use super::*;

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
    assert!(g.begin(A));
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
            assert!(g.change(IDLE, BUSY));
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
    assert!(!g.begin(B));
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
