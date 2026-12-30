//! Plain G-code for hobby and small-shop routers (Onefinity/Buildbotics, Masso, GRBL-style
//! controllers): one `.nc` program per sheet or panel in G0/G1/G2/G3 only.
//!
//! - Work zero is the sheet's (or panel's) corner at X0 Y0, X along its length; Z0 is the top of
//!   the stock, or the spoilboard with `gcode_z_zero` `bed`.
//! - The router compensation is in the path (no G41/G42): outlines run outside the part, cut-outs
//!   and pocket walls inside, each a tool radius off. A feature narrower than the cutter is left
//!   out and listed rather than cut into the part.
//! - Order on a sheet: holes smaller than the router with a drill (one tool change per size), then
//!   with the router: holes it can mill, grooves and pockets, through cut-outs, and every outline
//!   last, with tabs, so no part comes loose early (cut-outs get up to two tabs too).
//! - Depth is taken in passes of `pass_depth` (the tooling's), or `gcode_pass_depth` when that is
//!   0; drills peck `peck_depth` at a time, or the pass depth (at most twice the drill) when that
//!   is 0. Through cuts go `gcode_cut_below` into the spoilboard.
//! - Onion skin (the tooling's `onion`): the outlines and cut-outs it applies to stop that far
//!   above the spoilboard and get no tabs; with its cleanup on, one last pass at full depth round
//!   each of them, cut-outs first, at a slower feed, after every part is cut.
//!
//! Everything the form asks for is in mm (feeds in mm/min); `gcode_units` `inch` only changes what
//! the program says. Edge bores, cuts on the underside, countersinks and V-cut mitres are listed in
//! report.txt, not written.

use crate::cix::{area2, dist_to_segment, fmt_pt, is_box, narrow_groove, num_short, part_area, placement, pt, pts, over_edge, segments_cross, trim_ends};
use crate::nest;
use crate::tooling::{Skin, SkinOn, Tooling};
use serde_json::Value;
use std::fmt::Write as _;

type P2 = [f64; 2];

/// Above the top face, where a peck drill comes back up to clear chips.
const PECK_CLEAR: f64 = 2.0;
/// How far a hole may be from the router's size and still be plunged with it, mm.
const PLUNGE_FIT: f64 = 0.1;
/// Turns sharper than this get an arc round the corner; gentler ones a mitred point.
const ARC_TURN_DEG: f64 = 20.0;

/// What to do with holes smaller than the router.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DrillStop {
    /// `M6 Tn` before each drill size (Buildbotics and Masso pause for the change).
    M6,
    /// `M0` pause before each drill size (GRBL has no M6).
    M0,
    /// Not drilled: listed in report.txt.
    Skip,
}

/// How the machine learns a new bit's length, for a program that changes bits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BitChange {
    /// Not said: a program that needs a second bit is not written.
    Unchosen,
    /// Lengths already in the controller's tool table: `T n M6` then `G43 H n`.
    Stored,
    /// The machine measures each bit itself at `T n M6`.
    Measures,
    /// A program per bit (`NEXT_FILE` between them): the operator sets Z0 before each.
    Rezero,
}

/// The line between the programs of one sheet when each bit gets its own.
pub const NEXT_FILE: &str = "\u{c}\n";

/// The G-code post's own settings, from the form's `gcode_*` fields.
#[derive(Debug, Clone, PartialEq)]
pub struct Opts {
    pub inch: bool,
    pub z_from_bed: bool,
    pub safe_z: f64,
    pub feed: f64,
    pub plunge_feed: f64,
    pub rpm: f64,
    pub pass_depth: f64,
    pub cut_below: f64,
    /// Router passes this far apart when clearing, as a share of its diameter.
    pub stepover: f64,
    pub climb: bool,
    pub tabs: usize,
    pub tab_length: f64,
    pub tab_height: f64,
    pub drills: DrillStop,
    /// The work offset every program selects, 54 to 59.
    pub work_offset: u8,
    pub bit_change: BitChange,
    /// The controller's tool table numbers, by tool (`router`, `vbit`, `drill5`, `groove6`):
    /// what stored lengths go by.
    pub tool_numbers: Vec<(String, u32)>,
    /// The nest's part spacing, to warn when it is narrower than the router.
    pub spacing: f64,
    /// Name each kind of cut in a comment (`view::MARK`), for the cut path view. Never set
    /// for a program that is written to a file.
    pub marks: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            inch: false,
            z_from_bed: false,
            safe_z: 10.0,
            feed: 2500.0,
            plunge_feed: 600.0,
            rpm: 18000.0,
            pass_depth: 5.0,
            cut_below: 0.5,
            stepover: 0.4,
            climb: true,
            tabs: 4,
            tab_length: 10.0,
            tab_height: 3.0,
            drills: DrillStop::M6,
            work_offset: 54,
            bit_change: BitChange::Unchosen,
            tool_numbers: Vec::new(),
            spacing: 12.7,
            marks: false,
        }
    }
}

impl Opts {
    pub fn from_options(o: &Value) -> Result<Opts, String> {
        let d = Opts::default();
        let num = |k: &str, def: f64, min: f64| -> Result<f64, String> {
            match &o[k] {
                Value::Null => Ok(def),
                v => v.as_f64().filter(|x| *x >= min).ok_or_else(|| format!("`{k}` must be a number of at least {min}")),
            }
        };
        let pick = |k: &str, def: &str, allowed: &[&str]| -> Result<String, String> {
            let v = o[k].as_str().unwrap_or(def).trim().to_ascii_lowercase();
            let v = if v.is_empty() { def.to_string() } else { v };
            if allowed.contains(&v.as_str()) {
                Ok(v)
            } else {
                Err(format!("unknown {k} `{v}`: {}", allowed.join(" or ")))
            }
        };
        let positive = |k: &str, def: f64| -> Result<f64, String> {
            let v = num(k, def, 0.0)?;
            if v > 0.0 { Ok(v) } else { Err(format!("`{k}` must be above 0")) }
        };
        let drills = match pick("gcode_drills", "m6", &["m6", "m0", "skip"])?.as_str() {
            "m0" => DrillStop::M0,
            "skip" => DrillStop::Skip,
            _ => DrillStop::M6,
        };
        let bit_change = match pick("gcode_bit_change", "choose", &["choose", "stored", "measures", "rezero"])?.as_str() {
            "stored" => BitChange::Stored,
            "measures" => BitChange::Measures,
            "rezero" => BitChange::Rezero,
            _ => BitChange::Unchosen,
        };
        if drills == DrillStop::M0 && matches!(bit_change, BitChange::Stored | BitChange::Measures) {
            return Err("G-code drilling `m0` (no M6, for GRBL) only works with the bit change `rezero`: stored and measured lengths both need M6".into());
        }
        let tool_numbers = tool_numbers(o["gcode_tool_numbers"].as_str().unwrap_or(""))?;
        let work_offset = pick("gcode_work_offset", "g54", &["g54", "g55", "g56", "g57", "g58", "g59"])?[1..].parse().unwrap_or(54);
        Ok(Opts {
            inch: pick("gcode_units", "mm", &["mm", "inch"])? == "inch",
            z_from_bed: pick("gcode_z_zero", "top", &["top", "bed"])? == "bed",
            safe_z: positive("gcode_safe_z", d.safe_z)?,
            feed: positive("gcode_feed", d.feed)?,
            plunge_feed: positive("gcode_plunge_feed", d.plunge_feed)?,
            rpm: num("gcode_rpm", d.rpm, 0.0)?,
            pass_depth: positive("gcode_pass_depth", d.pass_depth)?,
            cut_below: num("gcode_cut_below", d.cut_below, 0.0)?,
            stepover: (positive("gcode_stepover", d.stepover * 100.0)? / 100.0).clamp(0.05, 0.9),
            climb: pick("gcode_direction", "climb", &["climb", "conventional"])? == "climb",
            tabs: num("gcode_tabs", d.tabs as f64, 0.0)?.round() as usize,
            tab_length: positive("gcode_tab_length", d.tab_length)?,
            tab_height: num("gcode_tab_height", d.tab_height, 0.0)?,
            drills,
            work_offset,
            bit_change,
            tool_numbers,
            spacing: num("spacing", d.spacing, 0.0)?,
            marks: false,
        })
    }
}

/// `router=1, drill5=2, vbit=3` as pairs.
fn tool_numbers(text: &str) -> Result<Vec<(String, u32)>, String> {
    let mut out: Vec<(String, u32)> = Vec::new();
    for item in text.split([',', ';']).map(str::trim).filter(|i| !i.is_empty()) {
        let bad = || format!("Tool table numbers: `{item}` is not like router=1, drill5=2, vbit=3 or groove6=4");
        let (key, number) = item.split_once('=').ok_or_else(bad)?;
        let key = key.trim().to_ascii_lowercase();
        let number: u32 = number.trim().trim_start_matches(['T', 't', 'H', 'h']).parse().ok().filter(|n| *n > 0).ok_or_else(bad)?;
        let key = match ["drill", "groove"].iter().find_map(|k| Some((*k, key.strip_prefix(k)?))) {
            Some((kind, dia)) => format!("{kind}{}", num_short(dia.trim().parse::<f64>().map_err(|_| bad())?)),
            None if key == "router" || key == "vbit" => key,
            None => return Err(bad()),
        };
        if out.iter().any(|(k, n)| *k == key || *n == number) {
            return Err(format!("Tool table numbers: `{item}` repeats a tool or a number"));
        }
        out.push((key, number));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// geometry

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}
fn add(a: P2, b: P2) -> P2 {
    [a[0] + b[0], a[1] + b[1]]
}
fn mul(a: P2, k: f64) -> P2 {
    [a[0] * k, a[1] * k]
}
fn cross(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn dot(a: P2, b: P2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn len(a: P2) -> f64 {
    a[0].hypot(a[1])
}
fn unit(a: P2) -> P2 {
    let n = len(a);
    if n == 0.0 { [1.0, 0.0] } else { mul(a, 1.0 / n) }
}
/// The normal to the right of direction `d`.
fn right(d: P2) -> P2 {
    [d[1], -d[0]]
}

/// Drops repeated points (and a closing repeat of the first).
fn clean(p: &[P2]) -> Vec<P2> {
    let mut out: Vec<P2> = Vec::new();
    for &q in p {
        if out.last().is_none_or(|l| len(sub(q, *l)) > 1e-6) {
            out.push(q);
        }
    }
    while out.len() > 1 && len(sub(out[0], *out.last().unwrap())) <= 1e-6 {
        out.pop();
    }
    out
}

fn ccw(mut p: Vec<P2>) -> Vec<P2> {
    if area2(&p) < 0.0 {
        p.reverse();
    }
    p
}

fn inside(p: P2, poly: &[P2]) -> bool {
    let mut c = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            c = !c;
        }
    }
    c
}

fn seg_seg_dist(a: [P2; 2], b: [P2; 2]) -> f64 {
    if segments_cross(a, b) {
        return 0.0;
    }
    dist_to_segment(a[0], b).min(dist_to_segment(a[1], b)).min(dist_to_segment(b[0], a)).min(dist_to_segment(b[1], a))
}

/// One move of a toolpath.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Seg {
    Line(P2),
    Arc { to: P2, c: P2, ccw: bool },
}

impl Seg {
    fn end(&self) -> P2 {
        match *self {
            Seg::Line(p) => p,
            Seg::Arc { to, .. } => to,
        }
    }
}

/// A toolpath: a start and moves. Closed paths end back on their start.
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub start: P2,
    pub segs: Vec<Seg>,
}

impl Path {
    /// Points along the path: line ends and a few points on each arc.
    fn samples(&self) -> Vec<P2> {
        let mut out = vec![self.start];
        let mut at = self.start;
        for s in &self.segs {
            if let Seg::Arc { to, c, ccw } = *s {
                let r = len(sub(at, c));
                let a0 = (at[1] - c[1]).atan2(at[0] - c[0]);
                let mut sweep = (to[1] - c[1]).atan2(to[0] - c[0]) - a0;
                if ccw && sweep <= 0.0 {
                    sweep += std::f64::consts::TAU;
                }
                if !ccw && sweep >= 0.0 {
                    sweep -= std::f64::consts::TAU;
                }
                // a point every 2°, so the chords stay within a hair of the arc
                let n = (sweep.abs().to_degrees() / 2.0).ceil().max(2.0) as usize;
                for k in 1..n {
                    let a = a0 + sweep * k as f64 / n as f64;
                    out.push([c[0] + r * a.cos(), c[1] + r * a.sin()]);
                }
            }
            out.push(s.end());
            at = s.end();
        }
        out
    }

