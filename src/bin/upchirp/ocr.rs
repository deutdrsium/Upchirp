use super::*;
use std::sync::{
    Arc,
    mpsc::{self, Receiver, TryRecvError},
};
use windows::{
    ApplicationModel::DataTransfer::{Clipboard, ClipboardContentOptions, DataPackage},
    Win32::UI::{
        Controls::{EM_SETLIMITTEXT, EM_SETSEL},
        HiDpi::GetDpiForWindow,
    },
    core::HSTRING,
};

const ACTION: u32 = WM_APP + 30;
const CLOSE: usize = 2;
const ZH: usize = 10;
const EN: usize = 11;
const COPY: usize = 12;
const EDIT: usize = 13;

enum Task {
    Pending(Receiver<Result<String>>),
    Ready,
    Failed,
}

impl Task {
    fn start(work: impl FnOnce() -> Result<String> + Send + 'static) -> Result<Self> {
        // Each attempt owns a separate receiver. Dropping it retires all late replies.
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new().spawn(move || {
            let _ = tx.send(work());
        })?;
        Ok(Self::Pending(rx))
    }

    fn poll(&mut self) -> Option<Result<String>> {
        let Self::Pending(rx) = self else { return None };
        let result = match rx.try_recv() {
            Ok(Ok(text)) if text.trim().is_empty() => Err(Error::from(ERROR_NO_DATA.to_hresult())),
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(E_FAIL.into()),
        };
        *self = if result.is_ok() {
            Self::Ready
        } else {
            Self::Failed
        };
        Some(result)
    }

    fn confirm(&self, text: &str, write: impl FnOnce(&str) -> Result<()>) -> Result<()> {
        if !matches!(self, Self::Ready) || text.trim().is_empty() || text.contains('\0') {
            return Err(E_INVALIDARG.into());
        }
        if cancelled() {
            return Err(E_ABORT.into());
        }
        write(text)
    }
}

fn copy_text(text: &str) -> Result<()> {
    let content = DataPackage::new()?;
    content.SetText(&HSTRING::from(text))?;
    let options = ClipboardContentOptions::new()?;
    options.SetIsRoamable(false)?;
    options.SetIsAllowedInHistory(false)?;
    if cancelled() {
        return Err(E_ABORT.into());
    }
    if !Clipboard::SetContentWithOptions(&content, &options)? {
        return Err(E_FAIL.into());
    }
    // The write has committed. The tray process can serve delayed data if flushing fails.
    let _ = Clipboard::Flush();
    Ok(())
}

pub(super) struct Review {
    hwnd: HWND,
    image: Arc<Image>,
    task: Task,
}

impl Drop for Review {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if id == EDIT {
            if matches!(msg, WM_COPY | WM_CUT | WM_CONTEXTMENU)
                || (msg == WM_CHAR && matches!(w.0, 3 | 24))
            {
                return LRESULT(0);
            }
        } else if msg == WM_CLOSE || (msg == WM_COMMAND && w.0 >> 16 == BN_CLICKED as usize) {
            let action = if msg == WM_CLOSE { CLOSE } else { w.0 };
            let _ = PostMessageW(Some(hwnd), ACTION, WPARAM(action), l);
            return LRESULT(0);
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

impl Review {
    pub(super) fn new(owner: HWND, image: Image) -> Result<Self> {
        unsafe {
            let dpi = GetDpiForWindow(owner).max(96) as i32;
            let scale = |n: i32| n * dpi / 96;
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(
                MonitorFromRect(&image.bounds, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            )
            .ok()?;
            let work = monitor.rcWork;
            let (width, height) = (scale(480), scale(320));
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("#32770"),
                w!("文字识别（实验性）"),
                WS_CAPTION | WS_SYSMENU | WS_POPUP,
                work.left + (work.right - work.left - width) / 2,
                work.top + (work.bottom - work.top - height) / 2,
                width,
                height,
                Some(owner),
                None,
                None,
                None,
            )?;
            let review = Self {
                hwnd,
                image: Arc::new(image),
                task: Task::Failed,
            };
            SetWindowSubclass(hwnd, Some(subclass), 0, 0).ok()?;
            let mut area = RECT::default();
            GetClientRect(hwnd, &mut area)?;
            let y = area.bottom - scale(42);
            let edit = CreateWindowExW(
                WS_EX_CLIENTEDGE,
                w!("EDIT"),
                w!(""),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_TABSTOP
                    | WS_VSCROLL
                    | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32),
                scale(12),
                scale(12),
                area.right - scale(24),
                y - scale(22),
                Some(hwnd),
                Some(HMENU(EDIT as _)),
                None,
                None,
            )?;
            SetWindowSubclass(edit, Some(subclass), EDIT, 0).ok()?;
            SendMessageW(edit, EM_SETLIMITTEXT, Some(WPARAM(1_000_000)), None);
            for (id, title, x) in [
                (ZH, w!("识别中文"), 12),
                (EN, w!("识别英文"), 116),
                (CLOSE, w!("取消"), 256),
                (COPY, w!("确认复制"), 360),
            ] {
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("BUTTON"),
                    title,
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                    scale(x),
                    y,
                    scale(96),
                    scale(30),
                    Some(hwnd),
                    Some(HMENU(id as _)),
                    None,
                    None,
                )?;
            }
            Ok(review)
        }
    }

