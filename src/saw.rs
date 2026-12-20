//! Rip-cut nesting for a beam saw: every cut runs right across the piece it is made in
//! (guillotine cuts), so a saw can follow the pattern.
//!
//! Level 1 rips the sheet into strips, level 2 cross-cuts each strip into pieces, level 3 recuts a
//! piece into the parts stacked in it (and cuts off what is left over), and with four levels a
//! fourth cut trims a part narrower than its piece. Cuts are `kerf` wide; `trim` is cut off the
//! sheet's edges first and kept clear at the far edges. Grain is kept the way `nest` keeps it:
//! the sheet's grain runs along its length (x).
//!
//! The pattern is built in a frame where rips run along x. Ripping across the sheet is the same
//! pattern turned onto the sheet, so `First::Auto` tries both and keeps the one using fewer
//! sheets. Several part orders are tried for each, whole and sheet by sheet (each sheet by the
//! order that fills it most), and the best kept: fewest sheets, then fewest parts left out, then
//! the least used on the last sheet, leaving the biggest offcut.
//!
//! Placements are the same as `nest`'s (rotation 0 or 90 only), so the paperwork, labels and the
//! model nest read them unchanged. Each sheet also carries its cuts, in the order they are made.

use crate::nest::{Part, Placement, Turn};

const EPS: f64 = 1e-6;

/// Which way the first cuts (the rips) run on the sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum First {
    /// Both are tried; the better pattern is kept.
    Auto,
    /// Along the sheet's length (x): strips as long as the sheet.
    Along,
    /// Across the sheet (along y): strips as wide as the sheet.
    Across,
}

/// The sheet as the saw sees it, in mm.
#[derive(Clone, Copy, Debug)]
pub struct Saw {
    pub length: f64,
    pub width: f64,
    /// Cut off each edge the saw starts from, and kept clear at the far edges.
    pub trim: f64,
    pub kerf: f64,
    /// Cut levels: 3 (rip, cross-cut, recut) or 4 (and a trim on the narrower parts).
    pub levels: u8,
    pub first: First,
}

/// One cut, a straight line right across the piece it is made in. The kerf lies from `at` to
/// `at + kerf`; `along_x` cuts run along the sheet's x at y = `at`, from x = `from` to `to`, the
/// others along y at x = `at`. `size` is what the cut takes off: the strip, piece or part on its
/// near side, the measure the saw is set to.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    /// Where it comes in the sequence, as `2`, `2.3`, `2.3.1`; `T` for a trim cut.
    pub label: String,
    /// 1 rip, 2 cross-cut, 3 recut, 4 trim of a narrow part; a trim off the sheet's edge has the
    /// level of the cuts it comes before.
    pub level: u8,
    pub along_x: bool,
    pub at: f64,
    pub from: f64,
    pub to: f64,
    pub size: f64,
    /// A trim off an edge, not a cut between parts.
    pub trim: bool,
}

/// One sheet's pattern.
#[derive(Clone, Debug, Default)]
pub struct Pattern {
    pub parts: Vec<Placement>,
    pub cuts: Vec<Cut>,
    /// The rips run along the sheet's length.
    pub rip_along: bool,
}

#[derive(Debug, Default)]
pub struct SawNesting {
    pub sheets: Vec<Pattern>,
    pub unplaced: Vec<(String, String)>,
}

