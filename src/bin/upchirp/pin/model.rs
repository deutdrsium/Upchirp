use super::*;

pub(super) fn rect(x: i32, y: i32, width: i32, height: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}

pub(super) fn size(r: RECT) -> (i32, i32) {
    (r.right - r.left, r.bottom - r.top)
}

pub(super) fn strip(screen: RECT, dpi: u32) -> RECT {
    let (w, h) = size(screen);
    rect(
        screen.left,
        screen.top,
        w,
        (288 * dpi.max(96) as i32 / 96).min(h),
    )
}

pub(super) struct Item {
    pub id: u64,
    pub window: Window,
    pub original: Image,
    pub thumb: Image,
    pub free: RECT,
    pub zoom: i32,
    pub opacity: i32,
    wheel_delta: [i32; 2],
}

impl Item {
    pub fn new(window: Window, original: Image) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            window,
            free: original.bounds,
            zoom: 100,
            opacity: 100,
            wheel_delta: [0; 2],
            thumb: paint::thumbnail(&original),
            original,
        }
    }

    pub fn wheel(&mut self, point: POINT, w: WPARAM) {
        const MK_CONTROL: usize = 0x0008;
        let ctrl = w.0 & MK_CONTROL != 0;
        let delta = &mut self.wheel_delta[ctrl as usize];
        *delta += i32::from((w.0 >> 16) as i16);
        let steps = *delta / WHEEL_DELTA as i32;
        *delta %= WHEEL_DELTA as i32;
        if ctrl {
            self.opacity = (self.opacity + 10 * steps).clamp(10, 100);
        } else if steps != 0 {
            self.scale(point, steps * 10);
        }
    }

    pub fn scale(&mut self, point: POINT, step: i32) {
        let (w, h) = size(self.original.bounds);
        self.zoom = (self.zoom + step).clamp(10, 400.min(16384 * 100 / w.max(h)));
        let (nw, nh) = ((w * self.zoom / 100).max(1), (h * self.zoom / 100).max(1));
        let (ow, oh) = size(self.free);
        self.free = rect(
            point.x - (point.x - self.free.left) * nw / ow,
            point.y - (point.y - self.free.top) * nh / oh,
            nw,
            nh,
        );
    }
}

#[derive(Default)]
pub(super) struct Board {
    // The prefix is the ordered row of thumbnails. Each item owns one original.
    pub items: Vec<Item>,
    pub count: usize,
    pub page: usize,
    pub rack: Option<RECT>,
    pub dpi: u32,
    pub hidden: bool,
    pub through: bool,
    closed: Option<(Item, Option<usize>)>,
}

impl Board {
    pub fn hang(&mut self, item: Item) {
        self.page = self.count / self.capacity();
        self.items.insert(self.count, item);
        self.count += 1;
        self.hidden = false;
    }

    pub fn toggle_through(&mut self, registered: bool) {
        self.through = registered && !self.through;
    }

    pub fn close(&mut self, index: usize) {
        let slot = (index < self.count).then_some(index);
        let mut item = self.remove(index);
        // Retain at most one selection, without a HWND or another copy of the pixels.
        item.window = Window(HWND::default());
        self.closed = Some((item, slot));
    }

    pub fn undo(&mut self, create: impl FnOnce() -> Result<Window>) -> Result<()> {
        if self.closed.is_some() {
            let window = create()?;
            let (mut item, slot) = self.closed.take().unwrap();
            item.window = window;
            if let Some(i) = slot {
                self.items.insert(i.min(self.count), item);
                self.count += 1;
                self.page = i.min(self.count - 1) / self.capacity();
            } else {
                self.items.push(item);
            }
        }
        Ok(())
    }

