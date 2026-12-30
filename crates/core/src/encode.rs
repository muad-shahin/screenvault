//! Frame encoding: downscale to at most 1920px wide, then lossy WebP.
//!
//! WebP reality check (investigated Stage 1): the pure-Rust `image-webp`
//! crate (0.2.5, the `image` crate's backend) DOES support lossy VP8
//! encoding with a 0–100 quality knob via
//! `EncoderParams { use_lossy: true, lossy_quality }` — its README states
//! "Encoder: This crate supports lossy and lossless encoding", and the
//! shipped source has a `lossy` encoder module. Compression ratio is
//! admittedly weaker than libwebp, but there is no C code, no libwebp
//! binding, and quality 60–90 maps directly onto `lossy_quality`.
//! (Note: the `image` crate's own default WebP path is lossless-only and
//! ignores quality, which is why we call `image-webp` directly and use
//! `image` only for resize/decode.)
//!
//! Alpha is dropped before encoding (screenshots are opaque); encoding
//! RGB avoids a lossless alpha chunk bloating every file.

use crate::error::{Error, Result};
use std::path::PathBuf;

/// Frames wider than this are downscaled (aspect preserved) before
/// encoding and OCR, bounding both file size and OCR cost on 4K displays.
pub const MAX_FRAME_WIDTH: u32 = 1920;

/// Result of encoding one frame.
#[derive(Debug, Clone)]
pub struct EncodedImage {
    /// Complete WebP file bytes (RIFF container, lossy VP8 chunk).
    pub bytes: Vec<u8>,
    /// Stored image dimensions (after downscale).
    pub width: u32,
    pub height: u32,
    /// The downscaled RGBA pixels that were encoded. OCR runs on exactly
    /// these pixels so word boxes line up with the stored image.
    pub rgba: Vec<u8>,
}

/// Downscale RGBA to `max_width` if wider (Triangle filter: fast, good
/// text legibility), otherwise return the input unchanged.
pub fn downscale_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    max_width: u32,
) -> Result<(Vec<u8>, u32, u32)> {
    validate_rgba(rgba, width, height)?;
    if width <= max_width {
        return Ok((rgba.to_vec(), width, height));
    }
    let new_height = ((height as u64 * max_width as u64) / width as u64).max(1) as u32;
    let img = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| Error::InvalidImage("rgba buffer size mismatch".into()))?;
    let resized = image::imageops::resize(
        &img,
        max_width,
        new_height,
        image::imageops::FilterType::Triangle,
    );
    Ok((resized.into_raw(), max_width, new_height))
}

fn validate_rgba(rgba: &[u8], width: u32, height: u32) -> Result<()> {
    if width == 0 || height == 0 || rgba.len() < (width as usize) * (height as usize) * 4 {
        return Err(Error::InvalidImage(format!(
            "buffer {} bytes too small for {width}x{height} RGBA",
            rgba.len()
        )));
    }
    Ok(())
}

/// Encode an RGBA frame as lossy WebP at `quality` (clamped to 1..=100;
/// settings restrict it to 60..=90), downscaling to [`MAX_FRAME_WIDTH`]
/// first.
pub fn encode_webp(rgba: &[u8], width: u32, height: u32, quality: u8) -> Result<EncodedImage> {
    let (rgba, width, height) = downscale_rgba(rgba, width, height, MAX_FRAME_WIDTH)?;

    // Drop alpha: RGB input keeps the encoder on the plain VP8 path.
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for px in rgba.chunks_exact(4) {
        rgb.extend_from_slice(&px[..3]);
    }

    let mut bytes = Vec::new();
    let mut encoder = image_webp::WebPEncoder::new(&mut bytes);
    let mut params = image_webp::EncoderParams::default();
    params.use_lossy = true;
    params.lossy_quality = quality.clamp(1, 100);
    encoder.set_params(params);
    encoder
        .encode(&rgb, width, height, image_webp::ColorType::Rgb8)
        .map_err(|e| Error::Encode(e.to_string()))?;

    Ok(EncodedImage {
        bytes,
        width,
        height,
        rgba,
    })
}

/// Relative path for a frame captured at `captured_at_ms` (Unix epoch ms):
/// `frames/YYYY-MM-DD/HH-MM-SS-mmm.webp`, in **UTC**.
///
/// UTC (not local time) is deliberate: paths stay unique and sortable
/// across DST transitions and timezone travel, and no timezone database
/// is needed. The UI converts `captured_at_ms` to local time for display;
/// the folder date is only an on-disk organization detail. The full path
/// is `data_dir.join(frame_rel_path(..))`, i.e. `data/frames/...` when
/// the data dir is named `data`.
///
/// Conversion is implemented manually (civil-from-days algorithm) to
/// avoid a date/time dependency for one formatting call.
pub fn frame_rel_path(captured_at_ms: i64) -> PathBuf {
    let (year, month, day, hh, mm, ss, ms) = utc_parts(captured_at_ms);
    PathBuf::from(format!(
        "frames/{year:04}-{month:02}-{day:02}/{hh:02}-{mm:02}-{ss:02}-{ms:03}.webp"
    ))
}