    fn start(&mut self, language: usize) -> Result<()> {
        let image = self.image.clone();
        let (w, h) = dimensions(image.bounds)?;
        let tag = if language == EN {
            "en-US"
        } else {
            "zh-Hans-CN"
        };
        self.task = Task::start(move || {
            upchirp_ocr::recognize(w as u32, h as u32, &image.pixels, tag).map(|r| r.plain_text())
        })?;
        unsafe {
            if SetTimer(Some(self.hwnd), 1, 35, None) == 0 {
                return Err(E_FAIL.into());
            }
            for id in [EDIT, COPY, EN, ZH] {
                let _ = EnableWindow(GetDlgItem(Some(self.hwnd), id as i32)?, false);
            }
            SetWindowTextW(
                GetDlgItem(Some(self.hwnd), EDIT as i32)?,
                if language == EN {
                    w!("正在识别英文…")
                } else {
                    w!("正在识别中文…")
                },
            )?;
            if IsWindowVisible(self.hwnd).as_bool() {
                let _ = SetFocus(Some(GetDlgItem(Some(self.hwnd), CLOSE as i32)?));
            }
        }
        Ok(())
    }

    fn update(&mut self) -> Result<()> {
        let Some(result) = self.task.poll() else {
            return Ok(());
        };
        unsafe {
            KillTimer(Some(self.hwnd), 1)?;
            let edit = GetDlgItem(Some(self.hwnd), EDIT as i32)?;
            let ready = result.is_ok();
            let text = match result {
                Ok(text) => text.replace('\n', "\r\n"),
                Err(e) if e.code() == ERROR_NO_DATA.to_hresult() => {
                    "未识别到文字。请更换语言或重新选择区域。".into()
                }
                Err(e) if e.code() == ERROR_NOT_SUPPORTED.to_hresult() => {
                    "系统未安装该识别语言。请选择其他语言。".into()
                }
                Err(e) if e.code() == E_INVALIDARG => "选区过大，请缩小选区后重试。".into(),
                Err(_) => "系统文字识别不可用。请重试或取消。".into(),
            };
            SetWindowTextW(edit, &HSTRING::from(text))?;
            for id in [EDIT, COPY, EN, ZH] {
                let _ = EnableWindow(
                    GetDlgItem(Some(self.hwnd), id as i32)?,
                    ready || id == ZH || id == EN,
                );
            }
            if ready && GetForegroundWindow() == self.hwnd {
                let _ = SetFocus(Some(edit));
            }
        }
        Ok(())
    }

