use super::*;
use Action::*;
use Feature::*;
use preferences::Preferences;
use std::fs;

#[test]
fn effective_shortcuts_and_rollback() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("upchirp-keys-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("selection_style");
    fs::write(&path, "selection_style=plain").unwrap();
    let mut host = Host {
        prefs: Preferences::load(&path).unwrap(),
        mouse: true,
        path: Some(path.clone()),
        ..Default::default()
    };
    host.bind(|_, k| k.unwrap().key != VK_F8);
    let s = host.state(false);
    assert_eq!(s.mouse, "Win + 鼠标左键");
    assert_eq!(s.style, Style::Plain);
    assert_eq!(s.shortcuts[0].active, "Ctrl+Shift+F9");
    assert!(
        matches!(&s.shortcuts[0].registration,Registration::Fallback{wanted} if wanted=="Ctrl+Shift+F8")
    );
    host.mouse = false;
    assert!(host.state(false).mouse.is_empty());
    for name in ["F1", "F2", "F3", "F4", "Ctrl+F12"] {
        assert!(!host.replace_key(Capture, Hotkey::parse(name).unwrap(), |_, _| panic!())?);
    }
    let key = Hotkey::parse("Ctrl+Alt+K").unwrap();
    let old = host.keys[0];
    assert!(!host.replace_key(Capture, key, |_, _| false)?);
    assert_eq!(host.keys[0], old);
    host.path = None;
    let mut changes = Vec::new();
    assert!(
        host.replace_key(Capture, key, |id, k| {
            changes.push((id, k));
            true
        })
        .is_err()
    );
    assert_eq!(changes, [(110, Some(key)), (110, None)]);
    assert_eq!(host.keys[0], old);
    host.path = Some(path.clone());
    changes.clear();
    assert!(host.replace_key(Capture, key, |id, k| {
        changes.push((id, k));
        true
    })?);
    assert_eq!(changes, [(110, Some(key)), (100, None)]);
    assert_eq!(Preferences::load(&path).unwrap(), host.prefs);
    let mut msg = MSG {
        message: WM_HOTKEY,
        wParam: WPARAM(110),
        lParam: LPARAM(((key.key.0 as isize) << 16) | key.modifiers.0 as isize),
        ..Default::default()
    };
    assert_eq!(host.registered(&msg), Some(Capture));
    msg.wParam = WPARAM(100);
    assert_eq!(host.registered(&msg), None);
    for f in [Ocr, Pin, Rope, Annotate] {
        let i = f as usize;
        if !host.prefs.enabled(f) {
            assert!(host.state(false).shortcuts[i].active.is_empty());
            continue;
        }
        host.prefs.shortcuts[i] = Hotkey::parse("Ctrl+Alt+Q");
        host.bind(|_, _| true);
        assert!(host.keys[i].is_some());
        host.prefs.modules[i] = Some(false);
        host.bind(|_, _| true);
        assert_eq!(host.state(false).modules[i], Module::Off);
        assert!(host.keys[i].is_none());
        if f == Pin {
            assert_eq!(host.state(false).modules[Rope as usize], Module::Off);
        }
        host.prefs.modules[i] = Some(true);
        host.bind(|_, _| true);
        assert!(host.keys[i].is_some());
    }
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
    Ok(())
}
#[test]
fn startup_only_changes_own_entry_on_request() -> Result<()> {
    let cmd = &[34, 65, 34, 0];
    assert!(!startup_change(None, None, cmd, |_| panic!())?);
    assert!(startup_change(None, Some(cmd), cmd, |_| panic!())?);
    assert!(startup_change(Some(false), Some(&[66, 0]), cmd, |_| panic!()).is_err());
    assert!(startup_change(Some(true), None, cmd, |_| Err(E_ACCESSDENIED.into())).is_err());
    assert!(startup_change(Some(true), None, cmd, |on| {
        assert!(on);
        Ok(())
    })?);
    assert!(!startup_change(Some(false), Some(cmd), cmd, |on| {
        assert!(!on);
        Ok(())
    })?);
    Ok(())
}

fn actual() -> State {
    let mut state = State {
        modules: [
            Module::On,
            Module::Off,
            Module::NotInstalled,
            Module::NotInstalled,
            Module::NotInstalled,
        ],
        preference: Some(Theme::Light),
        ..Default::default()
    };
    state.shortcuts[0] = Shortcut {
        active: "Ctrl+Shift+F9".into(),
        registration: Registration::Fallback {
            wanted: "Ctrl+Shift+F8".into(),
        },
    };
    state.shortcuts[1].active = "Ctrl + P".into();
    state.shortcuts[2].active = "F12".into();
    state
}
fn prepare(w: &mut Window, dpi: u32) -> Result<()> {
    w.state.dpi = dpi;
    let (x, y) = if w.menu() {
        w.state.menu_size()
    } else {
        client_size(dpi)
    };
    w.surface = Some(Surface::new(
        SIZE {
            cx: x as i32,
            cy: y as i32,
        },
        w.menu(),
    )?);
    w.relayout()?;
    w.paint()
}