/// A part in the frame where rips run along x: its size each way it may lie there, and the
/// sheet rotation each gives.
#[derive(Clone, Debug)]
struct Item {
    index: usize,
    ways: Vec<([f64; 2], u32)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Order {
    Longest,
    Largest,
    Widest,
}

#[derive(Clone, Copy)]
struct Strategy {
    order: Order,
    /// The strip opener lies with its longer allowed side across the strip.
    tall: bool,
}

/// What one sheet got in the rip-along frame: (item index, x, y, size, rotation) and the cuts.
type Filled = (Vec<(usize, f64, f64, [f64; 2], u32)>, Vec<Cut>);

fn items(parts: &[Part], along: bool) -> Vec<Item> {
    parts
        .iter()
        .enumerate()
        .map(|(index, p)| {
            // in the rip frame, ripping across: frame x is the sheet's y
            let sheet_rots: &[u32] = match p.turn {
                Turn::Free => &[0, 90],
                Turn::Along => &[0],
                Turn::Across => &[90],
            };
            let ways = sheet_rots
                .iter()
                .map(|&rot| {
                    let foot = if rot == 0 { [p.length, p.width] } else { [p.width, p.length] };
                    if along { (foot, rot) } else { ([foot[1], foot[0]], rot) }
                })
                .collect();
            Item { index, ways }
        })
        .collect()
}

fn sort(items: &mut [Item], parts: &[Part], order: Order) {
    let key = |it: &Item| -> (f64, f64) {
        let p = &parts[it.index];
        let (lo, hi) = (p.length.min(p.width), p.length.max(p.width));
        match order {
            Order::Longest => (hi, lo),
            Order::Largest => (hi * lo, hi),
            Order::Widest => (lo, hi),
        }
    };
    items.sort_by(|a, b| {
        let (ka, kb) = (key(a), key(b));
        kb.0.total_cmp(&ka.0).then(kb.1.total_cmp(&ka.1)).then(parts[a.index].id.cmp(&parts[b.index].id))
    });
}

/// The way of `it` that fits `w` × `h` and scores best by `score`, with its score.
fn best_way<F: Fn([f64; 2]) -> Option<[f64; 3]>>(it: &Item, w: f64, h: f64, score: F) -> Option<(usize, [f64; 3])> {
    let mut best: Option<(usize, [f64; 3])> = None;
    for (k, (s, _)) in it.ways.iter().enumerate() {
        if s[0] <= w + EPS && s[1] <= h + EPS {
            if let Some(sc) = score(*s) {
                if best.is_none_or(|(_, b)| sc > b) {
                    best = Some((k, sc));
                }
            }
        }
    }
    best
}

/// The pool item that fits `w` × `h` best by `score` (highest), earliest in the pool on a tie.
fn pick<F: Fn([f64; 2]) -> Option<[f64; 3]>>(pool: &[Item], w: f64, h: f64, score: F) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, [f64; 3])> = None;
    for (i, it) in pool.iter().enumerate() {
        if let Some((k, sc)) = best_way(it, w, h, &score) {
            if best.is_none_or(|(_, _, b)| sc > b) {
                best = Some((i, k, sc));
            }
        }
    }
    best.map(|(i, k, _)| (i, k))
}