    /// The same path run the other way.
    fn reversed(&self) -> Path {
        let mut starts = vec![self.start];
        starts.extend(self.segs.iter().map(|s| s.end()));
        let n = self.segs.len();
        let segs = (0..n)
            .rev()
            .map(|i| match self.segs[i] {
                Seg::Line(_) => Seg::Line(starts[i]),
                Seg::Arc { c, ccw, .. } => Seg::Arc { to: starts[i], c, ccw: !ccw },
            })
            .collect();
        Path { start: *starts.last().unwrap(), segs }
    }

    fn length(&self) -> f64 {
        let s = self.samples();
        s.windows(2).map(|w| len(sub(w[1], w[0]))).sum()
    }
}

/// The path of a tool's centre `d` off the closed counter-clockwise polygon `p`: outside when `d`
/// is positive, inside when negative. Sharp corners the tool rolls round get an arc, gentle ones a
/// mitred point; corners the other way meet where the offset sides cross. Runs counter-clockwise.
/// `None` when the path would come closer than `|d|` to the polygon or cross itself: a feature
/// narrower than the tool.
pub fn offset(p: &[P2], d: f64) -> Option<Path> {
    let p = clean(p);
    let n = p.len();
    if n < 3 {
        return None;
    }
    let dir: Vec<P2> = (0..n).map(|i| unit(sub(p[(i + 1) % n], p[i]))).collect();
    // each vertex: the point(s) the path passes there
    let mut corners: Vec<(P2, Option<(P2, P2)>)> = Vec::with_capacity(n);
    for i in 0..n {
        let (din, dout) = (dir[(i + n - 1) % n], dir[i]);
        let (nin, nout) = (right(din), right(dout));
        let turn = cross(din, dout);
        let angle = dot(din, dout).clamp(-1.0, 1.0).acos().to_degrees();
        let a = add(p[i], mul(nin, d));
        let b = add(p[i], mul(nout, d));
        // the tool rolls round this corner (a gap between the offset sides)
        let gap = (turn > 0.0) == (d > 0.0) && angle > 1e-9;
        if gap && angle > ARC_TURN_DEG {
            corners.push((a, Some((b, p[i]))));
        } else if angle < 1e-9 {
            corners.push((a, None));
        } else {
            // the offset sides' crossing (mitre)
            let k = 1.0 + dot(nin, nout);
            if k < 1e-9 {
                return None;
            }
            corners.push((add(p[i], mul(add(nin, nout), d / k)), None));
        }
    }
    let ccw_arc = d > 0.0;
    let mut segs = Vec::new();
    let start = corners[0].1.map_or(corners[0].0, |(b, _)| b);
    for k in 1..=n {
        let (a, arc) = corners[k % n];
        segs.push(Seg::Line(a));
        if let Some((b, c)) = arc {
            segs.push(Seg::Arc { to: b, c, ccw: ccw_arc });
        }
    }
    // the last move ends on the start
    let path = Path { start, segs };
    // check it: never nearer the polygon than the tool's radius, never across itself
    let r = d.abs();
    let edges: Vec<[P2; 2]> = (0..n).map(|i| [p[i], p[(i + 1) % n]]).collect();
    let s = path.samples();
    let moves: Vec<[P2; 2]> = s.windows(2).map(|w| [w[0], w[1]]).filter(|m| len(sub(m[1], m[0])) > 1e-9).collect();
    // most pairs are far apart: their boxes say so without measuring (fuel: this is the
    // heaviest loop of an export)
    let boxed = |l: &[P2; 2]| [l[0][0].min(l[1][0]), l[0][1].min(l[1][1]), l[0][0].max(l[1][0]), l[0][1].max(l[1][1])];
    let apart = |a: &[f64; 4], b: &[f64; 4], by: f64| a[0] > b[2] + by || b[0] > a[2] + by || a[1] > b[3] + by || b[1] > a[3] + by;
    let edge_boxes: Vec<[f64; 4]> = edges.iter().map(boxed).collect();
    let move_boxes: Vec<[f64; 4]> = moves.iter().map(boxed).collect();
    for (m, mb) in moves.iter().zip(&move_boxes) {
        for (e, eb) in edges.iter().zip(&edge_boxes) {
            if !apart(mb, eb, r) && seg_seg_dist(*m, *e) < r - 0.01 {
                return None;
            }
        }
    }
    for i in 0..moves.len() {
        for j in i + 2..moves.len() {
            if i == 0 && j == moves.len() - 1 {
                continue;
            }
            if !apart(&move_boxes[i], &move_boxes[j], 0.0) && segments_cross(moves[i], moves[j]) {
                return None;
            }
        }
    }
    if inside(path.start, &p) != (d < 0.0) {
        return None;
    }
    Some(path)
}

/// The x-ranges along the line at height `y` where a tool of radius `r` fits inside `poly`
/// without coming nearer its edges than `r`.
fn row(poly: &[P2], y: f64, r: f64) -> Vec<(f64, f64)> {
    let n = poly.len();
    let mut xs: Vec<f64> = Vec::new();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a[1] > y) != (b[1] > y) {
            xs.push(a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
        }
    }
    xs.sort_by(f64::total_cmp);
    let mut free: Vec<(f64, f64)> = xs.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0], c[1])).collect();
    // take away where each edge's capsule of radius r crosses the line
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let Some((lo, hi)) = capsule_on_row(a, b, r, y) else { continue };
        let mut next = Vec::new();
        for (s, e) in free {
            if hi <= s || lo >= e {
                next.push((s, e));
                continue;
            }
            if lo > s {
                next.push((s, lo));
            }
            if hi < e {
                next.push((hi, e));
            }
        }
        free = next;
    }
    free.into_iter().filter(|(s, e)| e - s > 0.01).collect()
}

/// Where the points within `r` of the segment `a`–`b` meet the line at height `y`.
fn capsule_on_row(a: P2, b: P2, r: f64, y: f64) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for c in [a, b] {
        let dy = y - c[1];
        if dy.abs() < r {
            let h = (r * r - dy * dy).sqrt();
            lo = lo.min(c[0] - h);
            hi = hi.max(c[0] + h);
        }
    }
    // the band beside the segment: |n·(p-a)| < r and 0 < u·(p-a) < L, with p = (x, y)
    let l = len(sub(b, a));
    if l > 1e-9 {
        let u = mul(sub(b, a), 1.0 / l);
        let nn = right(u);
        let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
        // each condition is k*x + m in (min, max)
        for (k, m, min, max) in [
            (nn[0], nn[1] * (y - a[1]) - nn[0] * a[0], -r, r),
            (u[0], u[1] * (y - a[1]) - u[0] * a[0], 0.0, l),
        ] {
            if k.abs() < 1e-12 {
                if m <= min || m >= max {
                    t0 = f64::INFINITY;
                }
                continue;
            }
            let (x0, x1) = ((min - m) / k, (max - m) / k);
            t0 = t0.max(x0.min(x1));
            t1 = t1.min(x0.max(x1));
        }
        if t0 < t1 {
            lo = lo.min(t0);
            hi = hi.max(t1);
        }
    }
    (lo < hi).then_some((lo, hi))
}

/// Whether the straight move `m` keeps a tool of radius `r` inside `poly` and off its edges.
fn clear_move(poly: &[P2], m: [P2; 2], r: f64) -> bool {
    let n = poly.len();
    inside(m[0], poly) && (0..n).all(|i| seg_seg_dist(m, [poly[i], poly[(i + 1) % n]]) >= r - 0.01)
}

/// Zigzag rows that clear the inside of `poly` with a tool of radius `r`, rows `step` apart, as
/// runs the tool can follow without lifting: each run a list of points.
fn raster(poly: &[P2], r: f64, step: f64) -> Vec<Vec<P2>> {
    let (ymin, ymax) = poly.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p[1]), b.max(p[1])));
    let (y0, y1) = (ymin + r, ymax - r);
    if y1 < y0 - 1e-9 {
        return Vec::new();
    }
    let count = ((y1 - y0) / step).ceil().max(0.0) as usize + 1;
    let mut rows: Vec<Vec<(f64, f64, f64)>> = (0..count)
        .map(|k| {
            // just inside the end rows, where the edges' capsules only touch
            let y = if count == 1 { (y0 + y1) / 2.0 } else { y0 + (y1 - y0) * k as f64 / (count - 1) as f64 };
            let y = y.clamp(y0 + 1e-6, (y1 - 1e-6).max(y0 + 1e-6));
            row(poly, y, r).into_iter().map(|(s, e)| (y, s, e)).collect()
        })
        .collect();
    let mut runs = Vec::new();
    while let Some(k0) = rows.iter().position(|r| !r.is_empty()) {
        let mut run: Vec<P2> = Vec::new();
        let mut k = k0;
        let mut forward = true;
        let mut iv = rows[k].remove(0);
        loop {
            let (y, s, e) = iv;
            let (a, b) = if forward { ([s, y], [e, y]) } else { ([e, y], [s, y]) };
            run.push(a);
            run.push(b);
            // on to an overlapping range in the next row, if the step across stays clear
            k += 1;
            if k >= rows.len() {
                break;
            }
            let at = b;
            let next = rows[k].iter().position(|&(ny, ns, ne)| {
                let target = if forward { [ne, ny] } else { [ns, ny] };
                ns < e && ne > s && clear_move(poly, [at, target], r)
            });
            let Some(j) = next else { break };
            iv = rows[k].remove(j);
            forward = !forward;
        }
        runs.push(run);
    }
    runs
}

/// Splits a closed path for `count` tabs, each leaving `gap` of path (the tab plus the tool's
/// width) cut only down to the tab's top. A tab may span several short moves (a curve laid out in
/// facets) but never starts or ends part way round an arc. Returns each move and whether it is
/// over a tab.
fn with_tabs(path: &Path, count: usize, gap: f64) -> Vec<(Seg, bool)> {
    let plain: Vec<(Seg, bool)> = path.segs.iter().map(|&s| (s, false)).collect();
    if count == 0 {
        return plain;
    }
    // where each move starts along the path, and its length
    let mut at = path.start;
    let mut along = 0.0;
    let mut info: Vec<(P2, f64, f64)> = Vec::new();
    for s in &path.segs {
        let l = match *s {
            Seg::Line(e) => len(sub(e, at)),
            Seg::Arc { .. } => Path { start: at, segs: vec![*s] }.length(),
        };
        info.push((at, along, l));
        along += l;
        at = s.end();
    }
    let total = along;
    let count = count.min((total / (gap * 4.0)).floor() as usize);
    if count == 0 {
        return plain;
    }
    let in_arc = |x: f64| {
        path.segs.iter().zip(&info).any(|(s, (_, s0, l))| matches!(s, Seg::Arc { .. }) && x > s0 + 1e-6 && x < s0 + l - 1e-6)
    };
    // each tab's span along the path: evenly spread, nudged off any arc's middle
    let mut tabs: Vec<(f64, f64)> = Vec::new();
    for k in 0..count {
        let want = total * (k as f64 + 0.5) / count as f64;
        let tries = [0.0, 0.5, -0.5, 1.0, -1.0, 2.0, -2.0];
        for t in tries {
            let c = (want + t * gap).clamp(gap / 2.0 + 0.5, total - gap / 2.0 - 0.5);
            let (a, b) = (c - gap / 2.0, c + gap / 2.0);
            if !in_arc(a) && !in_arc(b) && !tabs.iter().any(|&(x, y)| a < y + gap && b > x - gap) {
                tabs.push((a, b));
                break;
            }
        }
    }
    let on_tab = |x: f64| tabs.iter().any(|&(a, b)| x > a && x < b);
    let mut out = Vec::new();
    for (s, &(start, s0, l)) in path.segs.iter().zip(&info) {
        match *s {
            Seg::Line(end) => {
                let mut cuts: Vec<f64> = tabs.iter().flat_map(|&(a, b)| [a, b]).filter(|x| *x > s0 + 1e-6 && *x < s0 + l - 1e-6).collect();
                cuts.sort_by(f64::total_cmp);
                cuts.push(s0 + l);
                let mut from = s0;
                for x in cuts {
                    let p = if x >= s0 + l { end } else { add(start, mul(unit(sub(end, start)), x - s0)) };
                    out.push((Seg::Line(p), on_tab((from + x) / 2.0)));
                    from = x;
                }
            }
            arc => out.push((arc, on_tab(s0 + l / 2.0))),
        }
    }
    out
}

