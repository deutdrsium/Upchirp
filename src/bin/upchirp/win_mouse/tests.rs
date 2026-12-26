use super::*;

fn event(vk: VIRTUAL_KEY, down: bool, time: u32) -> KBDLLHOOKSTRUCT {
    KBDLLHOOKSTRUCT {
        vkCode: vk.0 as u32,
        flags: if down { Default::default() } else { LLKHF_UP },
        time,
        ..Default::default()
    }
}
impl Keys {
    fn key(&mut self, g: &Gesture, vk: VIRTUAL_KEY, down: bool) -> bool {
        self.keyboard(g, &event(vk, down, 0), |_| false, || panic!(), || panic!())
    }
}

#[test]
fn short_press_exact_hold_repeat_and_release_race() {
    for win in [VK_LWIN, VK_RWIN] {
        for elapsed in [399, 400, 401] {
            for timer_first in [true, false] {
                let g = Gesture::new();
                let mut k = Keys::default();
                let start = u32::MAX - 200;
                let masks = Cell::new(0);
                let wakes = Cell::new(0);
                let mask = || {
                    masks.set(masks.get() + 1);
                    true
                };
                let wake = || {
                    wakes.set(wakes.get() + 1);
                    true
                };
                let pressed = |v| v == win;
                let send = |k: &mut Keys, down, ms| {
                    assert!(!k.keyboard(
                        &g,
                        &event(win, down, start.wrapping_add(ms)),
                        pressed,
                        mask,
                        wake
                    ))
                };
                send(&mut k, true, 0);
                send(&mut k, true, 250);
                k.timeout(&g, start.wrapping_add(399), pressed, mask, wake);
                assert_eq!(g.phase.load(SeqCst), ARMED);
                let now = start.wrapping_add(elapsed);
                if timer_first {
                    k.timeout(&g, now, pressed, mask, wake);
                    assert_eq!(
                        g.phase.load(SeqCst),
                        if elapsed >= 400 { FREE } else { ARMED }
                    );
                    send(&mut k, true, elapsed);
                }
                send(&mut k, false, elapsed);
                k.timeout(&g, now + 900, pressed, mask, wake);
                let count = usize::from(elapsed >= 400);
                assert_eq!((masks.get(), wakes.get()), (count, count));
                assert_eq!(g.phase.load(SeqCst), if count == 1 { FREE } else { IDLE });
                assert!(k.since.is_none());
                assert_eq!(k.win, 0);
            }
        }
    }
}

#[test]
fn conflicts_cancel_until_the_next_physical_press() {
    let g = Gesture::new();
    let mut k = Keys::default();
    for key in [
        VK_E, VK_TAB, VK_LMENU, VK_RMENU, VK_CONTROL, VK_SHIFT, VK_RWIN, VK_ESCAPE,
    ] {
        assert!(!k.key(&g, VK_LWIN, true));
        assert!(!k.key(&g, key, true));
        assert!(!k.key(&g, key, false));
        assert!(!k.key(&g, VK_LWIN, true));
        k.timeout(&g, 500, |_| true, || panic!(), || panic!());
        assert_eq!(g.phase.load(SeqCst), IDLE);
        assert!(!k.key(&g, VK_LWIN, false));
    }
    for key in [
        VK_E, VK_LBUTTON, VK_RBUTTON, VK_CONTROL, VK_SHIFT, VK_MENU, VK_RWIN,
    ] {
        k.keyboard(
            &g,
            &event(VK_LWIN, true, 0),
            |v| v == key,
            || panic!(),
            || panic!(),
        );
        assert!(k.since.is_none());
        k.key(&g, VK_LWIN, false);
    }
    for msg in [
        WM_RBUTTONDOWN,
        WM_MOUSEWHEEL,
        WM_MBUTTONDOWN,
        WM_XBUTTONDOWN,
    ] {
        k.key(&g, VK_RWIN, true);
        assert!(!mouse(&mut k, &g, msg, A));
        k.key(&g, VK_RWIN, true);
        assert!(k.since.is_none());
        k.key(&g, VK_RWIN, false);
    }
    let mut injected = event(VK_RWIN, true, 0);
    injected.flags |= LLKHF_INJECTED;
    k.keyboard(&g, &injected, |_| false, || panic!(), || panic!());
    assert_eq!(g.phase.load(SeqCst), IDLE);
    k.key(&g, VK_RWIN, true);
    injected.flags |= LLKHF_UP;
    injected.time = 500;
    k.keyboard(&g, &injected, |_| false, || panic!(), || panic!());
    assert_eq!(g.phase.load(SeqCst), ARMED);
    assert!(!mouse(&mut k, &g, WM_MOUSEMOVE, A));
    k.timeout(&g, 400, |v| v == VK_RWIN, || true, || true);
    assert_eq!(g.phase.load(SeqCst), FREE);
}