/// Fills one sheet `len` × `wid` (rip frame) from `pool`, taking what it places out of the pool.
fn fill(pool: &mut Vec<Item>, len: f64, wid: f64, saw: &Saw, st: Strategy) -> Filled {
    let (trim, kerf) = (saw.trim, saw.kerf);
    let (x_end, y_end) = (len - trim, wid - trim);
    let mut placed = Vec::new();
    let mut cuts = Vec::new();
    if trim > EPS {
        cuts.push(Cut { label: "T".into(), level: 1, along_x: true, at: trim - kerf, from: 0.0, to: len, size: trim, trim: true });
    }
    let mut y = trim;
    let mut strip_no = 0;
    loop {
        // the strip opener: the first part in the pool's order that fits what is left
        let opener = pool.iter().enumerate().find_map(|(i, it)| {
            let way = if st.tall {
                best_way(it, x_end - trim, y_end - y, |s| Some([s[1], 0.0, 0.0]))
            } else {
                best_way(it, x_end - trim, y_end - y, |s| Some([-s[1], 0.0, 0.0]))
            };
            way.map(|(k, _)| (i, k))
        });
        let Some((oi, ok)) = opener else { break };
        let h = pool[oi].ways[ok].0[1];
        strip_no += 1;
        let strip_cut = cuts.len();
        cuts.push(Cut { label: strip_no.to_string(), level: 1, along_x: true, at: y + h, from: 0.0, to: len, size: h, trim: false });
        if trim > EPS {
            cuts.push(Cut { label: format!("{strip_no}.T"), level: 2, along_x: false, at: trim - kerf, from: y, to: y + h, size: trim, trim: true });
        }
        let mut x = trim;
        let mut col_no = 0;
        let mut first = Some((oi, ok));
        loop {
            let next = first.take().or_else(|| {
                // the piece that fills most of the strip's height, then the longest
                pick(pool, x_end - x, h, |s| Some([s[1], s[0], 0.0]))
            });
            let Some((ci, ck)) = next else { break };
            let it = pool.remove(ci);
            let (size, rot) = it.ways[ck];
            let c = size[0];
            col_no += 1;
            let col_label = format!("{strip_no}.{col_no}");
            cuts.push(Cut { label: col_label.clone(), level: 2, along_x: false, at: x + c, from: y, to: y + h, size: c, trim: false });
            // the parts stacked in the piece, from its bottom
            let mut stack = vec![(it.index, size, rot)];
            let mut top = y + size[1];
            loop {
                let room = y + h - (top + kerf);
                if room < EPS {
                    break;
                }
                let four = saw.levels >= 4;
                let found = pick(pool, c, room, |s| {
                    let exact = (s[0] - c).abs() < 1e-3;
                    if exact || four { Some([if exact { 1.0 } else { 0.0 }, s[1], s[0]]) } else { None }
                });
                let Some((si, sk)) = found else { break };
                let it = pool.remove(si);
                let (size, rot) = it.ways[sk];
                stack.push((it.index, size, rot));
                top += kerf + size[1];
            }
            let mut py = y;
            for (r, (index, size, rot)) in stack.iter().enumerate() {
                placed.push((*index, x, py, *size, *rot));
                let part_top = py + size[1];
                // a recut above every part with anything (part or waste) above it in the piece
                if part_top < y + h - EPS {
                    cuts.push(Cut {
                        label: format!("{col_label}.{}", r + 1),
                        level: 3,
                        along_x: true,
                        at: part_top,
                        from: x,
                        to: x + c,
                        size: size[1],
                        trim: false,
                    });
                }
                if size[0] < c - 1e-3 {
                    cuts.push(Cut {
                        label: format!("{col_label}.{}.1", r + 1),
                        level: 4,
                        along_x: false,
                        at: x + size[0],
                        from: py,
                        to: part_top,
                        size: size[0],
                        trim: false,
                    });
                }
                py = part_top + kerf;
            }
            x += c + kerf;
        }
        // nothing left to cut off past the strip: no rip needed (the sheet's own edge)
        if y + h >= wid - EPS {
            cuts.remove(strip_cut);
        }
        y += h + kerf;
    }
    // a cross-cut at the far end of a strip with nothing past it is the sheet's edge
    cuts.retain(|c| c.trim || c.along_x || c.at < len - EPS);
    (placed, cuts)
}

/// Turns a pattern made in the rip frame onto the sheet.
fn onto_sheet(parts: &[Part], filled: Filled, along: bool) -> Pattern {
    let (placed, cuts) = filled;
    let parts_out = placed
        .into_iter()
        .map(|(index, x, y, size, rot)| {
            let (x, y, l, w) = if along { (x, y, size[0], size[1]) } else { (y, x, size[1], size[0]) };
            Placement { id: parts[index].id.clone(), x, y, rotation: rot, length: l, width: w, origin: [0.0, 0.0] }
        })
        .collect();
    let cuts = cuts.into_iter().map(|c| if along { c } else { Cut { along_x: !c.along_x, ..c } }).collect();
    Pattern { parts: parts_out, cuts, rip_along: along }
}