    pub fn reflow(&mut self, work_area: impl Fn(RECT) -> Option<RECT>) {
        if let Some(work) = self.rack.and_then(&work_area) {
            self.rack = Some(strip(work, self.dpi));
        }
        for item in self
            .items
            .iter_mut()
            .chain(self.closed.iter_mut().map(|(item, _)| item))
        {
            if let Some(mut work) = work_area(item.free) {
                if let Some(rack) = self.rack
                    && rack == strip(work, self.dpi)
                    && rack.bottom < work.bottom
                {
                    work.top = rack.bottom;
                }
                let (w, h) = size(item.free);
                let x = item
                    .free
                    .left
                    .clamp(work.left, (work.right - w).max(work.left));
                let y = item
                    .free
                    .top
                    .clamp(work.top, (work.bottom - h).max(work.top));
                item.free = rect(x, y, w, h);
            }
        }
    }

    pub fn visible_rack(&self) -> Option<RECT> {
        self.rack.filter(|_| !self.hidden)
    }

    pub fn scale(&self) -> f64 {
        self.dpi.max(96) as f64 / 96.
    }

    pub fn capacity(&self) -> usize {
        self.rack.map_or(6, |r| {
            ((size(r).0 as f64 / self.scale() / 200.) as usize).clamp(1, 6)
        })
    }

    pub fn visible(&self) -> std::ops::Range<usize> {
        let capacity = self.capacity();
        let start = self.page.min(self.count.saturating_sub(1) / capacity) * capacity;
        start..(start + capacity).min(self.count)
    }

    pub fn turn(&mut self, steps: i32) -> bool {
        let pages = self.count.div_ceil(self.capacity());
        if pages < 2 {
            return false;
        }
        let page = self.page.min(pages - 1);
        self.page = (page as i32 + steps).rem_euclid(pages as i32) as usize;
        self.page != page
    }

    pub fn card_size(&self, _item: &Item) -> (f64, f64) {
        (118., 76.)
    }

    pub fn slot(&self, p: POINT) -> Option<usize> {
        let r = self.visible_rack()?;
        ((r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y)).then(|| {
            let page = self.visible();
            page.start
                + (p.x - r.left) as usize * (page.len() + 1).min(self.capacity())
                    / size(r).0 as usize
        })
    }

    pub fn remove(&mut self, index: usize) -> Item {
        if index < self.count {
            self.count -= 1;
        }
        self.items.remove(index)
    }

    pub fn target(&self, index: usize, start: POINT, p: POINT) -> RECT {
        let free = self.items[index].free;
        let (w, h) = size(free);
        if index < self.count {
            rect(p.x - w / 2, p.y - h / 2, w, h)
        } else {
            rect(free.left + p.x - start.x, free.top + p.y - start.y, w, h)
        }
    }