#[test]
fn hidden_pages_and_input() -> Result<()> {
    let mut host = Host::default();
    let w = host.settings.insert(Window::new(false, POINT::default())?);
    let hwnd = w.hwnd;
    let ctrl = MOD_CONTROL;
    let none = HOT_KEY_MODIFIERS(0);
    for dpi in [96, 120, 144, 192] {
        assert!(!w.visible());
        w.sync(&actual());
        w.refresh()?;
        assert!(!w.visible());
        let mut bounds = RECT::default();
        unsafe {
            GetClientRect(hwnd, &mut bounds)?;
        }
        assert_eq!(
            (bounds.right as u32, bounds.bottom as u32),
            client_size(w.state.dpi)
        );
        prepare(w, dpi)?;
        assert!(w.state.shortcuts[2].active.is_empty());
        let pt = |x, y| POINT {
            x: x * dpi as i32 / 96,
            y: y * dpi as i32 / 96,
        };
        let button = Record(Capture);
        let layout = w.layout.as_ref().unwrap();
        let r = layout.buttons.iter().find(|(a, _)| *a == button).unwrap().1;
        let y = ((r.top + r.bottom) * 0.5) as i32;
        let p = pt(((r.left + r.right) * 0.5) as i32, y);
        for hit in [
            pt(r.left.ceil() as i32 + 1, y),
            p,
            pt(r.right as i32 - 2, y),
        ] {
            assert_eq!(layout.hit_test(hit), Some(button));
        }
        assert_eq!(layout.hit_test(pt(450, 34)), None);
        w.pointer(WM_LBUTTONDOWN, p);
        w.pointer(WM_MOUSEMOVE, pt(100, 60));
        assert_eq!(w.pointer(WM_LBUTTONUP, p), None);
        w.pointer(WM_LBUTTONDOWN, p);
        assert_eq!(w.pointer(WM_LBUTTONUP, p), Some(button));
        w.activate(button)?;
        assert_eq!(w.state.recording, Some(Capture));
        assert_ne!(
            w.layout.as_ref().unwrap().hit_test(pt(276, 34)),
            Some(button)
        );
        w.key(VK_ESCAPE, false, none)?;
        assert_eq!(w.state.recording, None);
        assert_eq!(w.state.shortcuts[0].active, "Ctrl+Shift+F9");
        w.activate(button)?;
        assert_eq!(w.key(VK_P, false, ctrl)?, None);
        assert_eq!(w.state.conflict, Some(Capture));
        w.activate(button)?;
        assert_eq!(
            w.key(VK_F10, false, ctrl)?,
            Some((button, Hotkey::parse("Ctrl+F10")))
        );
        w.state.focus = None;
        for vk in [VK_TAB, VK_DOWN, VK_RETURN] {
            w.key(vk, false, none)?;
        }
        assert_eq!(w.state.pressed, Some(Navigate(Page::Appearance)));
        w.key(VK_RETURN, true, none)?;
        assert_eq!(
            w.layout.as_ref().unwrap().hit_test(pt(490, 194)),
            Some(Animation)
        );
        w.activate(Navigate(Page::General))?;
        w.key(VK_TAB, false, MOD_SHIFT)?;
        w.state.focus = Some(Startup);
        w.key(VK_SPACE, false, none)?;
        assert_eq!(w.key(VK_SPACE, true, none)?, Some((Startup, None)));
        assert!(!w.state.startup);
        w.activate(Navigate(Page::Features))?;
        w.hide();
        assert!(w.surface.is_none() && w.started.is_none() && w.layout.is_none());
    }
    w.refresh()?;
    assert!(host.accepts(&MSG {
        hwnd,
        ..Default::default()
    }));
    let hotkey = MSG {
        message: WM_HOTKEY,
        lParam: LPARAM(((VK_P.0 as isize) << 16) | MOD_CONTROL.0 as isize),
        ..Default::default()
    };
    assert!(!host.accepts(&hotkey));
    host.settings.as_mut().unwrap().activate(Record(Capture))?;
    assert!(host.accepts(&hotkey));
    assert_eq!(host.handle(&hotkey)?, None);
    assert_eq!(
        host.settings.as_ref().unwrap().state.conflict,
        Some(Capture)
    );
    assert!(!host.accepts(&hotkey));
    assert_eq!(
        host.handle(&MSG {
            hwnd,
            message: CLOSE,
            ..Default::default()
        })?,
        None
    );
    assert!(host.settings.as_ref().unwrap().surface.is_none());
    host.update(&actual())?;
    host.destroy();
    assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
    Ok(())
}

