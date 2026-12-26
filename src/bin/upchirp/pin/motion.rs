use super::*;
use std::time::Instant;

const N: usize = 96;
pub(super) const OFFSET: f64 = 17.;
const REVEAL: Duration = Duration::from_millis(250);
const HZ: u128 = 360;
const SECOND: u128 = 1_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(super) enum Phase {
    Landing,
    #[default]
    Perched,
    Leaving,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(super) struct CardPose {
    pub id: u64,
    pub x: f64,
    pub y: f64,
    pub angle: f64,
    pub phase: Phase,
    pub progress: f64,
    pub(super) omega: f64,
    pub(super) node: usize,
}

impl CardPose {
    pub fn hit(&self, x: f64, y: f64, width: f64, height: f64) -> bool {
        let (s, c) = self.angle.sin_cos();
        let (x, y) = (x - self.x, y - self.y);
        self.phase != Phase::Leaving
            && (c * x + s * y).abs() <= width / 2.
            && (OFFSET..OFFSET + height).contains(&(c * y - s * x))
    }
}

pub(super) struct RackFrame {
    pub offset: f64,
    pub nodes: [(f64, f64); N + 1],
    pub cards: Vec<CardPose>,
}

impl RackFrame {
    pub fn hit(&self, board: &Board, p: POINT) -> Option<usize> {
        let rack = board.visible_rack()?;
        let x = (p.x - rack.left) as f64 / board.scale();
        if p.y < rack.top {
            return None;
        }
        let y = (p.y - rack.top) as f64 / board.scale() - self.offset;
        self.cards
            .iter()
            .zip(&board.items[board.visible()])
            .rposition(|(pose, item)| {
                let (width, height) = board.card_size(item);
                pose.id == item.id && pose.hit(x, y, width, height)
            })
            .map(|i| i + board.visible().start)
    }
}

pub(super) struct Motion {
    pub frame: RackFrame,
    v: [f64; N + 1],
    load: [f64; N + 1],
    rest: [f64; N + 1],
    pub closing: bool,
    shown: Duration,
    slide: Option<Instant>,
    travel: f64,
    last: Option<Instant>,
    remainder: u128,
    page: usize,
    substep: u8,
    pub drop_velocity: Option<(u64, f64)>,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            closing: false,
            shown: Duration::ZERO,
            slide: None,
            travel: 0.,
            frame: RackFrame {
                offset: 0.,
                nodes: [(0., 34.); N + 1],
                cards: Vec::new(),
            },
            v: [0.; N + 1],
            load: [0.; N + 1],
            rest: [34.; N + 1],
            last: None,
            remainder: 0,
            page: 0,
            substep: 0,
            drop_velocity: None,
        }
    }
}

impl Motion {
    pub fn active(&self) -> bool {
        self.slide.is_some() || self.last.is_some()
    }

    pub fn sync(&mut self, board: &Board, animate: bool, now: Instant) {
        let dropped = self.drop_velocity.take();
        let Some(rack) = board.visible_rack() else {
            self.closing = false;
            self.settle();
            self.frame.cards.clear();
            self.frame.nodes[N].0 = 0.;
            return;
        };
        if self.frame.nodes[N].0 == 0. {
            self.shown = Duration::ZERO;
        }
        if self.shown.is_zero() || self.shown == REVEAL {
            self.travel = if board.count == 0 { 46. } else { 210. };
        }
        if animate {
            self.slide_to_target(now);
        }
        let width = size(rack).0 as f64 / board.scale();
        let page = board.visible();
        let resize = self.frame.nodes[N].0 != width || page.start != self.page;
        self.page = page.start;
        let cards = &mut self.frame.cards;
        let items = &board.items[page];
        if !resize
            && dropped.is_none()
            && cards
                .iter()
                .filter(|c| c.phase != Phase::Leaving)
                .map(|c| c.id)
                .eq(items.iter().map(|i| i.id))
        {
            if !animate {
                self.settle();
            }
            return;
        }
        self.load.fill(0.);
        let mut old = std::mem::take(cards);
        for (i, item) in items.iter().enumerate() {
            let node = (((i as f64 + 0.5) * N as f64 / items.len() as f64).round() as usize)
                .clamp(1, N - 1);
            let mut pose = if let Some(pos) = old.iter().position(|c| c.id == item.id) {
                old.swap_remove(pos)
            } else {
                CardPose {
                    id: item.id,
                    x: 0.,
                    y: 34.,
                    angle: 0.,
                    phase: Phase::Leaving,
                    progress: 1.,
                    omega: 0.,
                    node,
                }
            };
            if let Some((_, vx)) = dropped.filter(|(id, _)| *id == item.id) {
                self.v[node] += 2.2;
                pose.angle = (-vx * 0.02).clamp(-0.3, 0.3);
                pose.omega = -vx * 0.006;
            } else if pose.phase == Phase::Leaving {
                self.v[node] += 2.6;
                pose.omega = 0.02;
            }
            if pose.phase == Phase::Leaving {
                pose.phase = Phase::Landing;
                pose.progress = 1. - pose.progress;
            }
            pose.node = node;
            pose.x = (i as f64 + 0.5) * width / items.len() as f64;
            self.load[node] = 0.084;
            cards.push(pose);
        }
        for mut pose in old {
            if board.items[..board.count]
                .iter()
                .any(|item| item.id == pose.id)
            {
                continue;
            }
            if pose.phase != Phase::Leaving {
                self.v[pose.node] -= 1.5;
                pose.phase = Phase::Leaving;
                pose.progress = 0.;
            }
            cards.push(pose);
        }
        // Solve the static difference equation by summing the changes in slope,
        // choosing the initial slope so both endpoints stay at 34.
        let mut slope = (1..N)
            .map(|i| (N - i) as f64 * (0.0015 + self.load[i]))
            .sum::<f64>()
            / (N as f64 * 0.2);
        for i in 0..=N {
            self.frame.nodes[i].0 = width * i as f64 / N as f64;
            if i > 0 && i < N {
                self.rest[i] = self.rest[i - 1] + slope;
                slope -= (0.0015 + self.load[i]) / 0.2;
            }
        }
        if !animate {
            self.settle();
        } else if resize {
            self.balance();
        } else {
            self.last.get_or_insert(now);
            self.positions();
        }
    }

