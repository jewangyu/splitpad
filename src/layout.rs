//! Pure layout maths: no Win32 calls, fully unit-tested.
//!
//! A *slot* is one of the nine numpad positions. Each slot has a *cycle* of
//! sizes given as percentages of the monitor work area. Pressing the same
//! hotkey again moves the window to the next size in the cycle. The default
//! cycles match the original WinSplit Revolution v9.02 (GPL-3.0).

/// Integer screen rectangle in physical pixels (left/top inclusive, right/bottom exclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    /// True when every edge is within `tol` pixels of `other`.
    pub fn approx_eq(&self, other: &Rect, tol: i32) -> bool {
        (self.left - other.left).abs() <= tol
            && (self.top - other.top).abs() <= tol
            && (self.right - other.right).abs() <= tol
            && (self.bottom - other.bottom).abs() <= tol
    }
}

/// A rectangle expressed in percent (0–100) of the work area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ratio {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Ratio {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    /// Converts to pixels inside `work`. Edges are rounded independently, so
    /// neighbouring tiles share an edge with no gaps or overlap.
    pub fn resolve(&self, work: Rect) -> Rect {
        let ww = work.width() as f64;
        let wh = work.height() as f64;
        let px = |pct: f64, len: f64| (pct * 0.01 * len).round() as i32;
        Rect {
            left: work.left + px(self.x, ww),
            top: work.top + px(self.y, wh),
            right: work.left + px(self.x + self.w, ww),
            bottom: work.top + px(self.y + self.h, wh),
        }
    }
}

/// The nine numpad slots, numbered like the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    BottomLeft = 1,
    Bottom = 2,
    BottomRight = 3,
    Left = 4,
    Center = 5,
    Right = 6,
    TopLeft = 7,
    Top = 8,
    TopRight = 9,
}

impl Slot {
    pub const ALL: [Slot; 9] = [
        Slot::BottomLeft,
        Slot::Bottom,
        Slot::BottomRight,
        Slot::Left,
        Slot::Center,
        Slot::Right,
        Slot::TopLeft,
        Slot::Top,
        Slot::TopRight,
    ];

    /// Maps a numpad digit (1–9) to its slot.
    pub fn from_digit(d: u8) -> Option<Slot> {
        Slot::ALL.get((d as usize).checked_sub(1)?).copied()
    }

    pub fn index(self) -> usize {
        self as usize - 1
    }
}

const T: f64 = 100.0 / 3.0; // one third
const TT: f64 = 200.0 / 3.0; // two thirds
const S: f64 = 100.0 / 6.0; // one sixth

/// Default size cycles, indexed by `Slot::index()`.
pub fn default_cycles() -> [Vec<Ratio>; 9] {
    // Each row: (top y, height) for bottom / full-height / top rows.
    let row = |y: f64, h: f64| {
        (
            // left column: 1/2, 1/3, 2/3 width
            vec![Ratio::new(0.0, y, 50.0, h), Ratio::new(0.0, y, T, h), Ratio::new(0.0, y, TT, h)],
            // right column: 1/2, 1/3, 2/3 width
            vec![Ratio::new(50.0, y, 50.0, h), Ratio::new(TT, y, T, h), Ratio::new(T, y, TT, h)],
        )
    };
    let (bl, br) = row(50.0, 50.0);
    let (l, r) = row(0.0, 100.0);
    let (tl, tr) = row(0.0, 50.0);
    [
        bl,
        vec![Ratio::new(0.0, 50.0, 100.0, 50.0), Ratio::new(T, 50.0, T, 50.0)],
        br,
        l,
        vec![
            Ratio::new(0.0, 0.0, 100.0, 100.0),
            Ratio::new(T, 0.0, T, 100.0),
            Ratio::new(S, 0.0, TT, 100.0),
        ],
        r,
        tl,
        vec![Ratio::new(0.0, 0.0, 100.0, 50.0), Ratio::new(T, 0.0, T, 50.0)],
        tr,
    ]
}

/// Pixel tolerance when deciding whether a window already sits on a cycle step.
/// Some apps snap their size to a character grid (terminals) or round odd pixels.
pub const MATCH_TOLERANCE: i32 = 4;