/// One whole nest: every sheet by `st`, or with `None` each sheet by the order that fills it most.
fn run(parts: &[Part], saw: &Saw, along: bool, st: Option<Strategy>) -> SawNesting {
    let (len, wid) = if along { (saw.length, saw.width) } else { (saw.width, saw.length) };
    let mut pool = items(parts, along);
    sort(&mut pool, parts, st.map_or(Order::Longest, |s| s.order));
    let mut out = SawNesting::default();
    // what fits on no sheet is left out at once
    pool.retain(|it| {
        let p = &parts[it.index];
        if !(p.length > 0.0 && p.width > 0.0 && p.length.is_finite() && p.width.is_finite()) {
            out.unplaced.push((p.id.clone(), "the part has no size".into()));
            return false;
        }
        if it.ways.iter().any(|(s, _)| s[0] <= len - 2.0 * saw.trim + EPS && s[1] <= wid - 2.0 * saw.trim + EPS) {
            return true;
        }
        let why = match p.turn {
            Turn::Free => "larger than the sheet inside its trim",
            _ => "larger than the sheet inside its trim, the way its grain must run",
        };
        out.unplaced.push((p.id.clone(), why.into()));
        false
    });
    while !pool.is_empty() {
        let before = pool.len();
        let filled = match st {
            Some(st) => fill(&mut pool, len, wid, saw, st),
            None => {
                // each sheet by whichever order fills it most
                let mut best: Option<(f64, Vec<Item>, Filled)> = None;
                for st in STRATEGIES {
                    let mut trial = pool.clone();
                    sort(&mut trial, parts, st.order);
                    let f = fill(&mut trial, len, wid, saw, st);
                    let area: f64 = f.0.iter().map(|q| q.3[0] * q.3[1]).sum();
                    if best.as_ref().is_none_or(|b| area > b.0 + EPS) {
                        best = Some((area, trial, f));
                    }
                }
                let (_, rest, f) = best.expect("strategies");
                pool = rest;
                f
            }
        };
        if pool.len() == before {
            break;
        }
        out.sheets.push(onto_sheet(parts, filled, along));
    }
    out
}

const STRATEGIES: [Strategy; 6] = [
    Strategy { order: Order::Longest, tall: false },
    Strategy { order: Order::Longest, tall: true },
    Strategy { order: Order::Largest, tall: false },
    Strategy { order: Order::Largest, tall: true },
    Strategy { order: Order::Widest, tall: false },
    Strategy { order: Order::Widest, tall: true },
];

fn cost(n: &SawNesting) -> (usize, usize, f64) {
    let last = n.sheets.last().map_or(0.0, |s| s.parts.iter().map(|p| p.length * p.width).sum());
    (n.sheets.len(), n.unplaced.len(), last)
}

/// Nests `parts` for the saw: every way `saw.first` allows and several orders, the best kept.
pub fn nest(parts: &[Part], saw: &Saw) -> SawNesting {
    let dirs: &[bool] = match saw.first {
        First::Auto => &[true, false],
        First::Along => &[true],
        First::Across => &[false],
    };
    let mut best: Option<SawNesting> = None;
    for &along in dirs {
        for st in STRATEGIES.iter().map(|&s| Some(s)).chain([None]) {
            let n = run(parts, saw, along, st);
            let better = best.as_ref().is_none_or(|b| {
                let (c, d) = (cost(&n), cost(b));
                (c.0, c.1).cmp(&(d.0, d.1)).then(c.2.total_cmp(&d.2)).is_lt()
            });
            if better {
                best = Some(n);
            }
        }
    }
    best.unwrap_or_default()
}