#[test]
fn interrupted_or_failed_hold_releases_the_reservation() {
    for phase in [IDLE, BUSY, RECORDING] {
        for (held, mask, wake) in [
            (false, true, true),
            (true, false, true),
            (true, true, false),
        ] {
            let g = Gesture::new();
            let mut k = Keys::default();
            k.key(&g, VK_LWIN, true);
            if phase != IDLE {
                assert!(g.change(ARMED, phase));
            }
            k.timeout(
                &g,
                400,
                |v| held && v == VK_LWIN,
                || {
                    assert_eq!(phase, IDLE);
                    mask
                },
                || wake,
            );
            assert_eq!(g.phase.load(SeqCst), phase);
            g.reset();
            k.key(&g, VK_LWIN, true);
            k.timeout(&g, 999, |v| v == VK_LWIN, || panic!(), || panic!());
            assert_eq!(g.phase.load(SeqCst), IDLE);
            k.key(&g, VK_LWIN, false);
            k.key(&g, VK_LWIN, true);
            k.timeout(&g, 400, |v| v == VK_LWIN, || true, || true);
            assert!(k.key(&g, VK_ESCAPE, true));
            assert_eq!(g.phase.load(SeqCst), ABORT);
            g.reset();
            assert!(k.key(&g, VK_ESCAPE, false));
            assert!(mouse(&mut k, &g, WM_LBUTTONDOWN, A));
            assert_eq!(g.phase.load(SeqCst), HELD);
        }
    }
}

#[test]
fn alt_click_keeps_the_down_point_and_never_requests_a_second_freeze() {
    for win in [VK_LWIN, VK_RWIN] {
        for alt in [VK_LMENU, VK_RMENU] {
            for order in [0, 1, 2] {
                let g = Gesture::new();
                let mut k = Keys::default();
                let wakes = Cell::new(0);
                let wake = || {
                    wakes.set(wakes.get() + 1);
                    true
                };
                if order == 0 {
                    k.key(&g, alt, true);
                }
                k.key(&g, win, true);
                if order == 2 {
                    k.timeout(&g, 400, |v| v == win, || true, wake);
                }
                if order != 0 {
                    k.key(&g, alt, true);
                }
                k.timeout(&g, 600, |v| v == win, || panic!(), || panic!());
                assert!(k.mouse(
                    &g,
                    WM_LBUTTONDOWN,
                    A,
                    |v| v == win || v == VK_MENU,
                    || true,
                    wake
                ));
                assert!(!mouse(&mut k, &g, WM_MOUSEMOVE, B));
                assert!(!k.key(&g, alt, false));
                assert!(!k.key(&g, win, false));
                assert!(mouse(&mut k, &g, WM_LBUTTONUP, B));
                assert_eq!(wakes.get(), 1);
                assert_eq!(g.phase.load(SeqCst), PICK);
                assert_eq!(point(g.start.load(SeqCst)), A);
                assert!(g.abort());
            }
        }
    }
}

