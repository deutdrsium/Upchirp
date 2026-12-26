use super::*;
use std::{ffi::OsString, fs, io::Write, os::windows::ffi::OsStringExt, path::Path};
#[cfg(not(test))]
use windows::Win32::System::DataExchange::*;
#[cfg(test)]
mod clipboard_tests;
#[cfg(test)]
use clipboard_tests::{
    CloseClipboard, EmptyClipboard, GlobalAlloc, GlobalFree, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::{System::Memory::*, UI::Controls::Dialogs::*};

pub struct Image {
    pub bounds: RECT,
    pub pixels: Vec<u8>,
}

pub fn crop(screens: &[Image], bounds: RECT) -> Result<Image> {
    let (w, h) = dimensions(bounds)?;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(w * h * 4)
        .map_err(|_| Error::from(E_OUTOFMEMORY))?;
    pixels.resize(w * h * 4, 0);
    let mut any = false;
    for screen in screens {
        let b = screen.bounds;
        let (sw, _) = dimensions(b)?;
        let left = b.left.max(bounds.left);
        let right = b.right.min(bounds.right);
        let top = b.top.max(bounds.top);
        let bottom = b.bottom.min(bounds.bottom);
        if left >= right || top >= bottom {
            continue;
        }
        any = true;
        let len = (right - left) as usize * 4;
        for y in top..bottom {
            let src = ((y - b.top) as usize * sw + (left - b.left) as usize) * 4;
            let dst = ((y - bounds.top) as usize * w + (left - bounds.left) as usize) * 4;
            pixels[dst..dst + len].copy_from_slice(&screen.pixels[src..src + len]);
        }
    }
    if !any {
        return Err(E_INVALIDARG.into());
    }
    Ok(Image { bounds, pixels })
}

struct GlobalData(HGLOBAL);
impl Drop for GlobalData {
    fn drop(&mut self) {
        unsafe {
            let _ = GlobalFree(Some(self.0));
        }
    }
}

fn dib(image: &Image) -> Result<GlobalData> {
    let (w, h) = dimensions(image.bounds)?;
    if image.pixels.len() != w * h * 4 {
        return Err(E_INVALIDARG.into());
    }
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w as i32,
        biHeight: h as i32,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    unsafe {
        let data = GlobalData(GlobalAlloc(
            GMEM_MOVEABLE,
            header.biSize as usize + image.pixels.len(),
        )?);
        let ptr = GlobalLock(data.0).cast::<BITMAPINFOHEADER>();
        if ptr.is_null() {
            return Err(Error::from_thread());
        }
        ptr.write(header);
        let dst = std::slice::from_raw_parts_mut(ptr.add(1).cast::<u8>(), image.pixels.len());
        for (out, row) in dst
            .chunks_exact_mut(w * 4)
            .zip(image.pixels.rchunks_exact(w * 4))
        {
            out.copy_from_slice(row);
            for alpha in out.iter_mut().skip(3).step_by(4) {
                *alpha = 255;
            }
        }
        let _ = GlobalUnlock(data.0);
        Ok(data)
    }
}

fn retry_open(mut open: impl FnMut() -> Result<()>) -> Result<()> {
    for _ in 0..3 {
        match open() {
            Err(e) if e.code() == E_ACCESSDENIED => std::thread::sleep(Duration::from_millis(4)),
            result => return result,
        }
    }
    open()
}

pub fn copy(hwnd: HWND, image: &Image) -> Result<()> {
    const CF_DIB: u32 = 8;
    unsafe {
        let register = |name: PCWSTR| match RegisterClipboardFormatW(name) {
            0 => Err(Error::from_thread()),
            id => Ok(id),
        };
        let cloud = register(w!("CanUploadToCloudClipboard"))?;
        let history = register(w!("CanIncludeInClipboardHistory"))?;
        let zero = || GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size_of::<u32>()).map(GlobalData);
        let items = [(cloud, zero()?), (history, zero()?), (CF_DIB, dib(image)?)];
        retry_open(|| OpenClipboard(Some(hwnd)))?;
        let set = (|| -> Result<()> {
            if cancelled() {
                return Err(E_ABORT.into());
            }
            EmptyClipboard()?;
            for (format, data) in items {
                SetClipboardData(format, Some(HANDLE(data.0.0)))?;
                std::mem::forget(data);
            }
            Ok(())
        })();
        set.and(CloseClipboard())
    }
}