    fn positions(&mut self) {
        for card in &mut self.frame.cards {
            if card.phase != Phase::Leaving {
                let n = card.x / self.frame.nodes[N].0 * N as f64;
                let i = (n as usize).min(N - 1);
                let a = self.frame.nodes[i].1;
                card.y = a + (self.frame.nodes[i + 1].1 - a) * (n - i as f64);
            }
        }
    }

    fn slide_to_target(&mut self, now: Instant) {
        let target = if self.closing { Duration::ZERO } else { REVEAL };
        if self.shown == target {
            self.slide = None;
            if self.closing {
                self.balance();
            }
        } else {
            self.slide.get_or_insert(now);
        }
        self.frame.offset = -self.travel * (1. - self.shown.div_duration_f64(REVEAL)).powi(2);
    }

    pub fn settle(&mut self) {
        self.slide = None;
        self.shown = REVEAL;
        self.frame.offset = 0.;
        self.balance();
    }

    fn balance(&mut self) {
        self.last = None;
        self.remainder = 0;
        self.substep = 0;
        self.v.fill(0.);
        for (p, y) in self.frame.nodes.iter_mut().zip(self.rest) {
            p.1 = y;
        }
        self.frame.cards.retain(|c| c.phase != Phase::Leaving);
        for c in &mut self.frame.cards {
            c.angle = 0.;
            c.omega = 0.;
            c.phase = Phase::Perched;
            c.progress = 1.;
        }
        self.positions();
    }

