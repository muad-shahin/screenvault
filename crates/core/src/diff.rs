//! Perceptual frame-diff: decide whether the screen changed enough to be
//! worth storing + OCR-ing.
//!
//! The frame is box-downscaled to a 32x18 grayscale (luma) fingerprint.
//! The delta between two fingerprints is the mean absolute luma difference
//! expressed as a percentage of full scale (255). A blinking cursor or a
//! clock ticking one digit moves a handful of cells slightly and stays
//! well under the default 1.5% threshold; scrolling, switching windows,
//! or typing a paragraph crosses it.
//!
//! The pipeline compares against the last *captured* frame (not the last
//! seen frame), so slow gradual change accumulates until it crosses the
//! threshold instead of being skipped forever.

use crate::error::{Error, Result};

pub const FINGERPRINT_WIDTH: usize = 32;
pub const FINGERPRINT_HEIGHT: usize = 18;
pub const FINGERPRINT_LEN: usize = FINGERPRINT_WIDTH * FINGERPRINT_HEIGHT;

/// 32x18 luma fingerprint of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fingerprint(pub [u8; FINGERPRINT_LEN]);

/// Pixel layout of an input buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Rgba,
    Rgb,
    /// Windows-native order (SoftwareBitmap / GDI). Supported so the OCR
    /// and capture paths never need an extra conversion pass just for diff.
    Bgra,
}

impl PixelFormat {
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            PixelFormat::Rgba | PixelFormat::Bgra => 4,
            PixelFormat::Rgb => 3,
        }
    }
}

