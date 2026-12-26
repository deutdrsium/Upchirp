use windows::{
    Foundation::Rect,
    Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::{
        Foundation::{E_INVALIDARG, ERROR_NOT_SUPPORTED},
        System::Com::CoIncrementMTAUsage,
    },
    core::{Error, Result},
};

#[derive(Debug)]
pub struct Recognition {
    pub text: String,
    pub lines: Vec<Line>,
}

#[derive(Debug)]
pub struct Line {
    pub text: String,
    pub bounds: Option<Rect>,
    pub words: Vec<Word>,
}

#[derive(Debug)]
pub struct Word {
    pub text: String,
    pub bounds: Rect,
}

pub fn recognize(width: u32, height: u32, bgrx: &[u8], language: &str) -> Result<Recognition> {
    let size = width.checked_mul(height).and_then(|n| n.checked_mul(4));
    if bgrx.is_empty() || size.map(|n| n as usize) != Some(bgrx.len()) {
        return Err(Error::new(
            E_INVALIDARG,
            "Invalid BGRX dimensions or length",
        ));
    }
    // Keep the MTA alive for the lifetime of windows-rs's cached WinRT factories.
    static MTA: std::sync::OnceLock<Result<()>> = std::sync::OnceLock::new();
    MTA.get_or_init(|| unsafe { CoIncrementMTAUsage().map(|_| ()) })
        .clone()?;
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .spawn_scoped(scope, || run(width, height, bgrx, language))?
            .join()
            .unwrap_or_else(|_| {
                Err(Error::new(
                    windows::Win32::Foundation::E_FAIL,
                    "OCR thread failed",
                ))
            })
    })
}

fn run(width: u32, height: u32, bgrx: &[u8], tag: &str) -> Result<Recognition> {
    if width.max(height) > OcrEngine::MaxImageDimension()? {
        return Err(Error::new(E_INVALIDARG, "Image exceeds Windows OCR limit"));
    }
    let languages = OcrEngine::AvailableRecognizerLanguages()?;
    let mut selected = None;
    for i in 0..languages.Size()? {
        let language = languages.GetAt(i)?;
        if language
            .LanguageTag()?
            .to_string()
            .eq_ignore_ascii_case(tag)
        {
            selected = Some(language);
            break;
        }
    }
    let language = selected.ok_or_else(|| {
        Error::new(
            ERROR_NOT_SUPPORTED.to_hresult(),
            "OCR language not installed",
        )
    })?;
    let engine = OcrEngine::TryCreateFromLanguage(&language)?;
    let writer = DataWriter::new()?;
    writer.WriteBytes(bgrx)?;
    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        width as i32,
        height as i32,
        BitmapAlphaMode::Ignore,
    )?;
    let result = engine.RecognizeAsync(&bitmap)?.join()?;
    let source = result.Lines()?;
    let mut lines = Vec::new();
    for i in 0..source.Size()? {
        let line = source.GetAt(i)?;
        let items = line.Words()?;
        let mut words = Vec::new();
        for j in 0..items.Size()? {
            let word = items.GetAt(j)?;
            words.push(Word {
                text: word.Text()?.to_string(),
                bounds: word.BoundingRect()?,
            });
        }
        lines.push(Line {
            text: line.Text()?.to_string(),
            bounds: words.iter().map(|w| w.bounds).reduce(union),
            words,
        });
    }
    Ok(Recognition {
        text: lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        lines,
    })
}

fn union(a: Rect, b: Rect) -> Rect {
    let x = a.X.min(b.X);
    let y = a.Y.min(b.Y);
    Rect {
        X: x,
        Y: y,
        Width: (a.X + a.Width).max(b.X + b.Width) - x,
        Height: (a.Y + a.Height).max(b.Y + b.Height) - y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_input() {
        for (w, h, len) in [
            (0, 1, 0),
            (1, 0, 0),
            (2, 1, 7),
            (1, 1, 5),
            (u32::MAX, u32::MAX, 4),
        ] {
            assert_eq!(
                recognize(w, h, &vec![0; len], "en-US").unwrap_err().code(),
                E_INVALIDARG
            );
        }
    }

    #[test]
    fn line_bounds() {
        let a = Rect {
            X: 20.,
            Y: 3.,
            Width: 8.,
            Height: 10.,
        };
        let b = Rect {
            X: 1.,
            Y: 5.,
            Width: 12.,
            Height: 12.,
        };
        assert_eq!(
            union(a, b),
            Rect {
                X: 1.,
                Y: 3.,
                Width: 27.,
                Height: 14.
            }
        );
    }
}
