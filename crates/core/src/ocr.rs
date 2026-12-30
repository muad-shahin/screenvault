//! OCR providers.
//!
//! Production OCR is the native Windows engine (`Windows.Media.Ocr`)
//! created from the user's profile languages, so Arabic + English work
//! with zero model downloads — whatever language packs the user has
//! installed in Windows are what get recognized. If no OCR-capable
//! language is installed, engine creation fails and we surface the typed
//! [`Error::OcrUnavailable`] so the UI can show install guidance.
//!
//! [`MockOcrProvider`] is deterministic synthetic OCR for Linux builds,
//! tests, and UI demo mode.

use crate::error::Result;
use crate::types::WordBox;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OcrResult {
    /// Full recognized text, lines joined with `\n`.
    pub text: String,
    /// Words with boxes normalized to 0..=1 against the input image.
    pub words: Vec<WordBox>,
}

/// Recognizes text in an RGBA frame (the downscaled pixels that get
/// stored, so boxes align with the saved image).
pub trait OcrProvider {
    fn recognize(&self, rgba: &[u8], width: u32, height: u32) -> Result<OcrResult>;
}

/// Deterministic mock: returns the same configured result for every frame.
/// Default content mixes Arabic and English so search/UI work can be
/// exercised end-to-end on Linux.
#[derive(Debug, Clone)]
pub struct MockOcrProvider {
    result: OcrResult,
}

impl Default for MockOcrProvider {
    fn default() -> Self {
        Self::new(OcrResult {
            text: "مرحبا بالعالم\nHello ScreenVault مرحبا".to_string(),
            words: vec![
                WordBox {
                    text: "مرحبا".into(),
                    x: 0.55,
                    y: 0.10,
                    width: 0.15,
                    height: 0.05,
                },
                WordBox {
                    text: "بالعالم".into(),
                    x: 0.35,
                    y: 0.10,
                    width: 0.18,
                    height: 0.05,
                },
                WordBox {
                    text: "Hello".into(),
                    x: 0.10,
                    y: 0.20,
                    width: 0.12,
                    height: 0.05,
                },
                WordBox {
                    text: "ScreenVault".into(),
                    x: 0.24,
                    y: 0.20,
                    width: 0.22,
                    height: 0.05,
                },
                WordBox {
                    text: "مرحبا".into(),
                    x: 0.48,
                    y: 0.20,
                    width: 0.15,
                    height: 0.05,
                },
            ],
        })
    }
}

impl MockOcrProvider {
    pub fn new(result: OcrResult) -> Self {
        Self { result }
    }

    /// Mock that returns plain text with no word boxes.
    pub fn with_text(text: impl Into<String>) -> Self {
        Self::new(OcrResult {
            text: text.into(),
            words: Vec::new(),
        })
    }
}

impl OcrProvider for MockOcrProvider {
    fn recognize(&self, _rgba: &[u8], _width: u32, _height: u32) -> Result<OcrResult> {
        Ok(self.result.clone())
    }
}

/// Native Windows OCR (`Windows.Media.Ocr::OcrEngine`).
///
/// The engine is created once from the user's profile languages
/// (`TryCreateFromUserProfileLanguages`). Frames are handed over as a
/// BGRA8 `SoftwareBitmap` copied from an `IBuffer`
/// (`SoftwareBitmap::CreateCopyFromBuffer`) — the most direct route, no
/// image encode/decode round-trip through a stream. `RecognizeAsync` is
/// blocked on with `.join()` (windows-future 0.3's blocking wait);
/// the pipeline runs on its own thread.
#[cfg(windows)]
pub struct WindowsOcrProvider {
    engine: windows::Media::Ocr::OcrEngine,
}

#[cfg(windows)]
impl WindowsOcrProvider {
    /// Create the engine. Fails with [`crate::Error::OcrUnavailable`] when
    /// Windows has no OCR language pack for any profile language (the
    /// user needs Settings → Time & language → Language & region → add
    /// Arabic/English with the OCR optional feature).
    pub fn new() -> Result<Self> {
        use crate::error::Error;
        use windows::Media::Ocr::OcrEngine;

        let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|e| {
            Error::OcrUnavailable(format!(
                "TryCreateFromUserProfileLanguages failed ({e}); \
                 install an OCR language pack (Arabic/English) in Windows Settings"
            ))
        })?;
        Ok(Self { engine })
    }

    /// BCP-47 tag of the recognizer language Windows picked, for display
    /// in settings/diagnostics. `None` if it cannot be read.
    pub fn recognizer_language(&self) -> Option<String> {
        self.engine
            .RecognizerLanguage()
            .and_then(|lang| lang.LanguageTag())
            .map(|tag| tag.to_string())
            .ok()
    }
}