/// ITU-R BT.601 luma, integer approximation.
#[inline]
fn luma(r: u8, g: u8, b: u8) -> u32 {
    (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000
}

/// Box-downscale `pixels` (row-major, tightly packed) to a 32x18 luma
/// fingerprint. Each output cell averages every source pixel in its box,
/// so small frames upscale by replication and large frames average
/// thousands of pixels per cell — both fine for change detection.
pub fn fingerprint(
    pixels: &[u8],
    width: u32,
    height: u32,
    format: PixelFormat,
) -> Result<Fingerprint> {
    let (w, h) = (width as usize, height as usize);
    let bpp = format.bytes_per_pixel();
    if w == 0 || h == 0 || pixels.len() < w * h * bpp {
        return Err(Error::InvalidImage(format!(
            "buffer {} bytes too small for {width}x{height} {format:?}",
            pixels.len()
        )));
    }

    let mut cells = [0u8; FINGERPRINT_LEN];
    for cy in 0..FINGERPRINT_HEIGHT {
        // Source row range for this cell; at least one row.
        let y0 = cy * h / FINGERPRINT_HEIGHT;
        let y1 = ((cy + 1) * h / FINGERPRINT_HEIGHT).max(y0 + 1).min(h);
        for cx in 0..FINGERPRINT_WIDTH {
            let x0 = cx * w / FINGERPRINT_WIDTH;
            let x1 = ((cx + 1) * w / FINGERPRINT_WIDTH).max(x0 + 1).min(w);
            let mut sum: u64 = 0;
            let mut count: u64 = 0;
            for y in y0..y1 {
                let row = y * w * bpp;
                for x in x0..x1 {
                    let i = row + x * bpp;
                    let (r, g, b) = match format {
                        PixelFormat::Rgba | PixelFormat::Rgb => {
                            (pixels[i], pixels[i + 1], pixels[i + 2])
                        }
                        PixelFormat::Bgra => (pixels[i + 2], pixels[i + 1], pixels[i]),
                    };
                    sum += luma(r, g, b) as u64;
                    count += 1;
                }
            }
            cells[cy * FINGERPRINT_WIDTH + cx] = (sum / count.max(1)) as u8;
        }
    }
    Ok(Fingerprint(cells))
}

/// Mean absolute luma delta between two fingerprints, as a percentage of
/// full scale: `0.0` = identical, `100.0` = black vs white everywhere.
pub fn delta_pct(prev: &Fingerprint, cur: &Fingerprint) -> f32 {
    let sum: u32 = prev
        .0
        .iter()
        .zip(cur.0.iter())
        .map(|(a, b)| a.abs_diff(*b) as u32)
        .sum();
    (sum as f32 / FINGERPRINT_LEN as f32) / 255.0 * 100.0
}

/// Capture decision: `true` when there is no previous frame or the delta
/// reaches `threshold_pct`. Strictly-below skips, so a delta exactly at
/// the threshold captures.
pub fn should_capture(prev: Option<&Fingerprint>, cur: &Fingerprint, threshold_pct: f32) -> bool {
    match prev {
        None => true,
        Some(prev) => delta_pct(prev, cur) >= threshold_pct,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        rgba.repeat((w * h) as usize)
    }

    fn fp(pixels: &[u8], w: u32, h: u32) -> Fingerprint {
        fingerprint(pixels, w, h, PixelFormat::Rgba).unwrap()
    }

    #[test]
    fn identical_frames_have_zero_delta_and_skip() {
        let a = solid(320, 180, [40, 80, 120, 255]);
        let (fa, fb) = (fp(&a, 320, 180), fp(&a, 320, 180));
        assert_eq!(delta_pct(&fa, &fb), 0.0);
        assert!(!should_capture(Some(&fa), &fb, 1.5));
    }

    #[test]
    fn no_previous_frame_always_captures() {
        let a = fp(&solid(64, 64, [0, 0, 0, 255]), 64, 64);
        assert!(should_capture(None, &a, 1.5));
    }

    #[test]
    fn small_change_skips() {
        // A "blinking cursor": flip a 10x20 block in a 1920x1080 frame.
        let (w, h) = (1920, 1080);
        let mut a = solid(w, h, [200, 200, 200, 255]);
        let fa = fp(&a, w, h);
        for y in 500..520 {
            for x in 900..910 {
                let i = ((y * w + x) * 4) as usize;
                a[i..i + 4].copy_from_slice(&[0, 0, 0, 255]);
            }
        }
        let fb = fp(&a, w, h);
        assert!(delta_pct(&fa, &fb) < 1.5, "delta {}", delta_pct(&fa, &fb));
        assert!(!should_capture(Some(&fa), &fb, 1.5));
    }

    #[test]
    fn big_change_captures() {
        let a = fp(&solid(640, 360, [20, 20, 20, 255]), 640, 360);
        let b = fp(&solid(640, 360, [230, 230, 230, 255]), 640, 360);
        assert!(delta_pct(&a, &b) > 50.0);
        assert!(should_capture(Some(&a), &b, 1.5));
    }

    #[test]
    fn threshold_boundary_captures_at_exactly_threshold() {
        // Construct fingerprints with a known delta: every cell differs by
        // 51 => 51/255 = exactly 20.0%.
        let a = Fingerprint([0; FINGERPRINT_LEN]);
        let b = Fingerprint([51; FINGERPRINT_LEN]);
        assert!((delta_pct(&a, &b) - 20.0).abs() < 1e-4);
        assert!(should_capture(Some(&a), &b, 20.0), "at threshold: capture");
        assert!(!should_capture(Some(&a), &b, 20.01), "below: skip");
    }

    #[test]
    fn rgb_and_bgra_formats_agree_with_rgba() {
        let (w, h) = (96, 54);
        let mut rgba = Vec::new();
        let mut rgb = Vec::new();
        let mut bgra = Vec::new();
        for i in 0..(w * h) {
            let (r, g, b) = ((i % 251) as u8, (i % 241) as u8, (i % 239) as u8);
            rgba.extend_from_slice(&[r, g, b, 255]);
            rgb.extend_from_slice(&[r, g, b]);
            bgra.extend_from_slice(&[b, g, r, 255]);
        }
        let base = fp(&rgba, w, h);
        assert_eq!(base, fingerprint(&rgb, w, h, PixelFormat::Rgb).unwrap());
        assert_eq!(base, fingerprint(&bgra, w, h, PixelFormat::Bgra).unwrap());
    }

    #[test]
    fn gradient_fingerprint_is_not_flat() {
        let (w, h) = (320, 180);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                px[i] = (x * 255 / w) as u8;
                px[i + 3] = 255;
            }
        }
        let f = fp(&px, w, h);
        assert!(f.0[0] < f.0[FINGERPRINT_WIDTH - 1]);
    }

    #[test]
    fn undersized_buffer_errors() {
        assert!(fingerprint(&[0u8; 10], 100, 100, PixelFormat::Rgba).is_err());
        assert!(fingerprint(&[], 0, 10, PixelFormat::Rgba).is_err());
    }
}