#[test]
fn hold_routes_the_first_drag_during_freeze_and_then_yields_to_the_overlay() {
    for showing in [false, true] {
        let g = Gesture::new();
        let mut k = Keys::default();
        k.key(&g, VK_LWIN, true);
        k.timeout(&g, 400, |v| v == VK_LWIN, || true, || true);
        if showing {
            assert!(g.change(FREE, ACTIVE));
            k.key(&g, VK_LMENU, true);
        }
        assert_eq!(
            k.mouse(
                &g,
                WM_LBUTTONDOWN,
                A,
                |v| matches!(v, VK_LWIN | VK_MENU),
                || panic!(),
                || panic!()
            ),
            !showing
        );
        assert_eq!(mouse(&mut k, &g, WM_LBUTTONUP, B), !showing);
        if showing {
            assert_eq!(g.phase.load(SeqCst), ACTIVE);
            assert!(!k.key(&g, VK_LMENU, false));
        } else {
            assert_eq!(g.phase.load(SeqCst), RELEASED);
            assert!(region(&g).is_some());
        }
        assert!(!k.key(&g, VK_LWIN, false));
    }
}

#[test]
fn recording_and_altgr_do_not_steal_input() {
    for recording in [true, false] {
        let g = Gesture::new();
        let mut k = Keys::default();
        if recording {
            g.change(IDLE, RECORDING);
        }
        k.key(&g, VK_LWIN, true);
        if !recording {
            k.key(&g, VK_CONTROL, true);
        }
        k.key(&g, VK_RMENU, true);
        assert!(!k.mouse(
            &g,
            WM_LBUTTONDOWN,
            A,
            |v| matches!(v, VK_LWIN | VK_MENU),
            || panic!(),
            || panic!()
        ));
        assert!(k.since.is_none());
        assert_eq!(
            g.phase.load(SeqCst),
            if recording { RECORDING } else { IDLE }
        );
    }
}

#[test]
fn review_escape_retry() {
    let g = Gesture::new();
    let mut k = Keys::default();
    assert!(!k.key(&g, VK_LWIN, true));
    assert!(mouse(&mut k, &g, WM_LBUTTONDOWN, A));
    assert!(k.key(&g, VK_ESCAPE, true));
    assert_eq!(g.phase.load(SeqCst), ABORT);
    g.reset();
    assert!(k.key(&g, VK_ESCAPE, false));
    assert!(mouse(&mut k, &g, WM_LBUTTONUP, B));
    assert!(
        mouse(&mut k, &g, WM_LBUTTONDOWN, A),
        "retry leaked to foreground"
    );
    assert_eq!(g.phase.load(SeqCst), HELD);
}

#[test]
fn foreground_only_receives_the_next_independent_escape() {
    let g = Gesture::new();
    let mut k = Keys::default();
    assert!(g.begin(A, HELD, IDLE));
    assert!(k.key(&g, VK_ESCAPE, true));
    g.reset();
    let foreground: Vec<_> = [
        (VK_ESCAPE, true),
        (VK_E, true),
        (VK_E, false),
        (VK_ESCAPE, true),
        (VK_ESCAPE, false),
        (VK_ESCAPE, true),
        (VK_ESCAPE, false),
    ]
    .into_iter()
    .filter(|&(vk, down)| !k.key(&g, vk, down))
    .collect();
    assert_eq!(
        foreground,
        [
            (VK_E, true),
            (VK_E, false),
            (VK_ESCAPE, true),
            (VK_ESCAPE, false)
        ]
    );
}

