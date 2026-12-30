//! Biesse CIX (CID3 REL=5.0) files from laid-flat panels, for the CIX exporter plugin
//! (`cix-export/`). Plain Rust over flatten's JSON, so `cargo test` covers it.
//!
//! Written to match CIX files that have cut parts on the shop's Rover (the `TESTOUT_0nN.cix`
//! samples, 2026-12-18):
//! - header `BEGIN ID CID3 / REL=5.0` and `MAINDATA` with LPX/LPY/LPZ, FCN=1 (mm), `ORLST="5"`;
//! - every macro on corner `CRN="2"`; with that origin and corner the machine's X/Y is a true top
//!   view (ORLST 1 / CRN 1 mirrored it: outlines were cut on the inside);
//! - no `GEO` block;
//! - bores are native `BG` macros, `DP` the depth into the panel; a through bore goes 0.1 below;
//! - routing is `ROUT` with `TNM` naming the tool, `AZ=90`, `DP=-12.7` (the path starts 12.7
//!   above the top face) and the depth carried by each `LINE_EP`'s `ZE`, a change in depth: a
//!   closed path ramps down along its longest side to its middle, goes round, runs on one tool
//!   width and ramps back up; a through rout goes 0.127 below the panel;
//! - `CRC` 1 = tool left of the path, 2 = tool right (outline counter-clockwise with 2);
//! - the program ends after the last macro: no TP0, no M-code.
//!
//! Saw grooves (not yet cut on the machine; check them in bSolid): with a saw blade named, a
//! straight top-face groove that runs edge to edge is cut with the blade, in passes side by side
//! when it is wider than the kerf. Each pass is a `GEO` line along the blade's middle at the top
//! face (`START_POINT`, one flat `LINE_EP`, `ENDPATH`) and a `CUT_GEO` naming it by `GID`, `DP`
//! the depth, `TNM` the blade, `TH` its diameter: the macro set Autodesk's Biesse CIX post writes
//! for a saw, with the depth carried by `DP` as the Rover's own `BG` and `ROUT` carry it.
//!
//! Edge (horizontal) bores and cuts on the underside are left out and listed, not written.
//!
//! Panel coordinates are flatten's: x along the long side, y across, origin at the box corner,
//! z from the top face down. A `flipped` panel already has its back face up. On a sheet, a part's
//! points go through `nest::to_sheet` with the placement `nest` made.

use crate::carve;
use crate::nest;
use serde_json::Value;
use std::fmt::Write as _;

type P2 = [f64; 2];

/// The corner every macro measures from, and the origin the program runs on.
const CRN: &str = "2";
const ORIGIN: &str = "5";
/// How far above the top face a rout starts (its `DP`), mm.
const CLEAR: f64 = 12.7;
/// How far below the panel a through rout and a through bore go, mm.
const ROUT_THROUGH: f64 = 0.127;
const BORE_THROUGH: f64 = 0.1;
/// How far a V cut runs past each end of its edge where there is room, mm (1 in, as the shop's own
/// mitre programs do), so the bit goes in and comes out clear of the corners.
const V_RUN: f64 = 25.4;
/// How far a folding head's centre runs past each end of its fold where there is room, mm. At the
/// end of the fold it is at full depth already, so less only leaves less room to come up in.
const FOLD_RUN: f64 = 50.0;
/// What the folding head's cuts are, said in the report.
const HEAD_UNPROVEN: &str = "UNPROVEN: the folding head's cuts follow a shop's own program reported to cut well in 19 mm board, but no \
file written by this post has been cut yet. That program only folds along the sheet's length: watch a fold that runs across it. Simulate it, then \
fold a scrap of the same board and set Folding head stops above bottom from it.";
/// The same for the saw and the folding head together.
const SAW_UNPROVEN: &str = "UNPROVEN: the tilted saw cuts and the folding head's cut follow a shop's own program for 19 mm board, \
but no file written by this post has been cut yet. That program only folds along the sheet's length: watch a fold that runs across it. Simulate it, then \
fold a scrap of the same board and set Folding head stops above bottom from it.";
/// The tilted saw cuts, against the V the folding head finishes: each stops `SAW_ABOVE` higher than
/// the head's tip, and keeps `SAW_OFF` off the V's side, measured level. With the 0.1 skin of the
/// program they come from, that is its 1.5 above the bottom and its line 0.5 beside the fold.
const SAW_ABOVE: f64 = 1.4;
const SAW_OFF: f64 = 0.4;

/// `CRC` values: cutter compensation.
const CRC_LEFT: u32 = 1;
const CRC_RIGHT: u32 = 2;

/// The tools the writer cuts with: see `crate::tooling`. Kept under its old name here.
pub use crate::tooling::{parse_bore_map, parse_tools, Tooling as Opts};
use crate::tooling::Skin;

/// Where a part's points go: as they are (a panel file), or onto a sheet.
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

/// A placement from `nest`'s JSON (`id`, `x`, `y`, `rotation`, `length`, `width`, `origin`).
pub(crate) fn placement(v: &Value) -> Option<nest::Placement> {
    Some(nest::Placement {
        id: v["id"].as_str()?.to_string(),
        x: v["x"].as_f64()?,
        y: v["y"].as_f64()?,
        rotation: v["rotation"].as_u64()? as u32,
        length: v["length"].as_f64()?,
        width: v["width"].as_f64()?,
        origin: pt(&v["origin"]).unwrap_or([0.0, 0.0]),
    })
}

fn num(v: f64) -> String {
    let v = if v.abs() < 5e-5 { 0.0 } else { v };
    format!("{v:.4}")
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

pub(crate) fn pt(v: &Value) -> Option<P2> {
    Some([v[0].as_f64()?, v[1].as_f64()?])
}

pub(crate) fn pts(v: &Value) -> Vec<P2> {
    v.as_array().into_iter().flatten().filter_map(pt).collect()
}

/// Twice the signed area: positive when counter-clockwise.
/// A pocket's raised shapes, where they lie on the sheet.
fn islands(op: &Value, place: Place) -> Vec<Vec<P2>> {
    op["islands"].as_array().into_iter().flatten().map(|r| pts(r).into_iter().map(|p| place.map(p)).collect()).collect()
}

pub(crate) fn area2(p: &[P2]) -> f64 {
    (0..p.len()).map(|i| {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        a[0] * b[1] - b[0] * a[1]
    }).sum()
}

/// The outline is just its box (nothing to route when the panel is cut to size).
/// A part's area, mm²: its outline's, or its box's when it has none.
pub(crate) fn part_area(panel: &Value) -> f64 {
    let o = pts(&panel["outline"]);
    if o.len() >= 3 {
        return area2(&o).abs() / 2.0;
    }
    pt(&panel["size"]).map_or(0.0, |s| s[0] * s[1])
}

pub(crate) fn is_box(outline: &[P2], size: P2) -> bool {
    let corners = [[0.0, 0.0], [size[0], 0.0], [size[0], size[1]], [0.0, size[1]]];
    outline.len() == 4
        && corners.iter().all(|c| outline.iter().any(|p| (p[0] - c[0]).abs() < 0.01 && (p[1] - c[1]).abs() < 0.01))
}

/// Builds one CIX file.
struct Writer {
    out: String,
    id: u32,
    /// Router pass depth and drill peck depth, mm (0: one pass, one plunge): written as the
    /// macros' own `VTR` (number of vertical passes), so the machine steps down itself.
    pass_depth: f64,
    peck_depth: f64,
    /// Whether marker lines name each kind of cut (the cut path view only).
    marks: bool,
    /// The closed rout being written is a circle: it ramps round it.
    ring: bool,
    /// Where open routs too short to ramp into were left out.
    short: Vec<P2>,
}

/// How many passes of at most `step` take `depth`: 1 when `step` is 0.
fn passes(depth: f64, step: f64) -> u32 {
    if step <= 0.0 || depth <= step + 1e-6 {
        1
    } else {
        (depth / step - 1e-6).ceil() as u32
    }
}

impl Writer {
    fn new(lpx: f64, lpy: f64, lpz: f64, material: &str) -> Self {
        let mut out = String::new();
        out.push_str("BEGIN ID CID3\n  REL=5.0\nEND ID\n");
        out.push_str("BEGIN MAINDATA\n");
        let _ = writeln!(out, "        LPX={}", num(lpx));
        let _ = writeln!(out, "        LPY={}", num(lpy));
        let _ = writeln!(out, "        LPZ={}", num(lpz));
        let _ = writeln!(out, "        MATERIAL={}", quoted(material));
        out.push_str("        FCN=1.0000\n");
        let _ = writeln!(out, "        ORLST={}", quoted(ORIGIN));
        out.push_str("        SIMMETRY=0\n        UNIQUE=1\nEND MAINDATA\n\n\n");
        Writer { out, id: 1000, pass_depth: 0.0, peck_depth: 0.0, marks: false, ring: false, short: Vec::new() }
    }

    /// Takes the router pass and drill peck depths from the tooling.
    fn steps(&mut self, opts: &Opts) {
        self.pass_depth = opts.pass_depth;
        self.peck_depth = opts.peck_depth;
        self.marks = opts.marks;
    }

    fn mark(&mut self, kind: &str) {
        if self.marks {
            let _ = writeln!(self.out, "{}{kind}", crate::view::MARK);
        }
    }

    fn next_id(&mut self) -> String {
        self.id += 1;
        format!("P{}", self.id)
    }

    fn mac(&mut self, name: &str, params: &[(&str, String)]) {
        let _ = write!(self.out, "BEGIN MACRO\n        NAME={name}\n");
        for (k, v) in params {
            let _ = writeln!(self.out, "        PARAM,NAME={k},VALUE={v}");
        }
        self.out.push_str("END MACRO\n\n");
    }

    /// `START_POINT` with the rout's own id, a `LINE_EP` to each `(point, change in depth)`,
    /// `ENDPATH`.
    fn path(&mut self, id: &str, start: P2, moves: &[(P2, f64)]) {
        self.mac("START_POINT", &[("ID", quoted(id)), ("X", num(start[0])), ("Y", num(start[1]))]);
        for (e, dz) in moves {
            let id = self.next_id();
            self.mac("LINE_EP", &[("ID", quoted(&id)), ("XE", num(e[0])), ("YE", num(e[1])), ("ZE", num(*dz))]);
        }
        let id = self.next_id();
        self.mac("ENDPATH", &[("ID", quoted(&id))]);
    }

    fn bore(&mut self, at: P2, dia: f64, depth: f64, through: bool) {
        let id = self.next_id();
        let depth = if through { depth + BORE_THROUGH } else { depth };
        let mut params = vec![
            ("CRN", quoted(CRN)), ("X", num(at[0])), ("Y", num(at[1])), ("Z", num(0.0)),
            ("DIA", num(dia)), ("ID", quoted(&id)), ("DP", num(depth)), ("SIDE", "0".into()),
            ("TTP", "0".into()), ("DX", "0".into()), ("DY", "0".into()), ("R", "0".into()),
            ("TCL", "0".into()), ("THR", "NO".into()),
        ];
        let n = passes(depth, self.peck_depth);
        if n > 1 {
            params.push(("VTR", n.to_string()));
        }
        self.mac("BG", &params);
    }

    #[allow(clippy::too_many_arguments)]
    /// A routed path `depth` deep (0.127 more when `through`) with the tool on side `crc`
    /// (0: on the line), ramped in and out as `ramped` lays it out.
    fn rout(&mut self, p: &[P2], closed: bool, depth: f64, through: bool, crc: u32, tool: &str, dia: f64) {
        if p.len() < 2 {
            return;
        }
        if !closed && p.windows(2).map(|w| len2d(w[0], w[1])).sum::<f64>() < RAMP_MIN {
            self.short.push(p[0]);
            return;
        }
        let depth = if through { depth + ROUT_THROUGH } else { depth };
        let vtr = passes(depth, self.pass_depth);
        let (start, moves, dp) = if closed && self.ring { ramped_ring(p, depth, dia) } else { ramped(p, closed, depth, dia) };
        let id = self.next_id();
        let mut params = vec![
            ("ID", quoted(&id)), ("CRN", quoted(CRN)), ("SIDE", "0".into()), ("DIA", num(dia)),
            ("AZ", "90".into()),
        ];
        if !tool.is_empty() {
            params.push(("TNM", quoted(tool)));
        }
        params.extend([
            ("CRC", crc.to_string()), ("TCL", "1".into()), ("BFC", "YES".into()), ("DP", num(dp)),
            ("TIN", "0".into()), ("AIN", "0".into()), ("DIN", "0".into()),
            ("TOU", "0".into()), ("AOU", "0".into()), ("DOU", "0".into()),
            ("OPT", "0".into()), ("TTP", "100".into()), ("THR", "NO".into()),
            ("SHP", "12".into()), ("SHT", "0".into()),
        ]);
        if vtr > 1 {
            params.push(("VTR", vtr.to_string()));
        }
        self.mac("ROUT", &params);
        self.path(&id, start, &moves);
    }
}

impl Writer {
    /// A V-bit run through `p` (x, y, depth under the top face), on the line: it enters at the
    /// first point's depth, and each `LINE_EP`'s `ZE` is the change in depth.
    fn trace(&mut self, p: &[carve::P3], tool: &str, dia: f64) {
        if p.len() < 2 {
            return;
        }
        let p = &*eased(p);
        // never DP=0: the Rover does not take it as "at the face"
        let start = p[0][2].max(0.02);
        let mut at = start;
        let moves: Vec<(P2, f64)> = p[1..]
            .iter()
            .map(|q| {
                let dz = q[2] - at;
                at = q[2];
                ([q[0], q[1]], dz)
            })
            .collect();
        let id = self.next_id();
        let mut params = vec![
            ("ID", quoted(&id)), ("CRN", quoted(CRN)), ("SIDE", "0".into()), ("DIA", num(dia)),
            ("AZ", "90".into()),
        ];
        if !tool.is_empty() {
            params.push(("TNM", quoted(tool)));
        }
        params.extend([
            ("CRC", "0".into()), ("TCL", "1".into()), ("BFC", "YES".into()), ("DP", num(start)),
            ("TIN", "0".into()), ("AIN", "0".into()), ("DIN", "0".into()),
            ("TOU", "0".into()), ("AOU", "0".into()), ("DOU", "0".into()),
            ("OPT", "0".into()), ("TTP", "100".into()), ("THR", "NO".into()),
            ("SHP", "12".into()), ("SHT", "0".into()),
        ]);
        self.mac("ROUT", &params);
        self.path(&id, [p[0][0], p[0][1]], &moves);
    }

    /// The same runs as ISO lines inside the CIX (Z0 the top face, down negative), after the
    /// first as a `ROUT`, which is what loads the tool and starts the spindle.
    fn trace_iso(&mut self, runs: &[Vec<carve::P3>], tool: &str, dia: f64, feed: f64) {
        let Some((first, rest)) = runs.split_first() else { return };
        self.trace(first, tool, dia);
        if rest.is_empty() {
            return;
        }
        let mut lines = vec!["G179".to_string(), format!("G00 Z{}", num(CLEAR))];
        for run in rest {
            let run = eased(run);
            lines.push(format!("G00 X{} Y{}", num(run[0][0]), num(run[0][1])));
            lines.push(format!("G01 Z{} F{}", num(-run[0][2]), num((feed / 4.0).round())));
            lines.extend(run[1..].iter().map(|q| format!("G01 X{} Y{} Z{} F{}", num(q[0]), num(q[1]), num(-q[2]), num(feed))));
            lines.push(format!("G00 Z{}", num(CLEAR)));
        }
        for line in lines {
            self.mac("ISO", &[("ISO", quoted(&line))]);
        }
    }

    /// A line from `a` to `b` at the top face as a `GEO`, which cuts nothing by itself. Returns its ID.
    fn geo_line(&mut self, a: P2, b: P2) -> String {
        self.geo_line_at(a, b, 0.0, false)
    }

    /// `geo_line`, `z` below the top face, and run from `b` to `a` when `back`.
    fn geo_line_at(&mut self, a: P2, b: P2, z: f64, back: bool) -> String {
        let gid = self.next_id();
        self.mac("GEO", &[
            ("ID", quoted(&gid)), ("SIDE", "0".into()), ("CRN", quoted(CRN)), ("DP", "0".into()),
            ("RTY", "rpNO".into()), ("NRP", "0".into()), ("DX", "0".into()), ("DY", "0".into()),
            ("RV", if back { "YES" } else { "NO" }.into()), ("COW", "NO".into()),
        ]);
        self.mac("START_POINT", &[("X", num(a[0])), ("Y", num(a[1])), ("Z", num(0.0))]);
        let id = self.next_id();
        self.mac("LINE_EP", &[
            ("ID", quoted(&id)), ("XE", num(b[0])), ("YE", num(b[1])), ("ZS", num(z)), ("ZE", num(0.0)),
        ]);
        let id = self.next_id();
        self.mac("ENDPATH", &[("ID", quoted(&id))]);
        gid
    }

    /// One straight saw pass from `a` to `b` (the blade's middle), `depth` into the top face:
    /// a `GEO` line and the `CUT_GEO` that cuts along it.
    fn saw(&mut self, a: P2, b: P2, depth: f64, tool: &str, dia: f64) {
        let gid = self.geo_line(a, b);
        let id = self.next_id();
        let mut params = vec![
            ("ID", quoted(&id)), ("GID", quoted(&gid)), ("SIL", quoted("")), ("Z", num(0.0)),
            ("DP", num(depth)), ("TH", num(dia)), ("THR", "0".into()), ("TTK", "0".into()),
            ("CRC", "0".into()), ("RV", "NO".into()), ("CKA", "azrNO".into()), ("AZ", "0".into()),
            ("OPT", "1".into()), ("RSP", "0".into()), ("IOS", "0".into()), ("WSP", "0".into()),
            ("DSP", "0".into()), ("OVM", "0".into()), ("DIN", "0".into()), ("DOU", "0".into()),
            ("TOS", "1".into()), ("VTR", "1".into()), ("GIP", "1".into()),
        ];
        if !tool.is_empty() {
            params.push(("TNM", quoted(tool)));
        }
        params.extend([
            ("SPI", quoted("")), ("BFC", "0".into()), ("SHP", "0".into()), ("BRC", "0".into()),
            ("BDR", "1".into()), ("PRV", "1".into()), ("NRV", "0".into()), ("DVR", "0".into()),
            ("KDT", "0".into()),
        ]);
        self.mac("CUT_GEO", &params);
    }
}

impl Writer {
    /// One fold from `a` to `b` with the folding head, its tip `left` above the panel's bottom: a
    /// `GEO` line and a `CUT_GEO`, parameter for parameter as in the shop's own program (`BTT`, `SHP`
    /// and the approach feeds are kept as they are there).
    fn fold_head(&mut self, a: P2, b: P2, left: f64, head: &crate::tooling::FoldHead) {
        let gid = self.geo_line(a, b);
        let id = self.next_id();
        self.mac("CUT_GEO", &[
            ("LAY", quoted("Layer 0")), ("ID", quoted(&id)), ("GID", quoted(&gid)), ("SIL", quoted("")), ("Z", "0".into()),
            ("DP", format!("LPZ-{}", num_short(left))), ("TNM", quoted(&head.tool)), ("THR", "NO".into()), ("RV", "NO".into()),
            ("TTK", num_short(head.width)), ("BTT", "0.1".into()), ("OVM", "0".into()), ("CRC", "0".into()), ("AZ", "0".into()),
            ("VTR", head.passes.to_string()), ("DVR", "0".into()), ("BDR", "YES".into()), ("PRV", "1".into()), ("NRV", "0".into()),
            ("DIN", "0".into()), ("DOU", "0".into()), ("OPT", "NO".into()), ("TOS", "YES".into()),
            ("RSP", num_short(head.rpm)), ("IOS", "7500".into()), ("WSP", num_short(head.feed)), ("DSP", "5000".into()),
            ("SPI", quoted("")), ("SHP", "16".into()),
        ]);
    }
}

impl Writer {
    /// A `CUT_GEO` along the line `gid`, parameter for parameter as in the shop's saw and folding
    /// head program. Its zero feeds and speeds are the tool table's own.
    fn fold_cut(&mut self, gid: &str, depth: String, tool: &str, crc: u32, tilt: u32, shp: u32) {
        let id = self.next_id();
        let zero = || "0".to_string();
        self.mac("CUT_GEO", &[
            ("LAY", quoted("Layer 0")), ("ID", quoted(&id)), ("GID", quoted(gid)), ("SIL", quoted("")), ("Z", zero()),
            ("DP", depth), ("TH", zero()), ("THR", zero()), ("TTK", zero()), ("CRC", crc.to_string()), ("RV", zero()),
            ("CKA", "2".into()), ("AZ", tilt.to_string()), ("OPT", "1".into()), ("RSP", zero()), ("IOS", zero()), ("WSP", zero()),
            ("DSP", zero()), ("OVM", zero()), ("DIN", zero()), ("DOU", zero()), ("TOS", "1".into()), ("VTR", "1".into()),
            ("GIP", "1".into()), ("TNM", quoted(tool)), ("SPI", quoted("")), ("BFC", zero()), ("SHT", zero()), ("SHP", shp.to_string()),
            ("SHD", zero()), ("BRC", zero()), ("BDR", zero()), ("PRV", "1".into()), ("NRV", zero()), ("DVR", zero()), ("KDT", zero()),
            ("COPRES", zero()), ("RMD", zero()), ("BTT", "0.1".into()),
        ]);
    }

    /// The two saw cuts of a fold from `a` to `b` in a board `t` thick, the blade tilted 45° to each
    /// side of it. Each runs with the fold line on its right: the line it follows is where the
    /// blade's outer face would meet the bottom of the board, `left + SAW_OFF` to the left of the fold.
    fn fold_saw(&mut self, a: P2, b: P2, left: f64, t: f64, tool: &str) {
        let u = unit2([b[0] - a[0], b[1] - a[1]]);
        let off = left + SAW_OFF;
        for back in [true, false] {
            let k = if back { off } else { -off };
            let [p, q] = [a, b].map(|p| [p[0] + u[1] * k, p[1] - u[0] * k]);
            let gid = self.geo_line_at(p, q, t, back);
            self.fold_cut(&gid, num_short(-(left + SAW_ABOVE)), tool, CRC_LEFT, 45, 12);
        }
    }
}

/// A folding head's cut kept until every saw cut on the sheet is made: its line, and the skin.
struct HeadCut(P2, P2, f64);

/// How far a blade `dia` across, cutting `depth` deep, cuts past its centre at the top face.
pub(crate) fn saw_run_out(dia: f64, depth: f64) -> f64 {
    let r = dia / 2.0;
    let d = depth.min(r);
    (r * r - (r - d) * (r - d)).max(0.0).sqrt()
}

/// The deepest cut the saw is given, as a share of its diameter (the arbor and flange need the rest).
const SAW_MAX_DEPTH: f64 = 0.35;
/// Where a bent part's kerfs are, in a line said once for them all.
pub(crate) const KERFS: &str = "its bending kerfs";

/// The widest groove the saw is given, in kerfs: wider ones are cleared faster by a router.
const SAW_MAX_KERFS: f64 = 4.0;

fn along(a: P2, b: P2, d: f64) -> P2 {
    let u = unit2([b[0] - a[0], b[1] - a[1]]);
    [a[0] + u[0] * d, a[1] + u[1] * d]
}

fn len2d(a: P2, b: P2) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// The shortest open rout that can be ramped into, mm: a shorter one is left out and listed.
const RAMP_MIN: f64 = 1.0;

/// How a rout `depth` deep runs, as the Rover's own programs do: it starts `CLEAR` above the top
/// face (`DP`) and each move changes the depth by its `ZE`. Returns the start, the moves and `DP`.
/// No move goes down steeper than 1:2, however short the path's sides are.
/// - closed: down a ramp onto the middle of the longest side, round, on past the middle by one
///   tool width, and up the same ramp; a longest side too short for that ramps round the ring;
/// - open (always on the line, `CRC` 0): down a ramp along the first segment and back to the start,
///   along the path, and up a ramp back along the last segment; an end segment too short for that
///   ramps out along the path and back, as often as it takes.
fn ramped(p: &[P2], closed: bool, depth: f64, dia: f64) -> (P2, Vec<(P2, f64)>, f64) {
    let h = depth + CLEAR;
    if closed {
        let n = p.len();
        let i = (0..n).max_by(|&a, &b| len2d(p[a], p[(a + 1) % n]).total_cmp(&len2d(p[b], p[(b + 1) % n]))).unwrap();
        let (a, b) = (p[i], p[(i + 1) % n]);
        let half = len2d(a, b) / 2.0;
        let mid = along(a, b, half);
        let over = dia.min(half / 2.0).max(0.0);
        if half - over < 2.0 * h {
            // the ring from a ramp's length before that middle, so it is at depth on it
            let mut ring = vec![mid];
            ring.extend((1..=n).map(|k| p[(i + k) % n]));
            let total: f64 = (0..ring.len()).map(|k| len2d(ring[k], ring[(k + 1) % ring.len()])).sum();
            let back = (2.0 * h) % total;
            let mut at = total;
            for k in (0..ring.len()).rev() {
                let (from, to) = (ring[k], ring[(k + 1) % ring.len()]);
                let l = len2d(from, to);
                at -= l;
                if at <= total - back + 1e-9 {
                    let start = along(from, to, total - back - at);
                    let mut turned = vec![start];
                    turned.extend((1..=ring.len()).map(|j| ring[(k + j) % ring.len()]));
                    return ramped_ring(&turned, depth, dia);
                }
            }
            return ramped_ring(&ring, depth, dia);
        }
        let ramp = 2.0 * h;
        let mut moves = vec![(mid, h)];
        // round from the side's end back to its start
        moves.extend((1..=n).map(|k| (p[(i + k) % n], 0.0)));
        moves.push((mid, 0.0));
        if over > 0.0 {
            moves.push((along(a, b, half + over), 0.0));
        }
        moves.push((along(a, b, half + over + ramp), -h));
        return (along(a, b, half - ramp), moves, -CLEAR);
    }
    let last = p.len() - 1;
    let full = 2.0 * h;
    let mut moves = if len2d(p[0], p[1]) >= full {
        vec![(along(p[0], p[1], full), h), (p[0], 0.0)]
    } else {
        out_and_back(p, h)
    };
    moves.extend(p[1..].iter().map(|&e| (e, 0.0)));
    if len2d(p[last - 1], p[last]) >= full {
        moves.push((along(p[last], p[last - 1], full), -h));
    } else {
        let back: Vec<P2> = p.iter().rev().copied().collect();
        moves.extend(out_and_back(&back, h).into_iter().map(|(q, z)| (q, -z)));
    }
    (p[0], moves, -CLEAR)
}

/// The moves that go `h` down from `p[0]` and end on it: out along the path and back, often enough
/// that the whole way is at least `2 h`.
fn out_and_back(p: &[P2], h: f64) -> Vec<(P2, f64)> {
    let total: f64 = p.windows(2).map(|w| len2d(w[0], w[1])).sum();
    let l = (2.0 * h).min(total);
    let reps = (h / l).ceil().max(1.0) as usize;
    let mut out = vec![p[0]];
    let mut at = 0.0;
    for w in p.windows(2) {
        let d = len2d(w[0], w[1]);
        if at + d >= l {
            out.push(along(w[0], w[1], l - at));
            break;
        }
        out.push(w[1]);
        at += d;
    }
    let way = 2.0 * l * reps as f64;
    let mut moves = Vec::new();
    for _ in 0..reps {
        for i in 1..out.len() {
            moves.push((out[i], h * len2d(out[i - 1], out[i]) / way));
        }
        for i in (0..out.len() - 1).rev() {
            moves.push((out[i], h * len2d(out[i + 1], out[i]) / way));
        }
    }
    moves
}

/// A rout round a ring too short-sided to ramp along one side: down a 1:2 ramp round the ring
/// from `p[0]`, once round at depth from there, on by one tool width and up as gently.
fn ramped_ring(p: &[P2], depth: f64, dia: f64) -> (P2, Vec<(P2, f64)>, f64) {
    let h = depth + CLEAR;
    let n = p.len();
    let total: f64 = (0..n).map(|i| len2d(p[i], p[(i + 1) % n])).sum();
    // longer than the ring on a small one: it goes round more than once
    let ramp = 2.0 * h;
    let over = dia.min(total / 4.0);
    // the moves along the ring from `from` to `to` mm, each with its share of `dz`
    let walk = |from: f64, to: f64, dz: f64| {
        let mut moves: Vec<(P2, f64)> = Vec::new();
        let (mut at, mut i) = (0.0, 0);
        while at < to - 1e-9 {
            let (a, b) = (p[i % n], p[(i + 1) % n]);
            let l = len2d(a, b);
            let (s, e) = (from.max(at), to.min(at + l));
            if e - s > 1e-9 {
                moves.push((along(a, b, e - at), dz * (e - s) / (to - from)));
            }
            at += l;
            i += 1;
        }
        moves
    };
    let mut moves = walk(0.0, ramp, h);
    moves.extend(walk(ramp, ramp + total + over, 0.0));
    moves.extend(walk(ramp + total + over, 2.0 * ramp + total + over, -h));
    (p[0], moves, -CLEAR)
}

/// A V-bit run that starts deep, led into: from the face down a 1:2 ramp out along the run and
/// back, never deeper than the run itself goes there, so nothing outside the drawn shape is cut.
/// A run that starts shallow, or a dot (whose plunge is the cut), is left as it is.
fn eased(run: &[carve::P3]) -> std::borrow::Cow<'_, [carve::P3]> {
    let d = run.first().map_or(0.0, |p| p[2]);
    let total: f64 = run.windows(2).map(|w| len2d([w[0][0], w[0][1]], [w[1][0], w[1][1]])).sum();
    if d <= 0.5 || total < 0.5 {
        return run.into();
    }
    let l = d.min(total);
    let reps = (d / l).ceil().max(1.0) as usize;
    // out along the run for `l`, in steps of no more than 1 mm so its depth is followed closely
    let mut out = vec![run[0]];
    let mut at = 0.0;
    for w in run.windows(2) {
        let len = len2d([w[0][0], w[0][1]], [w[1][0], w[1][1]]);
        let end = len.min(l - at);
        let steps = end.ceil().max(1.0) as usize;
        for k in 1..=steps {
            let f = end * k as f64 / steps as f64 / len.max(1e-9);
            out.push([0, 1, 2].map(|j| w[0][j] + (w[1][j] - w[0][j]) * f));
        }
        at += len;
        if at >= l - 1e-9 {
            break;
        }
    }
    let way = 2.0 * l * reps as f64;
    let mut gone = 0.0;
    let mut here = run[0];
    let mut led = vec![[run[0][0], run[0][1], 0.02]];
    for _ in 0..reps {
        for &q in out[1..].iter().chain(out[..out.len() - 1].iter().rev()) {
            gone += len2d([here[0], here[1]], [q[0], q[1]]);
            here = q;
            led.push([q[0], q[1], q[2].min(d * gone / way).max(0.02)]);
        }
    }
    // the last of the lead is back on the first point: down to its depth, then the run
    if (led[led.len() - 1][2] - d).abs() > 1e-6 {
        led.push(run[0]);
    }
    led.extend_from_slice(&run[1..]);
    led.into()
}

