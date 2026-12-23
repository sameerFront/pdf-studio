//! Windows' built-in text recognizer (`Windows.Media.Ocr`). It runs in-process and
//! offline, and is only present for languages whose Windows language pack includes OCR.

use image::GrayImage;

/// One recognized word with its box in image pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

#[cfg(windows)]
mod imp {
    use super::Word;
    use crate::error::{EngineError, Result};
    use image::GrayImage;
    use windows::core::HSTRING;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    fn err(e: windows::core::Error) -> EngineError {
        EngineError::failed("windows-ocr", e.message())
    }

    fn engine(prefix: &str) -> windows::core::Result<Option<OcrEngine>> {
        for l in OcrEngine::AvailableRecognizerLanguages()? {
            let tag = l.LanguageTag()?.to_string().to_ascii_lowercase();
            if tag == prefix || tag.starts_with(&format!("{prefix}-")) {
                return OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&HSTRING::from(tag))?).map(Some);
            }
        }
        Ok(None)
    }

    pub fn is_available(prefix: &str) -> bool {
        matches!(engine(prefix), Ok(Some(_)))
    }

    pub fn recognize(img: &GrayImage, prefix: &str) -> Result<Option<Vec<Word>>> {
        let run = || -> windows::core::Result<Option<Vec<Word>>> {
            let Some(engine) = engine(prefix)? else { return Ok(None) };
            let max = OcrEngine::MaxImageDimension()?;
            if img.width() > max || img.height() > max {
                return Ok(None);
            }
            let w = DataWriter::new()?;
            w.WriteBytes(img.as_raw())?;
            let bmp = SoftwareBitmap::CreateCopyFromBuffer(
                &w.DetachBuffer()?,
                BitmapPixelFormat::Gray8,
                img.width() as i32,
                img.height() as i32,
            )?;
            let mut out = Vec::new();
            for line in engine.RecognizeAsync(&bmp)?.join()?.Lines()? {
                for word in line.Words()? {
                    let r = word.BoundingRect()?;
                    out.push(Word { text: word.Text()?.to_string(), x0: r.X, y0: r.Y, x1: r.X + r.Width, y1: r.Y + r.Height });
                }
            }
            Ok(Some(out))
        };
        run().map_err(err)
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn is_available(_: &str) -> bool {
        false
    }
    pub fn recognize(_: &image::GrayImage, _: &str) -> crate::error::Result<Option<Vec<super::Word>>> {
        Ok(None)
    }
}

/// Whether Windows can recognize the language (primary subtag, e.g. `ar`).
pub fn is_available(language: &str) -> bool {
    imp::is_available(language)
}

/// Recognize a page. `None` when Windows has no recognizer for the language.
pub fn recognize(img: &GrayImage, language: &str) -> crate::error::Result<Option<Vec<Word>>> {
    imp::recognize(img, language)
}