/// Applies the "space between windows" setting to a tile `r` inside `work`.
/// - `gap > 0`: inner edges move in by half the gap each (so neighbours end up
///   `gap` apart) and edges on the screen border move in by the full gap.
/// - `gap < 0`: inner edges move *out* by `-gap`, so neighbouring windows
///   overlap and their 1 px borders stack into a single line. Screen-border
///   edges stay put.
/// - `gap == 0`: unchanged; neighbouring windows touch.
pub fn apply_gap(r: Rect, work: Rect, gap: i32) -> Rect {
    if gap == 0 {
        return r;
    }
    let at = |a: i32, b: i32| (a - b).abs() <= 2;
    let (first_half, second_half) = (gap / 2, gap - gap / 2);
    let shift = |on_screen: bool, inner: i32| -> i32 {
        match (gap > 0, on_screen) {
            (true, true) => gap,
            (true, false) => inner,
            (false, true) => 0,
            (false, false) => gap, // negative: moves outward
        }
    };
    let out = Rect {
        left: r.left + shift(at(r.left, work.left), first_half),
        top: r.top + shift(at(r.top, work.top), first_half),
        right: r.right - shift(at(r.right, work.right), second_half),
        bottom: r.bottom - shift(at(r.bottom, work.bottom), second_half),
    };
    // Never shrink a window to nothing with a silly gap value.
    if out.width() < 50 || out.height() < 50 {
        r
    } else {
        out
    }
}

/// Picks the next rect for a window currently at `current` (its visible frame).
/// If `current` matches step *i* of the cycle, returns step *i + 1* (wrapping);
/// otherwise returns the first step. This needs no stored state, as in the original.
/// Rects are compared and returned with `gap` applied.
pub fn next_rect(work: Rect, cycle: &[Ratio], current: Rect, gap: i32) -> Option<Rect> {
    let step = |r: &Ratio| apply_gap(r.resolve(work), work, gap);
    let first = step(cycle.first()?);
    let pos = cycle.iter().position(|r| step(r).approx_eq(&current, MATCH_TOLERANCE));
    Some(match pos {
        Some(i) => step(&cycle[(i + 1) % cycle.len()]),
        None => first,
    })
}

/// Maps `rect` from one work area to another, keeping its relative position and
/// size. Used for "move to next monitor".
pub fn map_between(rect: Rect, from: Rect, to: Rect) -> Rect {
    let fx = |v: i32| (v - from.left) as f64 / from.width().max(1) as f64;
    let fy = |v: i32| (v - from.top) as f64 / from.height().max(1) as f64;
    let tx = |f: f64| to.left + (f * to.width() as f64).round() as i32;
    let ty = |f: f64| to.top + (f * to.height() as f64).round() as i32;
    Rect {
        left: tx(fx(rect.left)),
        top: ty(fy(rect.top)),
        right: tx(fx(rect.right)),
        bottom: ty(fy(rect.bottom)),
    }
}

/// Default drop zones for drag-to-zone: halves, thirds and quarters.
pub fn default_zones() -> Vec<Ratio> {
    vec![
        Ratio::new(0.0, 0.0, 50.0, 100.0),  // left half
        Ratio::new(50.0, 0.0, 50.0, 100.0), // right half
        Ratio::new(0.0, 0.0, 100.0, 50.0),  // top half
        Ratio::new(0.0, 50.0, 100.0, 50.0), // bottom half
        Ratio::new(0.0, 0.0, T, 100.0),     // left third
        Ratio::new(T, 0.0, T, 100.0),       // middle third
        Ratio::new(TT, 0.0, T, 100.0),      // right third
        Ratio::new(0.0, 0.0, 50.0, 50.0),   // quarters
        Ratio::new(50.0, 0.0, 50.0, 50.0),
        Ratio::new(0.0, 50.0, 50.0, 50.0),
        Ratio::new(50.0, 50.0, 50.0, 50.0),
    ]
}