#[test]
fn repeated_escape_and_late_release_leave_retry_alone() {
    for released in [false, true] {
        let g = Gesture::new();
        let mut k = Keys::default();
        k.key(&g, VK_RWIN, true);
        assert!(mouse(&mut k, &g, WM_LBUTTONDOWN, A));
        if released {
            assert!(mouse(&mut k, &g, WM_LBUTTONUP, B));
        }
        assert!(k.key(&g, VK_ESCAPE, true));
        assert!(k.key(&g, VK_ESCAPE, true));
        assert_eq!(g.phase.load(SeqCst), ABORT);
        g.reset();
        if !released {
            assert!(mouse(&mut k, &g, WM_LBUTTONUP, B));
        }
        assert!(k.key(&g, VK_ESCAPE, true));
        if !released {
            assert!(k.key(&g, VK_ESCAPE, false));
        }
        assert!(mouse(&mut k, &g, WM_LBUTTONDOWN, B));
        if released {
            assert!(k.key(&g, VK_ESCAPE, true));
            assert!(k.key(&g, VK_ESCAPE, false));
        }
        assert_eq!(g.phase.load(SeqCst), HELD);
        assert!(k.key(&g, VK_ESCAPE, true));
        assert_eq!(g.phase.load(SeqCst), ABORT);
    }
}

#[test]
fn escape_preserves_shortcut_conflicts_and_passes_when_busy() {
    for busy in [false, true] {
        let g = Gesture::new();
        let mut k = Keys::default();
        k.key(&g, VK_LWIN, true);
        if busy {
            assert!(g.change(ARMED, BUSY));
        }
        assert!(mouse(&mut k, &g, WM_LBUTTONDOWN, A));
        if !busy {
            assert!(!k.key(&g, VK_E, true));
            assert!(!k.key(&g, VK_E, false));
        }
        assert_eq!(k.key(&g, VK_ESCAPE, true), !busy);
        assert_eq!(g.phase.load(SeqCst), if busy { BUSY } else { ABORT });
        assert_eq!(k.key(&g, VK_ESCAPE, false), !busy);
        g.reset();
        assert!(mouse(&mut k, &g, WM_LBUTTONUP, B));
        assert!(!mouse(&mut k, &g, WM_LBUTTONDOWN, A));
    }
}

const A: POINT = POINT { x: -1777, y: -403 };
const B: POINT = POINT { x: 765, y: 99 };
const BOUNDS: RECT = RECT {
    left: -1920,
    top: -600,
    right: 1920,
    bottom: 1080,
};
fn region(g: &Gesture) -> Option<RECT> {
    g.region(
        BOUNDS,
        &[Image {
            bounds: BOUNDS,
            pixels: vec![],
        }],
    )
}
fn mouse(k: &mut Keys, g: &Gesture, msg: u32, p: POINT) -> bool {
    k.mouse(
        g,
        msg,
        p,
        |v| matches!(v, VK_LWIN | VK_RWIN),
        || true,
        || true,
    )
}

#[test]
fn both_win_keys_both_release_orders_before_freeze_returns() {
    for win in [VK_LWIN, VK_RWIN] {
        for win_first in [false, true] {
            let mut k = Keys::default();
            let g = Gesture::new();
            k.key(&g, win, true);
            assert!(mouse(&mut k, &g, WM_LBUTTONDOWN, A));
            if win_first {
                k.key(&g, win, false);
            }
            assert!(mouse(&mut k, &g, WM_LBUTTONUP, B));
            if !win_first {
                k.key(&g, win, false);
            }
            assert!(!mouse(&mut k, &g, WM_MOUSEMOVE, A));
            assert!(g.change(RELEASED, BUSY));
            assert_eq!(
                region(&g),
                Some(RECT {
                    left: -1777,
                    top: -403,
                    right: 766,
                    bottom: 100
                })
            );
            assert!(!mouse(&mut k, &g, WM_LBUTTONDOWN, B));
        }
    }
}

#[test]
fn quick_click_and_busy_repeat() {
    let mut k = Keys::default();
    let g = Gesture::new();
    k.key(&g, VK_LWIN, true);
    assert!(mouse(&mut k, &g, WM_LBUTTONDOWN, A));
    assert!(mouse(&mut k, &g, WM_LBUTTONDOWN, B));
    assert!(mouse(&mut k, &g, WM_LBUTTONUP, A));
    assert_eq!(region(&g), None);
    assert!(g.change(RELEASED, BUSY));
    assert!(mouse(&mut k, &g, WM_LBUTTONDOWN, B));
    assert!(mouse(&mut k, &g, WM_LBUTTONUP, A));
    assert_eq!(region(&g), None);
    assert!(!g.begin(B, HELD, IDLE));
}