/// The order a sheet's inside cuts run in, as Cabinet Vision programs have it: every
/// hole first, then every groove a smaller bit or the saw cuts, then the main router's work. So the
/// machine goes to each once, not part by part.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    Drill,
    Grooves,
    Route,
}

const STEPS: [Step; 3] = [Step::Drill, Step::Grooves, Step::Route];

/// What one panel adds to a file: its cuts, mapped by `place`, and what was left out.
struct Cuts<'a> {
    w: &'a mut Writer,
    opts: &'a Opts,
    skipped: Vec<String>,
    /// Bore diameters drilled with another bit: (model, machine), once each per file.
    mapped: Vec<(f64, f64)>,
    /// Through routs that left an onion skin, for the cleanup pass: (path, crc, board).
    cleanup: Vec<(Vec<P2>, u32, f64, bool)>,
}

impl Cuts<'_> {
    /// The router for a groove `width` wide: the largest named one no wider than it.
    /// The smallest router there is.
    fn fine_tool(&self) -> (String, f64) {
        std::iter::once((self.opts.router_tool.clone(), self.opts.router_dia))
            .chain(self.opts.groove_tools.iter().cloned())
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or_default()
    }

    fn groove_tool(&self, width: f64) -> Option<(String, f64)> {
        std::iter::once((self.opts.router_tool.clone(), self.opts.router_dia))
            .chain(self.opts.groove_tools.iter().cloned())
            .filter(|(_, d)| *d <= width + 0.01)
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// Cuts a straight groove (centre line `a`-`b`, `width` wide, `depth` deep) with the saw
    /// when one is named and the groove suits it: it runs edge to edge, is no narrower than the
    /// kerf and no wider than `SAW_MAX_KERFS` of them, is not through, and its cut, run out past
    /// each end, keeps off every other part (`others`). Returns whether it was sawn; when a saw
    /// is named but the groove cannot be sawn, says why (the caller routes it).
    #[allow(clippy::too_many_arguments)]
    fn saw_groove(&mut self, name: &str, a: P2, b: P2, width: f64, depth: f64, through: bool, size: Option<P2>,
                  outline: &[P2], place: Place, at: P2, others: &[Vec<P2>], kerfs: bool) -> bool {
        let o = self.opts;
        if o.saw_tool.is_empty() || through {
            return false;
        }
        let (kerf, dia) = (o.saw_kerf, o.saw_dia);
        let at = if kerfs { KERFS.to_string() } else { fmt_pt(place.map(at)) };
        let mut why = |s: String| self.skipped.push(format!("ROUTED, NOT SAWN  {name}: groove at {at}: {s}"));
        if size.is_none() || trim_ends(a, b, kerf, size, outline).2 {
            why("it stops inside the panel".into());
            return false;
        }
        if width < kerf - 0.01 {
            why(format!("{} wide, narrower than the {} kerf", num_short(width), num_short(kerf)));
            return false;
        }
        if width > SAW_MAX_KERFS * kerf + 0.01 {
            // a wide dado is a router's job: no note needed
            return false;
        }
        if depth > SAW_MAX_DEPTH * dia {
            why(format!("{} deep is too deep for a Ø{} blade", num_short(depth), num_short(dia)));
            return false;
        }
        let run = saw_run_out(dia, depth);
        let passes: Vec<(P2, P2)> = groove_passes(a, b, width, kerf).into_iter().map(|(p, q)| (place.map(p), place.map(q))).collect();
        let reaches = passes.iter().any(|&(p, q)| {
            let seg = [along(q, p, len2d(p, q) + run), along(p, q, len2d(p, q) + run)];
            others.iter().any(|other| poly_near_segment(other, seg, kerf / 2.0))
        });
        if reaches {
            why(format!(
                "the blade's cut runs {} mm out past its ends and would reach a neighbouring part",
                num_short(run)
            ));
            return false;
        }
        let tool = o.saw_tool.clone();
        for (p, q) in passes {
            self.w.saw(p, q, depth, &tool, dia);
        }
        true
    }

    /// The V cut along each mitred end whose long face lies underneath, before any outline, while
    /// the sheet still holds every part: the tip runs `v_extra` below the board, moved out by as
    /// much as that widens the cut, so the mitre meets the long face's edge. It runs up to `V_RUN` past each corner. A mitre that cannot be V-cut is listed and its end
    /// stays square.
    fn vcuts(&mut self, panel: &Value, place: Place, others: &[Vec<P2>]) {
        let name = panel["name"].as_str().unwrap_or("?");
        let t = panel["thickness"].as_f64().unwrap_or(0.0);
        let own = pts(&panel["outline"]);
        let mut cut = 0.0;
        for op in panel["ops"].as_array().into_iter().flatten().filter(|o| o["kind"] == "bevel") {
            let q = pts(&op["outline"]);
            if q.len() != 4 {
                continue;
            }
            let (long, short) = ([q[0], q[1]], [q[3], q[2]]);
            let offset = dist_to_line(short[0], long);
            let angle = (offset / t).atan().to_degrees();
            let at = fmt_pt(place.map(long[0]));
            if op["face"] == "ref" {
                self.skipped.push(format!(
                    "NOT V-CUT  {name}: mitre at {at} has its long face up; turn the show face down. End routed square"
                ));
                continue;
            }
            if self.opts.v_tool.is_empty() {
                self.skipped.push(format!("NOT V-CUT  {name}: mitre at {at}: no V-bit named. End routed square"));
                continue;
            }
            let half = self.opts.v_angle / 2.0;
            if (angle - half).abs() > 0.5 {
                self.skipped.push(format!(
                    "NOT V-CUT  {name}: mitre at {at} is {}°, the {}° V-bit cuts {}°. End routed square",
                    num_short(angle), num_short(self.opts.v_angle), num_short(half)
                ));
                continue;
            }
            // out: from the short face's line toward the long face's, square to the line
            let dir = unit2([long[1][0] - long[0][0], long[1][1] - long[0][1]]);
            let mut out = [-dir[1], dir[0]];
            let s = [short[0][0] - long[0][0], short[0][1] - long[0][1]];
            if s[0] * out[0] + s[1] * out[1] > 0.0 {
                out = [-out[0], -out[1]];
            }
            let shift = self.opts.v_extra * half.to_radians().tan();
            let line = long.map(|p| [p[0] + out[0] * shift, p[1] + out[1] * shift]);
            let path = line.map(|p| place.map(p));
            // at the top face the cone is widest: this far all round its line, ends included. The
            // line runs `shift` out past the part's edge, so outward it reaches `shift + reach`.
            let reach = (t + self.opts.v_extra) * half.to_radians().tan();
            if others.iter().any(|o| poly_near_segment(o, [path[0], path[1]], reach)) {
                self.skipped.push(format!(
                    "NOT V-CUT  {name}: mitre at {at}: the V-bit reaches {} mm out past the part's edge and would cut \
                     a neighbouring part; give it more room on the sheet. End routed square",
                    num_short(shift + reach)
                ));
                continue;
            }
            // past each corner, as far as the cone keeps off the other parts and this one
            let run = |k: usize| {
                let (from, end) = (line[1 - k], line[k]);
                let len = len2d(from, end);
                (0..=V_RUN.ceil() as usize).map(|i| (V_RUN - i as f64).max(0.0)).find(|&r| {
                    let tail = [end, along(from, end, len + r)];
                    let on_sheet = tail.map(|p| place.map(p));
                    !others.iter().any(|o| poly_near_segment(o, on_sheet, reach)) && !tail_cuts_part(&own, long[k], tail, reach)
                })
            };
            let runs = [run(0).unwrap_or(0.0), run(1).unwrap_or(0.0)];
            if runs.iter().any(|r| *r < V_RUN) {
                self.skipped.push(format!(
                    "{name}: V cut at {at} runs {} and {} mm past its corners, not {}: more would cut a part",
                    num_short(runs[0]), num_short(runs[1]), num_short(V_RUN)
                ));
            }
            let len = len2d(line[0], line[1]);
            let path = [along(line[1], line[0], len + runs[0]), along(line[0], line[1], len + runs[1])].map(|p| place.map(p));
            self.w.rout(&path, false, t + self.opts.v_extra, false, 0, &self.opts.v_tool.clone(), 0.0);
            cut += len2d(long[0], long[1]);
        }
        let round: f64 = (0..own.len()).map(|i| len2d(own[i], own[(i + 1) % own.len()])).sum();
        if cut > 0.0 && cut > round - 1.0 {
            self.skipped.push(format!("LOOSE PART  {name}: mitred on every side, so its last V cut frees it before the outline: hold it down"));        }
    }

    /// The folds cut with the folding head, before anything else, while the sheet is whole and held.
    /// The head's cut runs out past the ends of a fold, as a saw's does: it is kept off the other
    /// parts and the rest of this one, or the fold is left out. Where the saw goes first, its two
    /// cuts are made here and the head's is returned, for `finish_folds` once all are sawn. A fold
    /// for the head alone is returned second, for `plain_folds` after the inside cuts.
    fn head_folds(&mut self, panel: &Value, place: Place, others: &[Vec<P2>]) -> (Vec<HeadCut>, Vec<HeadCut>) {
        let name = panel["name"].as_str().unwrap_or("?");
        let t = panel["thickness"].as_f64().unwrap_or(0.0);
        let (head, saw) = (self.opts.fold.clone(), self.opts.fold_saw.clone());
        let (mut later, mut plain) = (Vec::new(), Vec::new());
        for op in panel["ops"].as_array().into_iter().flatten().filter(|o| o["kind"] == "fold" && by_head(o)) {
            let q = pts(&op["outline"]);
            let [a, b] = q[..] else { continue };
            let sawn = op["cut"] == "saw-and-folding-head";
            let own = with_ends(pts(&panel["outline"]), [a, b]);
            let (depth, angle) = (op["depth"].as_f64().unwrap_or(0.0), op["angle"].as_f64().unwrap_or(0.0));
            let left = geom_round(t - depth);
            let line = format!("{name}: fold line {} from {} to {}", op["label"].as_str().unwrap_or(""), fmt_pt(place.map(a)), fmt_pt(place.map(b)));
            let mut no = |why: String| self.skipped.push(format!("NOT CUT: {line}: {why}"));
            if head.tool.is_empty() {
                no("no folding head is named under Tools".into());
                continue;
            }
            if sawn && saw.tool.is_empty() {
                no("no folding saw is named under Tools".into());
                continue;
            }
            if (angle - 90.0).abs() > 1.0 {
                no(format!("it folds {} degrees and the folding head cuts 90", num_short(angle)));
                continue;
            }
            // a 90 degree V is half as deep as it is wide
            if depth > head.width / 2.0 + 0.01 || depth >= head.dia / 2.0 {
                no(format!("{} deep is more than the folding head cuts", num_short(depth)));
                continue;
            }
            // how deep the tilted blade goes, along itself
            let slant = (depth - SAW_ABOVE) * std::f64::consts::SQRT_2;
            if sawn && slant > saw.dia * SAW_MAX_DEPTH {
                no(format!("{} deep at 45 degrees is more than the folding saw cuts", num_short(round1(slant))));
                continue;
            }
            if sawn && slant < saw.kerf {
                no("the board is too thin for the folding saw".into());
                continue;
            }
            // Half the V's width at the top face, and how far past its centre the head cuts. The cut
            // narrows as it comes up, so a strip with a round end of this width covers it.
            let (half, out) = (depth, saw_run_out(head.dia, depth));
            // The blade reaches furthest at the top face, at the sides of the V: a square end.
            let blade = if sawn { saw_run_out(saw.dia, slant) } else { 0.0 };
            let (tool, reach) = if blade > out { ("folding saw", blade) } else { ("folding head", out) };
            let len = len2d(a, b);
            let on = |r: f64| [along(b, a, len + r + out.max(blade) - half), along(a, b, len + r + out.max(blade) - half)].map(|p| place.map(p));
            // the three outer sides of the saw's cut past `end`, `r` further on
            let square = |from: P2, end: P2, r: f64| -> Vec<[P2; 2]> {
                if !sawn {
                    return Vec::new();
                }
                let u = unit2([end[0] - from[0], end[1] - from[1]]);
                let at = |d: f64, s: f64| [end[0] + u[0] * d - u[1] * s, end[1] + u[1] * d + u[0] * s];
                let (near, far) = (0.1, r + blade);
                vec![[at(near, half), at(far, half)], [at(far, half), at(far, -half)], [at(far, -half), at(near, -half)]]
            };
            let clear = |r: f64| {
                !others.iter().any(|o| {
                    poly_near_segment(o, on(r), half)
                        || [square(a, b, r), square(b, a, r)].iter().flatten().any(|e| poly_near_segment(o, e.map(|p| place.map(p)), 0.01))
                })
            };
            if !clear(0.0) {
                no(format!(
                    "the {tool} would cut into the part beside it: it cuts {} mm past each end and {} mm to each side. \
                     Part spacing of {} mm or more always clears it",
                    num_short(round1(reach)), num_short(round1(half)), num_short(reach.max(half).ceil())
                ));
                continue;
            }
            let own_clear = |from: P2, end: P2, r: f64| {
                let sides = square(from, end, r);
                !tail_cuts_part(&own, end, [end, along(from, end, len + r + reach - half)], half)
                    && !(0..own.len()).map(|i| [own[i], own[(i + 1) % own.len()]]).any(|e| {
                        !e.iter().any(|&p| len2d(p, end) < 0.05) && sides.iter().any(|&s| segments_cross(e, s))
                    })
            };
            if meets_board(panel, &own, a, b) || meets_board(panel, &own, b, a) || !own_clear(a, b, 0.0) || !own_clear(b, a, 0.0) {
                no(format!("past its end the {tool} would cut into another board of the same piece"));
                continue;
            }
            let r = (0..=10).map(|i| FOLD_RUN * (1.0 - i as f64 / 10.0)).find(|&r| clear(r) && own_clear(a, b, r) && own_clear(b, a, r)).unwrap_or(0.0);
            if r < FOLD_RUN {
                self.skipped.push(format!("{line}: the {tool} runs {} mm past its ends, not {}, to keep off a part", num_short(r), num_short(FOLD_RUN)));
            }
            let path = [along(b, a, len + r), along(a, b, len + r)].map(|p| place.map(p));
            let note = if sawn {
                self.w.fold_saw(path[0], path[1], left, t, &saw.tool);
                later.push(HeadCut(path[0], path[1], left));
                // where the inner sides of the two cuts meet: the wood above is loose
                let tall = t - (left + SAW_OFF) - saw.kerf * std::f64::consts::SQRT_2;
                if tall > 0.5 {
                    let loose = format!(
                        "{} the saw cuts free a strip {} mm wide and {} mm thick along each fold. All the saw cuts come first: take the strips out \
                         at the change to the folding head, before it cuts, once the tools have stopped and the machine is safe to reach into. This \
                         program has no stop of its own: if your machine does not pause and guard that change, add one or do not run it",
                        crate::post::BY_HAND, num_short(round1(2.0 * tall)), num_short(round1(tall))
                    );
                    if !self.skipped.contains(&loose) {
                        self.skipped.push(loose);
                    }
                }
                SAW_UNPROVEN
            } else {
                plain.push(HeadCut(path[0], path[1], left));
                HEAD_UNPROVEN
            };
            if !self.skipped.iter().any(|s| s == note) {
                self.skipped.push(note.into());
            }
        }
        (later, plain)
    }

    /// The folds the head cuts alone, after every inside cut and before the outlines, as the shop's
    /// own two-sided program has them after its other cuts.
    fn plain_folds(&mut self, cuts: Vec<HeadCut>) {
        self.w.mark("V cuts");
        for HeadCut(a, b, left) in cuts {
            self.w.fold_head(a, b, left, &self.opts.fold.clone());
        }
    }

    /// The folding head's one pass down each sawn fold.
    fn finish_folds(&mut self, cuts: Vec<HeadCut>) {
        for HeadCut(a, b, left) in cuts {
            let gid = self.w.geo_line(a, b);
            self.w.fold_cut(&gid, format!("LPZ-{}", num_short(left)), &self.opts.fold.tool.clone(), 0, 0, 16);
        }
    }

    /// The other fold lines of a miterfold, before the outlines, while the sheet holds: a V along each, leaving
    /// the skin it folds on, or, when the shop programs its own folds, the line alone as a `GEO`
    /// that no cut uses.
    fn folds(&mut self, panel: &Value, place: Place, others: &[Vec<P2>]) {
        let name = panel["name"].as_str().unwrap_or("?");
        for op in panel["ops"].as_array().into_iter().flatten().filter(|o| o["kind"] == "fold" && !by_head(o)) {
            let q = pts(&op["outline"]);
            let [a, b] = q[..] else { continue };
            let own = with_ends(pts(&panel["outline"]), [a, b]);
            let label = op["label"].as_str().unwrap_or("");
            let (depth, angle) = (op["depth"].as_f64().unwrap_or(0.0), op["angle"].as_f64().unwrap_or(0.0));
            let (pa, pb) = (place.map(a), place.map(b));
            let line = format!("{name}: fold line {label} from {} to {}", fmt_pt(pa), fmt_pt(pb));
            if op["cut"] != "v-bit" {
                let id = self.w.geo_line(pa, pb);
                self.skipped.push(format!(
                    "{line} is drawn as geometry {id} and has no cut on it: program the fold, {} deep for {} degrees",
                    num_short(depth), num_short(angle)
                ));
                continue;
            }
            if self.opts.v_tool.is_empty() {
                self.skipped.push(format!("NOT CUT: {line}: no V-bit is named (tick V-bit in Machine setup)"));
                continue;
            }
            // the V closes only when it is as wide as the boards turn
            if (self.opts.v_angle - angle).abs() > 1.0 {
                self.skipped.push(format!(
                    "NOT CUT: {line}: it folds {} degrees and the V-bit is {}", num_short(angle), num_short(self.opts.v_angle)
                ));
                continue;
            }
            // at the top face the cone is this wide all round the line, ends included
            let reach = depth * (self.opts.v_angle / 2.0).to_radians().tan();
            if others.iter().any(|o| poly_near_segment(o, [pa, pb], reach)) {
                self.skipped.push(format!("NOT CUT: {line}: the V-bit would cut into the part beside it, give the parts more spacing"));
                continue;
            }
            if meets_board(panel, &own, a, b) || meets_board(panel, &own, b, a) {
                self.skipped.push(format!("NOT CUT: {line}: at its end the V-bit would cut into the board beside it"));
                continue;
            }
            let run = |from: P2, end: P2| {
                let len = len2d(from, end);
                (0..=V_RUN.ceil() as usize).map(|i| (V_RUN - i as f64).max(0.0)).find(|&r| {
                    let tail = [end, along(from, end, len + r)];
                    let on_sheet = tail.map(|p| place.map(p));
                    !others.iter().any(|o| poly_near_segment(o, on_sheet, reach)) && !tail_cuts_part(&own, end, tail, reach)
                }).unwrap_or(0.0)
            };
            let len = len2d(a, b);
            let path = [along(b, a, len + run(b, a)), along(a, b, len + run(a, b))].map(|p| place.map(p));
            self.w.rout(&path, false, depth, false, 0, &self.opts.v_tool.clone(), 0.0);
        }
    }

    /// The onion skin a through cut in `panel` leaves (`cutout`: an inside one), listing a skin
    /// that is not thinner than the board.
    fn skin(&mut self, panel: &Value, cutout: bool) -> Option<f64> {
        let t = panel["thickness"].as_f64().unwrap_or(0.0);
        match self.opts.onion.for_cut(t, part_area(panel), cutout) {
            Skin::Leave(s) => Some(s),
            Skin::None => None,
            Skin::TooThick => {
                let note = format!(
                    "{}: onion skin {} mm is not thinner than the {} mm board: cut through",
                    panel["name"].as_str().unwrap_or("?"), num_short(self.opts.onion.thickness), num_short(t)
                );
                if !self.skipped.contains(&note) {
                    self.skipped.push(note);
                }
                None
            }
        }
    }

    /// A through rout of the main router round the closed path `p` in a board `t` thick: stopping `skin` above
    /// the bottom when there is one, and kept for the cleanup pass when that is on.
    fn through(&mut self, p: &[P2], t: f64, crc: u32, skin: Option<f64>) {
        let (tool, dia) = (self.opts.router_tool.clone(), self.opts.router_dia);
        match skin {
            Some(s) => {
                self.w.rout(p, true, t - s, false, crc, &tool, dia);
                if self.opts.onion.cleanup {
                    self.cleanup.push((p.to_vec(), crc, t, self.w.ring));
                }
            }
            None => self.w.rout(p, true, t, true, crc, &tool, dia),
        }
    }

    /// The onion skin's cleanup: one pass round every skinned rout at full depth (no `VTR`),
    /// after the parts it holds are cut (small parts before the larger ones, see `sheet_cix`).
    fn finish(&mut self) {
        for at in std::mem::take(&mut self.w.short) {
            self.skipped.push(format!("NOT CUT  a cut under {} mm long at {} is too short to ramp into", num_short(RAMP_MIN), fmt_pt(at)));
        }
        if self.cleanup.is_empty() {
            return;
        }
        let (tool, dia) = (self.opts.router_tool.clone(), self.opts.router_dia);
        let step = std::mem::replace(&mut self.w.pass_depth, 0.0);
        self.w.mark("skin cleanup");
        for (p, crc, t, ring) in std::mem::take(&mut self.cleanup) {
            self.w.ring = ring;
            self.w.rout(&p, true, t, true, crc, &tool, dia);
        }
        self.w.ring = false;
        self.w.pass_depth = step;
    }

    /// Bores, then pockets, then through cut-outs: all but the V cuts and the outline.
    fn panel(&mut self, panel: &Value, place: Place, others: &[Vec<P2>], step: Step) {
        let name = panel["name"].as_str().unwrap_or("?");
        let t = panel["thickness"].as_f64().unwrap_or(0.0);
        let ops: Vec<&Value> = panel["ops"].as_array().into_iter().flatten().collect();
        let tool = self.opts.router_tool.clone();
        let dia = self.opts.router_dia;
        if step == Step::Drill {
            self.w.mark("drilled holes");
        }
        for op in ops.iter().filter(|o| step == Step::Drill && o["kind"] == "bore" && big_hole(o, self.opts).is_none()) {
            if op["face"] != "ref" {
                self.skip(name, op);
                continue;
            }
            let Some(c) = pt(&op["center"]) else { continue };
            let through = op["through"] == true;
            let depth = if through { t } else { op["depth"].as_f64().unwrap_or(0.0) };
            let model = op["diameter"].as_f64().unwrap_or(0.0);
            let dia = self.opts.bore_dia(model);
            if (dia - model).abs() > 0.001 {
                self.mapped.push((model, dia));
            }
            self.w.bore(place.map(c), dia, depth, through);
        }
        for op in ops.iter().filter(|o| step == Step::Drill && o["kind"] == "countersink") {
            self.skip(name, op);
        }
        for op in ops.iter().filter(|o| step != Step::Drill && o["kind"] == "pocket") {
            if self.step_of(panel, op) != step {
                continue;
            }
            // fine shallow work goes to the V-bit, with the carving
            if !panel["kerf"].is_object() && carve::engraving(op, self.smallest()).is_some() {
                if !self.opts.v_tool.is_empty() {
                    continue;
                }
                let hint = "Fine shallow cuts (numbers, lines) can be engraved: tick V-bit in Machine setup and name it".to_string();
                if !self.skipped.contains(&hint) {
                    self.skipped.push(hint);
                }
            }
            if op["face"] != "ref" {
                self.skip(name, op);
                continue;
            }
            let mut mouth = pts(&op["outline"]);
            if mouth.len() < 3 {
                continue;
            }
            if area2(&mouth) < 0.0 {
                mouth.reverse();
            }
            let through = op["through"] == true;
            // an opening right through is cut round its edge with the holes, once
            if through && !is_slot(&mouth, dia) && also_a_hole(panel, &mouth) {
                continue;
            }
            let depth = if through { t } else { op["depth"].as_f64().unwrap_or(0.0) };
            let mapped: Vec<P2> = mouth.iter().map(|&p| place.map(p)).collect();
            self.w.mark(if narrow_groove(&mouth).is_some() { "grooves" } else if through { "cut-outs" } else { "pockets" });
            let size = pt(&panel["size"]);
            let edge = pts(&panel["outline"]);
            // A sign or the like: once a panel has a raised shape in a pocket, its pockets are
            // cleared, with the smallest router named (fine work wants the small bit).
            if !through && ops.iter().any(|o| o["kind"] == "pocket" && o["islands"].is_array()) {
                let (small, sdia) = self.fine_tool();
                let inner = islands(op, place);
                let open: Vec<P2> = if inner.is_empty() {
                    mapped.clone()
                } else {
                    crate::pocket::over_edges(&mouth, size, sdia / 2.0).into_iter().map(|p| place.map(p)).collect()
                };
                let runs = crate::pocket::runs(&open, &inner, sdia / 2.0, sdia * 0.4, true);
                if !runs.is_empty() {
                    let at = fmt_pt(place.map(pt(&op["center"]).unwrap_or([0.0, 0.0])));
                    if crate::pocket::pinched(&open, &inner, sdia) {
                        self.skipped.push(format!(
                            "{name}: pocket at {at}: gaps narrower than the Ø{} router are left standing round its raised parts",
                            num(sdia)
                        ));
                    }
                    for run in &runs {
                        self.w.rout(run, false, depth, false, 0, &small, sdia);
                    }
                    continue;
                }
                if !inner.is_empty() {
                    self.skipped.push(format!("NOT CUT  {name}: the pocket round a raised part is narrower than the Ø{} router", num(sdia)));
                    continue;
                }
            }
            match narrow_groove(&mouth) {
                // a straight groove that runs edge to edge: sawn, when a saw is named and fits
                Some((a, b, width))
                    if self.saw_groove(name, a, b, width, depth, through, size, &edge, place,
                                       pt(&op["center"]).unwrap_or([0.0, 0.0]), others, panel["kerf"].is_object()) => {}
                // a rabbet or a shoulder: the main router, hanging over the panel's edge
                Some((a, b, width)) if !through && over_edge(a, b, width, dia, size, &edge).is_some() => {
                    let Some((a, b, width, both)) = over_edge(a, b, width, dia, size, &edge) else { continue };
                    let (a, b, stopped) = trim_ends(a, b, dia, size, &edge);
                    if stopped && !both {
                        self.skipped.push(format!(
                            "{name}: stopped rabbet at {}: its ends are left round (Ø{})",
                            fmt_pt(place.map(pt(&op["center"]).unwrap_or([0.0, 0.0]))), num(dia)
                        ));
                    }
                    for (pa, pb) in groove_passes(a, b, width, dia) {
                        self.w.rout(&[place.map(pa), place.map(pb)], false, depth, false, 0, &tool, dia);
                    }
                }
                // a straight groove: passes side by side down its length with the largest router
                // that is not wider than it; none fits, it is left out
                Some((a, b, width)) => match self.groove_tool(width) {
                    None => self.skipped.push(format!(
                        "NOT CUT  {name}: groove {} wide at {} is narrower than every router named \
                         (main {}{}): add one to the groove routers in Machine setup",
                        num(width),
                        if panel["kerf"].is_object() { KERFS.to_string() } else { fmt_pt(place.map(pt(&op["center"]).unwrap_or([0.0, 0.0]))) },
                        num(dia),
                        self.opts.groove_tools.iter().map(|(n, d)| format!(", {n} {}", num(*d))).collect::<String>()
                    )),
                    Some((gtool, gdia)) => {
                        let (a, b, stopped) = trim_ends(a, b, gdia, size, &edge);
                        if stopped {
                            self.skipped.push(format!(
                                "{name}: stopped groove at {}: its ends are left round (Ø{})",
                                fmt_pt(place.map(pt(&op["center"]).unwrap_or([0.0, 0.0]))), num(gdia)
                            ));
                        }
                        for (pa, pb) in groove_passes(a, b, width, gdia) {
                            self.w.rout(&[place.map(pa), place.map(pb)], false, depth, through, 0, &gtool, gdia);
                        }
                    }
                },
                // counter-clockwise: the inside is on the left
                _ => {
                    if through {
                        let skin = self.skin(panel, true);
                        self.loose(name, &mapped, false, skin);
                        self.through(&mapped, depth, CRC_LEFT, skin);
                    } else {
                        self.w.rout(&mapped, true, depth, false, CRC_LEFT, &tool, dia);
                    }
                    if !through {
                        self.skipped.push(format!(
                            "{name}: pocket at {} routed round its edge only, not cleared",
                            fmt_pt(place.map(pt(&op["center"]).unwrap_or([0.0, 0.0])))
                        ));
                    }
                }
            }
        }
        if step != Step::Route {
            return;
        }
        self.w.mark("cut-outs");
        // the openings, then the round holes too big to drill
        let holes = panel["holes"].as_array().into_iter().flatten().map(|h| (pts(h), false));
        let round = (ops.iter()).filter_map(|o| big_hole(o, self.opts)).map(|(c, d)| (circle_ring(c, d), true));
        let all: Vec<(Vec<P2>, bool)> = holes.chain(round).collect();
        for (mut h, round) in all {
            if h.len() < 3 || cut_as_slot(panel, &h, dia) {
                continue;
            }
            // compensation cannot put the router inside an opening narrower than itself
            if crate::gcode::offset(&ccw_ring(&h), -dia / 2.0).is_none() {
                self.skipped.push(format!(
                    "NOT CUT  {name}: cut-out near {} is narrower than the Ø{} router",
                    fmt_pt(place.map(h[0])), num(dia)
                ));
                continue;
            }
            // clockwise: the hole's inside is on the right
            if area2(&h) > 0.0 {
                h.reverse();
            }
            let mapped: Vec<P2> = h.iter().map(|&p| place.map(p)).collect();
            let skin = self.skin(panel, true);
            self.loose(name, &mapped, round, skin);
            self.w.ring = round;
            self.through(&mapped, t, CRC_RIGHT, skin);
            self.w.ring = false;
        }
    }

    /// Lists a cut-out (`ring`, on the sheet) whose middle comes loose.
    fn loose(&mut self, name: &str, ring: &[P2], round: bool, skin: Option<f64>) {
        let line = loose_middle(name, ring, self.opts.router_dia, round, skin.is_some(), self.opts.onion.cleanup);
        self.skipped.extend(line);
    }

    /// Which step a pocket is cut in: with the grooves when it is a straight groove for the saw or
    /// a bit smaller than the main router (not a rabbet), else with the main router's work.
    fn step_of(&self, panel: &Value, op: &Value) -> Step {
        let mut mouth = pts(&op["outline"]);
        if op["face"] != "ref" || mouth.len() < 3 {
            return Step::Route;
        }
        if area2(&mouth) < 0.0 {
            mouth.reverse();
        }
        let Some((a, b, width)) = narrow_groove(&mouth) else { return Step::Route };
        let (size, edge) = (pt(&panel["size"]), pts(&panel["outline"]));
        if op["through"] != true && over_edge(a, b, width, self.opts.router_dia, size, &edge).is_some() {
            return Step::Route;
        }
        let small = self.groove_tool(width).is_some_and(|(_, d)| d < self.opts.router_dia - 0.001);
        if small || !self.opts.saw_tool.is_empty() {
            Step::Grooves
        } else {
            Step::Route
        }
    }

    /// The smallest flat tool named: what it cannot get into is engraved.
    fn smallest(&self) -> f64 {
        self.opts.groove_tools.iter().map(|(_, d)| *d).fold(self.opts.router_dia, f64::min)
    }

    /// The V-bit's runs for a part's fine shallow cuts, in panel coordinates.
    fn engrave(&mut self, panel: &Value) -> Vec<Vec<carve::P3>> {
        let mut runs = Vec::new();
        if self.opts.v_tool.is_empty() || panel["kerf"].is_object() {
            return runs;
        }
        let t = panel["thickness"].as_f64().unwrap_or(0.0);
        let smallest = self.smallest();
        let mut cuts = 0;
        for op in panel["ops"].as_array().into_iter().flatten() {
            let Some((region, depth)) = carve::engraving(op, smallest) else { continue };
            let cutters = carve::Cutters { max_depth: depth, ..self.opts.cutters(0.4) };
            runs.extend(carve::plan(&[region], t, &cutters).strokes);
            cuts += 1;
        }
        if cuts > 0 {
            self.skipped.push(format!(
                "ENGRAVE  {}: {cuts} fine cuts with the V-bit (not yet run on a machine: check it first)",
                panel["name"].as_str().unwrap_or("?")
            ));
        }
        runs
    }

    /// A part's V-carving: the router clears the flat floors now, and the V-bit's runs are
    /// returned, mapped by `place`, to be written together.
    fn carve(&mut self, panel: &Value, place: Place) -> Vec<Vec<carve::P3>> {
        let mut runs = self.engrave(panel);
        let placed = |runs: Vec<Vec<carve::P3>>| -> Vec<Vec<carve::P3>> {
            runs.iter().map(|s| s.iter().map(|p| { let q = place.map([p[0], p[1]]); [q[0], q[1], p[2]] }).collect()).collect()
        };
        let regions = carve::of_panel(panel);
        if regions.is_empty() {
            return placed(runs);
        }
        let name = panel["name"].as_str().unwrap_or("?");
        if self.opts.v_tool.is_empty() {
            self.skipped.push(format!("NOT CUT  {name}: V-carving needs a V-bit: tick V-bit in Machine setup and name it"));
            return placed(runs);
        }
        let t = panel["thickness"].as_f64().unwrap_or(0.0);
        let plan = carve::plan(&regions, t, &self.opts.cutters(0.4));
        let (tool, dia) = (self.opts.router_tool.clone(), self.opts.router_dia);
        for run in &plan.clear {
            let run: Vec<P2> = run.iter().map(|&p| place.map(p)).collect();
            self.w.rout(&run, false, plan.floor, false, 0, &tool, dia);
        }
        for wall in &plan.walls {
            let mut wall: Vec<P2> = wall.iter().map(|&p| place.map(p)).collect();
            wall.dedup();
            // a ring closes on itself: the closed rout does not want its first point twice
            let closed = wall.len() > 3 && len2d(wall[0], wall[wall.len() - 1]) < 0.01;
            if closed {
                wall.pop();
            }
            self.w.rout(&wall, closed, plan.floor, false, 0, &tool, dia);
        }
        self.skipped.push(format!(
            "V-CARVE  {name}: {} V-bit runs, up to {} deep (not yet run on a machine: check it first)",
            plan.strokes.len(), num(plan.deepest())
        ));
        runs.extend(plan.strokes);
        placed(runs)
    }

    fn carve_runs(&mut self, runs: Vec<Vec<carve::P3>>) {
        self.w.mark("V cuts");
        let (tool, dia) = (self.opts.v_tool.clone(), self.opts.v_dia);
        if self.opts.carve_iso {
            self.w.trace_iso(&runs, &tool, dia, self.opts.carve_feed);
        } else {
            for run in &runs {
                self.w.trace(run, &tool, dia);
            }
        }
    }

    /// The panel's outline, routed through with the outside on the right, after its other cuts.
    fn outline(&mut self, panel: &Value, place: Place) {
        self.w.mark("outlines");
        let t = panel["thickness"].as_f64().unwrap_or(0.0);
        let skin = self.skin(panel, false);
        let mut o = pts(&panel["outline"]);
        if o.len() < 3 {
            return;
        }
        // counter-clockwise: the outside is on the right
        if area2(&o) < 0.0 {
            o.reverse();
        }
        let mapped: Vec<P2> = o.iter().map(|&p| place.map(p)).collect();
        self.through(&mapped, t, CRC_RIGHT, skin);
    }

    /// What was left out, then each bore diameter drilled with another bit.
    fn report(self) -> Vec<String> {
        // a line that is the same for every kerf of a part is said once
        let mut said = std::collections::HashSet::new();
        let mut out = self.skipped;
        out.retain(|l| !l.contains(KERFS) || said.insert(l.clone()));
        let mut seen: Vec<(f64, f64)> = Vec::new();
        for m in self.mapped {
            if !seen.iter().any(|s| (s.0 - m.0).abs() < 0.001 && (s.1 - m.1).abs() < 0.001) {
                seen.push(m);
            }
        }
        for (a, b) in seen {
            out.push(format!("Ø{} bores in the model are drilled Ø{} (bore map)", num_short(a), num_short(b)));
        }
        out
    }

    fn skip(&mut self, name: &str, op: &Value) {
        let what = match op["kind"].as_str() {
            Some("bore") => format!("Ø{} bore", num(op["diameter"].as_f64().unwrap_or(0.0))),
            Some("countersink") => format!(
                "Ø{} countersink ({} deep)",
                num(op["diameter"].as_f64().unwrap_or(0.0)),
                num(op["depth"].as_f64().unwrap_or(0.0))
            ),
            _ => "pocket".to_string(),
        };
        let face = match op["face"].as_str() {
            Some("edge") => "an edge",
            Some("ref") => "the top face (no countersink tool)",
            _ => "the underside",
        };
        let at = pt(&op["center"]).map(fmt_pt).unwrap_or_default();
        self.skipped.push(format!("{name}: {what} at {at} on {face} not written"));
    }
}