#[cfg(windows)]
impl OcrProvider for WindowsOcrProvider {
    fn recognize(&self, rgba: &[u8], width: u32, height: u32) -> Result<OcrResult> {
        use crate::error::Error;
        use windows::core::Interface;
        use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
        use windows::Storage::Streams::Buffer;
        use windows::Win32::System::WinRT::IBufferByteAccess;

        let expected = (width as usize) * (height as usize) * 4;
        if width == 0 || height == 0 || rgba.len() < expected {
            return Err(Error::InvalidImage(format!(
                "buffer {} bytes too small for {width}x{height} RGBA",
                rgba.len()
            )));
        }
        // OcrEngine rejects images larger than MaxImageDimension on either
        // axis. Our frames are downscaled to <=1920 wide before OCR, so
        // this only trips on pathological aspect ratios; fail typed
        // rather than letting WinRT throw an opaque error.
        if let Ok(max_dim) = windows::Media::Ocr::OcrEngine::MaxImageDimension() {
            if width > max_dim || height > max_dim {
                return Err(Error::Ocr(format!(
                    "frame {width}x{height} exceeds OCR max dimension {max_dim}"
                )));
            }
        }

        // Copy RGBA -> BGRA into a WinRT buffer.
        let buffer = Buffer::Create(expected as u32)
            .map_err(|e| Error::Ocr(format!("Buffer::Create failed: {e}")))?;
        let byte_access: IBufferByteAccess = buffer
            .cast()
            .map_err(|e| Error::Ocr(format!("IBufferByteAccess cast failed: {e}")))?;
        // SAFETY: byte_access.Buffer() points to `expected` writable bytes
        // owned by `buffer`, which outlives this copy.
        unsafe {
            let dst = byte_access
                .Buffer()
                .map_err(|e| Error::Ocr(format!("IBufferByteAccess::Buffer failed: {e}")))?;
            let dst = std::slice::from_raw_parts_mut(dst, expected);
            for (d, s) in dst.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
                d[0] = s[2]; // B
                d[1] = s[1]; // G
                d[2] = s[0]; // R
                d[3] = 255; // opaque
            }
        }
        buffer
            .SetLength(expected as u32)
            .map_err(|e| Error::Ocr(format!("Buffer::SetLength failed: {e}")))?;

        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            width as i32,
            height as i32,
        )
        .map_err(|e| Error::Ocr(format!("CreateCopyFromBuffer failed: {e}")))?;

        let result = self
            .engine
            .RecognizeAsync(&bitmap)
            .and_then(|op| op.join())
            .map_err(|e| Error::Ocr(format!("RecognizeAsync failed: {e}")))?;

        let mut lines: Vec<String> = Vec::new();
        let mut words: Vec<WordBox> = Vec::new();
        let ocr_lines = result
            .Lines()
            .map_err(|e| Error::Ocr(format!("OcrResult::Lines failed: {e}")))?;
        for line in ocr_lines {
            if let Ok(text) = line.Text() {
                let text = text.to_string();
                if !text.trim().is_empty() {
                    lines.push(text);
                }
            }
            if let Ok(line_words) = line.Words() {
                for word in line_words {
                    let (Ok(text), Ok(rect)) = (word.Text(), word.BoundingRect()) else {
                        continue;
                    };
                    words.push(
                        WordBox {
                            text: text.to_string(),
                            x: rect.X / width as f32,
                            y: rect.Y / height as f32,
                            width: rect.Width / width as f32,
                            height: rect.Height / height as f32,
                        }
                        .clamped(),
                    );
                }
            }
        }

        // Prefer line-joined text (preserves layout); fall back to the
        // engine's flat text if lines came back empty.
        let text = if lines.is_empty() {
            result.Text().map(|t| t.to_string()).unwrap_or_default()
        } else {
            lines.join("\n")
        };
        Ok(OcrResult { text, words })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_default_is_arabic_and_english_with_boxes() {
        let mock = MockOcrProvider::default();
        let r = mock.recognize(&[0u8; 4], 1, 1).unwrap();
        assert!(r.text.contains("مرحبا"));
        assert!(r.text.contains("Hello"));
        assert_eq!(r.words.len(), 5);
        for w in &r.words {
            assert!((0.0..=1.0).contains(&w.x));
            assert!((0.0..=1.0).contains(&w.y));
            assert!(w.x + w.width <= 1.0 + f32::EPSILON);
        }
        // Deterministic: same result every call.
        assert_eq!(r, mock.recognize(&[], 0, 0).unwrap());
    }

    #[test]
    fn mock_custom_text() {
        let mock = MockOcrProvider::with_text("فاتورة invoice 42");
        let r = mock.recognize(&[], 0, 0).unwrap();
        assert_eq!(r.text, "فاتورة invoice 42");
        assert!(r.words.is_empty());
    }
}