/// The depths of each pass down to `depth` (positive, mm below the top), no deeper than `step`
/// each, evenly spread: as Z values, the last `-depth`.
fn levels(depth: f64, step: f64) -> Vec<f64> {
    let n = (depth / step - 1e-9).ceil().max(1.0) as usize;
    (1..=n).map(|k| -depth * k as f64 / n as f64).collect()
}

// ---------------------------------------------------------------------------------------------
// writing

/// Builds one program.
struct Prog<'a> {
    out: String,
    o: &'a Opts,
    /// Added to every Z: 0 with Z0 on the top, the stock's thickness with Z0 on the spoilboard.
    z0: f64,
    /// The tool's Z (on the top's scale); `None` before the first move.
    z: Option<f64>,
    feed: Option<f64>,
    /// The cutting feed's share: 1, less for the onion skin's cleanup pass.
    feed_scale: f64,
}

impl<'a> Prog<'a> {
    fn new(o: &'a Opts, thickness: f64) -> Self {
        Prog { out: String::new(), o, z0: if o.z_from_bed { thickness } else { 0.0 }, z: None, feed: None, feed_scale: 1.0 }
    }

    /// A length in the program's units, plain.
    fn n(&self, mm: f64) -> String {
        let v = if self.o.inch { mm / 25.4 } else { mm };
        let s = if self.o.inch { format!("{v:.4}") } else { format!("{v:.3}") };
        let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
        if s == "-0" || s.is_empty() { "0".into() } else { s }
    }

    fn line(&mut self, s: &str) {
        self.out.push_str(s);
        self.out.push('\n');
    }

    fn comment(&mut self, s: &str) {
        let s: String = s.chars().map(|c| if c == '(' || c == ')' || c.is_control() { ' ' } else { c }).collect();
        self.line(&format!("({})", s.trim()));
    }

    fn mark(&mut self, kind: &str) {
        if self.o.marks {
            self.comment(&format!("{}{kind}", crate::view::MARK));
        }
    }

    fn f(&mut self, feed: f64) -> String {
        if self.feed == Some(feed) {
            return String::new();
        }
        self.feed = Some(feed);
        let v = if self.o.inch { feed / 25.4 } else { feed };
        format!(" F{}", num_short(v.round().max(1.0)))
    }

    fn retract(&mut self) {
        if self.z != Some(self.o.safe_z) {
            let z = self.n(self.o.safe_z + self.z0);
            self.line(&format!("G0 Z{z}"));
            self.z = Some(self.o.safe_z);
        }
    }

    /// Up to safe Z, over to `p`.
    fn rapid(&mut self, p: P2) {
        self.retract();
        let (x, y) = (self.n(p[0]), self.n(p[1]));
        self.line(&format!("G0 X{x} Y{y}"));
    }

    /// Straight down (or up) to `z` at the plunge feed.
    fn plunge(&mut self, z: f64) {
        if self.z == Some(z) {
            return;
        }
        // quickly down to just above the top
        if self.z.is_none_or(|c| c > PECK_CLEAR) && z < PECK_CLEAR {
            let zz = self.n(PECK_CLEAR + self.z0);
            self.line(&format!("G0 Z{zz}"));
        }
        let f = self.f(self.o.plunge_feed);
        let zz = self.n(z + self.z0);
        self.line(&format!("G1 Z{zz}{f}"));
        self.z = Some(z);
    }

    fn go(&mut self, s: Seg) {
        let f = self.o.feed * self.feed_scale;
        match s {
            Seg::Line(p) => {
                let (x, y) = (self.n(p[0]), self.n(p[1]));
                let f = self.f(f);
                self.line(&format!("G1 X{x} Y{y}{f}"));
            }
            Seg::Arc { to, c, ccw } => {
                // I and J from the arc's start, which is where the tool is
                let (x, y) = (self.n(to[0]), self.n(to[1]));
                let (i, j) = (self.n(c[0]), self.n(c[1]));
                let f = self.f(f);
                self.line(&format!("{} X{x} Y{y} I{i} J{j}{f}", if ccw { "G3" } else { "G2" }));
            }
        }
    }

    /// Arcs carry their centre as absolute here: turned into I/J from `from`.
    fn go_from(&mut self, from: P2, s: Seg) {
        match s {
            Seg::Arc { to, c, ccw } => self.go(Seg::Arc { to, c: sub(c, from), ccw }),
            line => self.go(line),
        }
    }

    /// A closed path at each depth in `zs`, over tabs no lower than `tab_z`.
    fn closed(&mut self, path: &Path, tabbed: &[(Seg, bool)], zs: &[f64], tab_z: Option<f64>) {
        self.rapid(path.start);
        for &z in zs {
            self.plunge(z);
            let mut at = path.start;
            for &(s, tab) in tabbed {
                match tab_z {
                    Some(tz) if tab && z < tz => {
                        self.plunge(tz);
                        self.go_from(at, s);
                        self.plunge(z);
                    }
                    _ => self.go_from(at, s),
                }
                at = s.end();
            }
        }
        self.retract();
    }

    /// Back and forth along the open run `pts` at each depth.
    fn open(&mut self, pts: &[P2], zs: &[f64]) {
        if pts.len() < 2 {
            return;
        }
        self.rapid(pts[0]);
        let mut forward = true;
        for &z in zs {
            self.plunge(z);
            let run: Vec<P2> = if forward { pts[1..].to_vec() } else { pts[..pts.len() - 1].iter().rev().copied().collect() };
            for p in run {
                self.go(Seg::Line(p));
            }
            forward = !forward;
        }
        self.retract();
    }

    /// A drilled hole, pecked `step` at a time, clearing above the top between pecks.
    fn trace(&mut self, run: &[crate::carve::P3], feed: f64) {
        if run.len() < 2 {
            return;
        }
        self.rapid([run[0][0], run[0][1]]);
        self.plunge(-run[0][2]);
        for q in &run[1..] {
            let f = self.f(feed);
            let (x, y, z) = (self.n(q[0]), self.n(q[1]), self.n(self.z0 - q[2]));
            self.line(&format!("G1 X{x} Y{y} Z{z}{f}"));
            self.z = Some(-q[2]);
        }
        self.retract();
    }

    fn peck(&mut self, at: P2, depth: f64, step: f64) {
        self.rapid(at);
        for z in levels(depth, step) {
            self.plunge(z);
            let zz = self.n(PECK_CLEAR + self.z0);
            self.line(&format!("G0 Z{zz}"));
            self.z = Some(PECK_CLEAR);
        }
        self.retract();
    }

    /// A round hole of diameter `dia` milled with the router (radius `r`) by full circles at each
    /// depth, from the middle out, the circles `step` apart.
    fn circle(&mut self, c: P2, dia: f64, r: f64, step: f64, zs: &[f64]) {
        let outer = dia / 2.0 - r;
        if outer <= 0.01 {
            // the router's own size: plunged
            self.rapid(c);
            for &z in zs {
                self.plunge(z);
            }
            self.retract();
            return;
        }
        // rings from the outer one inward until the router covers the middle
        let mut rings = vec![outer];
        while *rings.last().unwrap() > r * 0.9 {
            let next = (rings.last().unwrap() - step).max(0.0);
            if next <= 0.01 {
                break;
            }
            rings.push(next);
        }
        rings.reverse();
        let ccw = self.o.climb;
        self.rapid([c[0] + rings[0], c[1]]);
        for &z in zs {
            self.plunge(z);
            for (k, &ring) in rings.iter().enumerate() {
                let p = [c[0] + ring, c[1]];
                if k > 0 {
                    self.go(Seg::Line(p));
                }
                self.go(Seg::Arc { to: p, c: [-ring, 0.0], ccw });
            }
            // off the wall before the next depth or lifting
            if rings.len() > 1 {
                self.go(Seg::Line([c[0] + rings[0], c[1]]));
            }
        }
        self.retract();
    }

    fn spindle_on(&mut self) {
        if self.o.rpm > 0.0 {
            self.line(&format!("M3 S{}", num_short(self.o.rpm.round())));
            self.line("G4 P2 (spin up, 2 s)");
        }
    }

    /// What the operator is told to do about a bit's length.
    fn length_note(&self, number: usize) -> String {
        let z0 = if self.o.z_from_bed { "on the spoilboard" } else { "on top of the stock" };
        let w = self.o.work_offset;
        match self.o.bit_change {
            BitChange::Stored => format!("length H{number} from the tool table, G{w} zero set to match"),
            BitChange::Measures => "the machine measures it".into(),
            _ => format!("set Z0 {z0} in G{w}"),
        }
    }

    /// `T n M6`, and the stored length with it.
    fn call(&mut self, number: usize) {
        self.line(&format!("T{number} M6"));
        if self.o.bit_change == BitChange::Stored {
            self.line(&format!("G43 H{number}"));
        }
    }

    /// The first tool, loaded before the program runs. With `M6` changes it is called too: some
    /// controllers and simulators refuse a move before any tool call. It is always called when
    /// the controller has a length to look up or measure.
    fn first_tool(&mut self, number: usize, what: &str) {
        let note = self.length_note(number);
        self.comment(&format!("Start with {what} loaded, {note}"));
        let by_controller = matches!(self.o.bit_change, BitChange::Stored | BitChange::Measures);
        if by_controller || self.o.drills == DrillStop::M6 {
            self.call(number);
            // the height is unknown after a call: lift before anything else
            self.z = None;
        }
        self.retract();
        self.spindle_on();
    }

    /// Only for stored and measured lengths: `Rezero` ends the program instead.
    fn tool_change(&mut self, number: usize, what: &str) {
        self.retract();
        self.line("M5");
        let note = self.length_note(number);
        self.comment(&format!("Load {what}, {note}"));
        self.call(number);
        self.z = None;
        self.retract();
        self.feed = None;
        self.spindle_on();
    }

    /// The top of a program: modes, work offset and, unless a length has to be applied first,
    /// the lift.
    fn begin(&mut self) {
        self.line(&format!("G90 G94 G17 {}", if self.o.inch { "G20" } else { "G21" }));
        self.line(&format!("G{}", self.o.work_offset));
        self.z = None;
        self.feed = None;
        if self.o.bit_change == BitChange::Stored {
            // no move until this program's own length is in
            self.line("G49");
        } else {
            self.retract();
        }
    }

    fn end(&mut self) {
        self.retract();
        self.line("M5");
        if self.o.bit_change == BitChange::Stored {
            self.line("G49");
        }
        self.line("G0 X0 Y0");
        self.line("M30");
    }
}

/// How deep each router pass goes: the tooling's pass depth when set, else `gcode_pass_depth`.
fn pass_step(tools: &Tooling, o: &Opts) -> f64 {
    if tools.pass_depth > 0.0 { tools.pass_depth } else { o.pass_depth }
}

/// How deep each peck of a drill `dia` across goes: the tooling's peck depth when set, else the
/// pass depth, at most twice the drill and at least 1 mm.
fn peck_step(tools: &Tooling, o: &Opts, dia: f64) -> f64 {
    if tools.peck_depth > 0.0 { tools.peck_depth } else { pass_step(tools, o).min(dia * 2.0).max(1.0) }
}

/// The tool number of the tooling's first groove router.
pub(crate) const GROOVE_T: usize = 11;

/// A part's cuts on the sheet, gathered before writing so each kind runs across every part.
#[derive(Default)]
struct Plan {
    /// (diameter, centre, depth)
    drills: Vec<(f64, P2, f64)>,
    /// (centre, diameter, depth)
    circles: Vec<(P2, f64, f64)>,
    /// open runs: (points, depth)
    grooves: Vec<(Vec<P2>, f64)>,
    /// case back grooves for a groove router: (which of the tooling's, run, depth)
    narrow: Vec<(usize, Vec<P2>, f64)>,
    /// cleared pockets: (zigzag runs, finishing wall pass, depth)
    pockets: Vec<(Vec<Vec<P2>>, Option<Path>, f64)>,
    /// inside profiles cut through: (path, depth, onion skin left)
    cutouts: Vec<(Path, f64, bool)>,
    /// outlines: (path, depth, onion skin left)
    outlines: Vec<(Path, f64, bool)>,
    /// the onion skin's cleanup pass: (path, full depth, an outline)
    cleanup: Vec<(Path, f64, bool)>,
    skipped: Vec<String>,
    mapped: Vec<(f64, f64)>,
    /// V-bit runs: (x, y, depth)
    carved: Vec<Vec<crate::carve::P3>>,
}

