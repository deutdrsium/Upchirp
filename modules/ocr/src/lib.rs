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

impl Recognition {
    pub fn plain_text(&self) -> String {
        let mut out = String::with_capacity(self.text.len());
        for (i, line) in self.lines.iter().enumerate() {
            if i != 0 {
                out.push('\n');
            }
            let start = out.len();
            let mut rest = line.text.as_str();
            for (j, word) in line.words.iter().enumerate() {
                let next = rest.trim_start();
                let sep = &rest[..rest.len() - next.len()];
                let Some(tail) = next.strip_prefix(&word.text) else {
                    out.truncate(start);
                    rest = &line.text;
                    break;
                };
                if j == 0 || sep != " " || !tight_pair(&line.words[j - 1], word) {
                    out.push_str(sep);
                }
                out.push_str(&word.text);
                rest = tail;
            }
            out.push_str(rest);
        }
        out
    }
}

fn tight_pair(left: &Word, right: &Word) -> bool {
    let (Some(a), Some(b)) = (left.text.chars().next_back(), right.text.chars().next()) else {
        return false;
    };
    let han = |c| matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{20000}'..='\u{2fa1f}');
    let closing = "，。、；：！？）》】」』”’";
    let opening = "（《【「『“‘";
    let l = left.bounds;
    let r = right.bounds;
    let height = l.Height.max(r.Height);
    if height <= 0. || r.X <= l.X || r.Y >= l.Y + l.Height || l.Y >= r.Y + r.Height {
        return false;
    }
    // Full-width punctuation often has ink on just one side of the cell.
    if closing.contains(a) && han(b) && left.text.chars().count() == 1 {
        return r.X - l.X <= 1.1 * height;
    }
    if han(a) && opening.contains(b) && right.text.chars().count() == 1 {
        return r.X + r.Width - l.X - l.Width <= 1.1 * height;
    }
    let adjacent = (han(a) && han(b))
        || (closing.contains(b) && (han(a) || a.is_ascii_digit()))
        || (opening.contains(a) && (han(b) || b.is_ascii_digit()));
    adjacent && r.X - l.X - l.Width <= 0.25 * height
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

    fn line(text: &str, boxes: &[(&str, f32, f32)]) -> Line {
        Line {
            text: text.into(),
            bounds: None,
            words: boxes
                .iter()
                .map(|&(s, x, w)| Word {
                    text: s.into(),
                    bounds: Rect {
                        X: x,
                        Y: 0.,
                        Width: w,
                        Height: 20.,
                    },
                })
                .collect(),
        }
    }

    #[test]
    fn plain_text_preserves_separators_and_lines() {
        let lines = vec![
            line(
                "中 文 ， 你 好 ！",
                &[
                    ("中", 0., 18.),
                    ("文", 20., 18.),
                    ("，", 42., 5.),
                    ("你", 61., 18.),
                    ("好", 81., 18.),
                    ("！", 102., 4.),
                ],
            ),
            line(
                "甲 乙  丙 12 34",
                &[
                    ("甲", 0., 18.),
                    ("乙", 27., 18.),
                    ("丙", 47., 18.),
                    ("12", 68., 17.),
                    ("34", 86., 17.),
                ],
            ),
            line(
                "Hello, world! 中文 2026",
                &[
                    ("Hello,", 0., 48.),
                    ("world!", 49., 50.),
                    ("中文", 101., 40.),
                    ("2026", 142., 40.),
                ],
            ),
        ];
        let raw = "中 文 ， 你 好 ！\n甲 乙  丙 12 34\nHello, world! 中文 2026";
        let result = Recognition {
            text: raw.into(),
            lines,
        };
        assert_eq!(
            result.plain_text(),
            "中文，你好！\n甲 乙  丙 12 34\nHello, world! 中文 2026"
        );
        assert_eq!(result.text, raw);
    }

    #[test]
    fn unaligned_words_keep_original_line() {
        let text = "甲 乙…丙";
        let lines = vec![line(
            text,
            &[("甲", 0., 18.), ("乙", 20., 18.), ("丙", 60., 18.)],
        )];
        assert_eq!(
            Recognition {
                text: text.into(),
                lines
            }
            .plain_text(),
            text
        );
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