    pub fn place(&mut self, index: usize, point: POINT, free: RECT) {
        let page = self.visible();
        let docked = index < self.count;
        let mut item = self.remove(index);
        if let Some(mut slot) = self.slot(point) {
            if docked && page.len() == 1 {
                slot = page.start;
            }
            if !docked && page.len() == self.capacity() && page.end == self.count {
                slot = self.count;
            }
            self.items.insert(slot.min(self.count), item);
            self.count += 1;
            self.page = slot / self.capacity();
        } else {
            item.free = free;
            self.items.push(item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Board {
        let bounds = rect(120, 50, 20, 10);
        Board {
            items: (1..=3)
                .map(|id| {
                    Item::new(
                        Window(HWND::default()),
                        Image {
                            bounds,
                            pixels: vec![id; 800],
                        },
                    )
                })
                .collect(),
            rack: Some(strip(rect(-1920, -200, 1920, 1080), 96)),
            ..Default::default()
        }
    }

    #[test]
    fn direct_hang_follows_last_card_and_preserves_free_items() {
        let mut b = board();
        b.hidden = true;
        for i in 1..=14 {
            let item = board().items.pop().unwrap();
            let original = item.original.pixels.clone();
            b.hang(item);
            assert_eq!(b.count, i);
            assert!(!b.hidden && b.visible().contains(&(i - 1)) && b.visible().len() <= 6);
            assert_eq!(b.items[i - 1].original.pixels, original);
            assert_eq!(b.items[i].original.pixels[0], 1);
        }
        assert_eq!(b.visible(), 12..14);
    }

    #[test]
    fn across_monitors_and_back_preserves_original_and_zoom() {
        let mut b = board();
        let p = POINT { x: -1830, y: -190 };
        b.items[0].scale(POINT { x: 130, y: 55 }, 50);
        let free = b.items[0].free;
        assert_eq!(free, rect(115, 48, 30, 15));
        let target = b.target(0, POINT { x: 130, y: 55 }, p);
        assert_eq!(target, rect(-1845, -197, 30, 15));
        b.place(0, p, target);
        assert_eq!(b.count, 1);
        assert_eq!(b.items[0].free, free);
        for point in [POINT { x: 0, y: -190 }, POINT { x: -1, y: 88 }] {
            assert!(b.slot(point).is_none());
        }
        let end = POINT { x: 45, y: 407 };
        let moved = b.target(0, p, end);
        assert_eq!(moved, rect(30, 400, 30, 15));
        b.place(0, end, moved);
        assert_eq!(b.count, 0);
        let item = &b.items[2];
        assert_eq!(item.free, moved);
        assert_eq!(item.original.bounds, rect(120, 50, 20, 10));
        assert_eq!(item.original.pixels, vec![1; 800]);
    }

    #[test]
    fn final_selection_survives_free_pin_rack_and_detach() {
        let desktop = rect(-160, -10, 320, 120);
        let screens = [
            Image {
                bounds: rect(-160, -10, 150, 120),
                pixels: [1, 2, 3, 0].repeat(150 * 120),
            },
            Image {
                bounds: rect(0, 0, 160, 100),
                pixels: [4, 5, 6, 0].repeat(160 * 100),
            },
        ];
        let drag = selection::Drag::begin(POINT { x: 139, y: 99 }, None, false);
        let r = drag.at(POINT { x: -139, y: 0 }, desktop).unwrap();
        let r = selection::nudge(r, desktop, VK_LEFT, true, false).unwrap();
        assert_eq!(r, rect(-140, 0, 280, 100));
        let source = selected_pixels(&screens, r).unwrap();
        let row = [
            [1, 2, 3, 0].repeat(130),
            vec![0; 40],
            [4, 5, 6, 0].repeat(140),
        ]
        .concat();
        let expected = row.repeat(100);
        assert_eq!(source.pixels, expected);
        let mut board = Board {
            rack: Some(strip(rect(-160, -10, 150, 120), 96)),
            ..Default::default()
        };
        board.items.push(Item::new(Window(HWND::default()), source));
        assert_eq!(board.items[0].free, r);
        let slot = POINT { x: -120, y: 15 };
        board.place(0, slot, r);
        assert_eq!(board.count, 1);
        board.items[0].thumb.pixels.fill(77);
        let end = POINT { x: 70, y: 60 };
        let target = board.target(0, slot, end);
        board.place(0, end, target);
        assert_eq!(board.count, 0);
        let item = &board.items[0];
        assert_eq!(item.free, rect(-70, 10, 280, 100));
        assert_eq!(item.original.bounds, r);
        assert_eq!(item.original.pixels, expected);
    }

    #[test]
    fn thumbnail_is_independent_of_cross_screen_bgrx() {
        let screens = [1, 2].map(|id| Image {
            bounds: rect((id as i32 - 2) * 200, 0, 200, 100),
            pixels: [id, 5, 7, 0].repeat(200 * 100),
        });
        let original = output::crop(&screens, rect(-140, 0, 280, 100)).unwrap();
        let mut item = Item::new(Window(HWND::default()), original);
        assert_eq!(size(item.thumb.bounds), (140, 50));
        assert_eq!(&item.thumb.pixels[276..284], &[1, 5, 7, 0, 2, 5, 7, 0]);
        item.thumb.pixels.fill(0);
        assert_eq!(item.original.pixels.len(), 280 * 100 * 4);
        assert_eq!(&item.original.pixels[556..564], &[1, 5, 7, 0, 2, 5, 7, 0]);
    }

    #[test]
    fn wheel_respects_modifiers_precision_and_original() {
        let mut b = board();
        let item = &mut b.items[0];
        let p = POINT { x: 130, y: 55 };
        let wheel = |delta: i16, flags| WPARAM(((delta as u16 as usize) << 16) | flags);
        item.wheel(p, wheel(-60, 8));
        item.wheel(p, wheel(240, 0));
        assert_eq!((item.zoom, item.opacity), (120, 100));
        item.wheel(p, wheel(-60, 8));
        assert_eq!((item.zoom, item.opacity), (120, 90));
        item.wheel(p, wheel(-1200, 8));
        assert_eq!(item.opacity, 10);
        item.wheel(p, wheel(1200, 8));
        assert_eq!(item.opacity, 100);
        assert_eq!(item.original.pixels, vec![1; 800]);
    }

    #[test]
    fn through_requires_recovery_and_hide_preserves_layout() {
        let mut b = board();
        b.count = 1;
        b.toggle_through(false);
        assert!(!b.through);
        b.toggle_through(true);
        b.hidden = true;
        assert!(b.through && b.visible_rack().is_none());
        b.toggle_through(true);
        b.hidden = false;
        assert!(!b.through);
        assert_eq!(b.count, 1);
        assert_eq!(b.items[0].original.pixels[0], 1);
        assert_eq!(b.items[1].free, rect(120, 50, 20, 10));
    }

    #[test]
    fn undo_only_last_close_and_recover_after_screen_change() {
        let mut b = board();
        b.count = 2;
        b.items[0].opacity = 40;
        b.items[0].free = rect(-1900, -180, 20, 10);
        b.close(1);
        b.close(0);
        assert!(b.undo(|| Err(E_FAIL.into())).is_err());
        b.hidden = true;
        b.items[0].free = rect(1079, 1919, 20, 10);
        let portrait = rect(0, 0, 1080, 1920);
        b.reflow(|_| Some(portrait));
        b.undo(|| Ok(Window(HWND::default()))).unwrap();
        b.undo(|| panic!("undo was not consumed")).unwrap();
        assert_eq!((b.items.len(), b.count), (2, 1));
        assert_eq!(b.rack, Some(strip(portrait, 96)));
        assert_eq!(b.items[0].free, rect(0, 288, 20, 10));
        assert_eq!(b.items[0].opacity, 40);
        assert_eq!(b.items[0].original.pixels, vec![1; 800]);
        assert_eq!(b.items[1].free, rect(1060, 1910, 20, 10));
        b.close(1);
        b.reflow(|_| Some(rect(-1920, 0, 1920, 1080)));
        b.undo(|| Ok(Window(HWND::default()))).unwrap();
        assert_eq!(b.count, 1);
        assert_eq!(b.items[1].free, rect(-20, 1070, 20, 10));
    }

    #[test]
    fn reorder_collapse_restore_and_release() {
        let mut b = board();
        let p = POINT { x: -100, y: -180 };
        for i in 0..3 {
            b.place(i, p, RECT::default());
        }
        b.place(2, POINT { x: -1920, ..p }, RECT::default());
        b.place(1, POINT { x: -400, ..p }, RECT::default());
        let rack = b.rack.take();
        assert_eq!(b.slot(p), None);
        b.rack = rack;
        b.hidden = true;
        assert_eq!(b.visible_rack(), None);
        b.hidden = false;
        assert_eq!(b.visible_rack(), rack);
        assert_eq!(b.count, 3);
        for id in [3, 2, 1] {
            let closed = b.remove(0);
            assert_eq!(closed.original.pixels[0], id);
            drop(closed);
            assert_eq!(b.count, b.items.len());
        }
        assert!(b.items.is_empty());
    }
}