/// Where a part's points go: as they are (a panel program), or onto a sheet.
#[derive(Clone, Copy)]
enum Place<'a> {
    Panel,
    On(&'a nest::Placement),
}

impl Place<'_> {
    fn map(&self, p: P2) -> P2 {
        match self {
            Place::Panel => p,
            Place::On(pl) => nest::to_sheet(pl, p),
        }
    }
}

impl Plan {
    fn part(&mut self, panel: &Value, place: Place, outline: bool, tools: &Tooling, o: &Opts) {
        let name = panel["name"].as_str().unwrap_or("?");
        let t = panel["thickness"].as_f64().unwrap_or(0.0);
        let d = tools.router_dia;
        let r = d / 2.0;
        let through_depth = t + o.cut_below;
        let at = |v: &Value| fmt_pt(place.map(pt(v).unwrap_or([0.0, 0.0])));
        for op in panel["ops"].as_array().into_iter().flatten() {
            let kind = op["kind"].as_str().unwrap_or("");
            let on_top = op["face"] == "ref";
            match kind {
                // too big to drill: routed round with the cut-outs
                "bore" if crate::cix::big_hole(op, tools).is_some() => {}
                "bore" if on_top => {
                    let Some(c) = pt(&op["center"]) else { continue };
                    let through = op["through"] == true;
                    let depth = if through { through_depth } else { op["depth"].as_f64().unwrap_or(0.0) };
                    let model = op["diameter"].as_f64().unwrap_or(0.0);
                    let dia = tools.bore_dia(model);
                    if (dia - model).abs() > 0.001 {
                        self.mapped.push((model, dia));
                    }
                    if dia >= d - PLUNGE_FIT {
                        self.circles.push((place.map(c), dia, depth));
                    } else if o.drills == DrillStop::Skip {
                        self.skipped.push(format!("{name}: Ø{} hole at {} is smaller than the router and drills are off: not drilled", num_short(dia), at(&op["center"])));
                    } else {
                        self.drills.push((dia, place.map(c), depth));
                    }
                }
                "pocket" if on_top => self.pocket(name, op, place, t, tools, o, panel),
                "fold" => self.skipped.push(format!(
                    "{name}: fold line {} at {} is not cut by this post: program it by hand, {} deep",
                    op["label"].as_str().unwrap_or(""), at(&op["center"]), num_short(op["depth"].as_f64().unwrap_or(0.0))
                )),
                "bevel" => self.skipped.push(format!("{name}: mitre at {} is not V-cut by this post: that end is cut square", at(&op["center"]))),
                _ => {
                    let what = match kind {
                        "bore" => format!("Ø{} hole", num_short(op["diameter"].as_f64().unwrap_or(0.0))),
                        "countersink" => format!("Ø{} countersink", num_short(op["diameter"].as_f64().unwrap_or(0.0))),
                        k => k.to_string(),
                    };
                    let face = match op["face"].as_str() {
                        Some("edge") => "an edge",
                        Some("ref") => "the top face",
                        _ => "the underside",
                    };
                    self.skipped.push(format!("{name}: {what} at {} on {face} not written", at(&op["center"])));
                }
            }
        }
        if !tools.v_tool.is_empty() && !panel["kerf"].is_object() {
            let mut cuts = 0;
            for op in panel["ops"].as_array().into_iter().flatten() {
                let Some((region, depth)) = crate::carve::engraving(op, tools.router_dia) else { continue };
                let cutters = crate::carve::Cutters { max_depth: depth, ..tools.cutters(o.stepover) };
                self.carved.extend(crate::carve::plan(&[region], t, &cutters).strokes.iter().map(|s| {
                    s.iter().map(|p| { let q = place.map([p[0], p[1]]); [q[0], q[1], p[2]] }).collect::<Vec<_>>()
                }));
                cuts += 1;
            }
            if cuts > 0 {
                self.skipped.push(format!(
                    "ENGRAVE  {name}: {cuts} fine cuts with the V-bit (not yet run on a machine: check it first)"
                ));
            }
        }
        let regions = crate::carve::of_panel(panel);
        if !regions.is_empty() {
            let carve = crate::carve::plan(&regions, t, &tools.cutters(o.stepover));
            let map = |run: &Vec<P2>| run.iter().map(|&p| place.map(p)).collect::<Vec<P2>>();
            if !carve.clear.is_empty() {
                self.pockets.push((carve.clear.iter().map(map).collect(), None, carve.floor));
            }
            self.grooves.extend(carve.walls.iter().map(|w| (map(w), carve.floor)));
            self.skipped.push(format!(
                "V-CARVE  {name}: {} V-bit runs, up to {} deep (not yet run on a machine: check it first)",
                carve.strokes.len(), num_short(carve.deepest())
            ));
            self.carved.extend(carve.strokes.iter().map(|s| {
                s.iter().map(|p| { let q = place.map([p[0], p[1]]); [q[0], q[1], p[2]] }).collect()
            }));
        }
        // the openings, then the round holes too big to drill
        let holes = panel["holes"].as_array().into_iter().flatten().map(|h| (pts(h), false));
        let round = (panel["ops"].as_array().into_iter().flatten())
            .filter_map(|o| crate::cix::big_hole(o, tools))
            .map(|(c, dia)| (crate::cix::circle_ring(c, dia), true));
        let all: Vec<(Vec<P2>, bool)> = holes.chain(round).collect();
        for (hole, round) in all {
            if crate::cix::cut_as_slot(panel, &hole, d) {
                continue;
            }
            let h = ccw(hole.into_iter().map(|p| place.map(p)).collect());
            if h.len() < 3 {
                continue;
            }
            match offset(&h, -r) {
                Some(path) => {
                    let skin = self.skin(panel, true, tools);
                    self.loose(name, &h, &path, round, skin.is_some(), tools, o);
                    self.through(if o.climb { path } else { path.reversed() }, t, skin, false, tools, o);
                }
                None => self.skipped.push(format!(
                    "NOT CUT  {name}: cut-out near {} is narrower than the Ø{} router",
                    fmt_pt(h[0]), num_short(d)
                )),
            }
        }
        if outline {
            let ol = ccw(pts(&panel["outline"]).into_iter().map(|p| place.map(p)).collect());
            if ol.len() >= 3 {
                match offset(&ol, r) {
                    // round the part clockwise to climb cut, counter-clockwise for conventional
                    Some(path) => {
                        let skin = self.skin(panel, false, tools);
                        self.through(if o.climb { path.reversed() } else { path }, t, skin, true, tools, o);
                    }
                    None => self.skipped.push(format!(
                        "NOT CUT  {name}: its outline has a notch or slot narrower than the Ø{} router; the part is not cut out",
                        num_short(d)
                    )),
                }
            }
        }
    }

    /// The onion skin a through cut in `panel` leaves (`cutout`: an inside one), listing a skin
    /// that is not thinner than the board.
    fn skin(&mut self, panel: &Value, cutout: bool, tools: &Tooling) -> Option<f64> {
        let t = panel["thickness"].as_f64().unwrap_or(0.0);
        match tools.onion.for_cut(t, part_area(panel), cutout) {
            Skin::Leave(s) => Some(s),
            Skin::None => None,
            Skin::TooThick => {
                let note = format!(
                    "{}: onion skin {} mm is not thinner than the {} mm board: cut through",
                    panel["name"].as_str().unwrap_or("?"), num_short(tools.onion.thickness), num_short(t)
                );
                if !self.skipped.contains(&note) {
                    self.skipped.push(note);
                }
                None
            }
        }
    }

    /// Lists a cut-out (`ring`, on the sheet, cut along `path`) whose middle comes loose: tabs
    /// hold it when it has no skin and its path is long enough to carry one.
    #[allow(clippy::too_many_arguments)]
    fn loose(&mut self, name: &str, ring: &[P2], path: &Path, round: bool, skin: bool, tools: &Tooling, o: &Opts) {
        let tabbed = o.tabs > 0 && o.tab_height > 0.0 && path.length() >= 4.0 * (o.tab_length + tools.router_dia);
        if skin || !tabbed {
            let line = crate::cix::loose_middle(name, ring, tools.router_dia, round, skin, tools.onion.cleanup);
            self.skipped.extend(line);
        }
    }

    /// A through cut round `path` in a board `t` thick: into the spoilboard, or stopping `skin`
    /// above it (and kept for the cleanup pass when that is on).
    fn through(&mut self, path: Path, t: f64, skin: Option<f64>, outline: bool, tools: &Tooling, o: &Opts) {
        let full = t + o.cut_below;
        let cut = match skin {
            Some(s) => {
                if tools.onion.cleanup {
                    self.cleanup.push((path.clone(), full, outline));
                }
                (path, t - s, true)
            }
            None => (path, full, false),
        };
        if outline { self.outlines.push(cut) } else { self.cutouts.push(cut) }
    }