    fn copy(&self, write: impl FnOnce(&str) -> Result<()>) -> Result<()> {
        unsafe {
            let edit = GetDlgItem(Some(self.hwnd), EDIT as i32)?;
            let len = GetWindowTextLengthW(edit);
            let mut buf = vec![0; len as usize + 1];
            if GetWindowTextW(edit, &mut buf) != len {
                return Err(E_FAIL.into());
            }
            self.task.confirm(
                &String::from_utf16(&buf[..len as usize]).map_err(|_| E_INVALIDARG)?,
                write,
            )
        }
    }
}

pub(super) fn handle(
    owner: HWND,
    shot: &mut Option<Shot>,
    last: &mut Option<RECT>,
    msg: &MSG,
) -> bool {
    let m = msg.message;
    let key = VIRTUAL_KEY(msg.wParam.0 as u16);
    let Some(s) = shot.as_mut() else { return false };
    let active = &mut s.review;
    if CANCEL.get()
        || s.drag.is_some()
        || (msg.hwnd == owner && m == WM_LBUTTONDOWN)
        || active
            .as_ref()
            .is_some_and(|review| s.selected != Some(review.image.bounds))
    {
        *active = None;
        return false;
    }
    if msg.hwnd == owner
        && m == WM_KEYDOWN
        && key == VK_O
        && msg.lParam.0 & (1 << 30) == 0
        && unsafe { GetKeyState(VK_CONTROL.0 as i32) } >= 0
    {
        #[cfg(feature = "annotate")]
        if s.editor.as_ref().is_some_and(|e| e.busy()) {
            return false;
        }
        if active.is_none()
            && let Some(bounds) = s.selected
        {
            let Ok(limit) = windows::Media::Ocr::OcrEngine::MaxImageDimension() else {
                alert(Some(owner), w!("系统文字识别不可用。"));
                return true;
            };
            if (bounds.right - bounds.left).max(bounds.bottom - bounds.top) as u32 > limit {
                alert(Some(owner), w!("选区过大，请缩小选区后重试。"));
                return true;
            }
            match s.final_image().and_then(|image| {
                let mut review = Review::new(owner, image)?;
                review.start(ZH)?;
                if cancelled() {
                    return Err(E_ABORT.into());
                }
                unsafe {
                    let _ = ShowWindow(review.hwnd, SW_SHOW);
                }
                Ok(review)
            }) {
                Ok(review) => s.review = Some(review),
                Err(_) if cancelled() => {}
                Err(_) => alert(Some(owner), w!("无法启动文字识别，请重试。")),
            }
        }
        return true;
    }
    let Some(review) = active.as_mut() else {
        return false;
    };
    let hwnd = review.hwnd;
    unsafe {
        if msg.hwnd == owner && m == WM_KEYDOWN {
            *active = None;
            return key == VK_ESCAPE;
        }
        if msg.hwnd != hwnd && !IsChild(hwnd, msg.hwnd).as_bool() {
            return false;
        }
        let result = match m {
            ACTION if msg.wParam.0 == CLOSE => {
                *active = None;
                return true;
            }
            WM_KEYDOWN if key == VK_ESCAPE => {
                *active = None;
                return true;
            }
            ACTION
                if matches!(msg.wParam.0, ZH | EN) && !matches!(review.task, Task::Pending(_)) =>
            {
                review.start(msg.wParam.0)
            }
            ACTION
                if msg.wParam.0 == COPY
                    && GetForegroundWindow() == hwnd
                    && GetDlgItem(Some(hwnd), COPY as i32)
                        .is_ok_and(|button| button.0 as isize == msg.lParam.0) =>
            {
                let result = review.copy(copy_text).map(|_| true);
                if complete(owner, shot, last, result).is_err() {
                    alert(Some(hwnd), w!("无法复制，请检查文字后重试。"));
                }
                return true;
            }
            WM_TIMER if msg.hwnd == hwnd && cancelled() => {
                *active = None;
                return true;
            }
            WM_TIMER if msg.hwnd == hwnd => review.update(),
            _ => {
                let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                if m == WM_KEYDOWN
                    && ((ctrl && matches!(key, VK_C | VK_X | VK_INSERT))
                        || (key == VK_DELETE && GetKeyState(VK_SHIFT.0 as i32) < 0))
                {
                    return true;
                }
                if m == WM_KEYDOWN && ctrl && key == VK_A {
                    SendMessageW(
                        GetDlgItem(Some(hwnd), EDIT as i32).unwrap_or_default(),
                        EM_SETSEL,
                        Some(WPARAM(0)),
                        Some(LPARAM(-1)),
                    );
                } else if !IsDialogMessageW(hwnd, msg).as_bool() {
                    let _ = TranslateMessage(msg);
                    DispatchMessageW(msg);
                }
                return true;
            }
        };
        if result.is_err() {
            *active = None;
            alert(Some(owner), w!("文字识别失败，请按 O 重试。"));
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(task: &mut Task) -> Result<String> {
        let start = std::time::Instant::now();
        loop {
            if let Some(answer) = task.poll() {
                return answer;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
    }

    #[test]
    fn cancel_and_late_reply() -> Result<()> {
        let (release, blocked) = mpsc::channel();
        let (done, finished) = mpsc::channel();
        let mut old = Task::start(move || {
            blocked.recv().unwrap();
            done.send(()).unwrap();
            Ok("过期".into())
        })?;
        assert!(old.poll().is_none());
        assert!(old.confirm("old", |_| panic!()).is_err());
        drop(old);
        let mut current = Task::start(|| Ok("新结果".into()))?;
        assert_eq!(wait(&mut current)?, "新结果");
        release.send(()).unwrap();
        finished.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(current.poll().is_none());
        assert!(matches!(current, Task::Ready));
        Ok(())
    }

    #[test]
    fn empty_and_error_never_copy() -> Result<()> {
        for (answer, code) in [
            (Ok(" \n".into()), ERROR_NO_DATA.to_hresult()),
            (
                Err(ERROR_NOT_SUPPORTED.to_hresult().into()),
                ERROR_NOT_SUPPORTED.to_hresult(),
            ),
            (Err(E_FAIL.into()), E_FAIL),
        ] {
            let mut task = Task::start(move || answer)?;
            assert_eq!(wait(&mut task).unwrap_err().code(), code);
            assert!(task.confirm("old", |_| panic!()).is_err());
        }
        Ok(())
    }

    #[test]
    fn hidden_review_copies_only_confirmed_edits() -> Result<()> {
        let image = Image {
            bounds: RECT {
                right: 32,
                bottom: 32,
                ..Default::default()
            },
            pixels: vec![255; 32 * 32 * 4],
        };
        let mut review = Review::new(HWND::default(), image)?;
        unsafe {
            assert!(!IsWindowVisible(review.hwnd).as_bool());
            review.start(EN)?;
            assert!(review.copy(|_| panic!()).is_err());
            let (tx, rx) = mpsc::channel();
            review.task = Task::Pending(rx);
            tx.send(Ok("原文\nText".into())).unwrap();
            review.update()?;
            let edit = GetDlgItem(Some(review.hwnd), EDIT as i32)?;
            let mut buf = [0; 64];
            let len = GetWindowTextW(edit, &mut buf);
            assert_eq!(
                String::from_utf16_lossy(&buf[..len as usize]),
                "原文\r\nText"
            );
            SetWindowTextW(edit, w!("  "))?;
            assert!(review.copy(|_| panic!()).is_err());
            SetWindowTextW(edit, w!("已修改\r\nEdited"))?;
            CANCEL.set(true);
            assert_eq!(review.copy(|_| panic!()).unwrap_err().code(), E_ABORT);
            CANCEL.set(false);
            assert!(review.copy(|_| Err(E_ACCESSDENIED.into())).is_err());
            let mut copied = String::new();
            review.copy(|s| {
                copied = s.to_owned();
                Ok(())
            })?;
            assert_eq!(copied, "已修改\r\nEdited");
            assert!(!IsWindowVisible(review.hwnd).as_bool());
        }
        Ok(())
    }
}