    pub fn advance(&mut self, now: Instant) {
        if let Some(start) = self.slide {
            // A cold render target or DXGI startup can consume the entire transition.
            let dt = now
                .saturating_duration_since(start)
                .min(Duration::from_millis(33));
            self.shown = if self.closing {
                self.shown.saturating_sub(dt)
            } else {
                (self.shown + dt).min(REVEAL)
            };
            self.slide = Some(now);
            self.slide_to_target(now);
        }
        let Some(last) = self.last else {
            return;
        };
        let elapsed = now.saturating_duration_since(last);
        if elapsed > Duration::from_millis(250) {
            self.balance();
            return;
        }
        self.last = Some(now);
        self.remainder += elapsed.as_nanos() * HZ;
        while self.remainder >= SECOND {
            self.remainder -= SECOND;
            let nodes = &mut self.frame.nodes;
            for i in 1..N {
                self.v[i] = (self.v[i]
                    + 0.2 * (nodes[i - 1].1 - 2. * nodes[i].1 + nodes[i + 1].1)
                    + 0.0015
                    + self.load[i])
                    * 0.992;
            }
            for (p, v) in nodes.iter_mut().zip(&self.v) {
                p.1 += v;
            }
            self.substep = (self.substep + 1) % 6;
            for c in &mut self.frame.cards {
                if self.substep == 0 {
                    c.omega = (c.omega - 0.03 * c.angle) * 0.94;
                    c.angle += c.omega;
                }
                if c.phase != Phase::Perched {
                    let seconds = if c.phase == Phase::Landing {
                        0.38
                    } else {
                        0.62
                    };
                    c.progress = (c.progress + 1. / (HZ as f64 * seconds)).min(1.);
                    if c.phase == Phase::Landing && c.progress >= 1. {
                        c.phase = Phase::Perched;
                    }
                }
            }
            self.frame
                .cards
                .retain(|c| c.phase != Phase::Leaving || c.progress < 1.);
            if self.substep == 0
                && self.v.iter().all(|v| v.abs() < 0.003)
                && nodes
                    .iter()
                    .zip(&self.rest)
                    .all(|(p, r)| (p.1 - r).abs() < 0.1)
                && self.frame.cards.iter().all(|c| {
                    c.phase == Phase::Perched && c.omega.abs() < 0.0003 && c.angle.abs() < 0.002
                })
            {
                self.balance();
                return;
            }
        }
        self.positions();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Board {
        let mut b = Board::default();
        b.rack = Some(strip(rect(-1296, -80, 1296, 900), 144));
        b.dpi = 144;
        for _ in 0..4 {
            b.items.push(Item::new(
                Window(HWND::default()),
                Image {
                    bounds: rect(0, 0, 20, 10),
                    pixels: vec![1; 800],
                },
            ));
        }
        b
    }

    #[test]
    fn viewport_matrix() {
        for width in [1120, 3840] {
            for dpi in [96, 144, 192] {
                for n in [1, 10, 50, 100] {
                    let mut b = board();
                    b.items.clear();
                    b.dpi = dpi;
                    let r = strip(rect(-width, -80, width, 2160), dpi);
                    b.rack = Some(r);
                    for _ in 0..n {
                        b.items.push(Item::new(
                            Window(HWND::default()),
                            Image {
                                bounds: rect(0, 0, 118, 76),
                                pixels: vec![2; 118 * 76 * 4],
                            },
                        ));
                    }
                    let mut m = Motion::default();
                    let now = Instant::now();
                    m.sync(&b, false, now);
                    b.count = n;
                    m.sync(&b, true, now);
                    let mut lowest = 0f64;
                    let mut max_y = 0f64;
                    for tick in 0..=300 {
                        m.advance(now + Duration::from_millis(tick * 17));
                        max_y = max_y.max(m.frame.nodes.iter().map(|p| p.1).fold(0., f64::max));
                        for (i, pose) in m.frame.cards.iter().enumerate() {
                            let (s, c) = pose.angle.sin_cos();
                            for x in [-59., 59.] {
                                for y in [OFFSET, OFFSET + 76.] {
                                    let px = pose.x + c * x - s * y;
                                    let py = pose.y + s * x + c * y;
                                    assert!((0. ..width as f64 / b.scale()).contains(&px));
                                    assert!((0. ..size(r).1 as f64 / b.scale()).contains(&py));
                                    lowest = lowest.max(py);
                                }
                            }
                            let point = POINT {
                                x: r.left + ((pose.x - s * 55.) * b.scale()).round() as i32,
                                y: r.top + ((pose.y + c * 55.) * b.scale()).round() as i32,
                            };
                            assert_eq!(m.frame.hit(&b, point), Some(i));
                        }
                    }
                    assert!(max_y + 170. <= size(r).1 as f64 / b.scale());
                    assert!(!m.active());
                    let mut seen = std::collections::HashSet::new();
                    loop {
                        assert_eq!(
                            m.load.iter().filter(|v| **v != 0.).count(),
                            b.visible().len()
                        );
                        for (i, pose) in b.visible().zip(&m.frame.cards) {
                            assert_eq!(pose.id, b.items[i].id);
                            let p = POINT {
                                x: r.left + (pose.x * b.scale()).round() as i32,
                                y: r.top + ((pose.y + 55.) * b.scale()).round() as i32,
                            };
                            assert_eq!(m.frame.hit(&b, p), Some(i));
                            seen.insert(pose.id);
                        }
                        if b.visible().end == n {
                            break;
                        }
                        assert!(b.turn(1));
                        m.sync(&b, true, now);
                    }
                    assert_eq!(seen.len(), n);
                    while b.count != 0 {
                        let i = b.visible().start;
                        let id = b.items[i].id;
                        let pixels = b.items[i].original.pixels.as_ptr();
                        b.place(i, POINT { x: 100, y: 900 }, rect(0, 900, 118, 76));
                        let free = b.items.last().unwrap();
                        assert_eq!((free.id, free.original.pixels.as_ptr()), (id, pixels));
                        assert_eq!(size(free.original.bounds), (118, 76));
                        m.sync(&b, false, now);
                    }
                    println!("{width}/{dpi} n={n} max_y={max_y:.1} max_bottom={lowest:.1}");
                }
            }
        }
    }

    #[test]
    fn equal_time_at_60_144_and_240_hz() {
        let now = Instant::now();
        let mut b = board();
        let mut runs = [Motion::default(), Motion::default(), Motion::default()];
        for motion in &mut runs {
            motion.sync(&b, true, now);
        }
        b.count = 4;
        for (m, hz) in runs.iter_mut().zip([60, 144, 240]) {
            m.sync(&b, true, now);
            for tick in 1..=hz {
                m.advance(now + Duration::from_nanos(tick * 1_000_000_000 / hz));
            }
            assert!(m.active());
            assert_eq!(m.frame.nodes[0], (0., 34.));
            assert_eq!(m.frame.nodes[N], (864., 34.));
            assert_eq!(m.frame.cards.len(), 4);
            assert!(
                m.frame
                    .cards
                    .iter()
                    .all(|c| c.phase == Phase::Perched && c.progress == 1.)
            );
        }
        for m in &runs[1..] {
            assert_eq!(m.frame.nodes, runs[0].frame.nodes);
            assert_eq!(m.frame.cards, runs[0].frame.cards);
        }
    }

    #[test]
    fn interrupted_exit_keeps_identity_and_never_hits_a_ghost() {
        let mut m = Motion::default();
        let mut b = board();
        let now = Instant::now();
        m.sync(&b, false, now);
        b.count = 1;
        m.sync(&b, true, now);
        m.advance(now + Duration::from_millis(190));
        let pose = m.frame.cards[0];
        assert!(pose.angle != 0. && (pose.progress - 0.5).abs() < 0.01);
        let (s, c) = pose.angle.sin_cos();
        let p = POINT {
            x: -1296 + ((pose.x - 40. * s) * 1.5).round() as i32,
            y: -80 + ((pose.y + 40. * c) * 1.5).round() as i32,
        };
        assert_eq!(m.frame.hit(&b, p), Some(0));
        b.close(0);
        m.sync(&b, true, now + Duration::from_millis(190));
        assert_eq!(m.frame.hit(&b, p), None);
        m.advance(now + Duration::from_millis(400));
        assert_eq!(m.frame.cards[0].phase, Phase::Leaving);
        b.undo(|| Ok(Window(HWND::default()))).unwrap();
        m.sync(&b, true, now + Duration::from_millis(400));
        assert_eq!(m.frame.cards.len(), 1);
        assert_eq!(m.frame.cards[0].id, pose.id);
        assert_eq!(m.frame.cards[0].phase, Phase::Landing);
        b.count = 0;
        m.sync(&b, true, now + Duration::from_millis(400));
        for ms in [600, 800, 1000] {
            m.advance(now + Duration::from_millis(ms));
        }
        assert_eq!(m.frame.cards.len(), 1);
        m.advance(now + Duration::from_millis(1030));
        assert!(m.frame.cards.is_empty());
    }

    #[test]
    fn settles_only_when_balanced_and_stops_on_hide_pause_or_reduced_motion() {
        let mut m = Motion::default();
        let mut b = board();
        let now = Instant::now();
        m.sync(&b, true, now);
        b.count = 1;
        m.sync(&b, true, now);
        m.v.fill(0.);
        m.frame.cards[0].omega = 0.;
        m.frame.cards[0].phase = Phase::Perched;
        m.advance(now + Duration::from_millis(17));
        assert!(m.active());
        for tick in 2..=600 {
            m.advance(now + Duration::from_millis(tick * 17));
        }
        assert!(!m.active());
        assert!((m.frame.nodes[48].1 - (34. + 8.64 + 10.08)).abs() < 1e-8);
        b.count = 2;
        m.sync(&b, true, now);
        m.advance(now + Duration::from_secs(3600));
        assert!(!m.active());
        b.count = 3;
        m.sync(&b, false, now);
        assert!(!m.active());
        assert!(
            m.frame
                .cards
                .iter()
                .all(|c| c.phase == Phase::Perched && c.angle == 0.)
        );
        b.count = 4;
        m.sync(&b, true, now);
        b.hidden = true;
        m.sync(&b, true, now);
        assert!(!m.active());
        assert!(m.frame.cards.is_empty());
        b.hidden = false;
        b.dpi = 96;
        b.reflow(|_| Some(rect(50, 0, 864, 720)));
        m.sync(&b, true, now);
        assert!(m.active());
        assert_eq!(m.frame.hit(&b, POINT { x: 158, y: 90 }), None);
        for tick in 1..=16 {
            m.advance(now + Duration::from_millis(tick * 17));
        }
        assert!(!m.active());
        assert_eq!(m.frame.nodes[N], (864., 34.));
        assert_eq!(m.frame.hit(&b, POINT { x: 158, y: 90 }), Some(0));
    }
}