/// The saw's settings from the entry's parameters: the sheet as `nest::sheet_of` reads it, its
/// edge trim as the trim, `kerf` (default 4.4 mm), `saw_levels` (3) and `first_cut` (auto).
pub fn saw_of(params: &serde_json::Value) -> Result<Saw, String> {
    let sheet = crate::nest::sheet_of(params)?;
    let kerf = params["kerf"].as_f64().unwrap_or(4.4);
    if !(kerf > 0.0 && kerf < 20.0) {
        return Err("the saw kerf must be more than 0 and under 20 mm".into());
    }
    let levels = params["saw_levels"].as_u64().unwrap_or(3);
    if !(3..=4).contains(&levels) {
        return Err("saw cut levels must be 3 or 4".into());
    }
    let first = match params["first_cut"].as_str().unwrap_or("auto") {
        "auto" | "" => First::Auto,
        "along" => First::Along,
        "across" => First::Across,
        other => return Err(format!("unknown first cut `{other}`: auto, along or across")),
    };
    Ok(Saw { length: sheet.length, width: sheet.width, trim: sheet.margin, kerf, levels: levels as u8, first })
}

/// Whether the entry's parameters ask for the saw.
pub fn wanted(params: &serde_json::Value) -> bool {
    params["cut_by"] == "saw"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(id: &str, length: f64, width: f64, turn: Turn) -> Part {
        Part { id: id.to_string(), length, width, turn }
    }

    const SAW: Saw = Saw { length: 2440.0, width: 1220.0, trim: 10.0, kerf: 4.4, levels: 3, first: First::Auto };

    /// A rectangle of the sheet still in one piece, as the saw cuts it.
    #[derive(Clone, Copy, Debug)]
    struct Piece {
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
    }

    /// Checks a pattern the way the saw would cut it: parts inside the trim, kerf apart, turned as
    /// allowed; every cut runs right across a single piece; and once all are made, every part is a
    /// piece of its own of its own size.
    fn check(parts: &[Part], saw: &Saw, n: &SawNesting) {
        let placed: usize = n.sheets.iter().map(|s| s.parts.len()).sum();
        assert_eq!(placed + n.unplaced.len(), parts.len());
        for sheet in &n.sheets {
            for (i, a) in sheet.parts.iter().enumerate() {
                assert!(a.x >= saw.trim - EPS && a.y >= saw.trim - EPS, "{a:?}");
                assert!(a.x + a.length <= saw.length - saw.trim + EPS, "{a:?}");
                assert!(a.y + a.width <= saw.width - saw.trim + EPS, "{a:?}");
                let p = parts.iter().find(|p| p.id == a.id).unwrap();
                match p.turn {
                    Turn::Along => assert_eq!(a.rotation, 0),
                    Turn::Across => assert_eq!(a.rotation, 90),
                    Turn::Free => {}
                }
                let want = if a.rotation == 0 { (p.length, p.width) } else { (p.width, p.length) };
                assert_eq!((a.length, a.width), want);
                for b in &sheet.parts[i + 1..] {
                    let k = saw.kerf - 1e-6;
                    let apart = a.x + a.length + k <= b.x
                        || b.x + b.length + k <= a.x
                        || a.y + a.width + k <= b.y
                        || b.y + b.width + k <= a.y;
                    assert!(apart, "{a:?} and {b:?} are closer than the kerf");
                }
            }
            // cut the sheet as listed
            let mut pieces = vec![Piece { x0: 0.0, y0: 0.0, x1: saw.length, y1: saw.width }];
            for c in &sheet.cuts {
                let (lo, hi) = (c.at, c.at + saw.kerf);
                let crossed: Vec<usize> = (0..pieces.len())
                    .filter(|&i| {
                        let p = pieces[i];
                        if c.along_x {
                            hi > p.y0 + EPS && lo < p.y1 - EPS && c.from < p.x1 - EPS && c.to > p.x0 + EPS
                        } else {
                            hi > p.x0 + EPS && lo < p.x1 - EPS && c.from < p.y1 - EPS && c.to > p.y0 + EPS
                        }
                    })
                    .collect();
                assert_eq!(crossed.len(), 1, "cut {} ({c:?}) crosses {} pieces", c.label, crossed.len());
                let p = pieces.remove(crossed[0]);
                // right across: from edge to edge of that piece
                if c.along_x {
                    assert!(c.from <= p.x0 + EPS && c.to >= p.x1 - EPS, "cut {} stops inside {p:?}", c.label);
                    pieces.push(Piece { y1: lo.max(p.y0), ..p });
                    pieces.push(Piece { y0: hi.min(p.y1), ..p });
                } else {
                    assert!(c.from <= p.y0 + EPS && c.to >= p.y1 - EPS, "cut {} stops inside {p:?}", c.label);
                    pieces.push(Piece { x1: lo.max(p.x0), ..p });
                    pieces.push(Piece { x0: hi.min(p.x1), ..p });
                }
                pieces.retain(|p| p.x1 - p.x0 > EPS && p.y1 - p.y0 > EPS);
                // no cut goes through a part
                for a in &sheet.parts {
                    let through = if c.along_x {
                        hi > a.y + EPS && lo < a.y + a.width - EPS && c.from < a.x + a.length - EPS && c.to > a.x + EPS
                    } else {
                        hi > a.x + EPS && lo < a.x + a.length - EPS && c.from < a.y + a.width - EPS && c.to > a.y + EPS
                    };
                    assert!(!through, "cut {} goes through {}", c.label, a.id);
                }
            }
            for a in &sheet.parts {
                let own = pieces.iter().any(|p| {
                    (p.x0 - a.x).abs() < 1e-3
                        && (p.y0 - a.y).abs() < 1e-3
                        && (p.x1 - a.x - a.length).abs() < 1e-3
                        && (p.y1 - a.y - a.width).abs() < 1e-3
                });
                assert!(own, "{} is not cut free to its size", a.id);
            }
            let max_level = sheet.cuts.iter().map(|c| c.level).max().unwrap_or(0);
            assert!(max_level <= saw.levels);
        }
    }

    fn cabinet_parts() -> Vec<Part> {
        // a few base and upper cabinets in 3/4 ply: sides, bottoms, stretchers, shelves, backs
        let mut v = Vec::new();
        for c in 0..4 {
            v.push(part(&format!("C{c} Side L"), 774.7, 600.0, Turn::Along));
            v.push(part(&format!("C{c} Side R"), 774.7, 600.0, Turn::Along));
            v.push(part(&format!("C{c} Bottom"), 863.6, 600.0, Turn::Free));
            v.push(part(&format!("C{c} Stretcher F"), 863.6, 114.3, Turn::Free));
            v.push(part(&format!("C{c} Stretcher B"), 863.6, 114.3, Turn::Free));
            v.push(part(&format!("C{c} Shelf"), 860.0, 560.0, Turn::Free));
        }
        for c in 0..3 {
            v.push(part(&format!("U{c} Side L"), 762.0, 304.8, Turn::Along));
            v.push(part(&format!("U{c} Side R"), 762.0, 304.8, Turn::Along));
            v.push(part(&format!("U{c} Top"), 742.0, 304.8, Turn::Free));
            v.push(part(&format!("U{c} Bottom"), 742.0, 304.8, Turn::Free));
        }
        v
    }

    #[test]
    fn cabinet_parts_cut_by_rips_and_cross_cuts() {
        let parts = cabinet_parts();
        let n = nest(&parts, &SAW);
        assert!(n.unplaced.is_empty());
        check(&parts, &SAW, &n);
        // 4.5 m² of parts on 2.98 m² sheets
        let area: f64 = parts.iter().map(|p| p.length * p.width).sum();
        let sheet = SAW.length * SAW.width;
        assert!(n.sheets.len() as f64 <= (area / sheet / 0.75).ceil(), "{} sheets for {:.2} sheets of parts", n.sheets.len(), area / sheet);
    }

    #[test]
    fn four_levels_trim_narrow_parts_and_stay_cuttable() {
        let mut parts = cabinet_parts();
        parts.push(part("Filler", 762.0, 76.2, Turn::Free));
        parts.push(part("Toe kick", 1800.0, 101.6, Turn::Free));
        let saw = Saw { levels: 4, ..SAW };
        let n = nest(&parts, &saw);
        check(&parts, &saw, &n);
        let n3 = nest(&parts, &SAW);
        check(&parts, &SAW, &n3);
    }

    #[test]
    fn rips_go_the_way_asked_and_grain_is_kept() {
        let parts = vec![part("A", 2000.0, 400.0, Turn::Along), part("B", 300.0, 900.0, Turn::Across), part("C", 500.0, 500.0, Turn::Free)];
        for first in [First::Along, First::Across] {
            let saw = Saw { first, ..SAW };
            let n = nest(&parts, &saw);
            check(&parts, &saw, &n);
            assert_eq!(n.sheets[0].rip_along, first == First::Along);
            let rip = n.sheets[0].cuts.iter().find(|c| c.level == 1 && !c.trim).unwrap();
            assert_eq!(rip.along_x, first == First::Along);
        }
    }

    #[test]
    fn equal_strips_share_one_rip_and_kerf_sets_the_spacing() {
        // four 600 wide sides fill two 600 strips, two per strip
        let parts: Vec<Part> = (0..4).map(|i| part(&format!("S{i}"), 1200.0, 600.0, Turn::Along)).collect();
        let saw = Saw { length: 2404.0, width: 1204.0, trim: 0.0, kerf: 4.0, levels: 3, first: First::Along };
        let n = nest(&parts, &saw);
        assert_eq!(n.sheets.len(), 1);
        check(&parts, &saw, &n);
        let rips: Vec<&Cut> = n.sheets[0].cuts.iter().filter(|c| c.level == 1).collect();
        assert_eq!(rips.len(), 1);
        assert_eq!((rips[0].at, rips[0].size), (600.0, 600.0));
        let crosses: Vec<f64> = n.sheets[0].cuts.iter().filter(|c| c.level == 2).map(|c| c.at).collect();
        assert_eq!(crosses, vec![1200.0, 1200.0]);
    }

    #[test]
    fn too_big_is_left_out_with_why() {
        let parts = vec![part("Long", 3000.0, 100.0, Turn::Free), part("Turned", 1500.0, 2000.0, Turn::Along)];
        let n = nest(&parts, &SAW);
        assert!(n.sheets.is_empty());
        assert_eq!(n.unplaced.len(), 2);
        assert!(n.unplaced[1].1.contains("grain"));
    }

    #[test]
    fn random_parts_always_make_a_cuttable_pattern() {
        let mut seed: u64 = 777;
        let mut rnd = |lo: f64, hi: f64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            lo + (hi - lo) * ((seed >> 33) as f64 / (1u64 << 31) as f64)
        };
        for levels in [3, 4] {
            let parts: Vec<Part> = (0..70)
                .map(|i| {
                    let turn = [Turn::Free, Turn::Along, Turn::Across][i % 3];
                    part(&format!("P{i}"), rnd(60.0, 1100.0).round(), rnd(40.0, 700.0).round(), turn)
                })
                .collect();
            let saw = Saw { levels, ..SAW };
            let n = nest(&parts, &saw);
            assert!(n.unplaced.is_empty());
            check(&parts, &saw, &n);
        }
    }

    #[test]
    fn settings_are_read_and_checked() {
        let s = saw_of(&serde_json::json!({"kerf": 3.2, "saw_levels": 4, "first_cut": "across", "margin": 12})).unwrap();
        assert_eq!((s.kerf, s.levels, s.first, s.trim), (3.2, 4, First::Across, 12.0));
        assert!(saw_of(&serde_json::json!({"saw_levels": 2})).is_err());
        assert!(saw_of(&serde_json::json!({"kerf": 0})).is_err());
        assert!(saw_of(&serde_json::json!({"first_cut": "sideways"})).is_err());
    }
}
