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

pub(super) fn strip(screen: RECT) -> RECT {
    let (w, h) = size(screen);
    rect(screen.left, screen.top, w, 100.min(h))
}

pub(super) struct Item {
    pub window: Window,
    pub original: Image,
    pub thumb: Image,
    pub free: RECT,
    pub zoom: i32,
}

impl Item {
    pub fn new(window: Window, original: Image) -> Self {
        Self {
            window,
            free: original.bounds,
            zoom: 100,
            thumb: paint::thumbnail(&original),
            original,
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
    pub rack: Option<RECT>,
    pub hidden: bool,
}

impl Board {
    pub fn visible_rack(&self) -> Option<RECT> {
        self.rack.filter(|_| !self.hidden)
    }

    pub fn slot_width(&self, rack: RECT) -> i32 {
        (size(rack).0 / self.count.max(1) as i32).clamp(1, 144)
    }

    pub fn slot(&self, p: POINT) -> Option<usize> {
        let r = self.visible_rack()?;
        ((r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y))
            .then(|| ((p.x - r.left) / self.slot_width(r)) as usize)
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
        let slot = self.slot(point);
        let mut item = self.remove(index);
        if let Some(slot) = slot {
            self.items.insert(slot.min(self.count), item);
            self.count += 1;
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
            rack: Some(strip(rect(-1920, -200, 1920, 1080))),
            ..Default::default()
        }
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
        for point in [POINT { x: 0, y: -190 }, POINT { x: -1, y: -100 }] {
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
            rack: Some(strip(rect(-160, -10, 150, 120))),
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
    fn reorder_collapse_restore_and_release() {
        let mut b = board();
        let p = POINT { x: -100, y: -180 };
        for i in 0..3 {
            b.place(i, p, RECT::default());
        }
        b.place(2, POINT { x: -1920, ..p }, RECT::default());
        b.place(1, POINT { x: -1600, ..p }, RECT::default());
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