#[test]
fn hidden_menu_uses_actual_rows_and_alpha() -> Result<()> {
    let mut w = Window::new(true, POINT::default())?;
    let mut a = actual();
    a.mouse.clear();
    w.sync(&a);
    assert!(w.state.mouse.is_empty());
    prepare(&mut w, 96)?;
    let l = w.layout.as_ref().unwrap();
    assert_eq!(
        l.buttons.iter().map(|b| b.0).collect::<Vec<_>>(),
        [Run(Capture), Run(Ocr), Settings, Exit]
    );
    let s = w.surface.as_ref().unwrap();
    let pixels = unsafe {
        std::slice::from_raw_parts(s.bits.cast::<u8>(), (s.size.cx * s.size.cy * 4) as usize)
    };
    assert_eq!(&pixels[..4], &[0; 4]);
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|v| v[3] > 0 && v[3] < 255)
    );
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|v| v[..3].iter().all(|&c| c <= v[3]))
    );
    assert_eq!(w.activate(Settings)?, Some((Settings, None)));
    a.modules[1] = Module::NotInstalled;
    w.sync(&a);
    prepare(&mut w, 192)?;
    assert_eq!(w.state.menu_size(), (524, 378));
    w.key(VK_ESCAPE, false, HOT_KEY_MODIFIERS(0))?;
    assert!(!w.visible() && w.surface.is_none());
    let work = RECT {
        left: -1920,
        top: -20,
        right: 0,
        bottom: 1060,
    };
    let size = SIZE { cx: 524, cy: 378 };
    for anchor in [POINT { x: -1920, y: -20 }, POINT { x: 0, y: 1100 }] {
        let p = position(work, anchor, size, true);
        assert!(
            p.x >= work.left
                && p.y >= work.top
                && p.x + size.cx <= work.right
                && p.y + size.cy <= work.bottom
        );
    }
    Ok(())
}

#[test]
fn preferences_round_trip_and_failures() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "upchirp-settings-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir)?;
    let path = dir.join("prefs");
    assert_eq!(Preferences::load(&path)?, Preferences::default());
    fs::write(&path, "selection_style=plain\n")?;
    let mut prefs = Preferences::load(&path)?;
    assert_eq!(prefs.style, Style::Plain);
    prefs.theme = Some(Theme::Dark);
    prefs.modules[2] = Some(false);
    prefs.animation = false;
    prefs.shortcuts[0] = Hotkey::parse("Ctrl+Shift+F8");
    prefs.directory = Some(dir.join("啁啾=截图"));
    prefs.save(&path)?;
    assert_eq!(Preferences::load(&path)?, prefs);
    let mut bad = prefs.clone();
    let lock =
        std::os::windows::fs::OpenOptionsExt::share_mode(fs::OpenOptions::new().read(true), 1)
            .open(&path)?;
    bad.style = Style::Glow;
    assert!(bad.save(&path).is_err());
    drop(lock);
    assert_eq!(Preferences::load(&path)?, prefs);
    assert_eq!(fs::read_dir(&dir)?.count(), 1);
    bad.directory = Some("C:\\bad\nstartup=true".into());
    assert!(bad.save(&path).is_err());
    assert_eq!(Preferences::load(&path)?, prefs);
    fs::write(
        &path,
        "selection_style=?\nshortcut.capture=Ctrl+Ctrl+F8\nshortcut.ocr=F42\nmodule.pin=X\ntheme=?\ndirectory=relative\nstartup=true\n",
    )?;
    assert_eq!(Preferences::load(&path)?, Preferences::default());
    fs::write(&path, [0xff])?;
    assert!(Preferences::load(&path).is_err());
    assert!(prefs.save(&dir).is_err());
    assert!(dir.is_dir());
    fs::remove_dir_all(dir)
}

#[test]
#[ignore = "Offscreen fallback fixture"]
fn fallback_png() -> Result<()> {
    let mut w = Window::new(false, POINT::default())?;
    w.sync(&actual());
    prepare(&mut w, 96)?;
    let s = w.surface.as_ref().unwrap();
    let mut pixels =
        unsafe { std::slice::from_raw_parts(s.bits.cast::<u8>(), 530 * 268 * 4) }.to_vec();
    for v in pixels.as_chunks_mut::<4>().0 {
        v.swap(0, 2);
        v[3] = 255;
    }
    let mut png = png::Encoder::new(
        fs::File::create("target/host-fallback.png").unwrap(),
        530,
        268,
    );
    png.set_color(png::ColorType::Rgba);
    png.write_header()
        .unwrap()
        .write_image_data(&pixels)
        .unwrap();
    Ok(())
}