pub(crate) fn fmt_pt(p: P2) -> String {
    format!("({}, {})", num(p[0]), num(p[1]))
}

fn unit2(a: P2) -> P2 {
    let n = a[0].hypot(a[1]);
    if n == 0.0 { [1.0, 0.0] } else { [a[0] / n, a[1] / n] }
}

/// How far `p` is from the line through `l`.
fn dist_to_line(p: P2, l: [P2; 2]) -> f64 {
    let d = unit2([l[1][0] - l[0][0], l[1][1] - l[0][1]]);
    ((p[0] - l[0][0]) * d[1] - (p[1] - l[0][1]) * d[0]).abs()
}

/// How far `p` is from the segment `l`.
pub(crate) fn dist_to_segment(p: P2, l: [P2; 2]) -> f64 {
    let (a, b) = (l[0], l[1]);
    let ab = [b[0] - a[0], b[1] - a[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    let k = if len2 == 0.0 { 0.0 } else { (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len2).clamp(0.0, 1.0) };
    (p[0] - a[0] - k * ab[0]).hypot(p[1] - a[1] - k * ab[1])
}

pub(crate) fn segments_cross(a: [P2; 2], b: [P2; 2]) -> bool {
    let side = |p: P2, l: [P2; 2]| (l[1][0] - l[0][0]) * (p[1] - l[0][1]) - (l[1][1] - l[0][1]) * (p[0] - l[0][0]);
    side(a[0], b) * side(a[1], b) < 0.0 && side(b[0], a) * side(b[1], a) < 0.0
}

/// Whether any part of the closed polygon `poly` comes within `r` of the segment `l`.
fn poly_near_segment(poly: &[P2], l: [P2; 2], r: f64) -> bool {
    let n = poly.len();
    (0..n).any(|i| {
        let e = [poly[i], poly[(i + 1) % n]];
        segments_cross(e, l)
            || dist_to_segment(e[0], l) < r
            || dist_to_segment(e[1], l) < r
            || dist_to_segment(l[0], e) < r
            || dist_to_segment(l[1], e) < r
    })
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Whether the folding head cuts the fold `op`, alone or after the saw.
fn by_head(op: &Value) -> bool {
    op["cut"] == "folding-head" || op["cut"] == "saw-and-folding-head"
}

/// The outline `own` with the ends of a fold as corners of it: a fold ends part way along a side,
/// and the two halves of that side only touch it there.
fn with_ends(own: Vec<P2>, ends: [P2; 2]) -> Vec<P2> {
    let mut out: Vec<P2> = Vec::new();
    for i in 0..own.len() {
        let e = [own[i], own[(i + 1) % own.len()]];
        out.push(e[0]);
        let on = |p: &P2| dist_to_segment(*p, e) < 0.05 && len2d(*p, e[0]) > 0.05 && len2d(*p, e[1]) > 0.05;
        let mut mid: Vec<P2> = ends.into_iter().filter(on).collect();
        mid.sort_by(|p, q| len2d(*p, e[0]).total_cmp(&len2d(*q, e[0])));
        out.extend(mid);
    }
    out
}

fn geom_round(v: f64) -> f64 {
    crate::geom::round3(v)
}

/// Whether a fold from `from` to `end`, carried on past `end`, would cut into a board of the same
/// piece (`own` its outline) that starts there. It is only safe when that board's side is mitred,
/// so the V follows the mitre.
fn meets_board(panel: &Value, own: &[P2], from: P2, end: P2) -> bool {
    let mitred = |e: [P2; 2]| {
        panel["ops"].as_array().into_iter().flatten().filter(|o| o["kind"] == "bevel").any(|o| {
            let l = pts(&o["outline"]);
            l.len() == 4 && e.iter().all(|&p| dist_to_segment(p, [l[0], l[1]]) < 0.1)
        })
    };
    let n = own.len();
    let d = unit2([end[0] - from[0], end[1] - from[1]]);
    (0..n).map(|i| [own[i], own[(i + 1) % n]]).any(|e| {
        let away = if len2d(e[0], end) < 0.1 { e[1] } else if len2d(e[1], end) < 0.1 { e[0] } else { return false };
        let k = unit2([away[0] - end[0], away[1] - end[1]]);
        k[0] * d[0] + k[1] * d[1] > 0.3 && !mitred(e)
    })
}

/// Whether a V cut's run past the corner `corner` of the part `own` would cut that part: the run
/// (`tail`, from the end of the mitred side) goes into it at an inside corner, or the cone (`reach`
/// round it) meets a side that does not touch the corner. The two sides at the corner don't count:
/// the run only follows the mitre's own plane past them.
fn tail_cuts_part(own: &[P2], corner: P2, tail: [P2; 2], reach: f64) -> bool {
    let n = own.len();
    if n < 3 || len2d(tail[0], tail[1]) < 1e-9 {
        return false;
    }
    let mid = [(tail[0][0] + tail[1][0]) / 2.0, (tail[0][1] + tail[1][1]) / 2.0];
    crate::floors::inside(mid, own)
        || (0..n).any(|i| {
            let e = [own[i], own[(i + 1) % n]];
            let at_corner = e.iter().any(|&p| len2d(p, corner) < 0.05);
            !at_corner
                && (segments_cross(e, tail)
                    || e.iter().any(|&p| dist_to_segment(p, tail) < reach)
                    || tail.iter().any(|&p| dist_to_segment(p, e) < reach))
        })
}

/// A groove's centre line from `a` to `b`, cut with a `d` router: an end inside the panel is
/// pulled in by `d/2` so the cut stops at the groove's end (and is reported as stopped); an end
/// on the panel's edge (its box, or its `outline` where that is shaped) stays. Without the
/// panel's `size` both ends stay.
pub(crate) fn trim_ends(a: P2, b: P2, d: f64, size: Option<P2>, outline: &[P2]) -> (P2, P2, bool) {
    let Some(size) = size else { return (a, b, false) };
    let on_edge = |p: P2| {
        p[0] < 0.01 || p[1] < 0.01 || p[0] > size[0] - 0.01 || p[1] > size[1] - 0.01
            || (outline.len() > 2 && crate::floors::to_ring(p, outline) < 0.02)
    };
    let dir = unit2([b[0] - a[0], b[1] - a[1]]);
    let len = (b[0] - a[0]).hypot(b[1] - a[1]);
    let (mut a2, mut b2, mut stopped) = (a, b, false);
    if !on_edge(a) {
        let k = (d / 2.0).min(len / 2.0);
        a2 = [a[0] + dir[0] * k, a[1] + dir[1] * k];
        stopped = true;
    }
    if !on_edge(b) {
        let k = (d / 2.0).min(len / 2.0);
        b2 = [b[0] - dir[0] * k, b[1] - dir[1] * k];
        stopped = true;
    }
    (a2, b2, stopped)
}

/// A straight cut whose long side lies on the panel's edge (a rabbet, the shoulder of a tongue or
/// tenon), as the router of diameter `d` cuts it: widened out over that edge, so a router wider
/// than the cut hangs over the edge instead of into the part, and leaves no round corner there
/// where the cut stops. At most `d` past the edge, which is no more than the part spacing.
/// Returns the centre line, the width to clear and whether both sides are open; `None` when
/// neither long side is on the edge.
pub(crate) fn over_edge(a: P2, b: P2, width: f64, d: f64, size: Option<P2>, outline: &[P2]) -> Option<(P2, P2, f64, bool)> {
    let size = size?;
    let dir = unit2([b[0] - a[0], b[1] - a[1]]);
    let across = [-dir[1], dir[0]];
    let boxed = [[0.0, 0.0], [size[0], 0.0], size, [0.0, size[1]]];
    let edge = if outline.len() > 2 { outline } else { &boxed[..] };
    // a side is open when all of it runs along the edge
    let open = |s: f64| {
        (0..=8).all(|k| {
            let f = k as f64 / 8.0;
            let q = |i: usize| a[i] + (b[i] - a[i]) * f + across[i] * s * width / 2.0;
            crate::floors::to_ring([q(0), q(1)], edge) < 0.02
        })
    };
    let stops = trim_ends(a, b, d, Some(size), outline).2;
    let more = (d - width).max(if stops { d / 2.0 } else { 0.0 });
    // and the router over it meets none of the part again (the far side of a narrow notch)
    let clear = |s: f64| {
        (0..=16).all(|k| {
            let f = k as f64 / 16.0;
            (1..=4).all(|n| {
                let out = s * (width / 2.0 + more * n as f64 / 4.0 + 0.05);
                let q = |i: usize| a[i] + (b[i] - a[i]) * f + across[i] * out;
                !crate::floors::inside([q(0), q(1)], edge)
            })
        })
    };
    let (left, right) = (open(1.0) && clear(1.0), open(-1.0) && clear(-1.0));
    if !left && !right {
        return None;
    }
    let (l, r) = (if left { more } else { 0.0 }, if right { more } else { 0.0 });
    let shift = (l - r) / 2.0;
    let m = |p: P2| [p[0] + across[0] * shift, p[1] + across[1] * shift];
    Some((m(a), m(b), width + l + r, left && right))
}

/// The passes that clear a groove `width` wide along `a`–`b` with a `d` router: one down the
/// middle when the router is the groove's width, else side by side from edge to edge, each
/// overlapping the last by at least a fifth of the router.
pub(crate) fn groove_passes(a: P2, b: P2, width: f64, d: f64) -> Vec<(P2, P2)> {
    let spare = (width - d).max(0.0);
    if spare < 0.01 {
        return vec![(a, b)];
    }
    let n = (spare / (0.8 * d)).ceil() as usize + 1;
    let dir = unit2([b[0] - a[0], b[1] - a[1]]);
    let across = [-dir[1], dir[0]];
    (0..n)
        .map(|i| {
            let off = -spare / 2.0 + spare * i as f64 / (n - 1) as f64;
            let m = |p: P2| [p[0] + across[0] * off, p[1] + across[1] * off];
            (m(a), m(b))
        })
        .collect()
}

fn ccw_ring(p: &[P2]) -> Vec<P2> {
    let mut p = p.to_vec();
    if area2(&p) < 0.0 {
        p.reverse();
    }
    p
}

/// The largest drill taken to exist, mm: a 35 mm cup bit is the biggest common boring bit.
pub(crate) const DRILL_MAX: f64 = 35.0;

/// What a line about a cut-out whose middle comes loose opens with. It is a warning to review.
pub(crate) const LOOSE: &str = "LOOSE CUT-OUT";

/// A round hole right through that is too big to drill, as (centre, diameter): it is routed
/// round its edge like any cut-out. A size named in the bore map is drilled as the map says.
pub(crate) fn big_hole(op: &Value, tools: &Opts) -> Option<(P2, f64)> {
    if op["kind"] != "bore" || op["face"] != "ref" || op["through"] != true {
        return None;
    }
    let dia = op["diameter"].as_f64()?;
    let mapped = tools.bore_map.iter().any(|m| (m.0 - dia).abs() < 0.05);
    (dia > DRILL_MAX + 0.05 && !mapped).then(|| pt(&op["center"]).map(|c| (c, dia))).flatten()
}

/// A circle as a clockwise ring, its chords within 0.05 mm of it.
pub(crate) fn circle_ring(c: P2, dia: f64) -> Vec<P2> {
    let r = dia / 2.0;
    let n = (std::f64::consts::PI / (1.0 - 0.05 / r).acos()).ceil().max(24.0) as usize;
    (0..n)
        .map(|k| {
            let a = -std::f64::consts::TAU * k as f64 / n as f64;
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        })
        .collect()
}

/// Whether routing round the inside of `ring` with a `dia` router leaves a piece in the middle:
/// some point of it lies farther from the edge than the router is wide.
fn leaves_middle(ring: &[P2], dia: f64) -> bool {
    let lo = |i: usize| ring.iter().map(|p| p[i]).fold(f64::MAX, f64::min);
    let hi = |i: usize| ring.iter().map(|p| p[i]).fold(f64::MIN, f64::max);
    let (x0, y0, x1, y1) = (lo(0), lo(1), hi(0), hi(1));
    let step = (dia / 4.0).max(1.0);
    let steps = |from: f64, to: f64| (1..).map(move |k| from + k as f64 * step).take_while(move |v| *v < to);
    x1 - x0 > 2.0 * dia && y1 - y0 > 2.0 * dia && steps(x0, x1).any(|x| {
        steps(y0, y1).any(|y| crate::floors::inside([x, y], ring) && crate::floors::to_ring([x, y], ring) > dia + 0.05)
    })
}

/// The line about a cut-out (`ring`, on the sheet) whose middle comes loose: with no skin under
/// it, or when the cleanup pass cuts the skin away. `None` when it is held, or nothing is left.
pub(crate) fn loose_middle(name: &str, ring: &[P2], dia: f64, round: bool, skin: bool, cleanup: bool) -> Option<String> {
    if (skin && !cleanup) || !leaves_middle(ring, dia) {
        return None;
    }
    let lo = |i: usize| ring.iter().map(|p| p[i]).fold(f64::MAX, f64::min);
    let hi = |i: usize| ring.iter().map(|p| p[i]).fold(f64::MIN, f64::max);
    let size = if round {
        format!("Ø{}", num_short(hi(0) - lo(0)))
    } else {
        format!("{} x {}", num_short(hi(0) - lo(0)), num_short(hi(1) - lo(1)))
    };
    let why = if skin { "in the onion skin's cleanup pass" } else { "as it is cut: no onion skin holds it" };
    let at = fmt_pt([(lo(0) + hi(0)) / 2.0, (lo(1) + hi(1)) / 2.0]);
    Some(format!("{LOOSE}  {name}: the middle of the {size} cut-out at {at} comes loose {why}"))
}

/// Whether two rings are the same opening.
pub(crate) fn same_ring(a: &[P2], b: &[P2]) -> bool {
    let size = area2(a).abs();
    (size - area2(b).abs()).abs() < 0.01 * size && a.iter().all(|q| crate::floors::to_ring(*q, b) < 0.05)
}

/// An opening right through a board is read twice: as one of its `holes`, and as a through pocket.
/// It is cut once. A straight slot no wider than the main router is cut by the pocket, down its
/// middle (with a groove router when it is narrower); every other opening is cut round its edge
/// as a hole.
pub(crate) fn is_slot(mouth: &[P2], dia: f64) -> bool {
    narrow_groove(mouth).is_some_and(|(_, _, width)| width <= dia + 0.01)
}

/// Whether `panel` lists the through pocket `mouth` among its holes too.
pub(crate) fn also_a_hole(panel: &Value, mouth: &[P2]) -> bool {
    panel["holes"].as_array().into_iter().flatten().any(|h| same_ring(&pts(h), mouth))
}

/// Whether the hole `h` of `panel` is a slot its through pocket cuts.
pub(crate) fn cut_as_slot(panel: &Value, h: &[P2], dia: f64) -> bool {
    panel["ops"].as_array().into_iter().flatten()
        .filter(|o| o["kind"] == "pocket" && o["face"] == "ref" && o["through"] == true)
        .map(|o| pts(&o["outline"]))
        .any(|mouth| same_ring(h, &mouth) && is_slot(&mouth, dia))
}

/// A rectangle's two short-side midpoints and its width, when it is a rectangle.
pub(crate) fn narrow_groove(p: &[P2]) -> Option<(P2, P2, f64)> {
    if p.len() != 4 {
        return None;
    }
    let d = |a: P2, b: P2| (a[0] - b[0]).hypot(a[1] - b[1]);
    let (s0, s1) = (d(p[0], p[1]), d(p[1], p[2]));
    if (d(p[2], p[3]) - s0).abs() > 0.01 || (d(p[3], p[0]) - s1).abs() > 0.01 {
        return None;
    }
    // square corners: the diagonals are equal
    if (d(p[0], p[2]) - d(p[1], p[3])).abs() > 0.01 {
        return None;
    }
    let mid = |a: P2, b: P2| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    if s0 <= s1 {
        Some((mid(p[0], p[1]), mid(p[2], p[3]), s0))
    } else {
        Some((mid(p[1], p[2]), mid(p[3], p[0]), s1))
    }
}

/// One laid panel (an element of flatten's `panels`) as a CIX file of its own: the panel cut to
/// size, its top-face cuts, and its outline routed only when it is not a plain rectangle.
/// Returns the file and what it left out.
pub fn panel_cix(panel: &Value, opts: &Opts) -> (String, Vec<String>) {
    let size = pt(&panel["size"]).unwrap_or([0.0, 0.0]);
    let t = panel["thickness"].as_f64().unwrap_or(0.0);
    let material = panel["material"].as_str().unwrap_or("");
    let mut w = Writer::new(size[0], size[1], t, material);
    w.steps(opts);
    let outline = pts(&panel["outline"]);
    let shaped = outline.len() >= 3 && !is_box(&outline, size);
    let mut cuts = Cuts { w: &mut w, opts, skipped: Vec::new(), mapped: Vec::new(), cleanup: Vec::new() };
    let (sawn, plain) = cuts.head_folds(panel, Place::Panel, &[]);
    cuts.finish_folds(sawn);
    for step in STEPS {
        cuts.panel(panel, Place::Panel, &[], step);
    }
    cuts.plain_folds(plain);
    cuts.folds(panel, Place::Panel, &[]);
    cuts.vcuts(panel, Place::Panel, &[]);
    let carved = cuts.carve(panel, Place::Panel);
    cuts.carve_runs(carved);
    if shaped {
        cuts.outline(panel, Place::Panel);
    }
    cuts.finish();
    let skipped = cuts.report();
    (w.out, skipped)
}

/// One sheet of `nest`'s output (`material`, `thickness`, `parts`) as one CIX file, the sheet
/// `size` long and wide: every part's inside cuts first, then every V cut (folds, then mitred
/// ends, which go right through), and only then the outlines, so no part comes loose early (and last
/// an onion skin's cleanup). `panels` are flatten's panels, found by name. A part naming no panel is an error.
pub fn sheet_cix(sheet: &Value, size: P2, panels: &[Value], opts: &Opts) -> Result<(String, Vec<String>), String> {
    let t = sheet["thickness"].as_f64().unwrap_or(0.0);
    let mut w = Writer::new(size[0], size[1], t, sheet["material"].as_str().unwrap_or(""));
    w.steps(opts);
    let mut placed = Vec::new();
    for v in sheet["parts"].as_array().into_iter().flatten() {
        let pl = placement(v).ok_or_else(|| format!("a part on the sheet is not a placement: {v}"))?;
        if ![0, 90, 180, 270].contains(&pl.rotation) {
            return Err(format!("`{}` is turned {}°: only 0, 90, 180 and 270 are written", pl.id, pl.rotation));
        }
        let panel = panels
            .iter()
            .find(|p| p["name"] == pl.id.as_str())
            .ok_or_else(|| format!("the sheet places `{}`, which was not laid flat", pl.id))?;
        placed.push((panel, pl));
    }
    // every part's outline on the sheet, to keep a saw's run-out and a V cut off its neighbours
    let footprints: Vec<Vec<P2>> = placed
        .iter()
        .map(|(panel, pl)| pts(&panel["outline"]).into_iter().map(|p| nest::to_sheet(pl, p)).collect())
        .collect();
    let others = |k: usize| -> Vec<Vec<P2>> {
        footprints.iter().enumerate().filter(|(j, _)| *j != k).map(|(_, f)| f.clone()).collect()
    };
    let mut cuts = Cuts { w: &mut w, opts, skipped: Vec::new(), mapped: Vec::new(), cleanup: Vec::new() };
    let (mut sawn, mut plain) = (Vec::new(), Vec::new());
    for (k, (panel, pl)) in placed.iter().enumerate() {
        let (s, p) = cuts.head_folds(panel, Place::On(pl), &others(k));
        sawn.extend(s);
        plain.extend(p);
    }
    cuts.finish_folds(sawn);
    for step in STEPS {
        for (k, (panel, pl)) in placed.iter().enumerate() {
            cuts.panel(panel, Place::On(pl), &others(k), step);
        }
    }
    cuts.plain_folds(plain);
    for (k, (panel, pl)) in placed.iter().enumerate() {
        cuts.w.mark("V cuts");
        cuts.folds(panel, Place::On(pl), &others(k));
    }
    for (k, (panel, pl)) in placed.iter().enumerate() {
        cuts.w.mark("V cuts");
        cuts.vcuts(panel, Place::On(pl), &others(k));
    }
    let mut carved = Vec::new();
    for (panel, pl) in &placed {
        carved.extend(cuts.carve(panel, Place::On(pl)));
    }
    cuts.carve_runs(carved);
    // The parts an onion skin holds (the small ones) go first and are cut free before the larger
    // parts, which are still holding the sheet down while that is done.
    let (skinned, rest): (Vec<_>, Vec<_>) =
        placed.iter().partition(|(panel, _)| cuts.skin(panel, false).is_some());
    for (panel, pl) in &skinned {
        cuts.outline(panel, Place::On(pl));
    }
    if !skinned.is_empty() {
        cuts.finish();
    }
    for (panel, pl) in &rest {
        cuts.outline(panel, Place::On(pl));
    }
    cuts.finish();
    let skipped = cuts.report();
    Ok((w.out, skipped))
}

/// A file name the machine's PC takes: letters, digits, `-` and `_`.
pub(crate) fn file_stem(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if s.is_empty() { "panel".into() } else { s }
}

pub(crate) fn unique(stem: String, taken: &mut Vec<String>) -> String {
    let mut name = stem.clone();
    let mut n = 2;
    while taken.iter().any(|t| t.eq_ignore_ascii_case(&name)) {
        name = format!("{stem}_{n}");
        n += 1;
    }
    taken.push(name.clone());
    name
}

/// The export slot: lays the matching panels flat and nests them with the plugin's own `nest`
/// (`layout` `sheets`, one CIX per sheet), or lays them flat only (`panels`, one CIX per panel),
/// and zips the files with `report.txt`.
pub fn export(options: &Value, run: crate::Run) -> Result<Vec<u8>, String> {
    Ok(zip(&files(options, run)?))
}

/// What `export` zips, as (file name, bytes): the CIX files, the paperwork and `report.txt`,
/// cut with the form's tooling (this exporter never reads a tooling file). The command plugin's
/// `cix` entry goes through `crate::post` too, so both refuse parts nested closer than the router.
pub fn files(options: &Value, run: crate::Run) -> Result<Vec<(String, Vec<u8>)>, String> {
    let tools = Opts::from_options(options)?;
    // slots are checked against, and relieved for, the router that cuts them
    let mut options = options.clone();
    options["router_dia"] = serde_json::json!(tools.router_dia);
    crate::post::files(&options, run, &BiesseCix, &tools, &crate::tooling::Source::Form, None, "")
}

/// The Biesse CIX post: one CIX per sheet or panel, and a bSuite worklist for the job.
pub struct BiesseCix;

impl crate::post::Post for BiesseCix {
    fn id(&self) -> &'static str {
        "biesse-cix"
    }

    fn ext(&self) -> Option<&'static str> {
        Some("cix")
    }

    fn run_time(&self, program: &str, tools: &Opts, options: &serde_json::Value) -> Option<(f64, String)> {
        let feed = options["time_feed"].as_f64().filter(|f| *f > 0.0).unwrap_or(crate::time::CIX_FEED);
        let seconds = crate::time::cix(program, feed, &tools.v_tool, tools.carve_feed);
        Some((seconds, format!("at an assumed {} mm/min", num_short(feed))))
    }

    fn notes(&self, tools: &Opts) -> String {
        let mut report = String::from("Biesse CIX export (cutwork-cix)\n\n");
        report.push_str(
            "Written like programs that have cut parts on the Rover (origin 5, corner 2, ramped routs).\n\
             Grooves and V cuts have not been cut on the machine yet: check those sheets in bSolid.\n\n",
        );
        if tools.router_tool.is_empty() {
            report.push_str("No router tool named: ROUT macros carry no TNM.\n\n");
        }
        if !tools.saw_tool.is_empty() {
            let _ = writeln!(
                report,
                "Edge-to-edge grooves sawn with {} ({} kerf, Ø{}) as GEO + CUT_GEO: not yet cut on the machine, \
                 check them in bSolid.\n",
                tools.saw_tool, num_short(tools.saw_kerf), num_short(tools.saw_dia)
            );
        }
        if tools.pass_depth > 0.0 || tools.peck_depth > 0.0 {
            let _ = writeln!(
                report,
                "Stepped as the macros' own passes (VTR): routs {} mm a pass, bores {} mm a peck. \
                 Not yet cut on the machine: check the passes in bSolid.\n",
                if tools.pass_depth > 0.0 { num_short(tools.pass_depth) } else { "full depth".into() },
                if tools.peck_depth > 0.0 { num_short(tools.peck_depth) } else { "one plunge".into() },
            );
        }
        let skin = &tools.onion;
        if skin.thickness > 0.0 {
            let _ = writeln!(
                report,
                "Onion skin: through routs stop {} mm above the bottom of the board (DP/ZE to that depth, no 0.127 below){}. \
                 {} Not yet cut on the machine: check the depths in bSolid.\n",
                num_short(skin.thickness),
                match skin.on {
                    crate::tooling::SkinOn::Both => "",
                    crate::tooling::SkinOn::Outlines => ", outlines only",
                    crate::tooling::SkinOn::Cutouts => ", cut-outs only",
                },
                if skin.cleanup {
                    "A second ROUT round each skinned path, at full depth in one pass, comes after the skinned parts are cut \
                     and cuts the skin away; its feed is the tool's own (the cleanup feed is for G-code)."
                } else {
                    "No cleanup pass: break the parts out and trim the skin."
                }
            );
        }
        if tools.v_tool.is_empty() {
            report.push_str("No V tool named: mitred ends are routed square.\n\n");
        } else {
            let _ = writeln!(
                report,
                "V cuts with {} ({}° included), tip {} mm below the board, before the outlines, up to 25.4 mm past \
                 each corner: check them in simulation.\n",
                tools.v_tool, num_short(tools.v_angle), num_short(tools.v_extra)
            );
        }
        report
    }

    fn panel(&self, panel: &Value, tools: &Opts) -> Result<(String, Vec<String>), String> {
        Ok(panel_cix(panel, tools))
    }

    fn sheet(&self, sheet: &Value, size: [f64; 2], panels: &[Value], tools: &Opts) -> Result<(String, Vec<String>), String> {
        sheet_cix(sheet, size, panels, tools)
    }

    /// The worklist that loads every CIX in order, named for the job: S2M's `.bwkl` (the
    /// default), the Rover's own `.wlist`, or none (`worklist` `none` or `false`).
    fn cuts(&self, program: &str) -> bool {
        program.contains("BEGIN MACRO")
    }

    fn job_files(&self, programs: &[(String, String)], params: &Value, job: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
        let format = match &params["worklist"] {
            Value::Bool(false) => "none",
            Value::String(f) => f.as_str(),
            _ => "bwkl",
        };
        if !matches!(format, "bwkl" | "wlist" | "none") {
            return Err(format!("unknown worklist `{format}`: bwkl, wlist or none"));
        }
        if format == "none" {
            return Ok(Vec::new());
        }
        let folder = params["worklist_folder"].as_str().unwrap_or(WORKLIST_FOLDER);
        let name = if job.is_empty() { "worklist".to_string() } else { file_stem(job) };
        let text = if format == "wlist" { worklist(programs, folder) } else { bwkl(programs, folder) };
        Ok(vec![(format!("{name}.{format}"), text.into_bytes())])
    }
}

/// The machine PC's folder that bSuite loads programs from by default.
pub const WORKLIST_FOLDER: &str = "C:/WNC/home/d_xnc/P_P/";

fn xml_attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A `MAINDATA` value of a CIX file we wrote (`LPX`, `MATERIAL`), unquoted.
fn maindata(cix: &str, key: &str) -> String {
    cix.lines()
        .map(str::trim)
        .find_map(|l| l.strip_prefix(&format!("{key}=")))
        .map(|v| v.trim_matches('"').replace("\"\"", "\""))
        .unwrap_or_default()
}

/// A GUID-shaped id that is the same for the same name and place in the list.
fn item_id(name: &str, k: usize) -> String {
    let a = crc32(format!("{k}:{name}").as_bytes());
    let b = crc32(format!("{name}:{k}:b").as_bytes());
    let c = crc32(format!("c:{name}:{k}").as_bytes());
    let d = crc32(format!("{k}:d:{name}").as_bytes());
    format!(
        "{a:08x}-{:04x}-4{:03x}-{:04x}-{:04x}{d:08x}",
        b >> 16, b & 0x0fff, 0x8000 | (c >> 16 & 0x3fff), c & 0xffff
    )
}

/// A bSuite worklist (`.wlist`, Version 5, as a Rover keeps in `p_p/dstn`): one item
/// per CIX, in order, quantity 1, each pointing at `folder` + its file name, with its panel size
/// from the file's `MAINDATA` and its material as the description. UTF-8 with a BOM, CRLF.
pub fn worklist(programs: &[(String, String)], folder: &str) -> String {
    let mut folder = folder.trim().replace('\\', "/");
    if !folder.is_empty() && !folder.ends_with('/') {
        folder.push('/');
    }
    let mut x = String::from("\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Worklist Description=\"\" Version=\"5\">\n  <Items>\n");
    for (k, (name, cix)) in programs.iter().enumerate() {
        let var = |v: &str| {
            let e = maindata(cix, v);
            let value = e.parse::<f64>().map(|f| format!("{f}")).unwrap_or_else(|_| e.clone());
            format!(
                "              <ParametricVariable TypeCode=\"String\" VariableName=\"{v}\" Expression=\"{}\" ExpressionValue=\"{}\" MeasureUnit=\"\" />\n",
                xml_attr(&e), xml_attr(&value)
            )
        };
        let _ = write!(
            x,
            "    <CadProgramWorklistItem Id=\"{}\" Name=\"{}\" Counter=\"0\" Label=\"\" Quantity=\"1\" Description=\"{}\" UsingDefaultOrigins=\"true\" LastAccess=\"01/01/0001 00:00:00\" ProgramUri=\"file:///{}{}\">\n\
             \x20     <ExecutionTimeData ExecutionTime=\"00:00:00\" DateTime=\"01/01/0001 00:00:00\" Quantity=\"0\" />\n\
             \x20     <Origins />\n\
             \x20     <ProgramDocumentNode Id=\"document\" Name=\"document\">\n\
             \x20       <Variables />\n\
             \x20       <Children>\n\
             \x20         <ProgramPanelNode Id=\"1001\" Name=\"P1001\">\n\
             \x20           <Variables>\n{}{}{}\
             \x20           </Variables>\n\
             \x20           <ExecutionParameters />\n\
             \x20           <Children />\n\
             \x20         </ProgramPanelNode>\n\
             \x20       </Children>\n\
             \x20     </ProgramDocumentNode>\n\
             \x20     <PropertyBags />\n\
             \x20   </CadProgramWorklistItem>\n",
            item_id(name, k),
            xml_attr(name),
            xml_attr(&maindata(cix, "MATERIAL")),
            xml_attr(folder.trim_start_matches("file:///")),
            xml_attr(name),
            var("LPX"), var("LPY"), var("LPZ"),
        );
    }
    x.push_str("  </Items>\n  <Variables />\n</Worklist>");
    x.replace('\n', "\r\n")
}

/// A material as S2M writes it in a worklist's Description: spaces and slashes to `_`.
fn s2m_material(m: &str) -> String {
    m.chars().map(|c| if c == ' ' || c == '/' || c == '\\' { '_' } else { c }).collect()
}

/// The worklist S2M writes beside its CIX files (`.bwkl`), which the shop loads on the Rover:
/// one `ProgramWorklistItem` per CIX, in order, quantity 1, `File` the program's path on the
/// machine's PC, its panel size from the file's `MAINDATA` and its material as S2M spells it.
/// Every item carries the same ID, as S2M's do. ASCII XML, no BOM, CRLF, ending in a newline.
pub fn bwkl(programs: &[(String, String)], folder: &str) -> String {
    let mut folder = folder.trim().trim_start_matches("file:///").replace('/', "\\");
    if !folder.is_empty() && !folder.ends_with('\\') {
        folder.push('\\');
    }
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Worklist Description=\"\">\n  <RowCollection>\n");
    for (name, cix) in programs {
        let _ = writeln!(
            x,
            "    <ProgramWorklistItem File=\"{}{}\" Quantity=\"1\" Counter=\"0\" ExecutionTime=\"--:--:--\" IsExecutionTimeDirty=\"true\" HashCode=\"\" Description=\"{}\" OriginId=\"-1\" ID=\"ca68af6b-43ec-486a-af61-f591dc6abcf9\" Label=\"\">\n      <Parameters>",
            xml_attr(&folder), xml_attr(name), xml_attr(&s2m_material(&maindata(cix, "MATERIAL")))
        );
        for v in ["LPX", "LPY", "LPZ"] {
            let _ = writeln!(
                x,
                "        <Parameter Name=\"{v}\" Value=\"{}\" Scope=\"P1001\" Type=\"System.String\" />",
                xml_attr(&maindata(cix, v))
            );
        }
        x.push_str("      </Parameters>\n    </ProgramWorklistItem>\n");
    }
    x.push_str("  </RowCollection>\n</Worklist>\n");
    x.replace('\n', "\r\n")
}