/// The zone for a cursor at `(x, y)`: among zones containing the cursor, the
/// one whose centre is nearest. Overlapping zones stay reachable this way: near
/// the left edge you get the left third, a bit further in the left half.
pub fn pick_zone(work: Rect, zones: &[Ratio], x: i32, y: i32) -> Option<Rect> {
    zones
        .iter()
        .map(|z| z.resolve(work))
        .filter(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
        .min_by_key(|r| {
            let dx = (2 * x - r.left - r.right) as i64;
            let dy = (2 * y - r.top - r.bottom) as i64;
            dx * dx + dy * dy
        })
}

/// Grid the zone editor snaps to: 24 columns (halves, thirds, quarters,
/// sixths, eighths) by 12 rows.
pub const SNAP_COLS: u32 = 24;
pub const SNAP_ROWS: u32 = 12;

/// The zone spanned by two corner points in the work area, in percent. With
/// `snap`, edges go to the nearest grid line. Returns None if it's empty.
pub fn rect_from_points(work: Rect, a: (i32, i32), b: (i32, i32), snap: bool) -> Option<Ratio> {
    let pct = |v: i32, origin: i32, len: i32, div: u32| {
        let p = ((v - origin) as f64 / len.max(1) as f64 * 100.0).clamp(0.0, 100.0);
        if snap {
            let step = 100.0 / div as f64;
            (p / step).round() * step
        } else {
            (p * 100.0).round() / 100.0
        }
    };
    let x1 = pct(a.0.min(b.0), work.left, work.width(), SNAP_COLS);
    let x2 = pct(a.0.max(b.0), work.left, work.width(), SNAP_COLS);
    let y1 = pct(a.1.min(b.1), work.top, work.height(), SNAP_ROWS);
    let y2 = pct(a.1.max(b.1), work.top, work.height(), SNAP_ROWS);
    (x2 - x1 >= 1.0 && y2 - y1 >= 1.0).then(|| Ratio::new(x1, y1, x2 - x1, y2 - y1))
}

/// Indexes of all zones under a point, smallest first.
pub fn zones_at(work: Rect, zones: &[Ratio], x: i32, y: i32) -> Vec<usize> {
    let mut hits: Vec<(usize, i64)> = zones
        .iter()
        .enumerate()
        .map(|(i, z)| (i, z.resolve(work)))
        .filter(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
        .map(|(i, r)| (i, r.width() as i64 * r.height() as i64))
        .collect();
    hits.sort_by_key(|&(i, area)| (area, i));
    hits.into_iter().map(|(i, _)| i).collect()
}

/// Index of the zone under a point, preferring the smallest, so zones drawn
/// inside bigger ones can still be picked.
pub fn zone_at(work: Rect, zones: &[Ratio], x: i32, y: i32) -> Option<usize> {
    zones_at(work, zones, x, y).first().copied()
}

/// What a click selects: the smallest zone under the point, or, if the current
/// selection is under it, the next bigger one (wrapping). Repeated clicks on
/// one spot cycle through overlapping zones, so covered zones stay reachable.
pub fn click_select(work: Rect, zones: &[Ratio], x: i32, y: i32, current: Option<usize>) -> Option<usize> {
    let hits = zones_at(work, zones, x, y);
    match current.and_then(|c| hits.iter().position(|&h| h == c)) {
        Some(pos) => hits.get((pos + 1) % hits.len()).copied(),
        None => hits.first().copied(),
    }
}

/// Zone presets offered by the editor.
pub fn zone_preset(name: &str) -> Vec<Ratio> {
    let col = |x: f64, w: f64| Ratio::new(x, 0.0, w, 100.0);
    match name {
        "thirds" => vec![col(0.0, T), col(T, T), col(TT, T), col(0.0, TT), col(T, TT)],
        "ultrawide" => vec![col(0.0, 25.0), col(25.0, 50.0), col(75.0, 25.0), col(0.0, 75.0), col(25.0, 75.0)],
        "quarters" => vec![
            Ratio::new(0.0, 0.0, 50.0, 50.0),
            Ratio::new(50.0, 0.0, 50.0, 50.0),
            Ratio::new(0.0, 50.0, 50.0, 50.0),
            Ratio::new(50.0, 50.0, 50.0, 50.0),
        ],
        _ => default_zones(),
    }
}

/// Mosaic: `n` tiles filling `work` in a grid. The column count is chosen so
/// tiles are closest to a comfortable 4:3-ish shape (so an ultrawide gets more
/// columns). Tiles go row by row; the last row's tiles widen to fill it.
pub fn mosaic_rects(work: Rect, n: usize) -> Vec<Rect> {
    if n == 0 {
        return Vec::new();
    }
    let (w, h) = (work.width().max(1) as f64, work.height().max(1) as f64);
    let target = 1.4_f64;
    let cols = (1..=n)
        .min_by(|&a, &b| {
            let score = |c: usize| {
                let rows = n.div_ceil(c);
                // Penalise empty cells so 5 windows don't become a 3×3 with holes.
                let empty = (rows * c - n) as f64;
                ((w / c as f64) / (h / rows as f64) / target).ln().abs() + empty * 0.35
            };
            score(a).total_cmp(&score(b))
        })
        .unwrap_or(1);
    let rows = n.div_ceil(cols);
    let mut out = Vec::with_capacity(n);
    for row in 0..rows {
        let in_row = if row == rows - 1 { n - cols * (rows - 1) } else { cols };
        let top = work.top + (h * row as f64 / rows as f64).round() as i32;
        let bottom = work.top + (h * (row + 1) as f64 / rows as f64).round() as i32;
        for c in 0..in_row {
            let left = work.left + (w * c as f64 / in_row as f64).round() as i32;
            let right = work.left + (w * (c + 1) as f64 / in_row as f64).round() as i32;
            out.push(Rect { left, top, right, bottom });
        }
    }
    out
}

/// Matches windows to mosaic tiles so they move as little as possible: the
/// closest (window centre, tile centre) pair is matched first, then the next
/// closest among those left, and so on. Returns the window index for each tile.
pub fn assign_tiles(frames: &[Rect], tiles: &[Rect]) -> Vec<usize> {
    let centre = |r: &Rect| ((r.left + r.right) as i64, (r.top + r.bottom) as i64);
    let mut pairs: Vec<(i64, usize, usize)> = Vec::with_capacity(frames.len() * tiles.len());
    for (w, f) in frames.iter().enumerate() {
        for (t, tile) in tiles.iter().enumerate() {
            let (a, b) = (centre(f), centre(tile));
            pairs.push(((a.0 - b.0).pow(2) + (a.1 - b.1).pow(2), w, t));
        }
    }
    pairs.sort();
    let mut window_for = vec![usize::MAX; tiles.len()];
    let mut used = vec![false; frames.len()];
    for (_, w, t) in pairs {
        if !used[w] && window_for[t] == usize::MAX {
            used[w] = true;
            window_for[t] = w;
        }
    }
    window_for
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mosaic_fills_screen() {
        assert!(mosaic_rects(WORK, 0).is_empty());
        assert_eq!(mosaic_rects(WORK, 1), vec![WORK]);
        // Two windows on 1080p: side by side.
        assert_eq!(mosaic_rects(WORK, 2), vec![Rect::new(0, 0, 960, 1032), Rect::new(960, 0, 1920, 1032)]);
        // Four: 2×2.
        let four = mosaic_rects(WORK, 4);
        assert_eq!(four[3], Rect::new(960, 516, 1920, 1032));
        // Ultrawide with 3 windows: three columns.
        let uw = Rect::new(0, 0, 3440, 1392);
        let three = mosaic_rects(uw, 3);
        assert!(three.iter().all(|r| r.top == 0 && r.bottom == 1392), "{three:?}");
        // Every count covers the whole area exactly (sum of areas).
        for n in 1..=12 {
            let tiles = mosaic_rects(WORK, n);
            assert_eq!(tiles.len(), n);
            let area: i64 = tiles.iter().map(|r| r.width() as i64 * r.height() as i64).sum();
            assert_eq!(area, 1920 * 1032, "n={n}");
        }
    }

    #[test]
    fn tiles_go_to_nearest_windows() {
        let tiles = mosaic_rects(WORK, 2); // left half, right half
        // Window A sits on the right, B on the left: they keep their sides.
        let frames = [Rect::new(1200, 100, 1800, 900), Rect::new(100, 100, 700, 900)];
        assert_eq!(assign_tiles(&frames, &tiles), vec![1, 0]);
        // Every window gets exactly one tile.
        let frames = [Rect::new(0, 0, 10, 10); 5];
        let mut got = assign_tiles(&frames, &mosaic_rects(WORK, 5));
        got.sort();
        assert_eq!(got, vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn gap_overlaps_inner_edges_only() {
        let left = Rect::new(0, 0, 960, 1032);
        let right = Rect::new(960, 0, 1920, 1032);
        // -1: inner edges grow by 1 px so borders stack; screen edges stay.
        assert_eq!(apply_gap(left, WORK, -1), Rect::new(0, 0, 961, 1032));
        assert_eq!(apply_gap(right, WORK, -1), Rect::new(959, 0, 1920, 1032));
        // 0: unchanged.
        assert_eq!(apply_gap(left, WORK, 0), left);
    }

    #[test]
    fn positive_gap_spaces_windows_evenly() {
        let left = apply_gap(Rect::new(0, 0, 960, 1032), WORK, 8);
        let right = apply_gap(Rect::new(960, 0, 1920, 1032), WORK, 8);
        assert_eq!(left, Rect::new(8, 8, 956, 1024));
        assert_eq!(right, Rect::new(964, 8, 1912, 1024));
        assert_eq!(right.left - left.right, 8);
        // Absurd gaps leave the rect alone.
        assert_eq!(apply_gap(Rect::new(0, 0, 60, 60), WORK, 40), Rect::new(0, 0, 60, 60));
    }

    #[test]
    fn cycling_works_with_gap() {
        let cycle = &default_cycles()[Slot::Left.index()];
        let s0 = next_rect(WORK, cycle, Rect::new(1, 2, 3, 4), -1).unwrap();
        assert_eq!(s0, Rect::new(0, 0, 961, 1032));
        let s1 = next_rect(WORK, cycle, s0, -1).unwrap();
        assert_eq!(s1, Rect::new(0, 0, 641, 1032));
        let s0 = next_rect(WORK, cycle, Rect::new(1, 2, 3, 4), 12).unwrap();
        assert_eq!(next_rect(WORK, cycle, s0, 12).unwrap(), apply_gap(cycle[1].resolve(WORK), WORK, 12));
    }

    #[test]
    fn drawing_snaps_to_grid() {
        // Rough drag from near the left edge to about a third across, full height.
        let r = rect_from_points(WORK, (5, 3), (650, 1030), true).unwrap();
        assert_eq!(r, Ratio::new(0.0, 0.0, 100.0 / 3.0, 100.0));
        // Direction doesn't matter.
        assert_eq!(rect_from_points(WORK, (650, 1030), (5, 3), true), Some(r));
        // A tiny drag snaps to nothing.
        assert_eq!(rect_from_points(WORK, (100, 100), (110, 110), true), None);
        // Without snapping, edges follow the cursor (to 0.01%).
        let free = rect_from_points(WORK, (0, 0), (100, 1032), false).unwrap();
        assert_eq!(free.w, 5.21);
    }

    #[test]
    fn zone_at_prefers_smallest() {
        let zones = vec![Ratio::new(0.0, 0.0, 50.0, 100.0), Ratio::new(0.0, 0.0, 25.0, 50.0)];
        assert_eq!(zone_at(WORK, &zones, 100, 100), Some(1));
        assert_eq!(zone_at(WORK, &zones, 100, 900), Some(0));
        assert_eq!(zone_at(WORK, &zones, 1500, 100), None);
    }

    #[test]
    fn clicks_cycle_through_overlaps() {
        let zones = zone_preset("ultrawide"); // 1: ¼, 2: ½, 3: ¼, 4: left ¾, 5: right ¾
        let x = 100; // inside zone 0 (left quarter) and zone 3 (left three quarters)
        let first = click_select(WORK, &zones, x, 500, None);
        assert_eq!(first, Some(0));
        let second = click_select(WORK, &zones, x, 500, first);
        assert_eq!(second, Some(3));
        assert_eq!(click_select(WORK, &zones, x, 500, second), Some(0));
        // Selection elsewhere doesn't affect a new spot.
        assert_eq!(click_select(WORK, &zones, 1900, 500, Some(0)), Some(2));
    }

    #[test]
    fn presets_are_in_bounds() {
        for name in ["default", "thirds", "ultrawide", "quarters"] {
            for z in zone_preset(name) {
                assert!(z.x >= 0.0 && z.y >= 0.0 && z.x + z.w <= 100.0 + 1e-9 && z.y + z.h <= 100.0 + 1e-9, "{name} {z:?}");
            }
        }
    }

    #[test]
    fn zones_by_cursor() {
        let z = default_zones();
        let pick = |x, y| pick_zone(WORK, &z, x, y).unwrap();
        // Near the left edge, middle height: left third.
        assert_eq!(pick(100, 516), Rect::new(0, 0, 640, 1032));
        // Quarter of the way across, middle height: left half.
        assert_eq!(pick(480, 516), Rect::new(0, 0, 960, 1032));
        // Near the top-left: top-left quarter.
        assert_eq!(pick(480, 200), Rect::new(0, 0, 960, 516));
        // Centre: middle third.
        assert_eq!(pick(960, 516), Rect::new(640, 0, 1280, 1032));
        // Top centre: top half.
        assert_eq!(pick(960, 100), Rect::new(0, 0, 1920, 516));
        // Outside the work area: nothing.
        assert_eq!(pick_zone(WORK, &z, 2000, 100), None);
    }

    // 1080p screen with a 48px taskbar at the bottom.
    const WORK: Rect = Rect::new(0, 0, 1920, 1032);

    #[test]
    fn slot_digits() {
        assert_eq!(Slot::from_digit(1), Some(Slot::BottomLeft));
        assert_eq!(Slot::from_digit(9), Some(Slot::TopRight));
        assert_eq!(Slot::from_digit(0), None);
        assert_eq!(Slot::from_digit(10), None);
        assert_eq!(Slot::Center.index(), 4);
    }

    #[test]
    fn halves_tile_without_gaps() {
        let c = default_cycles();
        let left = c[Slot::Left.index()][0].resolve(WORK);
        let right = c[Slot::Right.index()][0].resolve(WORK);
        assert_eq!(left, Rect::new(0, 0, 960, 1032));
        assert_eq!(right, Rect::new(960, 0, 1920, 1032));
    }

    #[test]
    fn thirds_share_edges() {
        let c = default_cycles();
        let l = c[Slot::Left.index()][1].resolve(WORK); // left third
        let m = c[Slot::Center.index()][1].resolve(WORK); // middle third
        let r = c[Slot::Right.index()][1].resolve(WORK); // right third
        assert_eq!(l.right, m.left);
        assert_eq!(m.right, r.left);
        assert_eq!(r.right, 1920);
    }

    #[test]
    fn work_area_offset_is_respected() {
        // Second monitor to the right, taskbar on its top edge.
        let work = Rect::new(1920, 40, 4480, 1440);
        let tr = default_cycles()[Slot::TopRight.index()][0].resolve(work);
        assert_eq!(tr, Rect::new(3200, 40, 4480, 740));
    }

    #[test]
    fn cycling_advances_and_wraps() {
        let cycle = &default_cycles()[Slot::TopLeft.index()];
        let steps: Vec<Rect> = cycle.iter().map(|r| r.resolve(WORK)).collect();
        // Unknown position -> first step.
        let random = Rect::new(100, 100, 500, 500);
        assert_eq!(next_rect(WORK, cycle, random, 0), Some(steps[0]));
        assert_eq!(next_rect(WORK, cycle, steps[0], 0), Some(steps[1]));
        assert_eq!(next_rect(WORK, cycle, steps[1], 0), Some(steps[2]));
        assert_eq!(next_rect(WORK, cycle, steps[2], 0), Some(steps[0]));
    }

    #[test]
    fn cycling_tolerates_small_snapping() {
        let cycle = &default_cycles()[Slot::Left.index()];
        let s0 = cycle[0].resolve(WORK);
        let nudged = Rect { right: s0.right - 3, bottom: s0.bottom - 2, ..s0 };
        assert_eq!(next_rect(WORK, cycle, nudged, 0), Some(cycle[1].resolve(WORK)));
    }

    #[test]
    fn empty_cycle_gives_none() {
        assert_eq!(next_rect(WORK, &[], WORK, 0), None);
    }

    #[test]
    fn map_to_other_monitor_keeps_proportions() {
        let a = Rect::new(0, 0, 1920, 1080);
        let b = Rect::new(1920, 0, 4480, 1440);
        let left_half = Rect::new(0, 0, 960, 1080);
        assert_eq!(map_between(left_half, a, b), Rect::new(1920, 0, 3200, 1440));
    }
}