#[test]
fn drag_preview_uses_latest_without_move_wakes() {
    let g = Gesture::new();
    let mut k = Keys::default();
    k.key(&g, VK_RWIN, true);
    let wakes = Cell::new(0);
    let mut send = |msg, p| {
        k.mouse(
            &g,
            msg,
            p,
            |v| v == VK_RWIN,
            || true,
            || {
                wakes.set(wakes.get() + 1);
                true
            },
        )
    };
    assert!(send(WM_LBUTTONDOWN, B));
    for x in -1800..=-1777 {
        assert!(!send(WM_MOUSEMOVE, POINT { x, ..A }));
    }
    assert_eq!(wakes.get(), 1);
    assert_eq!(region(&g).unwrap().left, A.x);
    assert!(send(WM_LBUTTONUP, POINT { x: -10, ..A }));
    assert_eq!(region(&g).unwrap().left, -10);
    assert_eq!(wakes.get(), 2);
}

#[test]
fn escape_and_failed_freeze_drain_the_pair_then_retry() {
    for escape in [true, false] {
        let mut k = Keys::default();
        let g = Gesture::new();
        k.key(&g, VK_LWIN, true);
        assert!(mouse(&mut k, &g, WM_LBUTTONDOWN, A));
        if escape {
            assert!(g.abort());
            assert!(!g.abort());
        }
        g.reset();
        assert!(mouse(&mut k, &g, WM_LBUTTONUP, B));
        assert!(!mouse(&mut k, &g, WM_LBUTTONUP, B));
        assert!(mouse(&mut k, &g, WM_LBUTTONDOWN, B));
        assert!(mouse(&mut k, &g, WM_LBUTTONUP, A));
        assert!(g.abort());
    }
}

#[test]
fn ordinary_click_left_first_shortcuts_and_modifier_conflicts_pass() {
    let g = Gesture::new();
    let mut k = Keys::default();
    assert!(!mouse(&mut k, &g, WM_LBUTTONDOWN, A));
    k.key(&g, VK_LWIN, true);
    assert!(!mouse(&mut k, &g, WM_LBUTTONUP, A));
    k.key(&g, VK_LWIN, false);
    for vk in [
        VK_ESCAPE, VK_E, VK_D, VK_CONTROL, VK_SHIFT, VK_MENU, VK_RWIN,
    ] {
        k.key(&g, VK_LWIN, true);
        assert!(!k.key(&g, vk, true));
        assert!(!k.key(&g, vk, false));
        assert!(!mouse(&mut k, &g, WM_LBUTTONDOWN, A));
        k.key(&g, VK_LWIN, false);
    }
    k.key(&g, VK_RWIN, true);
    for held in [VK_CONTROL, VK_SHIFT, VK_MENU, VK_RBUTTON] {
        assert!(!k.mouse(
            &g,
            WM_LBUTTONDOWN,
            A,
            |v| v == VK_RWIN || v == held,
            || panic!(),
            || panic!()
        ));
    }
    assert_eq!(g.phase.load(SeqCst), IDLE);
}

#[test]
fn failed_mask_or_notification_keeps_click_paired() {
    for (mask, wake) in [(false, true), (true, false), (false, false)] {
        let g = Gesture::new();
        let mut k = Keys::default();
        k.key(&g, VK_RWIN, true);
        assert!(k.mouse(&g, WM_LBUTTONDOWN, A, |v| v == VK_RWIN, || mask, || wake));
        assert!(mouse(&mut k, &g, WM_LBUTTONUP, A));
        assert_eq!(g.phase.load(SeqCst), if wake { MASK_FAILED } else { IDLE });
        k.key(&g, VK_RWIN, false);
        assert!(!mouse(&mut k, &g, WM_LBUTTONDOWN, B));
    }
}