/// A thickness for a file name: `18`, `18.5`.
pub(crate) fn num_short(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// A zip of stored (uncompressed) files.
pub fn zip(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut central) = (Vec::new(), Vec::new());
    let u16le = |v: &mut Vec<u8>, n: u16| v.extend_from_slice(&n.to_le_bytes());
    let u32le = |v: &mut Vec<u8>, n: u32| v.extend_from_slice(&n.to_le_bytes());
    for (name, data) in files {
        let (crc, size, offset) = (crc32(data), data.len() as u32, out.len() as u32);
        // local header: version 2.0, no flags, stored, 1980-01-01 00:00
        u32le(&mut out, 0x0403_4b50);
        for n in [20, 0, 0, 0, 0x21] {
            u16le(&mut out, n);
        }
        for n in [crc, size, size] {
            u32le(&mut out, n);
        }
        u16le(&mut out, name.len() as u16);
        u16le(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        u32le(&mut central, 0x0201_4b50);
        for n in [20, 20, 0, 0, 0, 0x21] {
            u16le(&mut central, n);
        }
        for n in [crc, size, size] {
            u32le(&mut central, n);
        }
        for n in [name.len() as u16, 0, 0, 0, 0] {
            u16le(&mut central, n);
        }
        u32le(&mut central, 0);
        u32le(&mut central, offset);
        central.extend_from_slice(name.as_bytes());
    }
    let (cd_offset, cd_size) = (out.len() as u32, central.len() as u32);
    out.extend_from_slice(&central);
    u32le(&mut out, 0x0605_4b50);
    for n in [0, 0, files.len() as u16, files.len() as u16] {
        u16le(&mut out, n);
    }
    u32le(&mut out, cd_size);
    u32le(&mut out, cd_offset);
    u16le(&mut out, 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn side() -> Value {
        json!({
            "name": "Base Side L", "material": "Birch plywood", "thickness": 18.0,
            "size": [700.0, 500.0], "flipped": false,
            "outline": [[0, 0], [700, 0], [700, 500], [0, 500]],
            "holes": [],
            "ops": [
                {"kind": "bore", "face": "ref", "center": [37, 32, 0], "diameter": 5.0, "depth": 12.0,
                 "through": false, "axis": [0, 0, 1]},
                {"kind": "bore", "face": "ref", "center": [100, 100, 0], "diameter": 8.0, "depth": 18.0,
                 "through": true, "axis": [0, 0, 1]},
                {"kind": "bore", "face": "edge", "center": [0, 250, 9], "diameter": 8.0, "depth": 30.0,
                 "through": false, "axis": [1, 0, 0]},
                {"kind": "pocket", "face": "ref", "center": [350, 10, 0], "diameter": 0.0, "depth": 8.0,
                 "through": false, "axis": [0, 0, 1],
                 "outline": [[0, 7, 0], [700, 7, 0], [700, 13, 0], [0, 13, 0]]},
                {"kind": "pocket", "face": "back", "center": [350, 250, 18], "diameter": 0.0, "depth": 5.0,
                 "through": false, "axis": [0, 0, -1], "outline": []}
            ]
        })
    }

    fn values(cix: &str, name: &str) -> Vec<String> {
        cix.lines()
            .filter_map(|l| l.trim().strip_prefix(&format!("PARAM,NAME={name},VALUE=")))
            .map(String::from)
            .collect()
    }

    #[test]
    fn pecks_and_passes_are_the_macros_own_vtr() {
        // none asked: no VTR, the output as before
        let (cix, _) = panel_cix(&side(), &Opts::default());
        assert!(values(&cix, "VTR").is_empty());
        let opts = Opts { peck_depth: 10.0, pass_depth: 5.0, router_dia: 6.0, ..Opts::default() };
        let (cix, _) = panel_cix(&side(), &opts);
        // each macro with its VTR: 12 and 18.1 deep bores in 10 pecks, the 8 deep groove in 5 passes
        let macros: Vec<(&str, Option<String>)> = cix
            .split("BEGIN MACRO")
            .skip(1)
            .map(|m| (m.lines().nth(1).unwrap().trim(), values(m, "VTR").pop()))
            .filter(|(n, _)| *n == "NAME=BG" || *n == "NAME=ROUT")
            .collect();
        assert_eq!(macros, [
            ("NAME=BG", Some("2".into())), ("NAME=BG", Some("2".into())), ("NAME=ROUT", Some("2".into())),
        ]);
        // a cut no deeper than a step is one pass
        assert_eq!((passes(5.0, 5.0), passes(5.01, 5.0), passes(18.1, 6.0), passes(30.0, 0.0)), (1, 2, 4, 1));
    }

    #[test]
    fn a_panel_gets_the_rovers_header_and_native_bores() {
        let (cix, skipped) = panel_cix(&side(), &Opts::default());
        assert!(cix.starts_with("BEGIN ID CID3\n  REL=5.0\nEND ID\nBEGIN MAINDATA\n"));
        assert!(cix.contains("LPX=700.0000") && cix.contains("LPY=500.0000") && cix.contains("LPZ=18.0000"));
        assert!(cix.contains("MATERIAL=\"Birch plywood\""));
        assert!(cix.contains("ORLST=\"5\""), "the origin the Rover's own programs run on");
        assert_eq!(cix.matches("NAME=GEO\n").count(), 0);
        assert_eq!(cix.matches("NAME=BG\n").count(), 2);
        assert!(values(&cix, "CRN").iter().all(|c| c == "\"2\""));
        // depth positive; a through bore goes 0.1 below the board, THR always NO
        assert_eq!(values(&cix, "DP")[..2], ["12.0000".to_string(), "18.1000".to_string()]);
        assert_eq!(values(&cix, "THR")[..2], ["NO".to_string(), "NO".to_string()]);
        // the edge bore and the underside pocket are listed, not written
        assert_eq!(skipped.len(), 3, "{skipped:?}");
        assert!(skipped.iter().any(|s| s.contains("an edge")));
        assert!(skipped.iter().any(|s| s.contains("underside")));
        // a plain rectangle is not routed round
        assert!(!cix.lines().any(|l| l.trim() == "PARAM,NAME=CRC,VALUE=2"));
    }

    #[test]
    fn a_groove_is_one_pass_down_its_middle() {
        let opts = Opts { router_tool: "E6".into(), router_dia: 6.0, ..Opts::default() };
        let (cix, skipped) = panel_cix(&side(), &opts);
        assert_eq!(cix.matches("NAME=ROUT\n").count(), 1);
        let rout = &cix[cix.find("NAME=ROUT").unwrap()..];
        assert!(rout.contains("PARAM,NAME=CRC,VALUE=0"));
        assert!(rout.contains("PARAM,NAME=TNM,VALUE=\"E6\""));
        assert!(rout.contains("PARAM,NAME=DP,VALUE=-12.7000"));
        // end to end along the groove's middle, y 10: down a ramp from 12.7 above to 8 deep
        // (20.7 over 41.4) and back, along, and up a ramp back along it
        let id = values(rout, "ID")[0].clone();
        assert!(rout.contains(&format!("NAME=START_POINT\n        PARAM,NAME=ID,VALUE={id}\n        PARAM,NAME=X,VALUE=700.0000\n        PARAM,NAME=Y,VALUE=10.0000")));
        let ends: Vec<(String, String)> = values(rout, "XE").into_iter().zip(values(rout, "ZE")).collect();
        let want = [("658.6000", "20.7000"), ("700.0000", "0.0000"), ("0.0000", "0.0000"), ("41.4000", "-20.7000")];
        assert_eq!(ends, want.map(|(a, b)| (a.to_string(), b.to_string())));
        assert_eq!(skipped.len(), 2, "a groove as wide as the router is not flagged");
    }

    #[test]
    fn a_shaped_panel_and_its_cutout_are_routed_through() {
        let mut p = side();
        p["ops"] = json!([]);
        // an L: notch out of one corner, and a square through cut-out (clockwise)
        p["outline"] = json!([[0, 0], [700, 0], [700, 400], [600, 400], [600, 500], [0, 500]]);
        p["holes"] = json!([[[100, 100], [100, 200], [200, 200], [200, 100]]]);
        let (cix, _) = panel_cix(&p, &Opts::default());
        assert_eq!(cix.matches("NAME=ROUT\n").count(), 2);
        assert_eq!(values(&cix, "CRC"), ["2", "2"]);
        assert_eq!(values(&cix, "THR"), ["NO", "NO"]);
        // the outline routed last: onto the middle of the 700 side, the 6 corners, the middle, one
        // tool width on, up the ramp; 18 + 0.127 deep from 12.7 above
        let last = &cix[cix.rfind("NAME=ROUT").unwrap()..];
        assert_eq!(last.matches("NAME=LINE_EP").count(), 10);
        let ze = values(last, "ZE");
        assert_eq!((ze[0].as_str(), ze[9].as_str()), ("30.8270", "-30.8270"));
        assert!(!last.contains("TNM"), "no tool named: no TNM");
    }

    fn skinned(on: crate::tooling::SkinOn, cleanup: bool) -> Opts {
        Opts { onion: crate::tooling::OnionSkin { thickness: 0.5, on, cleanup, ..Default::default() }, ..Opts::default() }
    }

    fn shaped() -> Value {
        let mut p = side();
        p["ops"] = json!([]);
        p["outline"] = json!([[0, 0], [700, 0], [700, 400], [600, 400], [600, 500], [0, 500]]);
        p["holes"] = json!([[[100, 100], [100, 200], [200, 200], [200, 100]]]);
        p
    }

    #[test]
    fn an_onion_skin_stops_routs_short_and_the_cleanup_cuts_through_last() {
        use crate::tooling::SkinOn;
        // 18 - 0.5 deep from 12.7 above: 30.2; not through
        let (cix, _) = panel_cix(&shaped(), &skinned(SkinOn::Both, false));
        assert_eq!(cix.matches("NAME=ROUT\n").count(), 2);
        for r in routs(&cix) {
            assert_eq!(deepest_ze(r), "30.2000");
        }
        // with the cleanup: the cut-out, the outline, then both again at full depth in one pass
        let opts = Opts { pass_depth: 6.0, ..skinned(SkinOn::Both, true) };
        let (cix, _) = panel_cix(&shaped(), &opts);
        let r = routs(&cix);
        assert_eq!(r.len(), 4);
        let first_ze: Vec<String> = r.iter().map(|m| deepest_ze(m)).collect();
        assert_eq!(first_ze, ["30.2000", "30.2000", "30.8270", "30.8270"]);
        let vtr: Vec<Option<String>> = r.iter().map(|m| values(m.split("NAME=START_POINT").next().unwrap(), "VTR").pop()).collect();
        assert_eq!(vtr, [Some("3".into()), Some("3".into()), None, None]);
        assert_eq!(values(&cix, "CRC"), ["2", "2", "2", "2"]);
        // outlines only: the cut-out goes through
        let (cix, _) = panel_cix(&shaped(), &skinned(SkinOn::Outlines, false));
        let ze: Vec<String> = routs(&cix).iter().map(|m| deepest_ze(m)).collect();
        assert_eq!(ze, ["30.8270", "30.2000"]);
        // too thick for the board: through, and listed once
        let mut thick = skinned(SkinOn::Both, false);
        thick.onion.thickness = 20.0;
        let (cix, skipped) = panel_cix(&shaped(), &thick);
        assert!(routs(&cix).iter().all(|m| deepest_ze(m) == "30.8270"));
        assert_eq!(skipped.iter().filter(|s| s.contains("onion skin 20 mm")).count(), 1, "{skipped:?}");
        assert!(crate::post::Post::notes(&BiesseCix, &opts).contains("Onion skin"));
    }

    /// A board with one opening right through it, read as flatten reads it: a hole and a
    /// through pocket with the same outline.
    fn opening(ring: &[[i64; 2]]) -> Value {
        let mut p = side();
        let n = ring.len() as f64;
        let c = [ring.iter().map(|q| q[0]).sum::<i64>() as f64 / n, ring.iter().map(|q| q[1]).sum::<i64>() as f64 / n];
        p["holes"] = json!([ring]);
        p["ops"] = json!([{"kind": "pocket", "face": "ref", "center": [c[0], c[1], 0], "depth": 18.0,
            "through": true, "axis": [0, 0, 1], "outline": ring}]);
        p
    }

    const WINDOW: [[i64; 2]; 4] = [[100, 100], [300, 100], [300, 250], [100, 250]];
    const SLOT: [[i64; 2]; 4] = [[100, 100], [300, 100], [300, 108], [100, 108]];

    #[test]
    fn a_rectangular_cut_out_is_routed_round_once_and_not_cleared() {
        use crate::tooling::SkinOn;
        let p = opening(&WINDOW);
        let opts = Opts { router_dia: 10.0, ..Opts::default() };
        let (cix, _) = panel_cix(&p, &opts);
        // only the loop round the window, compensated: no passes down the middle (CRC 0)
        assert_eq!(values(&cix, "CRC"), ["2"]);
        assert_eq!(values(routs(&cix)[0], "ZE")[0], "30.8270");
        // with a skin, nothing goes through: 18 - 0.5 from 12.7 above
        let opts = Opts { router_dia: 10.0, ..skinned(SkinOn::Both, false) };
        let (cix, _) = panel_cix(&p, &opts);
        assert_eq!(values(&cix, "CRC"), ["2"]);
        assert_eq!(values(routs(&cix)[0], "ZE")[0], "30.2000");
        assert!(!cix.contains("30.8270"));
    }

    #[test]
    fn an_l_shaped_cut_out_is_routed_round_once() {
        let p = opening(&[[100, 100], [300, 100], [300, 200], [200, 200], [200, 300], [100, 300]]);
        let (cix, _) = panel_cix(&p, &Opts { router_dia: 10.0, ..Opts::default() });
        assert_eq!(values(&cix, "CRC"), ["2"]);
    }

    #[test]
    fn a_through_slot_is_cut_down_its_middle_and_not_round_its_edge() {
        let p = opening(&SLOT);
        // narrower than the router, with a bit that fits: that bit's passes only
        let opts = Opts { router_dia: 10.0, groove_tools: vec![("G6".into(), 6.0)], ..Opts::default() };
        let (cix, _) = panel_cix(&p, &opts);
        assert_eq!(values(&cix, "CRC"), ["0", "0"]);
        assert!(values(&cix, "TNM").iter().all(|t| t.contains("G6")));
        // as wide as the router: one pass of it
        let (cix, _) = panel_cix(&p, &Opts { router_dia: 8.0, ..Opts::default() });
        assert_eq!(values(&cix, "CRC"), ["0"]);
        // no bit fits: nothing is cut, and it is said once
        let (cix, skipped) = panel_cix(&p, &Opts { router_dia: 10.0, ..Opts::default() });
        assert!(routs(&cix).is_empty());
        assert_eq!(skipped.iter().filter(|s| s.starts_with("NOT CUT")).count(), 1, "{skipped:?}");
    }

    #[test]
    fn a_shaped_opening_narrower_than_the_router_is_not_cut() {
        let p = opening(&[[100, 100], [300, 100], [300, 108], [108, 108], [108, 300], [100, 300]]);
        let (cix, skipped) = panel_cix(&p, &Opts { router_dia: 10.0, ..Opts::default() });
        assert!(routs(&cix).is_empty());
        assert!(skipped.iter().any(|s| s.contains("NOT CUT") && s.contains("narrower")), "{skipped:?}");
    }

    #[test]
    fn on_a_sheet_every_cleanup_comes_after_every_outline() {
        let sheet = json!({"index": 1, "material": "Birch plywood", "thickness": 18.0, "parts": [
            {"id": "Base Side L", "x": 10.0, "y": 10.0, "rotation": 0, "length": 700.0, "width": 500.0, "origin": [0.0, 0.0]},
            {"id": "Base Side L", "x": 722.0, "y": 10.0, "rotation": 90, "length": 500.0, "width": 700.0, "origin": [0.0, 0.0]}]});
        let (cix, _) = sheet_cix(&sheet, [2800.0, 2070.0], &[shaped()], &skinned(crate::tooling::SkinOn::Both, true)).unwrap();
        let ze: Vec<String> = routs(&cix).iter().map(|m| deepest_ze(m)).collect();
        assert_eq!(ze.len(), 8);
        assert!(ze[..4].iter().all(|z| z == "30.2000") && ze[4..].iter().all(|z| z == "30.8270"), "{ze:?}");
    }

    #[test]
    fn a_sheet_places_its_parts_and_cuts_outlines_last() {
        let sheet = json!({"index": 1, "material": "Birch plywood", "thickness": 18.0, "parts": [
            {"id": "Base Side L", "x": 10.0, "y": 10.0, "rotation": 0, "length": 700.0, "width": 500.0, "origin": [0.0, 0.0]},
            {"id": "Base Side L", "x": 722.0, "y": 10.0, "rotation": 90, "length": 500.0, "width": 700.0, "origin": [0.0, 0.0]}]});
        let (cix, _) = sheet_cix(&sheet, [2800.0, 2070.0], &[side()], &Opts::default()).unwrap();
        assert!(cix.contains("LPX=2800.0000") && cix.contains("LPZ=18.0000"));
        assert_eq!(cix.matches("NAME=BG\n").count(), 4);
        // the second copy's 5 mm bore at (37, 32), turned a quarter: (722 + 500 - 32, 10 + 37)
        assert!(cix.contains("PARAM,NAME=X,VALUE=1190.0000\n        PARAM,NAME=Y,VALUE=47.0000"));
        // on a sheet every outline is cut, after every bore
        assert_eq!(values(&cix, "CRC").iter().filter(|c| *c == "2").count(), 2);
        let last_bore = cix.rfind("NAME=BG").unwrap();
        let first_outline = cix.find("PARAM,NAME=CRC,VALUE=2").unwrap();
        assert!(first_outline > last_bore);
        let bad = json!({"material": "MDF", "thickness": 18.0, "parts": [
            {"id": "Nope", "x": 0.0, "y": 0.0, "rotation": 0, "length": 1.0, "width": 1.0, "origin": [0.0, 0.0]}]});
        assert!(sheet_cix(&bad, [2800.0, 2070.0], &[side()], &Opts::default()).is_err());
    }

    #[test]
    fn a_routed_part_matches_the_rovers_own_program() {
        // TESTOUT_02N.cix, cut on the Rover 2026-12-18: a 482.6 x 279.4 part in 1/4 in, with the
        // 1/2 in router (DIA 11.2 in that program)
        let w = &mut Writer::new(2438.4, 1219.2, 6.35, "1/4 Prefinished Maple");
        let part = [[12.7, 12.7], [495.3, 12.7], [495.3, 292.1], [12.7, 292.1]];
        w.rout(&part, true, 6.35, true, CRC_RIGHT, "1_2CS", 11.2);
        let cix = &w.out;
        assert!(cix.contains("ORLST=\"5\""));
        let head = "NAME=ROUT\n        PARAM,NAME=ID,VALUE=\"P1001\"\n        PARAM,NAME=CRN,VALUE=\"2\"\n        \
PARAM,NAME=SIDE,VALUE=0\n        PARAM,NAME=DIA,VALUE=11.2000\n        PARAM,NAME=AZ,VALUE=90\n        \
PARAM,NAME=TNM,VALUE=\"1_2CS\"\n        PARAM,NAME=CRC,VALUE=2\n        PARAM,NAME=TCL,VALUE=1\n        \
PARAM,NAME=BFC,VALUE=YES\n        PARAM,NAME=DP,VALUE=-12.7000\n";
        assert!(cix.contains(head), "{cix}");
        assert!(cix.contains("NAME=START_POINT\n        PARAM,NAME=ID,VALUE=\"P1001\"\n        PARAM,NAME=X,VALUE=292.3540\n        PARAM,NAME=Y,VALUE=292.1000\n"));
        let got: Vec<String> = values(cix, "XE").iter().zip(values(cix, "YE")).zip(values(cix, "ZE"))
            .map(|((x, y), z)| format!("{x} {y} {z}")).collect();
        let want = [
            "254.0000 292.1000 19.1770", "12.7000 292.1000 0.0000", "12.7000 12.7000 0.0000",
            "495.3000 12.7000 0.0000", "495.3000 292.1000 0.0000", "254.0000 292.1000 0.0000",
            "242.8000 292.1000 0.0000", "204.4460 292.1000 -19.1770",
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn crc32_and_zip_layout() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let z = zip(&[("a.cix".into(), b"hi".to_vec()), ("report.txt".into(), b"ok".to_vec())]);
        assert_eq!(&z[..4], &[0x50, 0x4b, 0x03, 0x04]);
        let end = z.len() - 22;
        assert_eq!(&z[end..end + 4], &[0x50, 0x4b, 0x05, 0x06]);
        assert_eq!(u16::from_le_bytes([z[end + 10], z[end + 11]]), 2);
    }

    #[test]
    fn file_names_are_plain_and_unique() {
        let mut taken = Vec::new();
        assert_eq!(unique(file_stem("Base Side L"), &mut taken), "Base_Side_L");
        assert_eq!(unique(file_stem("Base Side/L"), &mut taken), "Base_Side_L_2");
    }

    #[test]
    fn export_zips_a_cix_per_sheet_or_per_panel() {
        let mut run = |command: &str, args: Value| match command {
            "inspect.measure" if args["names_only"] == true => Ok(json!({"bodies": [{"name": "Top"}]})),
            "inspect.measure" => Ok(json!({"bodies": [{"name": "Top", "material": "MDF"}]})),
            _ => Ok(json!({
                "positions": [[0,0,0],[600,0,0],[600,300,0],[0,300,0],[0,0,18],[600,0,18],[600,300,18],[0,300,18]],
                "triangles": [[0,2,1],[0,3,2],[4,5,6],[4,6,7]]})),
        };
        let z = export(&json!({"layout": "panels"}), &mut run).unwrap();
        let text = String::from_utf8_lossy(&z);
        assert!(text.contains("Top.cix") && text.contains("report.txt"));
        assert!(text.contains("LPX=600.0000"));
        let z = export(&json!({}), &mut run).unwrap();
        let text = String::from_utf8_lossy(&z);
        assert!(text.contains("Sheet01_MDF_18.cix"), "sheets is the default layout");
        assert!(text.contains("LPX=2438.4000") && text.contains("LPY=1219.2000"), "a 4 x 8 sheet by default");
        assert!(!text.contains("PARAM,NAME=TNM,VALUE=\"1_2CS\""), "no tool names by default");
        assert!(text.contains("PARAM,NAME=CRC,VALUE=2"), "the top is routed out of the sheet");
        assert!(text.contains("nest_sheets.html") && text.contains("labels.html"));
        assert!(text.contains("Program #</small>Sheet01_MDF_18"));
        assert!(text.contains("<span>Sheet01_MDF_18</span><span>S1 #1</span>"));
        let z = export(&json!({"paperwork": false}), &mut run).unwrap();
        assert!(!String::from_utf8_lossy(&z).contains("labels.html"));
        assert!(export(&json!({"layout": "nope"}), &mut run).is_err());
    }

    #[test]
    fn the_exporter_refuses_spacing_narrower_than_the_router() {
        // refused before the design is read
        let mut run = |command: &str, _: Value| -> Result<Value, String> { panic!("{command} was run") };
        let e = export(&json!({"spacing": 6.0, "router_dia": 19.05}), &mut run).unwrap_err();
        assert!(e.contains("Part spacing 6 mm is narrower than the 19.05 mm router (from the form)"), "{e}");
    }

    fn dado(width: f64) -> Value {
        // the back dado along a 762 side, running edge to edge, 6.35 deep
        let (y0, y1) = (19.05, 19.05 + width);
        json!({
            "name": "CNC BC2 Left Side", "material": "3/4 Prefinished Maple Plywood", "thickness": 19.05,
            "size": [762.0, 584.2], "outline": [[0, 0], [762, 0], [762, 584.2], [0, 584.2]], "holes": [],
            "ops": [{"kind": "pocket", "face": "ref", "center": [381, (y0 + y1) / 2.0, 0], "depth": 6.35,
                     "through": false, "axis": [0, 0, 1],
                     "outline": [[0, y0, 0], [762, y0, 0], [762, y1, 0], [0, y1, 0]]}]
        })
    }

    fn shop() -> Opts {
        Opts::from_options(&json!({"router_tool": "1_2CS", "groove_tools": "1_4DS:6.35", "bore_map": "7=8"})).unwrap()
    }

    fn routs(cix: &str) -> Vec<&str> {
        cix.split("NAME=ROUT\n").skip(1).collect()
    }

    #[test]
    fn a_dado_narrower_than_the_router_is_cut_with_a_smaller_one_in_passes() {
        let (cix, skipped) = panel_cix(&dado(6.731), &shop());
        let r = routs(&cix);
        assert_eq!(r.len(), 2, "two 1/4 in passes clear 6.731");
        assert!(r.iter().all(|x| x.contains("TNM,VALUE=\"1_4DS\"") && x.contains("DIA,VALUE=6.3500")));
        assert!(!cix.contains("TNM,VALUE=\"1_2CS\""), "the 1/2 in router never cuts it");
        // the passes' edges are the dado's edges: centres 19.05 + 3.175 and 25.781 - 3.175
        let ys: Vec<String> = values(&cix, "Y");
        assert!(ys.contains(&"22.2250".to_string()) && ys.contains(&"22.6060".to_string()), "{ys:?}");
        assert!(skipped.is_empty(), "{skipped:?}");
    }

    /// Two boards on one sheet, each with a hole, a narrow groove and a dado.
    fn two_boards(a: [f64; 2], b: [f64; 2], opts: &Opts) -> String {
        let panel = |name: &str, s: [f64; 2]| json!({"name": name, "size": s, "thickness": 19.0,
            "outline": [[0, 0], [s[0], 0], [s[0], s[1]], [0, s[1]]], "holes": [], "ops": [
                {"kind": "bore", "face": "ref", "center": [50, 50], "diameter": 5, "depth": 12},
                {"kind": "pocket", "face": "ref", "depth": 6,
                 "outline": [[0, 100, 0], [s[0], 100, 0], [s[0], 106.731, 0], [0, 106.731, 0]]},
                {"kind": "pocket", "face": "ref", "depth": 6,
                 "outline": [[0, 150, 0], [s[0], 150, 0], [s[0], 169.05, 0], [0, 169.05, 0]]}]});
        let part = |name: &str, s: [f64; 2], x: f64| json!({"id": name, "x": x, "y": 0, "rotation": 0,
            "length": s[0], "width": s[1], "origin": [0, 0]});
        let sheet = json!({"material": "m", "thickness": 19.0, "parts": [part("a", a, 0.0), part("b", b, a[0] + 20.0)]});
        sheet_cix(&sheet, [2400.0, 1200.0], &[panel("a", a), panel("b", b)], opts).unwrap().0
    }

    #[test]
    fn a_sheet_is_drilled_then_grooved_then_routed() {
        let cix = two_boards([600.0, 400.0], [600.0, 400.0], &shop());
        let order: Vec<&str> = cix.split("BEGIN MACRO").skip(1).filter_map(|m| {
            if m.contains("NAME=BG\n") { Some("bore") }
            else if !m.contains("NAME=ROUT\n") { None }
            else if m.contains("1_4DS") { Some("groove") }
            else { Some("router") }
        }).collect();
        assert_eq!(order, ["bore", "bore", "groove", "groove", "groove", "groove", "router", "router", "router", "router", "router", "router"]);
    }

    #[test]
    fn small_skinned_parts_are_cut_free_before_the_larger_ones() {
        let mut opts = shop();
        opts.onion.thickness = 2.54;
        opts.onion.under_area = 0.1;
        opts.onion.cleanup = true;
        // the large board is placed first, and still has its outline cut last
        let cix = two_boards([900.0, 500.0], [300.0, 200.0], &opts);
        let routs: Vec<&str> = routs(&cix);
        let last: Vec<bool> = routs[routs.len() - 3..].iter()
            .map(|r| r.split("NAME=START_POINT").nth(1).unwrap().split("NAME=X,VALUE=").nth(1).unwrap()
                .lines().next().unwrap().parse::<f64>().unwrap() > 900.0)
            .collect();
        // skin then cleanup of the small one (right of x 900), then the large one
        assert_eq!(last, [true, true, false]);
    }

    #[test]
    fn a_groove_no_router_fits_is_left_out_and_listed() {
        let mut opts = shop();
        opts.groove_tools.clear();
        let (cix, skipped) = panel_cix(&dado(6.731), &opts);
        assert!(routs(&cix).is_empty(), "nothing is cut wider than the groove");
        assert!(skipped.iter().any(|s| s.starts_with("NOT CUT") && s.contains("6.7310")), "{skipped:?}");
    }

    #[test]
    fn a_groove_wider_than_the_router_is_cleared_and_a_stopped_one_keeps_its_length() {
        let mut p = dado(19.05);
        let (cix, _) = panel_cix(&p, &shop());
        let r = routs(&cix);
        assert_eq!(r.len(), 2);
        assert!(r.iter().all(|x| x.contains("TNM,VALUE=\"1_2CS\"")));
        // stopped 100 from each end: the cutter's centre stops half its width short
        p["ops"][0]["outline"] = json!([[100, 19.05, 0], [662, 19.05, 0], [662, 38.1, 0], [100, 38.1, 0]]);
        let (cix, skipped) = panel_cix(&p, &shop());
        let xs = values(&cix, "X").into_iter().chain(values(&cix, "XE")).collect::<Vec<_>>();
        assert!(xs.contains(&"106.3500".to_string()) && xs.contains(&"655.6500".to_string()), "{xs:?}");
        assert!(skipped.iter().any(|s| s.contains("stopped groove")));
    }

    fn sawing() -> Opts {
        Opts { saw_tool: "SAW4".into(), saw_kerf: 4.0, saw_dia: 120.0, ..shop() }
    }

    fn saws(cix: &str) -> Vec<&str> {
        cix.split("NAME=CUT_GEO\n").skip(1).collect()
    }

    #[test]
    fn an_edge_to_edge_groove_is_sawn_in_passes_along_geo_lines() {
        let (cix, skipped) = panel_cix(&dado(6.731), &sawing());
        assert!(routs(&cix).is_empty(), "no router touches it");
        let s = saws(&cix);
        assert_eq!(s.len(), 2, "two 4 mm kerfs clear 6.731");
        assert_eq!(cix.matches("NAME=GEO\n").count(), 2);
        assert!(s.iter().all(|x| x.contains("TNM,VALUE=\"SAW4\"") && x.contains("DP,VALUE=6.3500")
            && x.contains("TH,VALUE=120.0000") && x.contains("CRC,VALUE=0")));
        // each CUT_GEO names the GEO just before it
        let gids = values(&cix, "GID");
        let geo_ids: Vec<String> = cix.split("NAME=GEO\n").skip(1).map(|g| values(g, "ID")[0].clone()).collect();
        assert_eq!(gids, geo_ids);
        // the passes' edges are the dado's: blade middles 19.05 + 2 and 25.781 - 2, edge to edge
        let mut ys = values(&cix, "Y");
        ys.sort();
        assert_eq!(ys, ["21.0500".to_string(), "23.7810".to_string()]);
        let ends: Vec<(String, String)> = values(&cix, "X").into_iter().zip(values(&cix, "XE")).collect();
        assert!(ends.iter().all(|(x, xe)| (x == "0.0000" && xe == "762.0000") || (x == "762.0000" && xe == "0.0000")), "{ends:?}");
        assert!(values(&cix, "ZE").iter().all(|z| z == "0.0000"), "the depth is DP's, the line is flat");
        assert!(skipped.is_empty(), "{skipped:?}");
    }

    #[test]
    fn without_a_saw_named_every_groove_is_routed() {
        let (cix, _) = panel_cix(&dado(6.731), &shop());
        assert!(saws(&cix).is_empty() && !cix.contains("NAME=GEO\n"));
        assert_eq!(routs(&cix).len(), 2);
    }

    #[test]
    fn a_stopped_or_wide_groove_is_routed_even_with_a_saw() {
        let mut p = dado(6.731);
        p["ops"][0]["outline"] = json!([[100, 19.05, 0], [662, 19.05, 0], [662, 25.781, 0], [100, 25.781, 0]]);
        let (cix, skipped) = panel_cix(&p, &sawing());
        assert!(saws(&cix).is_empty());
        assert_eq!(routs(&cix).len(), 2);
        assert!(skipped.iter().any(|s| s.starts_with("ROUTED, NOT SAWN") && s.contains("stops inside")), "{skipped:?}");
        // a 3/4 dado is five kerfs: the router clears it, without a note
        let (cix, skipped) = panel_cix(&dado(19.05), &sawing());
        assert!(saws(&cix).is_empty());
        assert!(!skipped.iter().any(|s| s.contains("NOT SAWN")), "{skipped:?}");
    }

    #[test]
    fn a_saw_whose_run_out_reaches_a_neighbour_is_routed_instead() {
        // 6.35 deep with a 120 blade runs 26.9 out past each end
        assert!((saw_run_out(120.0, 6.35) - 26.85).abs() < 0.05);
        let p = dado(6.731);
        let sheet = |x2: f64| json!({"material": "m", "thickness": 19.05, "parts": [
            {"id": "CNC BC2 Left Side", "x": 10.0, "y": 10.0, "rotation": 0, "length": 762.0, "width": 584.2},
            {"id": "Next", "x": x2, "y": 10.0, "rotation": 0, "length": 100.0, "width": 584.2}]});
        let mut next = p.clone();
        next["name"] = json!("Next");
        next["size"] = json!([100.0, 584.2]);
        next["outline"] = json!([[0, 0], [100, 0], [100, 584.2], [0, 584.2]]);
        next["ops"] = json!([]);
        let panels = [p, next];
        // 12 apart: the blade would cut the next part
        let (cix, skipped) = sheet_cix(&sheet(784.0), [2800.0, 2070.0], &panels, &sawing()).unwrap();
        assert!(saws(&cix).is_empty());
        assert!(skipped.iter().any(|s| s.contains("NOT SAWN") && s.contains("neighbouring")), "{skipped:?}");
        // 60 apart: sawn, on the sheet
        let (cix, _) = sheet_cix(&sheet(832.0), [2800.0, 2070.0], &panels, &sawing()).unwrap();
        assert_eq!(saws(&cix).len(), 2);
        let xs: Vec<String> = values(&cix, "X").into_iter().chain(values(&cix, "XE")).collect();
        assert!(xs.contains(&"772.0000".to_string()) && xs.contains(&"10.0000".to_string()), "{xs:?}");
    }

    #[test]
    fn a_7mm_confirmat_is_drilled_8_and_its_countersink_is_listed() {
        let mut p = dado(6.731);
        p["ops"] = json!([
            {"kind": "bore", "face": "ref", "center": [37, 50, 0], "diameter": 7.0, "depth": 19.05, "through": true, "axis": [0, 0, 1]},
            {"kind": "countersink", "face": "back", "center": [37, 50, 19.05], "diameter": 10.0, "depth": 1.5, "through": false, "axis": [0, 0, -1]},
            {"kind": "bore", "face": "ref", "center": [37, 100, 0], "diameter": 5.0, "depth": 12.0, "through": false, "axis": [0, 0, 1]}]);
        let (cix, skipped) = panel_cix(&p, &shop());
        assert_eq!(values(&cix, "DIA"), ["8.0000", "5.0000"]);
        assert!(routs(&cix).is_empty(), "the countersink is not routed");
        assert!(skipped.iter().any(|s| s.contains("Ø10.0000 countersink") && s.contains("underside")), "{skipped:?}");
        assert!(skipped.iter().any(|s| s.contains("Ø7 bores in the model are drilled Ø8")));
        assert!(parse_bore_map("7=x").is_err() && parse_tools("1_4DS").is_err());
    }

    fn skin() -> Value {
        // a toe kick skin laid show face down: its mitre's long line at x 1200 underneath, the
        // short line at x 1180.95 on top
        json!({
            "name": "CNC TK1 Skin", "material": "Mahogany", "thickness": 19.05,
            "size": [1200.0, 101.6], "outline": [[0, 0], [1200, 0], [1200, 101.6], [0, 101.6]], "holes": [],
            "ops": [{"kind": "bevel", "face": "back", "center": [1190.475, 50.8, 9.525], "depth": 19.05,
                     "through": true, "axis": [-0.707, 0, 0.707],
                     "outline": [[1200, 0, 19.05], [1200, 101.6, 19.05], [1180.95, 101.6, 0], [1180.95, 0, 0]]}]
        })
    }

    /// Where a V cut starts and where its far end is, on the sheet.
    fn v_line(rout: &str) -> [(f64, f64); 2] {
        let f = |k: &str, i: usize| values(rout, k)[i].parse::<f64>().unwrap();
        // the ramp in, back to the start, then the far end
        assert!((f("X", 0) - f("XE", 1)).abs() < 1e-6 && (f("Y", 0) - f("YE", 1)).abs() < 1e-6);
        [(f("X", 0), f("Y", 0)), (f("XE", 2), f("YE", 2))]
    }

    #[test]
    fn a_mitre_is_v_cut_an_inch_past_its_corners() {
        let mut opts = shop();
        opts.v_tool = "VBIT".into();
        let (cix, skipped) = panel_cix(&skin(), &opts);
        let r = routs(&cix);
        assert_eq!(r.len(), 1, "a panel cut to size gets the V cut alone");
        assert!(r[0].contains("TNM,VALUE=\"VBIT\"") && r[0].contains("ZE,VALUE=32.0500") && r[0].contains("CRC,VALUE=0"));
        // moved out by the 0.3 below the board, and 25.4 past the corners at y 0 and 101.6
        assert_eq!(v_line(r[0]), [(1200.3, -25.4), (1200.3, 127.0)]);
        assert!(skipped.is_empty(), "{skipped:?}");
        // no V tool: the end is routed square and listed
        let (cix, skipped) = panel_cix(&skin(), &shop());
        assert!(!cix.contains("VBIT") && skipped.iter().any(|s| s.starts_with("NOT V-CUT")));
        assert!(routs(&cix).is_empty(), "a panel cut to size: its square end needs no routing");
        // show face up: cannot be V-cut
        let mut up = skin();
        up["ops"][0]["face"] = json!("ref");
        let (_, skipped) = panel_cix(&up, &opts);
        assert!(skipped.iter().any(|s| s.contains("long face up")));
    }

    #[test]
    fn on_a_sheet_the_v_cuts_come_before_any_outline() {
        let mut opts = Opts { onion: crate::tooling::OnionSkin { thickness: 0.5, cleanup: true, ..Default::default() }, ..shop() };
        opts.v_tool = "VBIT".into();
        let part = |x: f64| json!({"id": "CNC TK1 Skin", "x": x, "y": 40.0, "rotation": 0, "length": 1200.0, "width": 101.6, "origin": [0.0, 0.0]});
        let sheet = json!({"index": 1, "material": "Mahogany", "thickness": 19.05, "parts": [part(10.0), part(1240.0)]});
        let tools = |o: &Opts| -> Vec<String> {
            let (cix, skipped) = sheet_cix(&sheet, [2438.4, 1219.2], &[skin()], o).unwrap();
            assert!(skipped.is_empty(), "{skipped:?}");
            for r in routs(&cix).iter().filter(|r| r.contains("1_2CS")) {
                // all four corners, the mitred side too, ramped in as any closed outline
                assert_eq!((r.matches("NAME=LINE_EP").count(), r.contains("DP,VALUE=-12.7000")), (8, true));
            }
            routs(&cix).iter().map(|r| values(r, "TNM")[0].trim_matches('"').to_string()).collect()
        };
        // the skin's cleanup stays last
        assert_eq!(tools(&opts), ["VBIT", "VBIT", "1_2CS", "1_2CS", "1_2CS", "1_2CS"]);
        opts.onion.thickness = 0.0;
        assert_eq!(tools(&opts), ["VBIT", "VBIT", "1_2CS", "1_2CS"]);
    }

    #[test]
    fn a_v_cuts_run_past_a_corner_stops_short_of_other_parts_and_its_own() {
        // a block beyond the mitre's far end (y 111.6), straight ahead of its line: the cone
        // reaches 19.35, so 40 of room leaves 20.65 of run; in steps of 1 from 25.4 that is 20.4
        let (cix, skipped) = skin_and_block([1100.0, 151.6], 0.3);
        let v = routs(&cix).into_iter().find(|r| r.contains("VBIT")).unwrap().to_string();
        assert_eq!(v_line(&v), [(1210.3, -15.4), (1210.3, 132.0)]);
        assert!(skipped.iter().any(|s| s.contains("runs 25.4 and 20.4 mm past its corners, not 25.4")), "{skipped:?}");
        // an L whose mitred side ends at the inside corner: a run on would cut into the part
        let mut opts = shop();
        opts.v_tool = "VBIT".into();
        let mut p = skin();
        p["size"] = json!([1300.0, 201.6]);
        p["outline"] = json!([[0, 0], [1200, 0], [1200, 101.6], [1300, 101.6], [1300, 201.6], [0, 201.6]]);
        let (cix, skipped) = panel_cix(&p, &opts);
        let r = routs(&cix);
        assert_eq!(v_line(r[0]), [(1200.3, -25.4), (1200.3, 101.6)]);
        assert!(r[1].contains("1_2CS") && skipped.iter().any(|s| s.contains("runs 25.4 and 0 mm")), "{skipped:?}");
    }

    #[test]
    fn a_v_cut_lies_as_in_the_shops_own_mitre_program() {
        // the right side of MITER SHELF TOP AND BOTTOM.bpp: its V line runs from (1233.159134,
        // 748.863463) to (1249.872949, 1259.787156) for an edge from (1233.989598, 774.249883)
        // to (1249.042485, 1234.400736)
        let (a, b) = ([1233.989598, 774.249883], [1249.042485, 1234.400736]);
        let u = unit2([b[0] - a[0], b[1] - a[1]]);
        let inner = |p: P2| json!([p[0] - u[1] * 19.0, p[1] + u[0] * 19.0, 0.0]);
        let shelf = json!({"name": "Shelf", "material": "wood", "thickness": 19.0, "size": [1249.042485, 1234.400736],
            "outline": [[15.054025, 774.249883], a, b, [0.0, 1234.400736]], "holes": [],
            "ops": [{"kind": "bevel", "face": "back", "center": [1241.0, 1000.0, 9.5], "depth": 19.0, "through": true,
                     "outline": [[a[0], a[1], 19.0], [b[0], b[1], 19.0], inner(b), inner(a)]}]});
        let mut opts = shop();
        opts.v_tool = "VBIT".into();
        opts.v_extra = 0.0;
        let (cix, skipped) = panel_cix(&shelf, &opts);
        let r = routs(&cix);
        assert_eq!((r.len(), r[0].contains("VBIT"), r[1].contains("1_2CS")), (2, true, true), "{skipped:?}");
        let got = v_line(r[0]);
        for (g, w) in got.iter().zip([(1233.159134, 748.863463), (1249.872949, 1259.787156)]) {
            assert!((g.0 - w.0).abs() < 0.001 && (g.1 - w.1).abs() < 0.001, "{got:?}");
        }
    }

    #[test]
    fn a_part_mitred_on_every_side_is_said_to_come_loose() {
        let mut opts = shop();
        opts.v_tool = "VBIT".into();
        let (l, w, t) = (600.0, 400.0, 19.0);
        let side = |a: P2, b: P2, c: P2, d: P2| json!({"kind": "bevel", "face": "back", "center": [0, 0, 9.5], "depth": t, "through": true,
            "outline": [[a[0], a[1], t], [b[0], b[1], t], [c[0], c[1], 0.0], [d[0], d[1], 0.0]]});
        let mut p = json!({"name": "Lid", "material": "wood", "thickness": t, "size": [l, w], "outline": [[0, 0], [l, 0], [l, w], [0, w]], "holes": [],
            "ops": [side([0.0, 0.0], [l, 0.0], [l - t, t], [t, t]), side([l, 0.0], [l, w], [l - t, w - t], [l - t, t]),
                    side([l, w], [0.0, w], [t, w - t], [l - t, w - t]), side([0.0, w], [0.0, 0.0], [t, t], [t, w - t])]});
        let loose = |p: &Value| panel_cix(p, &opts).1.iter().any(|s| s.starts_with("LOOSE PART  Lid"));
        assert!(loose(&p));
        p["ops"].as_array_mut().unwrap().pop();
        assert!(!loose(&p));
    }

    #[test]
    fn a_v_cut_that_would_reach_a_neighbour_is_left_out() {
        let mut opts = shop();
        opts.v_tool = "VBIT".into();
        let part = |x: f64| json!({"id": "CNC TK1 Skin", "x": x, "y": 10.0, "rotation": 0, "length": 1200.0, "width": 101.6, "origin": [0.0, 0.0]});
        let near_one = json!({"index": 1, "material": "Mahogany", "thickness": 19.05, "parts": [part(10.0), part(1222.7)]});
        let (_, skipped) = sheet_cix(&near_one, [2438.4, 1219.2], &[skin()], &opts).unwrap();
        assert!(skipped.iter().any(|s| s.contains("neighbouring part")), "{skipped:?}");
        let apart = json!({"index": 1, "material": "Mahogany", "thickness": 19.05, "parts": [part(10.0), part(1240.0)]});
        let (cix, skipped) = sheet_cix(&apart, [2438.4, 2438.4], &[skin()], &opts).unwrap();
        assert!(!skipped.iter().any(|s| s.contains("neighbouring")), "{skipped:?}");
        assert_eq!(cix.matches("TNM,VALUE=\"VBIT\"").count(), 2);
    }

    /// The skin on a sheet with its mitre's long line at x 1210, from y 10 to 111.6, and a plain
    /// block whose corner nearest the sheet's origin is at `at`, cut with the V-bit's tip `v_extra`
    /// below the board.
    fn skin_and_block(at: P2, v_extra: f64) -> (String, Vec<String>) {
        let mut opts = shop();
        opts.v_tool = "VBIT".into();
        opts.v_extra = v_extra;
        let block = json!({"name": "Block", "material": "Mahogany", "thickness": 19.05, "size": [300.0, 101.6],
            "outline": [[0, 0], [300, 0], [300, 101.6], [0, 101.6]], "holes": [], "ops": []});
        let part = |id: &str, x: f64, y: f64, l: f64| {
            json!({"id": id, "x": x, "y": y, "rotation": 0, "length": l, "width": 101.6, "origin": [0.0, 0.0]})
        };
        let sheet = json!({"index": 1, "material": "Mahogany", "thickness": 19.05,
            "parts": [part("CNC TK1 Skin", 10.0, 10.0, 1200.0), part("Block", at[0], at[1], 300.0)]});
        sheet_cix(&sheet, [2438.4, 1219.2], &[skin(), block], &opts).unwrap()
    }

    #[test]
    fn a_v_cut_keeps_its_whole_cone_off_a_neighbour() {
        let v_cuts = |cix: &str| cix.matches("TNM,VALUE=\"VBIT\"").count();
        // 0.3 below: the line runs at x 1210.3 and at the top face the cone reaches 19.35 all
        // round it, out to x 1229.65: 19.65 past the skin's edge
        let (cix, skipped) = skin_and_block([1229.5, 10.0], 0.3);
        assert_eq!(v_cuts(&cix), 0, "the cone would nick the block by 0.15");
        assert!(skipped.iter().any(|s| s.starts_with("NOT V-CUT") && s.contains("reaches 19.65 mm out")), "{skipped:?}");
        let (cix, skipped) = skin_and_block([1229.7, 10.0], 0.3);
        assert_eq!(v_cuts(&cix), 1, "{skipped:?}");
        assert!(skipped.is_empty(), "{skipped:?}");
        // past the line's end the cone is round: a corner 19.23 from the end is inside it
        let (cix, _) = skin_and_block([1223.9, 125.2], 0.3);
        assert_eq!(v_cuts(&cix), 0);
        let (cix, _) = skin_and_block([1224.1, 125.4], 0.3);
        assert_eq!(v_cuts(&cix), 1);
        // 3 below: the line runs at 1213 and the cone reaches 22.05 round it, out to 1235.05
        let (cix, skipped) = skin_and_block([1234.0, 10.0], 3.0);
        assert_eq!(v_cuts(&cix), 0, "the cone would nick the block by 1.05");
        assert!(skipped.iter().any(|s| s.contains("reaches 25.05 mm out")), "{skipped:?}");
        let (cix, skipped) = skin_and_block([1235.2, 10.0], 3.0);
        assert_eq!(v_cuts(&cix), 1, "{skipped:?}");
        assert!(cix.contains("X,VALUE=1213.0000"));
    }

    #[test]
    fn a_worklist_lists_each_cix_like_the_rovers_own() {
        let (cix, _) = panel_cix(&dado(6.731), &shop());
        let x = worklist(&[("Smith_Sheet01_ACX_19.05.cix".into(), cix.clone()), ("B&W.cix".into(), cix)], "C:\\WNC\\home\\d_xnc\\P_P");
        assert!(x.starts_with("\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<Worklist Description=\"\" Version=\"5\">\r\n"));
        assert!(!x.replace("\r\n", "").contains('\n'), "CRLF throughout");
        assert_eq!(x.matches("<CadProgramWorklistItem ").count(), 2);
        assert!(x.contains("Name=\"Smith_Sheet01_ACX_19.05.cix\" Counter=\"0\" Label=\"\" Quantity=\"1\" Description=\"3/4 Prefinished Maple Plywood\""));
        assert!(x.contains("ProgramUri=\"file:///C:/WNC/home/d_xnc/P_P/Smith_Sheet01_ACX_19.05.cix\""));
        assert!(x.contains("VariableName=\"LPX\" Expression=\"762.0000\" ExpressionValue=\"762\""));
        assert!(x.contains("VariableName=\"LPZ\" Expression=\"19.0500\" ExpressionValue=\"19.05\""));
        assert!(x.contains("Name=\"B&amp;W.cix\""));
        let ids: Vec<&str> = x.split("CadProgramWorklistItem Id=\"").skip(1).map(|r| &r[..36]).collect();
        assert!(ids[0] != ids[1] && ids.iter().all(|i| i.as_bytes()[14] == b'4' && i.matches('-').count() == 4));
        assert!(x.ends_with("</Items>\r\n  <Variables />\r\n</Worklist>"), "no newline at the end, as the Rover writes it");
    }

    #[test]
    fn a_bwkl_is_what_s2m_writes() {
        let mut p = dado(6.731);
        p["material"] = json!("3/4 THK (.73) Prefinished Ply");
        let (cix, _) = panel_cix(&p, &shop());
        let x = bwkl(&[("R620101N.cix".into(), cix.clone()), ("R620102N.cix".into(), cix)], WORKLIST_FOLDER);
        let want = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<Worklist Description=\"\">\r\n  <RowCollection>\r\n    \
<ProgramWorklistItem File=\"C:\\WNC\\home\\d_xnc\\P_P\\R620101N.cix\" Quantity=\"1\" Counter=\"0\" ExecutionTime=\"--:--:--\" \
IsExecutionTimeDirty=\"true\" HashCode=\"\" Description=\"3_4_THK_(.73)_Prefinished_Ply\" OriginId=\"-1\" \
ID=\"ca68af6b-43ec-486a-af61-f591dc6abcf9\" Label=\"\">\r\n      <Parameters>\r\n        \
<Parameter Name=\"LPX\" Value=\"762.0000\" Scope=\"P1001\" Type=\"System.String\" />\r\n        \
<Parameter Name=\"LPY\" Value=\"584.2000\" Scope=\"P1001\" Type=\"System.String\" />\r\n        \
<Parameter Name=\"LPZ\" Value=\"19.0500\" Scope=\"P1001\" Type=\"System.String\" />\r\n      </Parameters>\r\n    </ProgramWorklistItem>\r\n";
        assert!(x.starts_with(want), "{x}");
        assert_eq!(x.matches("<ProgramWorklistItem ").count(), 2);
        assert!(x.ends_with("    </ProgramWorklistItem>\r\n  </RowCollection>\r\n</Worklist>\r\n"));
    }

    use crate::tooling::SkinOn;

    /// A board with one round hole right through, `dia` across.
    fn round_hole(dia: f64) -> Value {
        let mut p = side();
        p["ops"] = json!([{"kind": "bore", "face": "ref", "center": [350, 250, 0], "diameter": dia, "depth": 18.0,
            "through": true, "axis": [0, 0, 1]}]);
        p
    }

    #[test]
    fn a_round_hole_too_big_to_drill_is_routed_round_its_edge() {
        let opts = Opts { router_dia: 10.0, ..Opts::default() };
        let (cix, skipped) = panel_cix(&round_hole(200.0), &opts);
        assert!(!cix.contains("NAME=BG\n"), "no drill bore");
        assert_eq!(values(&cix, "CRC"), ["2"]);
        // round a circle of 200 about (350, 250), through, ramping down and up over many sides
        let r = routs(&cix)[0];
        for (x, y) in values(r, "XE").iter().zip(values(r, "YE")) {
            let d = (x.parse::<f64>().unwrap() - 350.0).hypot(y.parse::<f64>().unwrap() - 250.0);
            assert!((d - 100.0).abs() < 0.06, "{d}");
        }
        let ze: Vec<f64> = values(r, "ZE").iter().map(|z| z.parse().unwrap()).collect();
        assert!(ze.iter().all(|z| *z < 7.0), "no plunge: {ze:?}");
        assert!((ze.iter().filter(|z| **z > 0.0).sum::<f64>() - 30.827).abs() < 0.01);
        assert!(ze.iter().sum::<f64>().abs() < 0.01);
        assert_eq!(skipped.iter().filter(|s| s.starts_with(LOOSE) && s.contains("Ø200")).count(), 1, "{skipped:?}");
        // the skin holds it: stops short, and nothing to say
        let (cix, skipped) = panel_cix(&round_hole(200.0), &Opts { router_dia: 10.0, ..skinned(SkinOn::Both, false) });
        let down: f64 = values(routs(&cix)[0], "ZE").iter().map(|z| z.parse::<f64>().unwrap().max(0.0)).sum();
        assert!((down - 30.2).abs() < 0.01, "{down}");
        assert!(!skipped.iter().any(|s| s.starts_with(LOOSE)), "{skipped:?}");
        // the cleanup lets it go again, at full depth
        let (cix, skipped) = panel_cix(&round_hole(200.0), &Opts { router_dia: 10.0, ..skinned(SkinOn::Both, true) });
        assert_eq!(routs(&cix).len(), 2);
        assert!(values(routs(&cix)[1], "ZE").iter().all(|z| z.parse::<f64>().unwrap() < 7.0));
        assert_eq!(skipped.iter().filter(|s| s.starts_with(LOOSE) && s.contains("cleanup")).count(), 1, "{skipped:?}");
    }

    #[test]
    fn drills_cups_and_mapped_bores_are_still_drilled() {
        for dia in [5.0, 35.0] {
            let (cix, _) = panel_cix(&round_hole(dia), &Opts::default());
            assert_eq!(cix.matches("NAME=BG\n").count(), 1);
            assert!(routs(&cix).is_empty());
        }
        let opts = Opts { bore_map: vec![(40.0, 40.0)], ..Opts::default() };
        let (cix, _) = panel_cix(&round_hole(40.0), &opts);
        assert_eq!(cix.matches("NAME=BG\n").count(), 1);
        assert!(routs(&cix).is_empty());
        // a blind 50 mm recess is as it was
        let mut p = round_hole(50.0);
        p["ops"][0]["through"] = json!(false);
        p["ops"][0]["depth"] = json!(10.0);
        assert_eq!(panel_cix(&p, &Opts::default()).0.matches("NAME=BG\n").count(), 1);
    }

    #[test]
    fn only_a_cut_out_with_something_left_in_the_middle_is_listed_as_loose() {
        let opts = Opts { router_dia: 10.0, ..Opts::default() };
        let loose = |p: &Value| panel_cix(p, &opts).1.into_iter().filter(|s| s.starts_with(LOOSE)).collect::<Vec<_>>();
        let window = loose(&opening(&WINDOW));
        assert_eq!(window.len(), 1);
        assert!(window[0].contains("200 x 150"), "{window:?}");
        // the router takes all of an opening 18 wide
        assert!(loose(&opening(&[[100, 100], [300, 100], [300, 118], [100, 118]])).is_empty());
    }

    /// The farthest a rout goes below where it starts: its `ZE`s added up as they run.
    fn deepest_ze(rout: &str) -> String {
        let (mut at, mut most) = (0.0f64, 0.0f64);
        for z in values(rout, "ZE") {
            at += z.parse::<f64>().unwrap();
            most = most.max(at);
        }
        format!("{:.4}", (most * 1000.0).round() / 1000.0)
    }

    /// The steepest a written ROUT goes down, as a slope, and the height it ends at.
    fn slopes(start: P2, moves: &[(P2, f64)], dp: f64) -> (f64, f64, f64) {
        let (mut at, mut z, mut steep, mut most) = (start, dp, 0.0f64, dp);
        for &(to, dz) in moves {
            if dz > 1e-9 {
                steep = steep.max(dz / len2d(at, to));
            }
            z += dz;
            most = most.max(z);
            at = to;
        }
        (steep, z, most)
    }

    fn assert_ramped(p: &[P2], closed: bool, depth: f64) {
        for dia in [3.175, 11.2] {
            let (start, moves, dp) = ramped(p, closed, depth, dia);
            let (steep, end, most) = slopes(start, &moves, dp);
            assert!(steep <= 0.5 + 1e-6, "slope {steep} for {p:?} closed {closed} depth {depth}");
            assert!((end - dp).abs() < 1e-6, "ends where it started, {end}");
            assert!((most - depth).abs() < 1e-6, "reaches {most}, not {depth}");
        }
    }

    #[test]
    fn no_rout_goes_down_steeper_than_one_in_two_however_short_its_sides() {
        let ring = |r: f64, n: usize| -> Vec<P2> {
            (0..n).map(|k| {
                let a = std::f64::consts::TAU * k as f64 / n as f64;
                [r * a.cos(), r * a.sin()]
            }).collect()
        };
        let open: [Vec<P2>; 6] = [
            // a short first segment, a short last one, both, and runs shorter than the ramp
            vec![[0.0, 0.0], [0.25, 0.0], [300.0, 0.0]],
            vec![[0.0, 0.0], [300.0, 0.0], [300.0, 0.25]],
            vec![[0.0, 0.0], [0.2, 0.1], [40.0, 0.0], [40.2, 0.1]],
            vec![[0.0, 0.0], [12.0, 0.0]],
            vec![[0.0, 0.0], [1.0, 0.0]],
            vec![[0.0, 0.0], [700.0, 0.0]],
        ];
        for depth in [2.0, 6.0, 19.177] {
            for p in &open {
                assert_ramped(p, false, depth);
            }
            // small squares, a long thin one, and curves made of short sides
            for p in [vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
                      vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]],
                      vec![[0.0, 0.0], [130.0, 0.0], [130.0, 12.0], [0.0, 12.0]],
                      vec![[0.0, 0.0], [700.0, 0.0], [700.0, 500.0], [0.0, 500.0]],
                      ring(8.0, 90), ring(200.0, 720)] {
                assert_ramped(&p, true, depth);
            }
        }
    }

    #[test]
    fn a_run_too_short_to_ramp_into_is_left_out_and_listed() {
        let mut w = Writer::new(1000.0, 500.0, 18.0, "Ply");
        w.rout(&[[5.0, 5.0], [5.4, 5.0]], false, 6.0, false, 0, "E6", 6.0);
        assert_eq!(w.short, [[5.0, 5.0]]);
        assert!(!w.out.contains("NAME=ROUT"));
    }

    #[test]
    fn a_v_bit_run_that_starts_deep_is_led_in_down_the_run() {
        // starts 6 deep, rising to the surface: the lead follows it, never deeper than the run
        let run = [[0.0, 0.0, 6.0], [30.0, 0.0, 6.0], [36.0, 0.0, 0.0]];
        let led = eased(&run);
        assert!(led[0][2] < 0.05, "starts at the face");
        assert!(led.ends_with(&run[1..]));
        for w in led.windows(2) {
            let (dz, dxy) = (w[1][2] - w[0][2], len2d([w[0][0], w[0][1]], [w[1][0], w[1][1]]));
            assert!(dz <= 0.5 * dxy + 1e-6, "{w:?}");
            assert!(w[1][2] <= 6.0 + 1e-9);
        }
        // a shorter run than the lead goes out and back as often as it takes
        let short = [[0.0, 0.0, 6.0], [2.0, 0.0, 6.0]];
        let led = eased(&short);
        assert!(led.windows(2).all(|w| w[1][2] - w[0][2] <= 0.5 * (w[1][0] - w[0][0]).abs() + 1e-6));
        // a shallow start and a dot are left alone
        for run in [vec![[0.0, 0.0, 0.1], [30.0, 0.0, 6.0]], vec![[0.0, 0.0, 6.0], [0.01, 0.0, 6.0]]] {
            assert_eq!(eased(&run).as_ref(), run.as_slice());
        }
    }
}