    #[allow(clippy::too_many_arguments)]
    fn pocket(&mut self, name: &str, op: &Value, place: Place, t: f64, tools: &Tooling, o: &Opts, panel: &Value) {
        let d = tools.router_dia;
        // fine shallow work goes to the V-bit, with the carving
        if !panel["kerf"].is_object() && crate::carve::engraving(op, d).is_some() {
            if !tools.v_tool.is_empty() {
                return;
            }
            let hint = "Fine shallow cuts (numbers, lines) can be engraved: tick V-bit in Machine setup and name it".to_string();
            if !self.skipped.contains(&hint) {
                self.skipped.push(hint);
            }
        }
        let mouth = ccw(pts(&op["outline"]));
        if mouth.len() < 3 {
            return;
        }
        let through = op["through"] == true;
        // an opening right through is cut round its edge with the holes, once
        if through && !crate::cix::is_slot(&mouth, d) && crate::cix::also_a_hole(panel, &mouth) {
            return;
        }
        let depth = if through { t + o.cut_below } else { op["depth"].as_f64().unwrap_or(0.0) };
        let kerfs = panel["kerf"].is_object();
        let at = if kerfs { crate::cix::KERFS.to_string() } else { fmt_pt(place.map(pt(&op["center"]).unwrap_or([0.0, 0.0]))) };
        let islands: Vec<Vec<P2>> = (op["islands"].as_array().into_iter().flatten())
            .map(|r| pts(r).into_iter().map(|p| place.map(p)).collect())
            .collect();
        if !islands.is_empty() && !through {
            let size = pt(&panel["size"]);
            let poly: Vec<P2> = crate::pocket::over_edges(&mouth, size, d / 2.0).into_iter().map(|p| place.map(p)).collect();
            let runs = crate::pocket::runs(&poly, &islands, d / 2.0, d * o.stepover, o.climb);
            if runs.is_empty() {
                self.skipped.push(format!("NOT CUT  {name}: pocket at {at} is narrower than the Ø{} router", num_short(d)));
                return;
            }
            if crate::pocket::pinched(&poly, &islands, d) {
                self.skipped.push(format!(
                    "{name}: pocket at {at}: gaps narrower than the Ø{} router are left standing round its raised parts",
                    num_short(d)
                ));
            }
            self.pockets.push((runs, None, depth));
            return;
        }
        if let Some((a, b, width)) = narrow_groove(&mouth) {
            let (size, edge) = (pt(&panel["size"]), pts(&panel["outline"]));
            // a rabbet or a shoulder: the router hangs over the panel's edge
            let over = if through { None } else { over_edge(a, b, width, d, size, &edge) };
            let (a, b, width, both) = over.unwrap_or((a, b, width, false));
            // a case back groove narrower than the router is cut with a groove router that fits
            let bit = op["back"].is_array().then(|| {
                (tools.groove_tools.iter().enumerate())
                    .filter(|(_, g)| g.1 <= width + 0.01)
                    .max_by(|a, b| a.1 .1.total_cmp(&b.1 .1))
            });
            if let (true, Some(Some((k, g)))) = (width < d - 0.01, bit) {
                let gd = g.1;
                let (a, b, stopped) = trim_ends(a, b, gd, size, &edge);
                if stopped {
                    self.skipped.push(format!("{name}: stopped groove at {at}: its ends are left round (Ø{})", num_short(gd)));
                }
                let mut run: Vec<P2> = Vec::new();
                for (i, (pa, pb)) in passes_across(a, b, width, gd, o.stepover).iter().enumerate() {
                    let (s, e) = if i % 2 == 0 { (*pa, *pb) } else { (*pb, *pa) };
                    run.push(place.map(s));
                    run.push(place.map(e));
                }
                self.narrow.push((k, run, depth));
                return;
            }
            if width < d - 0.01 {
                self.skipped.push(format!(
                    "NOT CUT  {name}: groove {} wide at {at} is narrower than the Ø{} router{}",
                    num_short(width), num_short(d),
                    if tools.groove_tools.is_empty() { "" } else { " (plain G-code uses a groove router only for case back grooves)" }
                ));
                return;
            }
            let (a, b, stopped) = trim_ends(a, b, d, size, &edge);
            if stopped && !both {
                self.skipped.push(format!("{name}: stopped groove at {at}: its ends are left round (Ø{})", num_short(d)));
            }
            let passes = passes_across(a, b, width, d, o.stepover);
            // all passes as one run, stepping across at the ends
            let mut run: Vec<P2> = Vec::new();
            for (k, (pa, pb)) in passes.iter().enumerate() {
                let (s, e) = if k % 2 == 0 { (*pa, *pb) } else { (*pb, *pa) };
                run.push(place.map(s));
                run.push(place.map(e));
            }
            self.grooves.push((run, depth));
            return;
        }
        let poly: Vec<P2> = ccw(mouth.iter().map(|&p| place.map(p)).collect());
        let r = d / 2.0;
        if through {
            match offset(&poly, -r) {
                Some(path) => {
                    let skin = self.skin(panel, true, tools);
                    self.loose(name, &poly, &path, false, skin.is_some(), tools, o);
                    self.through(if o.climb { path } else { path.reversed() }, t, skin, false, tools, o);
                }
                None => self.skipped.push(format!("NOT CUT  {name}: cut-out at {at} is narrower than the Ø{} router", num_short(d))),
            }
            return;
        }
        let runs = raster(&poly, r, d * o.stepover);
        if runs.is_empty() {
            self.skipped.push(format!("NOT CUT  {name}: pocket at {at} is narrower than the Ø{} router", num_short(d)));
            return;
        }
        let wall = offset(&poly, -r).map(|p| if o.climb { p } else { p.reversed() });
        if wall.is_none() {
            self.skipped.push(format!("{name}: pocket at {at} is cleared but its walls get no finishing pass (a corner is tighter than the router)"));
        }
        self.pockets.push((runs, wall, depth));
    }

    fn report(mut self) -> Vec<String> {
        // a line that is the same for every kerf of a part is said once
        let mut said = std::collections::HashSet::new();
        self.skipped.retain(|l| !l.contains(crate::cix::KERFS) || said.insert(l.clone()));
        let mut seen: Vec<(f64, f64)> = Vec::new();
        for m in std::mem::take(&mut self.mapped) {
            if !seen.iter().any(|s| (s.0 - m.0).abs() < 0.001 && (s.1 - m.1).abs() < 0.001) {
                seen.push(m);
            }
        }
        for (a, b) in seen {
            self.skipped.push(format!("Ø{} holes in the model are drilled Ø{} (bore map)", num_short(a), num_short(b)));
        }
        self.skipped
    }
}

/// Passes side by side along `a`–`b` clearing a groove `width` wide with a `d` router, no more
/// than `stepover` of the router apart; the outer passes touch the groove's sides.
fn passes_across(a: P2, b: P2, width: f64, d: f64, stepover: f64) -> Vec<(P2, P2)> {
    let spare = (width - d).max(0.0);
    if spare < 0.01 {
        return vec![(a, b)];
    }
    let n = (spare / (stepover * d)).ceil() as usize + 1;
    let across = right(unit(sub(b, a)));
    (0..n)
        .map(|i| {
            let off = -spare / 2.0 + spare * i as f64 / (n - 1) as f64;
            (add(a, mul(across, off)), add(b, mul(across, off)))
        })
        .collect()
}

/// Writes a plan as a whole program: header, drills by size, router work, outlines last.
fn write(plan: &Plan, title: &str, size: P2, t: f64, tools: &Tooling, o: &Opts) -> Result<String, String> {
    let mut p = Prog::new(o, t);
    let d = tools.router_dia;
    let r = d / 2.0;
    let router = if tools.router_tool.is_empty() { format!("Ø{} mm router", num_short(d)) } else { format!("{} Ø{} mm router", tools.router_tool, num_short(d)) };
    let mut sizes: Vec<f64> = Vec::new();
    for (dia, _, _) in &plan.drills {
        if !sizes.iter().any(|s| (s - dia).abs() < 0.001) {
            sizes.push(*dia);
        }
    }
    sizes.sort_by(f64::total_cmp);
    let inside = !(plan.circles.is_empty() && plan.grooves.is_empty() && plan.pockets.is_empty());
    let outside = !(plan.cutouts.is_empty() && plan.outlines.is_empty());
    // groove routers have numbers of their own, the same in every program
    let mut bits: Vec<usize> = plan.narrow.iter().map(|g| g.0).collect();
    bits.sort_unstable();
    bits.dedup();

    // every tool this program needs: (key in the tool table, its T number, what it is)
    let mut used: Vec<(String, usize, String)> = Vec::new();
    for (k, s) in sizes.iter().enumerate() {
        used.push((format!("drill{}", num_short(*s)), k + 2, format!("Ø{} mm drill", num_short(*s))));
    }
    if inside || outside {
        used.push(("router".into(), 1, router.clone()));
    }
    if !plan.carved.is_empty() {
        let name = if tools.v_tool.is_empty() { String::new() } else { format!("{} ", tools.v_tool) };
        used.push(("vbit".into(), sizes.len() + 2, format!("{name}{}° V-bit", num_short(tools.v_angle))));
    }
    for &k in &bits {
        let (name, dia) = &tools.groove_tools[k];
        let name = if name.is_empty() { String::new() } else { format!("{name} ") };
        used.push((format!("groove{}", num_short(*dia)), GROOVE_T + k, format!("{name}Ø{} mm groove router", num_short(*dia))));
    }
    if used.len() > 1 && o.bit_change == BitChange::Unchosen {
        let names: Vec<&str> = used.iter().map(|u| u.2.as_str()).collect();
        return Err(format!(
            "{title}: not written. It needs {} bits ({}) and nothing says how the machine learns each new bit's length, so it could cut too deep and crash. Choose G-code bit changes in Machine setup: stored tool lengths (G43), the machine measures each bit, or a program per bit so you set Z0 before each.",
            used.len(), names.join(", ")
        ));
    }
    // stored lengths go by the controller's table, so the numbers must be the table's
    if o.bit_change == BitChange::Stored {
        let missing: Vec<String> = used.iter().filter(|u| !o.tool_numbers.iter().any(|n| n.0 == u.0)).map(|u| format!("{}=?", u.0)).collect();
        if !missing.is_empty() {
            return Err(format!(
                "{title}: not written. Stored tool lengths need your controller's tool table numbers, or the wrong length is applied: add {} to Tool table numbers.",
                missing.join(", ")
            ));
        }
        for u in &mut used {
            u.1 = o.tool_numbers.iter().find(|n| n.0 == u.0).map_or(u.1, |n| n.1 as usize);
        }
    }
    let tool = |key: &str| -> (usize, String) {
        used.iter().find(|u| u.0 == key).map(|u| (u.1, format!("T{} {}", u.1, u.2))).unwrap_or_default()
    };
    let tools_line: Vec<&(String, usize, String)> = used.iter().collect();
    let head = |p: &mut Prog, list: &[&(String, usize, String)]| {
        p.comment(title);
        p.comment(&format!(
            "Stock {} x {} x {} {} - X0 Y0 its corner, Z0 {}",
            p.n(size[0]), p.n(size[1]), p.n(t), if o.inch { "in" } else { "mm" },
            if o.z_from_bed { "on the spoilboard" } else { "on top of the stock" }
        ));
        let list: Vec<String> = list.iter().map(|u| format!("T{} {}", u.1, u.2)).collect();
        p.comment(&format!("Tools in order: {}", list.join(", ")));
        p.begin();
    };
    let per_bit = o.bit_change == BitChange::Rezero;
    if !per_bit {
        head(&mut p, &tools_line);
    }
    let pass = pass_step(tools, o);
    let mut first = true;
    // a new bit: a change in the program, or with `Rezero` a program of its own
    let load = |p: &mut Prog, first: &mut bool, key: &str| {
        let (number, what) = tool(key);
        let start = std::mem::take(first);
        if per_bit {
            if !start {
                p.end();
                p.out.push_str(NEXT_FILE);
            }
            let one: Vec<&(String, usize, String)> = used.iter().filter(|u| u.0 == key).collect();
            head(p, &one);
            p.first_tool(number, &what);
        } else if start {
            p.first_tool(number, &what);
        } else {
            p.tool_change(number, &what);
        }
    };
    for s in &sizes {
        load(&mut p, &mut first, &format!("drill{}", num_short(*s)));
        p.mark("drilled holes");
        for (dia, c, depth) in &plan.drills {
            if (dia - s).abs() < 0.001 {
                p.peck(*c, *depth, peck_step(tools, o, *s));
            }
        }
    }
    if inside {
        load(&mut p, &mut first, "router");
        p.mark("milled holes");
        for (c, dia, depth) in &plan.circles {
            p.circle(*c, *dia, r, d * o.stepover, &levels(*depth, pass));
        }
        p.mark("grooves");
        for (run, depth) in &plan.grooves {
            p.open(run, &levels(*depth, pass));
        }
        p.mark("pockets");
        for (runs, wall, depth) in &plan.pockets {
            for z in levels(*depth, pass) {
                for run in runs {
                    p.open(run, &[z]);
                }
            }
            if let Some(w) = wall {
                let tabbed: Vec<(Seg, bool)> = w.segs.iter().map(|&s| (s, false)).collect();
                p.closed(w, &tabbed, &levels(*depth, pass), None);
            }
        }
    }
    if !plan.carved.is_empty() {
        load(&mut p, &mut first, "vbit");
        p.mark("V cuts");
        for run in &plan.carved {
            p.trace(run, tools.carve_feed);
        }
    }
    for &k in &bits {
        load(&mut p, &mut first, &format!("groove{}", num_short(tools.groove_tools[k].1)));
        // a small bit goes down no more than half its width a pass
        let step = pass.min(tools.groove_tools[k].1 / 2.0);
        p.mark("grooves");
        for (_, run, depth) in plan.narrow.iter().filter(|g| g.0 == k) {
            p.open(run, &levels(*depth, step));
        }
    }
    if outside {
        if !inside || !plan.carved.is_empty() || !bits.is_empty() {
            load(&mut p, &mut first, "router");
        }
        let tab_z = (o.tabs > 0 && o.tab_height > 0.0).then_some(-t + o.tab_height);
        // a cut-out's waste is held by up to two tabs too, so it is not thrown
        let plain = |path: &Path| -> Vec<(Seg, bool)> { path.segs.iter().map(|&s| (s, false)).collect() };
        // an onion skin holds a path's part instead of tabs
        p.mark("cut-outs");
        for (path, depth, skinned) in &plan.cutouts {
            let tabbed = if tab_z.is_some() && !skinned { with_tabs(path, o.tabs.min(2), o.tab_length + d) } else { plain(path) };
            p.closed(path, &tabbed, &levels(*depth, pass), if *skinned { None } else { tab_z });
        }
        p.mark("outlines");
        for (path, depth, skinned) in &plan.outlines {
            let tabbed = if tab_z.is_some() && !skinned { with_tabs(path, o.tabs, o.tab_length + d) } else { plain(path) };
            p.closed(path, &tabbed, &levels(*depth, pass), if *skinned { None } else { tab_z });
        }
        if !plan.cleanup.is_empty() {
            p.comment("Onion skin cleanup: one pass at full depth round each skinned path, cut-outs first");
            p.mark("skin cleanup");
            p.feed_scale = tools.onion.cleanup_feed / 100.0;
            let mut cleanup: Vec<&(Path, f64, bool)> = plan.cleanup.iter().collect();
            cleanup.sort_by_key(|c| c.2);
            for (path, depth, _) in cleanup {
                p.closed(path, &plain(path), &[-depth], None);
            }
            p.feed_scale = 1.0;
        }
    }
    if first && per_bit {
        head(&mut p, &tools_line);
    }
    p.end();
    Ok(p.out)
}