/// Split epoch milliseconds into UTC calendar parts.
/// (Howard Hinnant's civil-from-days algorithm.)
pub fn utc_parts(epoch_ms: i64) -> (i64, u32, u32, u32, u32, u32, u32) {
    let ms_of_day = epoch_ms.rem_euclid(86_400_000);
    let days = epoch_ms.div_euclid(86_400_000);
    let (hh, rem) = ((ms_of_day / 3_600_000) as u32, ms_of_day % 3_600_000);
    let (mm, rem) = ((rem / 60_000) as u32, rem % 60_000);
    let (ss, ms) = ((rem / 1_000) as u32, (rem % 1_000) as u32);

    // Days since 1970-01-01 -> civil date. Shift epoch to 0000-03-01 so
    // leap day falls at the end of the "year".
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097); // day of era [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // year of era
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // day of year (Mar-based)
    let mp = (5 * doy + 2) / 153; // month index, Mar=0
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if month <= 2 { y + 1 } else { y };
    (year, month, day, hh, mm, ss, ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: u32, h: u32) -> Vec<u8> {
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                px[i] = (x * 255 / w.max(1)) as u8;
                px[i + 1] = (y * 255 / h.max(1)) as u8;
                px[i + 2] = 128;
                px[i + 3] = 255;
            }
        }
        px
    }

    #[test]
    fn encodes_valid_lossy_webp_and_decodes_back() {
        let enc = encode_webp(&gradient(640, 360), 640, 360, 75).unwrap();
        assert_eq!(&enc.bytes[0..4], b"RIFF");
        assert_eq!(&enc.bytes[8..12], b"WEBP");
        // Lossy VP8 chunk, not lossless VP8L: quality is really applied.
        assert_eq!(&enc.bytes[12..16], b"VP8 ", "expected lossy VP8 chunk");
        assert_eq!((enc.width, enc.height), (640, 360));

        let decoded = image::load_from_memory_with_format(&enc.bytes, image::ImageFormat::WebP)
            .expect("encoded webp must decode");
        assert_eq!((decoded.width(), decoded.height()), (640, 360));
    }

    #[test]
    fn lower_quality_produces_smaller_file() {
        // Noisy content so quality has something to trade away.
        let (w, h) = (480, 270);
        let mut px = vec![0u8; (w * h * 4) as usize];
        let mut state = 0x1234_5678u32;
        for chunk in px.chunks_exact_mut(4) {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            chunk[0] = (state >> 24) as u8;
            chunk[1] = (state >> 16) as u8;
            chunk[2] = (state >> 8) as u8;
            chunk[3] = 255;
        }
        let low = encode_webp(&px, w, h, 60).unwrap();
        let high = encode_webp(&px, w, h, 90).unwrap();
        assert!(
            low.bytes.len() < high.bytes.len(),
            "q60 {} !< q90 {}",
            low.bytes.len(),
            high.bytes.len()
        );
    }

    #[test]
    fn downscales_wider_than_1920_preserving_aspect() {
        let enc = encode_webp(&gradient(3840, 2160), 3840, 2160, 75).unwrap();
        assert_eq!((enc.width, enc.height), (1920, 1080));
        assert_eq!(enc.rgba.len(), 1920 * 1080 * 4);
    }

    #[test]
    fn small_frames_are_not_upscaled() {
        let (px, w, h) = downscale_rgba(&gradient(800, 600), 800, 600, MAX_FRAME_WIDTH).unwrap();
        assert_eq!((w, h), (800, 600));
        assert_eq!(px.len(), 800 * 600 * 4);
    }

    #[test]
    fn rel_path_format_utc() {
        // 2026-12-29T21:10:27.123Z
        let ms = 1_798_578_627_123;
        assert_eq!(
            frame_rel_path(ms).to_string_lossy().replace('\\', "/"),
            "frames/2026-12-29/21-10-27-123.webp"
        );
        // Epoch and a leap day.
        assert_eq!(
            frame_rel_path(0).to_string_lossy().replace('\\', "/"),
            "frames/1970-01-01/00-00-00-000.webp"
        );
        // 2024-02-29T12:00:00Z
        assert_eq!(utc_parts(1_709_208_000_000), (2024, 2, 29, 12, 0, 0, 0));
        // Year boundary: 2025-12-31T23:59:59.999Z + 1ms
        assert_eq!(utc_parts(1_767_225_600_000), (2026, 1, 1, 0, 0, 0, 0));
    }

    #[test]
    fn invalid_buffer_errors() {
        assert!(encode_webp(&[0u8; 16], 100, 100, 75).is_err());
    }
}