fn encode(image: &mut Image, out: impl Write) -> std::result::Result<(), png::EncodingError> {
    let b = image.bounds;
    let mut encoder = png::Encoder::new(out, (b.right - b.left) as u32, (b.bottom - b.top) as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    for px in image.pixels.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
        px[3] = 255;
    }
    let mut writer = encoder.write_header()?;
    let mut stream = writer.stream_writer()?;
    stream.write_all(&image.pixels)?;
    stream.finish()?;
    writer.finish()
}

#[cfg(all(test, feature = "annotate"))]
pub(super) fn encoded_pixels(image: &mut Image) -> Vec<u8> {
    let mut bytes = Vec::new();
    encode(image, &mut bytes).unwrap();
    bytes
}

fn write_png(path: &Path, mut image: Image) -> std::io::Result<()> {
    let tmp = path.with_file_name(format!(".upchirp-{}.tmp", std::process::id()));
    if cancelled() {
        return Err(std::io::ErrorKind::Interrupted.into());
    }
    let mut file = fs::File::create_new(&tmp)?;
    let result = encode(&mut image, &mut file)
        .map_err(std::io::Error::other)
        .and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| {
        if cancelled() {
            Err(std::io::ErrorKind::Interrupted.into())
        } else {
            fs::rename(&tmp, path)
        }
    });
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn save(hwnd: HWND, image: Image, directory: Option<&Path>) -> Result<bool> {
    let initial = directory.map(|p| windows::core::HSTRING::from(p.as_os_str()));
    let mut path = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: w!("PNG (*.png)\0*.png\0"),
        lpstrDefExt: w!("png"),
        lpstrInitialDir: initial
            .as_ref()
            .map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr())),
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    unsafe {
        if !GetSaveFileNameW(&mut dialog).as_bool() {
            if CommDlgExtendedError().0 == 0 {
                return Ok(false);
            }
            return Err(E_FAIL.into());
        }
    }
    if cancelled() {
        return Ok(false);
    }
    let end = path.iter().position(|&v| v == 0).ok_or(E_FAIL)?;
    let name = OsString::from_wide(&path[..end]);
    write_png(Path::new(&name), image).map_err(|_| Error::from(E_FAIL))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn sample() -> Image {
        Image {
            bounds: RECT {
                left: -1,
                top: 0,
                right: 0,
                bottom: 2,
            },
            pixels: vec![1, 2, 3, 0, 4, 5, 6, 0],
        }
    }

    #[test]
    fn dib_is_bottom_up_and_freed_on_rejection() {
        let memory = dib(&sample()).unwrap();
        let handle = memory.0;
        unsafe {
            let ptr = GlobalLock(handle).cast::<BITMAPINFOHEADER>();
            assert!(!ptr.is_null());
            assert_eq!(
                ((*ptr).biWidth, (*ptr).biHeight, (*ptr).biBitCount),
                (1, 2, 32)
            );
            assert_eq!(
                std::slice::from_raw_parts(ptr.add(1).cast::<u8>(), 8),
                [4, 5, 6, 255, 1, 2, 3, 255]
            );
            let _ = GlobalUnlock(handle);
            drop(memory);
            clipboard_tests::assert_freed_once(handle);
        }
    }

    #[test]
    fn busy_clipboard_retries_are_bounded() {
        let mut calls = 0;
        retry_open(|| {
            calls += 1;
            if calls < 3 {
                Err(E_ACCESSDENIED.into())
            } else {
                Ok(())
            }
        })
        .unwrap();
        assert_eq!(calls, 3);
        calls = 0;
        assert!(
            retry_open(|| {
                calls += 1;
                Err(E_ACCESSDENIED.into())
            })
            .is_err()
        );
        assert_eq!(calls, 4);
        let mut invalid = sample();
        invalid.pixels.pop();
        assert!(dib(&invalid).is_err());
    }

    #[test]
    fn png_retry_preserves_existing_file_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("upchirp-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("图.png");
        fs::write(&path, b"old").unwrap();
        CANCEL.set(true);
        assert_eq!(
            write_png(&path, sample()).unwrap_err().kind(),
            std::io::ErrorKind::Interrupted
        );
        CANCEL.set(false);
        assert_eq!(fs::read(&path).unwrap(), b"old");
        let tmp = dir.join(format!(".upchirp-{}.tmp", std::process::id()));
        fs::write(&tmp, b"lock").unwrap();
        assert!(write_png(&path, sample()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"old");
        fs::remove_file(tmp).unwrap();
        write_png(&path, sample()).unwrap();
        let bytes = fs::read(&path).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut data = [0; 8];
        let info = reader.next_frame(&mut data).unwrap();
        assert_eq!((info.width, info.height), (1, 2));
        assert_eq!(data, [3, 2, 1, 255, 6, 5, 4, 255]);
    }
}