/// One laid-flat panel as a program of its own: the blank is the panel cut to size, so its
/// outline is cut only when it is not a plain rectangle.
pub fn panel_nc(panel: &Value, tools: &Tooling, o: &Opts) -> Result<(String, Vec<String>), String> {
    let size = pt(&panel["size"]).unwrap_or([0.0, 0.0]);
    let t = panel["thickness"].as_f64().unwrap_or(0.0);
    let outline = pts(&panel["outline"]);
    let shaped = outline.len() >= 3 && !is_box(&outline, size);
    let mut plan = Plan::default();
    plan.part(panel, Place::Panel, shaped, tools, o);
    let title = format!("{} - {} {} mm", panel["name"].as_str().unwrap_or("panel"), panel["material"].as_str().unwrap_or(""), num_short(t));
    let text = write(&plan, &title, size, t, tools, o)?;
    Ok((text, plan.report()))
}

/// One nested sheet as a program: every part's inside work, then every outline with tabs.
pub fn sheet_nc(sheet: &Value, size: P2, panels: &[Value], tools: &Tooling, o: &Opts) -> Result<(String, Vec<String>), String> {
    let t = sheet["thickness"].as_f64().unwrap_or(0.0);
    let mut plan = Plan::default();
    for v in sheet["parts"].as_array().into_iter().flatten() {
        let pl = placement(v).ok_or_else(|| format!("a part on the sheet is not a placement: {v}"))?;
        let panel = panels
            .iter()
            .find(|p| p["name"] == pl.id.as_str())
            .ok_or_else(|| format!("the sheet places `{}`, which was not laid flat", pl.id))?;
        plan.part(panel, Place::On(&pl), true, tools, o);
    }
    let title = format!(
        "Sheet {} - {} {} mm",
        sheet["index"].as_u64().unwrap_or(0), sheet["material"].as_str().unwrap_or(""), num_short(t)
    );
    let text = write(&plan, &title, size, t, tools, o)?;
    Ok((text, plan.report()))
}

/// The G-code post.
pub struct GCode(pub Opts);

impl crate::post::Post for GCode {
    fn id(&self) -> &'static str {
        "gcode"
    }

    fn ext(&self) -> Option<&'static str> {
        Some("nc")
    }

    fn notes(&self, tools: &Tooling) -> String {
        let o = &self.0;
        let mut s = String::from("G-code export (generic, G0/G1/G2/G3)\n\n");
        let _ = writeln!(
            s,
            "Units {}. X0 Y0 is the sheet's corner (X along its length), Z0 {}.",
            if o.inch { "inch (G20)" } else { "mm (G21)" },
            if o.z_from_bed { "on the spoilboard" } else { "on top of the stock" }
        );
        let _ = writeln!(
            s,
            "Router Ø{} mm, {} mm/min ({} plunge), {} rpm, {} mm a pass, {} mm into the spoilboard, {} cutting.",
            num_short(tools.router_dia), num_short(o.feed), num_short(o.plunge_feed), num_short(o.rpm),
            num_short(pass_step(tools, o)), num_short(o.cut_below), if o.climb { "climb" } else { "conventional" }
        );
        let skin = &tools.onion;
        let skin_everywhere = skin.thickness > 0.0 && skin.on == SkinOn::Both && skin.under_area <= 0.0;
        if skin.thickness > 0.0 {
            let on = match skin.on {
                SkinOn::Both => "outlines and cut-outs",
                SkinOn::Outlines => "outlines",
                SkinOn::Cutouts => "cut-outs",
            };
            let under = if skin.under_area > 0.0 { format!(" of parts under {} m²", num_short(skin.under_area)) } else { String::new() };
            let _ = writeln!(
                s,
                "Onion skin: {on}{under} stop {} mm above the spoilboard and get no tabs; the skin holds the parts.",
                num_short(skin.thickness)
            );
            if skin.cleanup {
                let _ = writeln!(
                    s,
                    "Cleanup pass: after every part is cut, one pass at full depth round each skinned path (cut-outs first) at {}% feed cuts the skin away. Parts are loose after it: hold them down.",
                    num_short(skin.cleanup_feed)
                );
            } else {
                s.push_str("No cleanup pass: break the parts out and trim the skin with a flush-trim bit or a knife.\n");
            }
        }
        if skin_everywhere {
            // every through cut keeps a skin: tabs never apply
        } else if o.tabs > 0 && o.tab_height > 0.0 {
            let _ = writeln!(
                s,
                "Up to {} tabs a part, {} mm long, {} mm high{}: cut them free and sand.",
                o.tabs, num_short(o.tab_length), num_short(o.tab_height),
                if skin.thickness > 0.0 { ", where there is no onion skin" } else { "" }
            );
        } else {
            s.push_str("No tabs: hold parts down (vacuum, screws or tape) or they come loose on the last pass.\n");
        }
        if tools.peck_depth > 0.0 {
            let _ = writeln!(s, "Drills peck {} mm at a time, clearing above the stock between pecks.", num_short(tools.peck_depth));
        }
        match o.drills {
            DrillStop::M6 => s.push_str("Holes smaller than the router: a drill per size, each program or change starting with Tn M6.\n"),
            DrillStop::M0 => s.push_str("Holes smaller than the router: a drill per size; no M6 is written (GRBL).\n"),
            DrillStop::Skip => s.push_str("Holes smaller than the router are not drilled: they are listed below.\n"),
        }
        let _ = writeln!(s, "Work offset G{}: set X0 Y0 and Z0 in it.", o.work_offset);
        s.push_str(match o.bit_change {
            BitChange::Unchosen => "Bit changes: not chosen, so only programs that use one bit are written.\n",
            BitChange::Stored => "Bit changes: stored tool lengths (Tn M6, G43 Hn). Check every H number in the controller's table before running. Not for GRBL or Masso.\n",
            BitChange::Measures => "Bit changes: Tn M6, and your machine must measure each bit there. If it does not, do not run these.\n",
            BitChange::Rezero => "Bit changes: a program per bit. Run them in number order, loading the bit and setting Z0 before each.\n",
        });
        if o.spacing + 0.01 < tools.router_dia {
            let _ = writeln!(
                s,
                "WARNING: Part spacing ({} mm) is less than the router ({} mm): neighbouring outlines cut into each other. Set Part spacing to at least the router's diameter.",
                num_short(o.spacing), num_short(tools.router_dia)
            );
        }
        s.push_str(
            "The router must be centre cutting: it plunges straight down.\n\
             Air-cut the first program (Z0 well above the stock) and check it in a G-code viewer first.\n\n",
        );
        s
    }

    fn below(&self) -> f64 {
        self.0.cut_below
    }

    fn cuts(&self, program: &str) -> bool {
        program.lines().any(|l| ["G1 ", "G2 ", "G3 "].iter().any(|g| l.starts_with(g)))
    }

    fn run_time(&self, program: &str, _: &Tooling, _: &Value) -> Option<(f64, String)> {
        Some((crate::time::gcode(program), "at the program's feeds".into()))
    }

    fn panel(&self, panel: &Value, tools: &Tooling) -> Result<(String, Vec<String>), String> {
        panel_nc(panel, tools, &self.0)
    }

    fn sheet(&self, sheet: &Value, size: [f64; 2], panels: &[Value], tools: &Tooling) -> Result<(String, Vec<String>), String> {
        sheet_nc(sheet, size, panels, tools, &self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Settings under which a program may change bits, the old `M6` behaviour.
    fn changes() -> Opts {
        Opts { bit_change: BitChange::Measures, ..Opts::default() }
    }
    use serde_json::json;

    fn tools(d: f64) -> Tooling {
        Tooling { router_dia: d, ..Tooling::default() }
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<P2> {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    fn bbox(p: &Path) -> (f64, f64, f64, f64) {
        p.samples().iter().fold((f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY), |b, q| {
            (b.0.min(q[0]), b.1.min(q[1]), b.2.max(q[0]), b.3.max(q[1]))
        })
    }

    #[test]
    fn an_outline_runs_a_radius_outside_with_arcs_round_its_corners() {
        let path = offset(&rect(0.0, 0.0, 100.0, 50.0), 3.0).unwrap();
        let (x0, y0, x1, y1) = bbox(&path);
        assert!((x0 + 3.0).abs() < 1e-6 && (y0 + 3.0).abs() < 1e-6 && (x1 - 103.0).abs() < 1e-6 && (y1 - 53.0).abs() < 1e-6);
        assert_eq!(path.segs.iter().filter(|s| matches!(s, Seg::Arc { ccw: true, .. })).count(), 4);
        assert_eq!(path.segs.last().unwrap().end(), path.start, "closed");
    }

    #[test]
    fn a_cutout_runs_a_radius_inside_and_a_too_small_one_is_refused() {
        let path = offset(&rect(10.0, 10.0, 60.0, 40.0), -3.0).unwrap();
        let (x0, y0, x1, y1) = bbox(&path);
        assert!((x0 - 13.0).abs() < 1e-6 && (y0 - 13.0).abs() < 1e-6 && (x1 - 57.0).abs() < 1e-6 && (y1 - 37.0).abs() < 1e-6);
        assert!(path.segs.iter().all(|s| matches!(s, Seg::Line(_))), "square corners inside: no arcs");
        assert!(offset(&rect(0.0, 0.0, 5.0, 40.0), -3.0).is_none(), "5 wide, 6 mm router");
    }

    #[test]
    fn a_notch_narrower_than_the_router_refuses_the_outline() {
        // a 4 mm slot into the top edge
        let p = vec![[0.0, 0.0], [100.0, 0.0], [100.0, 50.0], [52.0, 50.0], [52.0, 30.0], [48.0, 30.0], [48.0, 50.0], [0.0, 50.0]];
        assert!(offset(&p, 3.0).is_none());
        // a 20 mm one is fine
        let p = vec![[0.0, 0.0], [100.0, 0.0], [100.0, 50.0], [60.0, 50.0], [60.0, 30.0], [40.0, 30.0], [40.0, 50.0], [0.0, 50.0]];
        assert!(offset(&p, 3.0).is_some());
    }

    #[test]
    fn a_curve_is_followed_without_an_arc_at_every_facet() {
        let circle: Vec<P2> = (0..90).map(|k| {
            let a = k as f64 * std::f64::consts::TAU / 90.0;
            [50.0 + 40.0 * a.cos(), 50.0 + 40.0 * a.sin()]
        }).collect();
        let path = offset(&circle, 3.0).unwrap();
        assert!(path.segs.iter().all(|s| matches!(s, Seg::Line(_))));
        for q in path.samples() {
            let r = len(sub(q, [50.0, 50.0]));
            assert!(r > 42.9 && r < 43.1, "{r}");
        }
    }

    /// Each tab's length along the path: runs of moves over a tab.
    fn tab_runs(path: &Path, t: &[(Seg, bool)]) -> Vec<f64> {
        let mut runs = Vec::new();
        let mut at = path.start;
        let mut cur: Option<f64> = None;
        for (s, tab) in t {
            let l = Path { start: at, segs: vec![*s] }.length();
            cur = match (cur, tab) {
                (Some(c), true) => Some(c + l),
                (None, true) => Some(l),
                (Some(c), false) => {
                    runs.push(c);
                    None
                }
                (None, false) => None,
            };
            at = s.end();
        }
        runs.extend(cur);
        assert_eq!(at, path.start, "still closed");
        runs
    }

    #[test]
    fn tabs_leave_the_right_gap_and_fewer_on_small_parts() {
        let path = offset(&rect(0.0, 0.0, 400.0, 300.0), 3.0).unwrap();
        let runs = tab_runs(&path, &with_tabs(&path, 4, 16.0));
        assert_eq!(runs.len(), 4);
        assert!(runs.iter().all(|l| (l - 16.0).abs() < 1e-6), "{runs:?}");
        let small = offset(&rect(0.0, 0.0, 40.0, 30.0), 3.0).unwrap();
        assert!(tab_runs(&small, &with_tabs(&small, 4, 16.0)).len() <= 2);
    }

    #[test]
    fn a_round_cutout_gets_tabs_across_its_facets() {
        let circle: Vec<P2> = (0..72).map(|k| {
            let a = k as f64 * std::f64::consts::TAU / 72.0;
            [40.0 * a.cos(), 40.0 * a.sin()]
        }).collect();
        let path = offset(&circle, -3.175).unwrap();
        let runs = tab_runs(&path, &with_tabs(&path, 2, 16.35));
        assert_eq!(runs.len(), 2);
        assert!(runs.iter().all(|l| (l - 16.35).abs() < 0.05), "{runs:?}");
    }

    #[test]
    fn a_pocket_raster_stays_a_radius_off_every_wall() {
        // an L-shaped pocket
        let l = vec![[0.0, 0.0], [80.0, 0.0], [80.0, 30.0], [30.0, 30.0], [30.0, 70.0], [0.0, 70.0]];
        let runs = raster(&l, 3.0, 2.4);
        assert!(!runs.is_empty());
        let n = l.len();
        for run in &runs {
            for w in run.windows(2) {
                assert!(inside(w[0], &l));
                for i in 0..n {
                    assert!(seg_seg_dist([w[0], w[1]], [l[i], l[(i + 1) % n]]) > 3.0 - 0.02);
                }
            }
        }
        // the rows reach close to every wall: the area left is only the corners and scallops
        let cut_len: f64 = runs.iter().flat_map(|r| r.windows(2).map(|w| len(sub(w[1], w[0])))).sum();
        assert!(cut_len > 600.0, "{cut_len}");
    }

    fn panel() -> Value {
        json!({
            "name": "Side (L)", "material": "Ply", "thickness": 18.0, "size": [600.0, 300.0], "flipped": false,
            "outline": [[0, 0], [600, 0], [600, 300], [0, 300]],
            "holes": [[[200, 100], [260, 100], [260, 160], [200, 160]]],
            "ops": [
                {"kind": "bore", "face": "ref", "center": [37, 32, 0], "diameter": 5.0, "depth": 12.0, "through": false},
                {"kind": "bore", "face": "ref", "center": [100, 100, 0], "diameter": 35.0, "depth": 13.0, "through": false},
                {"kind": "bore", "face": "edge", "center": [0, 150, 9], "diameter": 8.0, "depth": 30.0, "through": false},
                {"kind": "pocket", "face": "ref", "center": [300, 15, 0], "depth": 8.0, "through": false,
                 "outline": [[0, 6, 0], [600, 6, 0], [600, 24, 0], [0, 24, 0]]}
            ]
        })
    }

    fn values(nc: &str, letter: char) -> Vec<f64> {
        nc.lines()
            .filter(|l| !l.starts_with('('))
            .flat_map(|l| l.split(' ').filter(move |w| w.starts_with(letter)).filter_map(|w| w[1..].parse().ok()))
            .collect()
    }

    fn onion() -> crate::tooling::OnionSkin {
        crate::tooling::OnionSkin { thickness: 0.5, ..Default::default() }
    }

    fn side_sheet() -> Value {
        json!({"index": 1, "material": "Ply", "thickness": 18.0,
            "parts": [{"id": "Side (L)", "x": 10.0, "y": 10.0, "rotation": 0, "length": 600.0, "width": 300.0}]})
    }

    #[test]
    fn an_onion_skin_stops_through_cuts_short_and_takes_the_place_of_tabs() {
        let t = Tooling { onion: onion(), ..tools(6.35) };
        let (nc, _) = sheet_nc(&side_sheet(), [1220.0, 810.0], &[panel()], &t, &changes()).unwrap();
        let zs = values(&nc, 'Z');
        // the cut-out and the outline stop 0.5 above the spoilboard; nothing goes deeper, no tabs
        assert!(zs.contains(&-17.5), "{zs:?}");
        assert!(zs.iter().all(|z| *z >= -17.5 - 1e-9), "{zs:?}");
        assert!(!zs.contains(&-15.0), "no tab where the skin holds the part");
        assert!(!nc.contains("cleanup"));
    }

    /// A board with one opening right through it, read as flatten reads it: a hole and a
    /// through pocket with the same outline.
    fn opening(w: f64, h: f64) -> Value {
        let ring = json!([[100.0, 100.0], [100.0 + w, 100.0], [100.0 + w, 100.0 + h], [100.0, 100.0 + h]]);
        let mut p = panel();
        p["holes"] = json!([ring]);
        p["ops"] = json!([{"kind": "pocket", "face": "ref", "center": [100.0 + w / 2.0, 100.0 + h / 2.0, 0],
            "depth": 18.0, "through": true, "outline": ring}]);
        p
    }

    #[test]
    fn a_rectangular_cut_out_is_cut_round_once_and_not_cleared() {
        // the program of the same board with the hole alone: the pocket adds nothing
        let p = opening(200.0, 150.0);
        let mut alone = p.clone();
        alone["ops"] = json!([]);
        let o = changes();
        for skin in [crate::tooling::OnionSkin::default(), onion()] {
            let t = Tooling { onion: skin, ..tools(6.35) };
            let (nc, _) = sheet_nc(&side_sheet(), [1220.0, 810.0], &[p.clone()], &t, &o).unwrap();
            let (want, _) = sheet_nc(&side_sheet(), [1220.0, 810.0], &[alone.clone()], &t, &o).unwrap();
            assert_eq!(nc, want);
            if t.onion.thickness > 0.0 {
                assert!(values(&nc, 'Z').iter().all(|z| *z >= -17.5 - 1e-9), "the skin is left everywhere");
            }
        }
    }

    #[test]
    fn a_through_slot_narrower_than_the_router_is_not_cut() {
        let t = tools(6.35);
        let (_, skipped) = sheet_nc(&side_sheet(), [1220.0, 810.0], &[opening(200.0, 5.0)], &t, &changes()).unwrap();
        assert_eq!(skipped.iter().filter(|s| s.starts_with("NOT CUT")).count(), 1, "{skipped:?}");
    }

    #[test]
    fn a_through_slot_as_wide_as_the_router_is_one_pass_down_its_middle() {
        let p = opening(200.0, 6.35);
        let mut none = p.clone();
        none["ops"] = json!([]);
        none["holes"] = json!([]);
        let t = tools(6.35);
        let o = changes();
        let cuts = |p: Value| sheet_nc(&side_sheet(), [1220.0, 810.0], &[p], &t, &o).unwrap().0;
        let (with, without) = (cuts(p), cuts(none));
        // the slot's middle is at y 10 (the part) + 103.175
        assert!(with.contains("Y113.175"), "{with}");
        assert!(!without.contains("Y113.175"));
    }

    #[test]
    fn the_cleanup_pass_cuts_the_skin_away_last_at_its_own_feed() {
        let skin = crate::tooling::OnionSkin { cleanup: true, cleanup_feed: 40.0, ..onion() };
        let t = Tooling { onion: skin, ..tools(6.35) };
        let o = changes();
        let (nc, _) = sheet_nc(&side_sheet(), [1220.0, 810.0], &[panel()], &t, &o).unwrap();
        let at = nc.find("(Onion skin cleanup").expect("a cleanup pass");
        let (before, after) = nc.split_at(at);
        // every cut before it keeps the skin; after it, full depth into the spoilboard at 40 % feed
        assert!(values(before, 'Z').iter().all(|z| *z >= -17.5 - 1e-9));
        let zs = values(after, 'Z');
        assert_eq!(zs.iter().filter(|z| **z == -18.5).count(), 2, "the cut-out, then the outline: {zs:?}");
        assert!(after.contains(" F1000"), "40 % of 2500");
        // the cut-out (inside the part) is cleaned up before the outline
        let first = &after[after.find("G1 X").unwrap()..];
        let x = values(first, 'X')[0];
        assert!(x > 200.0 && x < 280.0, "{x}");
        let notes = crate::post::Post::notes(&GCode(o), &t);
        assert!(notes.contains("Onion skin") && notes.contains("40% feed") && !notes.contains("tabs a part"), "{notes}");
    }

    #[test]
    fn an_onion_skin_can_skip_cutouts_or_large_parts() {
        // outlines only: the cut-out keeps its tabs and goes through
        let t = Tooling { onion: crate::tooling::OnionSkin { on: crate::tooling::SkinOn::Outlines, ..onion() }, ..tools(6.35) };
        let (nc, _) = sheet_nc(&side_sheet(), [1220.0, 810.0], &[panel()], &t, &changes()).unwrap();
        let zs = values(&nc, 'Z');
        assert!(zs.contains(&-17.5) && zs.contains(&-18.5) && zs.contains(&-15.0), "{zs:?}");
        // small parts only: this 0.18 m² side is cut through as before
        let t = Tooling { onion: crate::tooling::OnionSkin { under_area: 0.1, ..onion() }, ..tools(6.35) };
        let (nc, _) = sheet_nc(&side_sheet(), [1220.0, 810.0], &[panel()], &t, &changes()).unwrap();
        let zs = values(&nc, 'Z');
        assert!(!zs.contains(&-17.5) && zs.contains(&-18.5), "{zs:?}");
        // a skin no thinner than the board is cut through and listed
        let t = Tooling { onion: crate::tooling::OnionSkin { thickness: 18.0, ..onion() }, ..tools(6.35) };
        let (nc, skipped) = sheet_nc(&side_sheet(), [1220.0, 810.0], &[panel()], &t, &changes()).unwrap();
        assert!(values(&nc, 'Z').contains(&-18.5));
        assert_eq!(skipped.iter().filter(|s| s.contains("not thinner than the 18 mm board")).count(), 1, "{skipped:?}");
    }

    #[test]
    fn a_sheet_drills_first_then_routes_with_tabs_and_lists_what_it_left() {
        let sheet = json!({"index": 1, "material": "Ply", "thickness": 18.0,
            "parts": [{"id": "Side (L)", "x": 10.0, "y": 10.0, "rotation": 0, "length": 600.0, "width": 300.0}]});
        let o = changes();
        let (nc, skipped) = sheet_nc(&sheet, [1220.0, 810.0], &[panel()], &tools(6.35), &o).unwrap();
        assert!(nc.starts_with("(Sheet 1 - Ply 18 mm)"));
        assert!(nc.contains("G21") && !nc.contains("G20"));
        // the 5 mm hole is drilled first, then a tool change to the router
        let m6 = nc.find("T1 M6").expect("change to the router");
        assert!(nc[..m6].contains("X47 Y42"), "the drill hole at 37,32 moved by the placement");
        assert!(nc.contains("Ø5 mm drill"));
        // the router never goes below the spoilboard allowance, nor above safe Z
        let zs = values(&nc, 'Z');
        assert!(zs.iter().all(|z| *z >= -18.5 - 1e-9 && *z <= 10.0), "{zs:?}");
        assert!(zs.contains(&-18.5));
        // tabs: the outline rises to 3 mm above the bottom
        assert!(zs.contains(&-15.0));
        // the 35 mm hinge cup is milled with circles
        assert!(nc.contains("G2 ") || nc.contains("G3 "));
        assert!(skipped.iter().any(|s| s.contains("on an edge")), "{skipped:?}");
        // the outline is last and outside the part
        let last_cut = nc.rfind("G1 X").unwrap();
        let xs = values(&nc[last_cut..], 'X');
        assert!(xs[0] < 10.0 || xs[0] > 610.0 || values(&nc[last_cut..], 'Y')[0] < 10.0 || values(&nc[last_cut..], 'Y')[0] > 310.0);
        assert!(nc.trim_end().ends_with("M30"));
    }

    #[test]
    fn the_toolings_pecks_and_passes_step_the_drill_and_router() {
        let o = changes();
        // the 5 mm hole, 12 deep: by default pecked at 5 (the pass depth, at most twice the drill)
        let drill_zs = |nc: &str| -> Vec<f64> {
            let m6 = nc.find("T1 M6").unwrap();
            nc[..m6].lines().filter(|l| l.starts_with("G1 Z")).filter_map(|l| l[4..].split(' ').next()?.parse().ok()).collect()
        };
        let (nc, _) = panel_nc(&panel(), &tools(6.35), &o).unwrap();
        assert_eq!(drill_zs(&nc), [-4.0, -8.0, -12.0]);
        let t = Tooling { peck_depth: 6.0, pass_depth: 9.0, ..tools(6.35) };
        let (nc, _) = panel_nc(&panel(), &t, &o).unwrap();
        assert_eq!(drill_zs(&nc), [-6.0, -12.0]);
        // the outline, 18.5 deep, in passes no deeper than 9: three even ones
        let zs = values(&nc, 'Z');
        assert!(zs.contains(&-18.5) && !zs.iter().any(|z| (z + 5.0).abs() < 1e-9 || (z + 10.0).abs() < 1e-9), "{zs:?}");
        assert!(zs.iter().any(|z| (z + 18.5 / 3.0).abs() < 1e-3), "{zs:?}");
    }

    #[test]
    fn the_first_tool_is_called_before_any_move_over_the_work_only_with_m6() {
        let (nc, _) = panel_nc(&panel(), &tools(6.35), &changes()).unwrap();
        let call = nc.find("T2 M6\n").expect("the first drill is called");
        assert!(call < nc.find("G0 X").unwrap(), "{nc}");
        for drills in [DrillStop::M0, DrillStop::Skip] {
            let (nc, _) = panel_nc(&panel(), &tools(6.35), &Opts { drills, bit_change: BitChange::Rezero, ..changes() }).unwrap();
            let start = nc.find("(Start with").unwrap();
            assert!(nc[start..].lines().nth(1).unwrap().starts_with("M3"), "{nc}");
        }
    }

    #[test]
    fn inch_output_and_z_on_the_bed() {
        let o = Opts { inch: true, z_from_bed: true, drills: DrillStop::Skip, bit_change: BitChange::Rezero, ..changes() };
        let (nc, skipped) = panel_nc(&panel(), &tools(6.35), &o).unwrap();
        assert!(nc.contains("G20"));
        assert!(!nc.contains("M6"), "drills off: no tool change");
        assert!(skipped.iter().any(|s| s.contains("not drilled")));
        // Z0 on the bed: the deepest cut is 0.5 mm into the spoilboard, -0.0197 in
        let zs = values(&nc, 'Z');
        let min = zs.iter().cloned().fold(f64::INFINITY, f64::min);
        assert!((min + 0.0197).abs() < 1e-4, "{min}");
        // safe Z is 10 mm above the 18 mm top
        assert!(zs.iter().any(|z| (z - 1.1024).abs() < 1e-4));
    }

    #[test]
    fn a_groove_is_cleared_in_passes_and_a_narrow_one_left_out() {
        let (nc, skipped) = panel_nc(&panel(), &tools(6.35), &changes()).unwrap();
        // 18 wide with 6.35: the passes are ≤ 2.54 apart, the outer ones touch the sides
        let ys: Vec<f64> = values(&nc, 'Y').into_iter().filter(|y| (*y - 15.0).abs() <= 6.0).collect();
        assert!(ys.iter().any(|y| (y - 9.175).abs() < 1e-3) && ys.iter().any(|y| (y - 20.825).abs() < 1e-3), "{ys:?}");
        assert!(!skipped.iter().any(|s| s.contains("groove")));
        let (_, skipped) = panel_nc(&panel(), &tools(19.05), &changes()).unwrap();
        assert!(skipped.iter().any(|s| s.contains("NOT CUT") && s.contains("groove")), "{skipped:?}");
    }

    #[test]
    fn form_fields_read_and_bad_ones_are_named() {
        let o = Opts::from_options(&json!({"gcode_units": "inch", "gcode_tabs": 2, "gcode_drills": "M0", "gcode_stepover": 50})).unwrap();
        assert!(o.inch && o.tabs == 2 && o.drills == DrillStop::M0 && (o.stepover - 0.5).abs() < 1e-9);
        assert!(Opts::from_options(&json!({"gcode_units": "furlong"})).unwrap_err().contains("mm or inch"));
        assert!(Opts::from_options(&json!({"gcode_feed": 0})).unwrap_err().contains("gcode_feed"));
    }

    #[test]
    #[ignore]
    fn dump_sample() {
        let sheet = json!({"index": 1, "material": "Ply", "thickness": 18.0,
            "parts": [{"id": "Side (L)", "x": 10.0, "y": 10.0, "rotation": 90, "length": 300.0, "width": 600.0}]});
        let (nc, sk) = sheet_nc(&sheet, [1220.0, 810.0], &[panel()], &tools(6.35), &changes()).unwrap();
        std::fs::write("/tmp/sample.nc", nc).unwrap();
        println!("{sk:#?}");
        let circle: Vec<Value> = (0..72).map(|k| {
            let a = k as f64 * std::f64::consts::TAU / 72.0;
            json!([400.0 + 40.0 * a.cos(), 150.0 + 40.0 * a.sin()])
        }).collect();
        let shaped = json!({
            "name": "Shaped", "material": "Ply", "thickness": 18.0, "size": [600.0, 300.0],
            "outline": [[0, 100], [75, 100], [75, 0], [600, 0], [600, 300], [0, 300]],
            "holes": [circle],
            "ops": [{"kind": "pocket", "face": "ref", "center": [150, 200, 0], "depth": 6.0, "through": false,
                     "outline": [[100, 150, 0], [220, 150, 0], [220, 200, 0], [160, 200, 0], [160, 260, 0], [100, 260, 0]]}]
        });
        let sheet = json!({"index": 2, "material": "Ply", "thickness": 18.0,
            "parts": [{"id": "Shaped", "x": 10.0, "y": 10.0, "rotation": 0, "length": 600.0, "width": 300.0}]});
        let (nc, sk) = sheet_nc(&sheet, [1220.0, 810.0], &[shaped], &tools(6.35), &changes()).unwrap();
        std::fs::write("/tmp/shaped.nc", nc).unwrap();
        println!("{sk:#?}");
    }

    #[test]
    fn a_second_bit_is_refused_until_the_change_is_chosen() {
        let e = panel_nc(&panel(), &tools(6.35), &Opts::default()).unwrap_err();
        assert!(e.contains("not written") && e.contains("2 bits") && e.contains("bit changes"), "{e}");
        // one bit: written as it was, with its work offset
        let one = Opts { drills: DrillStop::Skip, ..Opts::default() };
        let (nc, _) = panel_nc(&panel(), &tools(6.35), &one).unwrap();
        assert!(nc.contains("G21\nG54\nG0 Z10\n") && !nc.contains("G43") && !nc.contains("G49"), "{nc}");
        let o = Opts::from_options(&json!({"gcode_work_offset": "G57", "gcode_drills": "skip"})).unwrap();
        assert!(panel_nc(&panel(), &tools(6.35), &o).unwrap().0.contains("\nG57\n"));
        for bad in [json!({"gcode_drills": "m0", "gcode_bit_change": "stored"}), json!({"gcode_drills": "m0", "gcode_bit_change": "measures"}), json!({"gcode_work_offset": "G60"}), json!({"gcode_tool_numbers": "router=1, drill5=1"}), json!({"gcode_tool_numbers": "saw=1"})] {
            assert!(Opts::from_options(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn stored_lengths_go_by_the_tables_numbers_and_lift_after_each_g43() {
        let o = Opts { bit_change: BitChange::Stored, ..Opts::default() };
        let e = panel_nc(&panel(), &tools(6.35), &o).unwrap_err();
        assert!(e.contains("drill5=?") && e.contains("router=?"), "{e}");
        let o = Opts::from_options(&json!({"gcode_bit_change": "stored", "gcode_tool_numbers": "router=7, drill 5.0=12"})).unwrap();
        let (nc, _) = panel_nc(&panel(), &tools(6.35), &o).unwrap();
        assert!(nc.contains("T12 Ø5 mm drill") && nc.contains("T7 "), "{nc}");
        // nothing moves before the first length is in
        let first = nc.find("\nG0 ").unwrap();
        assert!(nc[..first].ends_with("G49\n(Start with T12 Ø5 mm drill loaded, length H12 from the tool table, G54 zero set to match)\nT12 M6\nG43 H12"), "{nc}");
        // after each call the first move is the lift
        for call in ["G43 H12\n", "G43 H7\n"] {
            let after = &nc[nc.find(call).unwrap() + call.len()..];
            assert!(after.starts_with("G0 Z10\n"), "{after}");
        }
        assert!(nc.ends_with("M5\nG49\nG0 X0 Y0\nM30\n"), "{nc}");
    }

    #[test]
    fn rezero_writes_a_program_per_bit_that_any_controller_runs() {
        let o = Opts { bit_change: BitChange::Rezero, drills: DrillStop::M0, ..Opts::default() };
        let (nc, _) = panel_nc(&panel(), &tools(6.35), &o).unwrap();
        let each: Vec<&str> = nc.split(NEXT_FILE).collect();
        assert_eq!(each.len(), 2, "{nc}");
        for part in &each {
            assert!(part.contains("G21\nG54\nG0 Z10\n(Start with T") && part.ends_with("M30\n"), "{part}");
            assert!(part.contains("set Z0 on top of the stock in G54"), "{part}");
            assert!(!part.contains("M6") && !part.contains("M0\n") && !part.contains("G43"), "{part}");
        }
        assert!(each[0].contains("drill") && !each[1].contains("drill"), "{nc}");
        // with M6 drilling each program still calls its bit before it goes over the work
        let (nc, _) = panel_nc(&panel(), &tools(6.35), &Opts { drills: DrillStop::M6, ..o }).unwrap();
        for part in nc.split(NEXT_FILE) {
            assert!(part.find(" M6\n").unwrap() < part.find("G0 X").unwrap(), "{part}");
        }
    }

    #[test]
    fn a_round_hole_too_big_to_drill_is_cut_round_its_edge_with_the_skin() {
        let big = |dia: f64| {
            let mut p = panel();
            p["holes"] = json!([]);
            p["ops"] = json!([{"kind": "bore", "face": "ref", "center": [300.0, 150.0, 0], "diameter": dia,
                "depth": 18.0, "through": true}]);
            p
        };
        let t = Tooling { onion: onion(), ..tools(6.35) };
        let o = changes();
        let (nc, skipped) = sheet_nc(&side_sheet(), [1220.0, 810.0], &[big(200.0)], &t, &o).unwrap();
        assert!(values(&nc, 'Z').iter().all(|z| *z >= -17.5 - 1e-9), "{nc}");
        assert!(!skipped.iter().any(|s| s.starts_with(crate::cix::LOOSE)), "{skipped:?}");
        // nothing is cut near the middle of the hole (sheet 310, 160): only round its edge
        let mut x = f64::NAN;
        for l in nc.lines().filter(|l| !l.starts_with('(')) {
            let (mut y, word) = (f64::NAN, |w: &str, c: char| w.strip_prefix(c).and_then(|v| v.parse::<f64>().ok()));
            for w in l.split(' ') {
                x = word(w, 'X').unwrap_or(x);
                y = word(w, 'Y').unwrap_or(y);
            }
            assert!((x - 310.0).hypot(y - 160.0) > 90.0 || y.is_nan(), "{l}");
        }
        // no skin and no tabs: it comes loose, and is listed
        let loose = Opts { tabs: 0, ..changes() };
        let (_, skipped) = sheet_nc(&side_sheet(), [1220.0, 810.0], &[big(200.0)], &tools(6.35), &loose).unwrap();
        assert_eq!(skipped.iter().filter(|s| s.starts_with(crate::cix::LOOSE)).count(), 1, "{skipped:?}");
        // tabs hold it
        let held = Opts { tabs: 4, tab_height: 3.0, tab_length: 10.0, ..changes() };
        let (_, skipped) = sheet_nc(&side_sheet(), [1220.0, 810.0], &[big(200.0)], &tools(6.35), &held).unwrap();
        assert!(!skipped.iter().any(|s| s.starts_with(crate::cix::LOOSE)), "{skipped:?}");
        // a 35 mm cup is cut as before
        let mut alone = big(35.0);
        alone["ops"][0]["through"] = json!(true);
        assert!(crate::cix::big_hole(&alone["ops"][0], &t).is_none());
    }
}
