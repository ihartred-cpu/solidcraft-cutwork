//! The cut paths drawn as solids: each move of a sheet's program that goes below the top of the
//! stock, swept with its tool, as coloured mesh bodies beside the model. It reads the program the
//! post writes (with marker lines naming each kind of cut), not the model, so what is drawn is
//! what the machine is told.
//!
//! Where the program leaves the tool offset to the machine (CIX `CRC` 1 and 2) the offset is
//! worked out here, and the report says so.

use crate::{model, Run};
#[cfg(test)]
use crate::{cix, gcode};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

/// What every body this makes is named with first: flatten and nest leave such bodies out.
pub const PREFIX: &str = "TOOLPATH ";

/// What a marker line opens with: inside a G-code comment, or bare in a view-only CIX.
pub const MARK: &str = "#CUT ";

type P2 = [f64; 2];

/// The file the solids are written to in the output folder, then inserted from.
const FILE: &str = "cutwork_cut_paths.glb";
/// The list of the picture's files, which `insert` reads.
const INDEX: &str = "cutwork_cut_paths.txt";
/// SolidCraft refuses a plugin's file over 1 MiB, and the whole run with it: each file stays
/// under this, one piece of a mesh under `PIECE_MOST`, and there are no more than `FILES_MOST`.
const FILE_MOST: usize = 900_000;
const PIECE_MOST: usize = 500_000;
const FILES_MOST: usize = 40;
/// The most program text drawn in one run, all sheets together: reading it and making the solids
/// costs processing and memory the machine files must not be lost for.
const PROGRAM_MOST: usize = 2_500_000;

/// Kinds of cut, in the order listed, each with its colour.
const KINDS: &[(&str, [f64; 3])] = &[
    ("drilled holes", [0.05, 0.25, 0.9]),
    ("milled holes", [0.0, 0.65, 0.8]),
    ("grooves", [0.05, 0.6, 0.1]),
    ("pockets", [0.95, 0.45, 0.0]),
    ("cut-outs", [0.7, 0.05, 0.7]),
    ("outlines", [0.85, 0.02, 0.02]),
    ("skin cleanup", [0.35, 0.0, 0.0]),
    ("V cuts", [0.95, 0.8, 0.0]),
    ("saw cuts", [0.35, 0.1, 0.6]),
    ("folds", [0.95, 0.35, 0.55]),
    ("other cuts", [0.3, 0.3, 0.3]),
];

fn kind_of(name: &str) -> usize {
    KINDS.iter().position(|k| k.0 == name).unwrap_or(KINDS.len() - 1)
}

/// The shape a tool leaves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Bit {
    /// A flat end mill or drill this wide.
    Flat(f64),
    /// A V-bit: its widest, and its included angle in degrees.
    Vee(f64, f64),
}

/// One straight piece of a cut: from `a` to `b`, `[x, y, depth below the top face]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cut {
    pub kind: usize,
    pub bit: Bit,
    pub a: [f64; 3],
    pub b: [f64; 3],
}

/// A program read back: the stock and what is cut from it.
#[derive(Debug, Default)]
pub struct Cuts {
    /// Length, width, thickness.
    pub stock: [f64; 3],
    pub cuts: Vec<Cut>,
    /// What the picture leaves out or works out for itself.
    pub notes: Vec<String>,
}

impl Cuts {
    fn note(&mut self, s: &str) {
        if !self.notes.iter().any(|n| n == s) {
            self.notes.push(s.to_string());
        }
    }

    /// Adds a move, cut off where it comes above the top face.
    fn add(&mut self, kind: usize, bit: Bit, mut a: [f64; 3], mut b: [f64; 3]) {
        const SKIN: f64 = 1e-4;
        if a[2] <= SKIN && b[2] <= SKIN {
            return;
        }
        let at_top = |p: [f64; 3], q: [f64; 3]| {
            let f = -p[2] / (q[2] - p[2]);
            [p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f, 0.0]
        };
        if a[2] < 0.0 {
            a = at_top(a, b);
        }
        if b[2] < 0.0 {
            b = at_top(b, a);
        }
        self.cuts.push(Cut { kind, bit, a, b });
    }
}

// ---------------------------------------------------------------------------------------------
// reading G-code

/// Reads a program the G-code post wrote: G0 to G3 with I and J from the start, the tools named
/// in its comments.
pub fn read_gcode(nc: &str) -> Cuts {
    let mut out = Cuts::default();
    let (mut unit, mut z0, mut kind) = (1.0, 0.0, KINDS.len() - 1);
    let mut tools: HashMap<u32, Bit> = HashMap::new();
    let mut bit = Bit::Flat(0.0);
    // holes milled round: (centre, radius the tool reaches, depth)
    let mut discs: Vec<(P2, f64, f64)> = Vec::new();
    // x, y and Z as written, in mm
    let mut at: [Option<f64>; 3] = [None; 3];
    for line in nc.lines() {
        let line = line.trim();
        if let Some(comment) = line.strip_prefix('(').and_then(|l| l.strip_suffix(')')) {
            if let Some(k) = comment.strip_prefix(MARK) {
                kind = kind_of(k);
            } else if let Some(stock) = comment.strip_prefix("Stock ") {
                let unit = if stock.contains(" in ") { 25.4 } else { 1.0 };
                let n: Vec<f64> = stock.split_whitespace().filter_map(|w| w.parse().ok()).collect();
                if n.len() >= 3 {
                    out.stock = [n[0] * unit, n[1] * unit, n[2] * unit];
                }
                z0 = if stock.ends_with("on the spoilboard") { out.stock[2] } else { 0.0 };
            } else if let Some(list) = comment.strip_prefix("Tools in order: ") {
                for item in list.split(", ") {
                    let number = item.split_whitespace().next().and_then(|t| t.strip_prefix('T')).and_then(|t| t.parse().ok());
                    let Some(number) = number else { continue };
                    let words: Vec<&str> = item.split_whitespace().collect();
                    let tool = if item.ends_with("V-bit") {
                        // "T3 name 90° V-bit": its width never limits the view's cone
                        words.iter().find_map(|w| w.strip_suffix('°')?.parse().ok()).map(|a| Bit::Vee(f64::MAX, a))
                    } else {
                        words.iter().find_map(|w| w.strip_prefix('Ø')?.parse().ok()).map(Bit::Flat)
                    };
                    if let Some(tool) = tool {
                        tools.insert(number, tool);
                    }
                }
            } else if let Some(load) = comment.strip_prefix("Start with ").or_else(|| comment.strip_prefix("Load ")) {
                let number = load.split_whitespace().next().and_then(|t| t.strip_prefix('T')).and_then(|t| t.parse::<u32>().ok());
                if let Some(t) = number.and_then(|n| tools.get(&n)) {
                    bit = *t;
                }
            }
            continue;
        }
        // a trailing comment is not part of the move
        let code = line.split('(').next().unwrap_or("");
        let mut words = code.split_whitespace();
        let Some(g) = words.next() else { continue };
        if g == "G90" {
            if code.contains("G20") {
                unit = 25.4;
            }
            continue;
        }
        if !matches!(g, "G0" | "G1" | "G2" | "G3") {
            continue;
        }
        let mut to = at;
        let mut ij = [0.0, 0.0];
        for w in words {
            let (letter, value) = w.split_at(1);
            let Ok(v) = value.parse::<f64>() else { continue };
            match letter {
                "X" => to[0] = Some(v * unit),
                "Y" => to[1] = Some(v * unit),
                "Z" => to[2] = Some(v * unit),
                "I" => ij[0] = v * unit,
                "J" => ij[1] = v * unit,
                _ => {}
            }
        }
        if let ([Some(x0), Some(y0), Some(za)], [Some(x1), Some(y1), Some(zb)]) = (at, to) {
            let (da, db) = (z0 - za, z0 - zb);
            if g == "G2" || g == "G3" {
                let c = [x0 + ij[0], y0 + ij[1]];
                // a full ring of a milled hole: drawn as the one disc its rings clear
                if let (true, Bit::Flat(d)) = (kind == kind_of("milled holes") && (x1 - x0).hypot(y1 - y0) < 1e-6, bit) {
                    let reach = ij[0].hypot(ij[1]) + d / 2.0;
                    let depth = da.max(db);
                    match discs.iter_mut().find(|h| (h.0[0] - c[0]).hypot(h.0[1] - c[1]) < 0.01) {
                        Some(h) => (h.1, h.2) = (h.1.max(reach), h.2.max(depth)),
                        None => discs.push((c, reach, depth)),
                    }
                }
                // a turn no wider than the tool needs few facets: the sweep covers them
                let tight = matches!(bit, Bit::Flat(d) if (x0 - c[0]).hypot(y0 - c[1]) <= d / 2.0);
                let pts = arc([x0, y0], [x1, y1], c, g == "G3", if tight { PI / 4.0 } else { PI / 12.0 });
                let n = pts.len() - 1;
                for (k, w) in pts.windows(2).enumerate() {
                    let depth = |k: usize| da + (db - da) * k as f64 / n as f64;
                    out.add(kind, bit, [w[0][0], w[0][1], depth(k)], [w[1][0], w[1][1], depth(k + 1)]);
                }
            } else {
                out.add(kind, bit, [x0, y0, da], [x1, y1, db]);
            }
        }
        at = to;
    }
    // the rings, and the steps between them, lie inside their hole's disc
    out.cuts.retain(|cut| {
        let inside = |p: [f64; 3], h: &(P2, f64, f64)| (p[0] - h.0[0]).hypot(p[1] - h.0[1]) <= h.1 + 1e-3;
        cut.kind != kind_of("milled holes") || !discs.iter().any(|h| inside(cut.a, h) && inside(cut.b, h))
    });
    for (c, reach, depth) in discs {
        out.add(kind_of("milled holes"), Bit::Flat(reach * 2.0), [c[0], c[1], depth], [c[0], c[1], depth]);
    }
    out
}

/// Points along the arc from `a` to `b` round `c`, both ends given; `a == b` is a full circle.
pub(crate) fn arc(a: P2, b: P2, c: P2, ccw: bool, step: f64) -> Vec<P2> {
    let r = (a[0] - c[0]).hypot(a[1] - c[1]);
    let a0 = (a[1] - c[1]).atan2(a[0] - c[0]);
    let mut sweep = (b[1] - c[1]).atan2(b[0] - c[0]) - a0;
    if ccw && sweep <= 1e-6 {
        sweep += TAU;
    }
    if !ccw && sweep >= -1e-6 {
        sweep -= TAU;
    }
    let n = (sweep.abs() / step).ceil().max(1.0) as usize;
    let mut out = vec![a];
    for k in 1..n {
        let t = a0 + sweep * k as f64 / n as f64;
        out.push([c[0] + r * t.cos(), c[1] + r * t.sin()]);
    }
    out.push(b);
    out
}

// ---------------------------------------------------------------------------------------------
// reading CIX

/// What the view needs to know about the tools a CIX only names.
pub struct CixTools {
    pub v_tool: String,
    pub v_angle: f64,
    pub saw_kerf: f64,
}

/// A CIX number: `12.5000`, or `LPZ-0.2`.
fn value(v: &str, lpz: f64) -> Option<f64> {
    match v.strip_prefix("LPZ") {
        Some("") => Some(lpz),
        Some(rest) => rest.parse::<f64>().ok().map(|d| lpz + d),
        None => v.parse().ok(),
    }
}

/// Reads a program the CIX post wrote: bores (`BG`), routs (`ROUT` and their paths), saw and
/// folding head cuts (`CUT_GEO` along a `GEO`) and V-carve ISO lines.
pub fn read_cix(text: &str, tools: &CixTools) -> Cuts {
    let mut out = Cuts::default();
    let mut kind = KINDS.len() - 1;
    let mut name = "";
    let mut params: HashMap<&str, &str> = HashMap::new();
    // the path being read: the ROUT's settings (none for a GEO's), its points and their depths
    let mut rout: Option<(f64, u32, bool)> = None;
    let mut path: Vec<[f64; 3]> = Vec::new();
    let mut geo: Option<String> = None;
    let mut lines: HashMap<String, (P2, P2)> = HashMap::new();
    let mut iso: [Option<f64>; 3] = [None; 3];
    let mut in_macro = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(k) = line.strip_prefix(MARK) {
            kind = kind_of(k);
        } else if let Some(v) = line.strip_prefix("LPX=") {
            out.stock[0] = v.parse().unwrap_or(0.0);
        } else if let Some(v) = line.strip_prefix("LPY=") {
            out.stock[1] = v.parse().unwrap_or(0.0);
        } else if let Some(v) = line.strip_prefix("LPZ=") {
            out.stock[2] = v.parse().unwrap_or(0.0);
        } else if line == "BEGIN MACRO" {
            in_macro = true;
            name = "";
            params.clear();
        } else if in_macro && line.starts_with("NAME=") {
            name = &line[5..];
        } else if let Some(p) = line.strip_prefix("PARAM,NAME=") {
            if let Some((k, v)) = p.split_once(",VALUE=") {
                params.insert(k, v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v));
            }
        } else if line == "END MACRO" {
            in_macro = false;
            let lpz = out.stock[2];
            let get = |k: &str| params.get(k).and_then(|v| value(v, lpz));
            let text = |k: &str| params.get(k).copied().unwrap_or("");
            match name {
                "BG" => {
                    if let (Some(x), Some(y), Some(dp), Some(dia)) = (get("X"), get("Y"), get("DP"), get("DIA")) {
                        out.add(kind, Bit::Flat(dia), [x, y, dp], [x, y, dp]);
                    }
                }
                "ROUT" => {
                    let vee = !tools.v_tool.is_empty() && text("TNM") == tools.v_tool;
                    rout = Some((get("DIA").unwrap_or(0.0), get("CRC").unwrap_or(0.0) as u32, vee || kind == kind_of("V cuts")));
                    path.clear();
                    path.push([0.0, 0.0, get("DP").unwrap_or(0.0)]);
                    geo = None;
                }
                "GEO" => {
                    geo = Some(text("ID").to_string());
                    rout = None;
                    path.clear();
                }
                "START_POINT" => {
                    let (x, y) = (get("X").unwrap_or(0.0), get("Y").unwrap_or(0.0));
                    match path.first_mut() {
                        Some(p) => (p[0], p[1]) = (x, y),
                        None => path.push([x, y, 0.0]),
                    }
                }
                "LINE_EP" => {
                    let last = path.last().copied().unwrap_or([0.0; 3]);
                    // a rout's ZE is the change in depth
                    let depth = if rout.is_some() { last[2] + get("ZE").unwrap_or(0.0) } else { 0.0 };
                    path.push([get("XE").unwrap_or(last[0]), get("YE").unwrap_or(last[1]), depth]);
                }
                "ENDPATH" => {
                    if let Some((dia, crc, vee)) = rout.take() {
                        let bit = if vee { Bit::Vee(dia, tools.v_angle) } else { Bit::Flat(dia) };
                        let run = if crc == 0 {
                            path.clone()
                        } else {
                            out.note("Outlines and pockets written for tool compensation (CRC 1 or 2) are drawn with the offset worked out here, half the DIA in the file: the machine uses its own tool table.");
                            // CRC 1: the tool on the left of travel; 2: on the right
                            compensated(&path, dia / 2.0 * if crc == 1 { -1.0 } else { 1.0 })
                        };
                        for w in run.windows(2) {
                            out.add(kind, bit, w[0], w[1]);
                        }
                    } else if let (Some(id), true) = (geo.take(), path.len() >= 2) {
                        lines.insert(id, ([path[0][0], path[0][1]], [path[1][0], path[1][1]]));
                    }
                }
                "CUT_GEO" => {
                    let Some(&(a, b)) = lines.get(text("GID")) else { continue };
                    let depth = get("DP").unwrap_or(0.0);
                    if get("AZ").unwrap_or(0.0).abs() > 0.01 {
                        out.note("The tilted saw cuts that rough out a miterfold are not drawn; the folding head's finishing V is.");
                    } else if params.contains_key("TTK") && params.get("TTK") != Some(&"0") {
                        // the folding head: a 90° V as deep as it is told to go
                        out.note("Folding head cuts are drawn as a plain 90 degree V along the fold, without the head's run out.");
                        out.add(kind_of("folds"), Bit::Vee(f64::MAX, 90.0), [a[0], a[1], depth], [b[0], b[1], depth]);
                    } else {
                        out.note("Saw cuts are drawn as wide as the saw kerf, without the blade's run out past each end.");
                        out.add(kind_of("saw cuts"), Bit::Flat(tools.saw_kerf), [a[0], a[1], depth], [b[0], b[1], depth]);
                    }
                }
                "ISO" => {
                    let code = text("ISO");
                    let mut to = iso;
                    for w in code.split_whitespace().skip(1) {
                        let (letter, v) = w.split_at(1);
                        let Ok(v) = v.parse::<f64>() else { continue };
                        match letter {
                            "X" => to[0] = Some(v),
                            "Y" => to[1] = Some(v),
                            "Z" => to[2] = Some(v),
                            _ => {}
                        }
                    }
                    if let ([Some(x0), Some(y0), Some(z0)], [Some(x1), Some(y1), Some(z1)]) = (iso, to) {
                        out.add(kind_of("V cuts"), Bit::Vee(f64::MAX, tools.v_angle), [x0, y0, -z0], [x1, y1, -z1]);
                    }
                    iso = to;
                }
                _ => {}
            }
        }
    }
    out
}

/// The tool's centre for a path the machine compensates: each move `d` to the right of travel
/// (left when negative), inner corners trimmed to where the sides meet, outer ones rolled round.
pub(crate) fn compensated(path: &[[f64; 3]], d: f64) -> Vec<[f64; 3]> {
    let pts: Vec<[f64; 3]> = path.iter().copied().fold(Vec::new(), |mut v: Vec<[f64; 3]>, p| {
        if v.last().is_none_or(|q| (p[0] - q[0]).hypot(p[1] - q[1]) > 1e-6) {
            v.push(p);
        }
        v
    });
    if pts.len() < 2 {
        return pts;
    }
    let dirs: Vec<P2> = pts.windows(2).map(|w| {
        let (x, y) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
        let n = x.hypot(y);
        [x / n, y / n]
    }).collect();
    let side = |p: [f64; 3], u: P2| [p[0] + u[1] * d, p[1] - u[0] * d, p[2]];
    let mut out = vec![side(pts[0], dirs[0])];
    for i in 1..pts.len() - 1 {
        let (u, v) = (dirs[i - 1], dirs[i]);
        let turn = u[0] * v[1] - u[1] * v[0];
        let dot = u[0] * v[0] + u[1] * v[1];
        let (a, b) = (side(pts[i], u), side(pts[i], v));
        if turn.abs() < 1e-6 && dot > 0.0 {
            out.push(a);
        } else if turn * d > 0.0 {
            // the sides part: round the corner
            let c = [pts[i][0], pts[i][1]];
            for q in arc([a[0], a[1]], [b[0], b[1]], c, d > 0.0, PI / 12.0) {
                out.push([q[0], q[1], pts[i][2]]);
            }
        } else if 1.0 + dot > 1e-6 {
            let k = d / (1.0 + dot);
            out.push([pts[i][0] + (u[1] + v[1]) * k, pts[i][1] - (u[0] + v[0]) * k, pts[i][2]]);
        } else {
            out.push(a);
            out.push(b);
        }
    }
    let last = pts.len() - 1;
    out.push(side(pts[last], dirs[last - 1]));
    out
}

// ---------------------------------------------------------------------------------------------
// solids

#[derive(Default)]
struct Mesh {
    positions: Vec<[f64; 3]>,
    indices: Vec<u32>,
    /// Where each solid ends, (positions, indices): a mesh is only split between solids.
    ends: Vec<(usize, usize)>,
}

/// Points round each end of a move's footprint.
const CAP: usize = 6;

impl Mesh {
    /// The outline round two circles, counter-clockwise: `rb` round `b`, then `ra` round `a`.
    fn ring(a: P2, ra: f64, b: P2, rb: f64, z_a: f64, z_b: f64) -> Vec<[f64; 3]> {
        let heading = if (b[0] - a[0]).hypot(b[1] - a[1]) < 1e-9 { 0.0 } else { (b[1] - a[1]).atan2(b[0] - a[0]) };
        let cap = |c: P2, r: f64, from: f64, z: f64| {
            (0..=CAP).map(move |k| {
                let t = from + PI * k as f64 / CAP as f64;
                [c[0] + r * t.cos(), c[1] + r * t.sin(), z]
            })
        };
        cap(b, rb, heading - PI / 2.0, z_b).chain(cap(a, ra, heading + PI / 2.0, z_a)).collect()
    }

    /// A closed solid between two rings of as many points, `top` above `bottom`.
    fn prism(&mut self, top: &[[f64; 3]], bottom: &[[f64; 3]]) {
        let n = top.len() as u32;
        let t0 = self.positions.len() as u32;
        let b0 = t0 + n;
        self.positions.extend_from_slice(top);
        self.positions.extend_from_slice(bottom);
        for i in 1..n - 1 {
            self.indices.extend([t0, t0 + i, t0 + i + 1]);
            self.indices.extend([b0, b0 + i + 1, b0 + i]);
        }
        for i in 0..n {
            let j = (i + 1) % n;
            self.indices.extend([t0 + i, b0 + i, b0 + j, t0 + i, b0 + j, t0 + j]);
        }
        self.ends.push((self.positions.len(), self.indices.len()));
    }

    /// How many bytes the mesh takes in a file.
    fn bytes(&self) -> usize {
        12 * self.positions.len() + 4 * self.indices.len()
    }

    /// The mesh in pieces of at most `most` bytes, cut between solids.
    fn pieces(&self, most: usize) -> Vec<Mesh> {
        let mut out = vec![Mesh::default()];
        let mut from = (0, 0);
        for &(p, i) in &self.ends {
            let size = 12 * (p - from.0) + 4 * (i - from.1);
            if out.last().is_some_and(|m| !m.indices.is_empty() && m.bytes() + size > most) {
                out.push(Mesh::default());
            }
            let piece = out.last_mut().unwrap();
            let shift = piece.positions.len();
            piece.positions.extend_from_slice(&self.positions[from.0..p]);
            piece.indices.extend(self.indices[from.1..i].iter().map(|&k| (k as usize - from.0 + shift) as u32));
            from = (p, i);
        }
        out
    }

    fn cut(&mut self, c: &Cut, top_z: f64, at: P2) {
        let a = [c.a[0] + at[0], c.a[1] + at[1]];
        let b = [c.b[0] + at[0], c.b[1] + at[1]];
        let (top_a, top_b, low_a, low_b) = match c.bit {
            Bit::Flat(d) => (d / 2.0, d / 2.0, d / 2.0, d / 2.0),
            Bit::Vee(widest, angle) => {
                let slope = (angle.to_radians() / 2.0).tan();
                let r = |depth: f64| (depth * slope).min(widest / 2.0).max(0.02);
                (r(c.a[2]), r(c.b[2]), 0.02, 0.02)
            }
        };
        // straight down: a plain round, as deep as the move goes
        if (b[0] - a[0]).hypot(b[1] - a[1]) < 1e-6 {
            let round = |r: f64, z: f64| -> Vec<[f64; 3]> {
                (0..CAP * 4)
                    .map(|k| {
                        let t = TAU * k as f64 / (CAP * 4) as f64;
                        [a[0] + r * t.cos(), a[1] + r * t.sin(), z]
                    })
                    .collect()
            };
            let deep = top_z - c.a[2].max(c.b[2]);
            self.prism(&round(top_a.max(top_b), top_z), &round(low_a.max(low_b), deep));
            return;
        }
        let top = Mesh::ring(a, top_a, b, top_b, top_z, top_z);
        let bottom = Mesh::ring(a, low_a, b, low_b, top_z - c.a[2], top_z - c.b[2]);
        self.prism(&top, &bottom);
    }
}

/// The cuts with passes over the same line at shallower depths left out.
fn deepest(cuts: &[Cut]) -> Vec<Cut> {
    let key = |p: [f64; 3]| ((p[0] * 100.0).round() as i64, (p[1] * 100.0).round() as i64);
    type Key = (usize, i64, (i64, i64), (i64, i64));
    let mut seen: HashMap<Key, usize> = HashMap::new();
    let mut out: Vec<Cut> = Vec::new();
    for c in cuts {
        let width = match c.bit {
            Bit::Flat(d) => d,
            Bit::Vee(_, a) => -a,
        };
        let (mut a, mut b) = (c.a, c.b);
        if key(a) > key(b) {
            std::mem::swap(&mut a, &mut b);
        }
        let k = (c.kind, (width * 100.0).round() as i64, key(a), key(b));
        match seen.get(&k) {
            Some(&i) => {
                let old = &mut out[i];
                if a[2] >= old.a[2] - 1e-6 && b[2] >= old.b[2] - 1e-6 {
                    (old.a, old.b) = (a, b);
                } else if a[2] > old.a[2] + 1e-6 || b[2] > old.b[2] + 1e-6 {
                    // neither covers the other (two ramps): keep both
                    out.push(Cut { a, b, ..*c });
                }
            }
            None => {
                seen.insert(k, out.len());
                out.push(Cut { a, b, ..*c });
            }
        }
    }
    out
}

/// A glTF binary of named, coloured meshes (mm in, metres out, as glTF wants; Z stays up).
fn glb(meshes: &[(String, [f64; 4], Mesh)]) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let (mut accessors, mut views, mut mats, mut defs, mut nodes) = (vec![], vec![], vec![], vec![], vec![]);
    for (i, (name, colour, mesh)) in meshes.iter().enumerate() {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        let start = bin.len();
        for p in &mesh.positions {
            for k in 0..3 {
                let v = (p[k] / 1000.0) as f32;
                lo[k] = lo[k].min(v);
                hi[k] = hi[k].max(v);
                bin.extend(v.to_le_bytes());
            }
        }
        let mid = bin.len();
        for n in &mesh.indices {
            bin.extend(n.to_le_bytes());
        }
        views.push(json!({"buffer": 0, "byteOffset": start, "byteLength": mid - start, "target": 34962}));
        views.push(json!({"buffer": 0, "byteOffset": mid, "byteLength": bin.len() - mid, "target": 34963}));
        accessors.push(json!({"bufferView": 2 * i, "componentType": 5126, "count": mesh.positions.len(), "type": "VEC3", "min": lo, "max": hi}));
        accessors.push(json!({"bufferView": 2 * i + 1, "componentType": 5125, "count": mesh.indices.len(), "type": "SCALAR"}));
        let mut mat = json!({"name": name, "pbrMetallicRoughness": {"baseColorFactor": colour, "metallicFactor": 0.0, "roughnessFactor": 0.8}});
        if colour[3] < 1.0 {
            mat["alphaMode"] = json!("BLEND");
        }
        mats.push(mat);
        defs.push(json!({"name": name, "primitives": [{"attributes": {"POSITION": 2 * i}, "indices": 2 * i + 1, "material": i}]}));
        nodes.push(json!({"name": name, "mesh": i}));
    }
    let doc = json!({"asset": {"version": "2.0", "generator": "Cutwork"}, "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}], "nodes": nodes, "meshes": defs,
        "materials": mats, "accessors": accessors, "bufferViews": views, "buffers": [{"byteLength": bin.len()}]});
    let mut text = doc.to_string().into_bytes();
    text.resize(text.len().div_ceil(4) * 4, b' ');
    bin.resize(bin.len().div_ceil(4) * 4, 0);
    let mut out = Vec::new();
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend(((12 + 8 + text.len() + 8 + bin.len()) as u32).to_le_bytes());
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(text);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

/// The sheet's solids, its corner at `at`: the board, see-through, and the cuts by kind. Returns
/// the files, none over SolidCraft's limit, and each kind drawn.
pub fn solids(cuts: &Cuts, sheet: u64, at: P2) -> (Vec<Vec<u8>>, Vec<&'static str>) {
    let [length, width, t] = cuts.stock;
    let mut board = Mesh::default();
    let ring = |z: f64| {
        vec![[at[0], at[1], z], [at[0] + length, at[1], z], [at[0] + length, at[1] + width, z], [at[0], at[1] + width, z]]
    };
    board.prism(&ring(t), &ring(0.0));
    let mut meshes = vec![(format!("{PREFIX}S{sheet:02} board"), [0.75, 0.6, 0.4, 0.2], board)];
    let kept = deepest(&cuts.cuts);
    let mut drawn = Vec::new();
    for (k, (name, c)) in KINDS.iter().enumerate() {
        let mut mesh = Mesh::default();
        for cut in kept.iter().filter(|cut| cut.kind == k) {
            // a hair higher for each kind, so tops that overlap do not flicker
            mesh.cut(cut, t + 0.02 * (k + 1) as f64, at);
        }
        if !mesh.indices.is_empty() {
            meshes.push((format!("{PREFIX}S{sheet:02} {name}"), [c[0], c[1], c[2], 1.0], mesh));
            drawn.push(*name);
        }
    }
    // as many to a file as fit, each with some 800 bytes of description
    let mut files: Vec<Vec<(String, [f64; 4], Mesh)>> = vec![Vec::new()];
    let mut used = 0;
    for (name, colour, mesh) in &meshes {
        for (k, piece) in mesh.pieces(PIECE_MOST).into_iter().enumerate() {
            let size = piece.bytes() + 800;
            if used + size > FILE_MOST {
                files.push(Vec::new());
                used = 0;
            }
            used += size;
            let name = if k == 0 { name.clone() } else { format!("{name} {}", k + 1) };
            files.last_mut().unwrap().push((name, *colour, piece));
        }
    }
    (files.iter().map(|f| glb(f)).collect(), drawn)
}

// ---------------------------------------------------------------------------------------------
// into the design

/// The marked programs kept while the files are made, for the sheets to be drawn.
pub struct Wanted {
    /// The one sheet asked for, or 0 for every sheet.
    pub sheet: u64,
    /// The id of the post that writes them.
    pub post: &'static str,
    pub tools: crate::tooling::Tooling,
    /// Each sheet asked for and its program with its markers, or why it has none.
    pub programs: Vec<(u64, Result<String, &'static str>)>,
    /// How much program text is kept so far.
    pub kept: usize,
    /// The names of the parts on every sheet, to stand the picture clear of the model.
    pub parts: Vec<String>,
    /// The largest sheet of the job, length and width: offcuts are smaller than the rest.
    pub stock: [f64; 2],
}

const NO_PROGRAM: &str = "no program";
const TOO_MUCH: &str = "more than one picture can hold";

impl Wanted {
    /// Keeps sheet `index`'s program, `None` when nothing on it is cut, if that sheet is asked for.
    pub fn take(&mut self, index: u64, program: Option<&str>) {
        if self.sheet != 0 && self.sheet != index {
            return;
        }
        let kept = match program {
            None => Err(NO_PROGRAM),
            Some(p) if self.kept + p.len() > PROGRAM_MOST => Err(TOO_MUCH),
            Some(p) => {
                self.kept += p.len();
                Ok(p.to_string())
            }
        };
        self.programs.push((index, kept));
    }
}

/// A marked program without its marker lines: the program the machine file is written from.
pub fn unmarked(text: &str) -> String {
    let comment = format!("({MARK}");
    text.split_inclusive('\n').filter(|l| !l.starts_with(MARK) && !l.starts_with(&comment)).collect()
}

/// The picture of the sheets' cuts: its files for the output folder, and what to tell the user.
#[derive(Default)]
pub struct Picture {
    pub message: String,
    pub notes: Vec<String>,
    pub files: Vec<(String, Vec<u8>)>,
}

impl Picture {
    /// Nothing drawn, and why. The list of files is written empty, so that an earlier run's
    /// picture is not taken for this one's.
    pub fn none(why: &str) -> Picture {
        Picture { message: format!("cut paths not drawn: {why}"), notes: Vec::new(), files: vec![(INDEX.to_string(), Vec::new())] }
    }
}

/// "sheet 1", "sheets 1, 2, 4".
fn sheets_named(list: &[u64]) -> String {
    let numbers: Vec<String> = list.iter().map(u64::to_string).collect();
    format!("sheet{} {}", if list.len() == 1 { "" } else { "s" }, numbers.join(", "))
}

/// Draws the programs kept in `wanted` beside the model, each sheet beside its own nested sheet.
/// Only makes the files: SolidCraft puts a plugin's files in the folder when its run ends, so
/// `insert` brings them in on a run of its own.
pub fn show(wanted: &Wanted, params: &Value, run: Run) -> Result<Picture, String> {
    if params["layout"].as_str().unwrap_or("sheets") != "sheets" || crate::saw::wanted(params) {
        return Ok(Picture::none("only nested sheets cut by the router can be shown"));
    }
    if !matches!(wanted.post, "gcode" | "biesse-cix") {
        return Ok(Picture::none(&format!("the {} post writes no tool moves", wanted.post)));
    }
    if wanted.programs.is_empty() {
        return Ok(Picture::none(&match wanted.sheet {
            0 => "there is no sheet".to_string(),
            n => format!("there is no sheet {n} (Sheet to show)"),
        }));
    }
    let measured = run("inspect.measure", json!({"bodies": wanted.parts}))?;
    let (mut lo_x, mut lo_y) = (f64::MAX, f64::MAX);
    for b in measured["bodies"].as_array().into_iter().flatten() {
        lo_x = lo_x.min(b["bbox"]["min"][0].as_f64().unwrap_or(f64::MAX));
        lo_y = lo_y.min(b["bbox"]["min"][1].as_f64().unwrap_or(f64::MAX));
    }
    if lo_x == f64::MAX {
        (lo_x, lo_y) = (0.0, 0.0);
    }
    let gap = params["gap"].as_f64().unwrap_or(300.0).max(0.0);
    let (mut meshes, mut drawn, mut kinds, mut notes) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut missing: Vec<(&str, Vec<u64>)> = Vec::new();
    for (sheet, program) in &wanted.programs {
        let made = program.as_ref().map_err(|why| *why).and_then(|program| {
            let cuts = match wanted.post {
                "gcode" => read_gcode(program),
                _ => read_cix(program, &CixTools {
                    v_tool: wanted.tools.v_tool.clone(),
                    v_angle: wanted.tools.v_angle,
                    saw_kerf: wanted.tools.saw_kerf,
                }),
            };
            // in the row Nest in model draws this sheet in, to the right of it
            let [length, width, _] = cuts.stock;
            let [widest, pitch] = [length.max(wanted.stock[0]), width.max(wanted.stock[1])];
            let at = [lo_x + widest + gap, lo_y - gap - width - sheet.saturating_sub(1) as f64 * (pitch + gap)];
            let (files, drew) = solids(&cuts, *sheet, at);
            if meshes.len() + files.len() > FILES_MOST {
                return Err(TOO_MUCH);
            }
            Ok((files, drew, cuts.notes))
        });
        match made {
            Ok((files, drew, said)) => {
                meshes.extend(files);
                drawn.push(*sheet);
                kinds.extend(drew);
                for note in said {
                    if !notes.contains(&note) {
                        notes.push(note);
                    }
                }
            }
            Err(why) => match missing.iter_mut().find(|m| m.0 == why) {
                Some(m) => m.1.push(*sheet),
                None => missing.push((why, vec![*sheet])),
            },
        }
    }
    let missed: Vec<u64> = missing.iter().flat_map(|m| m.1.iter().copied()).collect();
    let mut why_missing: Vec<String> = missing.iter().map(|(why, list)| format!("{} ({why})", sheets_named(list))).collect();
    if missing.iter().any(|m| m.0 == TOO_MUCH) && wanted.sheet == 0 {
        why_missing.push("put one of those numbers in Sheet to show to draw it alone".into());
    }
    let why_missing = why_missing.join("; ");
    if drawn.is_empty() {
        return Ok(Picture::none(&why_missing));
    }
    let mut files: Vec<(String, Vec<u8>)> = meshes
        .into_iter()
        .enumerate()
        .map(|(k, bytes)| (if k == 0 { FILE.to_string() } else { FILE.replace(".glb", &format!("_{}.glb", k + 1)) }, bytes))
        .collect();
    let mut list = format!("#drawn {}\n", sheets_named(&drawn));
    if !missed.is_empty() {
        list.push_str(&format!("#missing {}\n", sheets_named(&missed)));
    }
    for f in &files {
        list.push_str(&format!("{}\n", f.0));
    }
    files.push((INDEX.to_string(), list.into_bytes()));
    let kinds: Vec<&str> = KINDS.iter().map(|k| k.0).filter(|k| kinds.contains(k)).collect();
    let only = if wanted.sheet == 0 { "" } else { " only, as Sheet to show asks" };
    let mut message = format!(
        "cut paths of {}{only} made ({}): run Show cut paths to see them beside the model",
        sheets_named(&drawn),
        kinds.join(", ")
    );
    if !why_missing.is_empty() {
        message = format!("NOT DRAWN: {why_missing}. {message}");
    }
    Ok(Picture { message, notes, files })
}

/// Puts the last picture made into the design, from the output folder.
pub fn insert(run: Run, read: crate::tooling::Read) -> Result<Value, String> {
    const NONE: &str = "there are no cut paths in the output folder yet: run Write machine files with Show cut paths ticked first";
    let list = read(INDEX)?.ok_or(NONE)?;
    let list = String::from_utf8_lossy(&list);
    let lines = || list.lines().map(str::trim).filter(|n| !n.is_empty());
    let names: Vec<&str> = lines().filter(|n| !n.starts_with('#')).collect();
    if names.is_empty() {
        return Err(NONE.into());
    }
    // a second picture would lie on the first, or leave an older one looking current
    let bodies = run("inspect.measure", json!({"names_only": true}))?;
    let old = bodies["bodies"].as_array().into_iter().flatten().filter_map(|b| b["name"].as_str()).any(|n| n.starts_with(PREFIX));
    if old {
        return Err("cut paths are already in the design: delete the TOOLPATH components, then run Show cut paths again".into());
    }
    for name in &names {
        run("file.insert_mesh", json!({"path": format!("grant:output/{name}"), "up": "z", "name": "TOOLPATH"}))?;
    }
    let said = |head: &str| lines().find_map(|l| l.strip_prefix(head));
    let drawn = said("#drawn ").map(|s| format!(" of {s}")).unwrap_or_default();
    let missing = said("#missing ").map(|s| format!("NOT DRAWN: {s}. ")).unwrap_or_default();
    Ok(json!({"message": format!(
        "{missing}cut paths{drawn} put beside the model, from the last Write machine files run that had Show cut paths ticked. Delete the TOOLPATH components when done."
    )}))
}

/// Whether a body is one this or Nest in model made.
pub fn made_here(name: &str) -> bool {
    name.starts_with(PREFIX) || name.starts_with(model::PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tooling::Tooling;

    fn sheet() -> (Value, [f64; 2], Vec<Value>) {
        let panel = json!({"name": "Side", "thickness": 18.0, "size": [600.0, 300.0], "material": "Ply",
            "outline": [[0.0, 0.0], [600.0, 0.0], [600.0, 300.0], [0.0, 300.0]],
            "holes": [[[200.0, 100.0], [300.0, 100.0], [300.0, 200.0], [200.0, 200.0]]],
            "ops": [
                {"kind": "bore", "face": "ref", "center": [50.0, 50.0], "diameter": 5.0, "depth": 12.0, "through": false},
                {"kind": "pocket", "face": "ref", "center": [300.0, 40.0], "depth": 8.0, "through": false,
                 "outline": [[0.0, 30.0], [600.0, 30.0], [600.0, 50.0], [0.0, 50.0]]}
            ]});
        let sheet = json!({"index": 1, "material": "Ply", "thickness": 18.0,
            "parts": [{"id": "Side", "x": 10.0, "y": 10.0, "rotation": 0, "length": 600.0, "width": 300.0, "origin": [0.0, 0.0]}]});
        (sheet, [1220.0, 610.0], vec![panel])
    }

    fn tools() -> Tooling {
        Tooling { router_dia: 12.7, ..Tooling::default() }
    }

    /// The farthest and deepest a kind reaches: [min x, max x, min y, max y, depth].
    fn reach(cuts: &Cuts, kind: &str) -> [f64; 5] {
        let mut r = [f64::MAX, f64::MIN, f64::MAX, f64::MIN, f64::MIN];
        for c in cuts.cuts.iter().filter(|c| c.kind == kind_of(kind)) {
            for p in [c.a, c.b] {
                r = [r[0].min(p[0]), r[1].max(p[0]), r[2].min(p[1]), r[3].max(p[1]), r[4].max(p[2])];
            }
        }
        r
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn a_gcode_sheet_reads_back_as_its_cuts() {
        let (s, size, panels) = sheet();
        // both ways of writing more than one bit: a program each, and stored lengths
        let numbers = vec![("router".into(), 7), ("drill5".into(), 12)];
        for (inch, bed, bit_change) in [(false, false, gcode::BitChange::Rezero), (true, true, gcode::BitChange::Stored)] {
            let plain = gcode::Opts { inch, z_from_bed: bed, bit_change, tool_numbers: numbers.clone(), ..gcode::Opts::default() };
            let marked = gcode::Opts { marks: true, ..plain.clone() };
            let (nc, _) = gcode::sheet_nc(&s, size, &panels, &tools(), &marked).unwrap();
            assert_eq!(unmarked(&nc), gcode::sheet_nc(&s, size, &panels, &tools(), &plain).unwrap().0);
            let cuts = read_gcode(&nc);
            assert!((cuts.stock[0] - 1220.0).abs() < 0.01 && (cuts.stock[2] - 18.0).abs() < 0.01, "{:?}", cuts.stock);
            let near = |a: f64, b: f64| (a - b).abs() < 0.01;
            let hole = reach(&cuts, "drilled holes");
            assert!(near(hole[0], 60.0) && near(hole[2], 60.0) && near(hole[4], 12.0), "{hole:?}");
            assert!(cuts.cuts.iter().any(|c| c.kind == kind_of("drilled holes") && c.bit == Bit::Flat(5.0)));
            let outline = reach(&cuts, "outlines");
            assert!(near(outline[0], 10.0 - 6.35) && near(outline[1], 610.0 + 6.35) && near(outline[4], 18.5), "{outline:?}");
            let hole = reach(&cuts, "cut-outs");
            assert!(near(hole[0], 216.35) && near(hole[1], 303.65) && near(hole[4], 18.5), "{hole:?}");
            let groove = reach(&cuts, "grooves");
            assert!(near(groove[4], 8.0) && groove[2] > 40.0 && groove[3] < 60.0, "{groove:?}");
        }
    }

    #[test]
    fn a_milled_hole_is_one_disc_as_wide_as_the_hole() {
        let (s, size, mut panels) = sheet();
        panels[0]["ops"] = json!([{"kind": "bore", "face": "ref", "center": [100.0, 100.0], "diameter": 35.0, "depth": 13.0, "through": false}]);
        let marked = gcode::Opts { marks: true, ..gcode::Opts::default() };
        let (nc, _) = gcode::sheet_nc(&s, size, &panels, &tools(), &marked).unwrap();
        let holes: Vec<Cut> = read_gcode(&nc).cuts.into_iter().filter(|c| c.kind == kind_of("milled holes")).collect();
        assert_eq!(holes.len(), 1, "{holes:?}");
        assert!(matches!(holes[0].bit, Bit::Flat(d) if near(d, 35.0)) && near(holes[0].a[2], 13.0), "{holes:?}");
        assert!(near(holes[0].a[0], 110.0) && near(holes[0].a[1], 110.0));
    }

    #[test]
    fn a_cix_sheet_reads_back_with_the_offset_worked_out() {
        let (s, size, panels) = sheet();
        let marked = Tooling { marks: true, ..tools() };
        let (cix_text, _) = cix::sheet_cix(&s, size, &panels, &marked).unwrap();
        assert_eq!(unmarked(&cix_text), cix::sheet_cix(&s, size, &panels, &tools()).unwrap().0);
        let cuts = read_cix(&cix_text, &CixTools { v_tool: String::new(), v_angle: 90.0, saw_kerf: 4.0 });
        assert_eq!(cuts.stock, [1220.0, 610.0, 18.0]);
        let hole = reach(&cuts, "drilled holes");
        assert!(near(hole[0], 60.0) && near(hole[4], 12.0), "{hole:?}");
        // the outline is written on the part's edge with CRC 2: the tool runs outside it
        let outline = reach(&cuts, "outlines");
        assert!(near(outline[0], 10.0 - 6.35) && near(outline[1], 610.0 + 6.35), "{outline:?}");
        assert!(near(outline[2], 10.0 - 6.35) && near(outline[3], 310.0 + 6.35) && outline[4] > 17.99, "{outline:?}");
        // the cut-out is inside its line
        let hole = reach(&cuts, "cut-outs");
        assert!(near(hole[0], 216.35) && near(hole[1], 303.65) && near(hole[2], 116.35) && near(hole[3], 203.65), "{hole:?}");
        assert!(near(reach(&cuts, "grooves")[4], 8.0));
        assert!(cuts.notes[0].contains("CRC"));
    }

    #[test]
    fn an_inner_corner_is_trimmed_and_an_outer_one_rolled() {
        // counter-clockwise square, tool on the right: outside, corners rolled
        let square = [[0.0, 0.0, 1.0], [100.0, 0.0, 1.0], [100.0, 100.0, 1.0], [0.0, 100.0, 1.0], [0.0, 0.0, 1.0]];
        let out = compensated(&square, 5.0);
        assert!(out.len() > 8 && out.iter().all(|p| p[0] >= -5.001 && p[0] <= 105.001));
        // on the left: inside, corners meeting
        let inside = compensated(&square, -5.0);
        assert_eq!(inside.len(), 5, "{inside:?}");
        assert!(inside[1..4].iter().all(|p| (p[0] - 5.0).abs() < 1e-6 || (p[0] - 95.0).abs() < 1e-6));
    }

    #[test]
    fn the_solids_are_a_closed_mesh_per_kind_and_passes_are_drawn_once() {
        let mut cuts = Cuts { stock: [500.0, 300.0, 18.0], ..Cuts::default() };
        for depth in [5.0, 10.0, 15.0] {
            cuts.add(kind_of("grooves"), Bit::Flat(6.0), [10.0, 10.0, depth], [100.0, 10.0, depth]);
            cuts.add(kind_of("grooves"), Bit::Flat(6.0), [100.0, 10.0, depth], [10.0, 10.0, depth]);
        }
        cuts.add(kind_of("grooves"), Bit::Flat(6.0), [0.0, 0.0, -10.0], [50.0, 0.0, -10.0]);
        assert_eq!(deepest(&cuts.cuts).len(), 1);
        let mut mesh = Mesh::default();
        mesh.cut(&deepest(&cuts.cuts)[0], 18.0, [0.0, 0.0]);
        // every edge is shared by exactly two triangles, run opposite ways
        let mut edges = std::collections::HashSet::new();
        for t in mesh.indices.chunks(3) {
            for k in 0..3 {
                assert!(edges.insert((t[k], t[(k + 1) % 3])));
            }
        }
        assert!(edges.iter().all(|&(a, b)| edges.contains(&(b, a))));
        let (files, drawn) = solids(&cuts, 2, [0.0, 0.0]);
        assert_eq!(files.len(), 1);
        let glb = &files[0];
        assert_eq!(drawn, ["grooves"]);
        assert_eq!(&glb[..4], b"glTF");
        assert_eq!(u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize, glb.len());
    }

    #[test]
    fn a_large_picture_is_split_into_files_solidcraft_will_take() {
        let mut cuts = Cuts { stock: [2440.0, 1220.0, 18.0], ..Cuts::default() };
        for i in 0..6000 {
            let (x, y) = (f64::from(i % 100) * 20.0, f64::from(i / 100) * 20.0);
            cuts.add(kind_of("outlines"), Bit::Flat(12.7), [x, y, 18.5], [x + 15.0, y + 3.0, 18.5]);
        }
        let (files, _) = solids(&cuts, 1, [0.0, 0.0]);
        assert!(files.len() > 2 && files.iter().all(|f| f.len() < 1024 * 1024), "{:?}", files.iter().map(Vec::len).collect::<Vec<_>>());
    }

    /// Draws the same program for each of `sheets`, with `wanted` as Sheet to show.
    fn picture(wanted: u64, sheets: &[u64], nc: &str) -> Picture {
        let mut w = Wanted { sheet: wanted, post: "gcode", tools: tools(), programs: Vec::new(), kept: 0, parts: vec!["Side".into()], stock: [0.0, 0.0] };
        for &k in sheets {
            w.take(k, Some(nc));
        }
        let mut run = |_: &str, _: Value| Ok(json!({"bodies": [{"name": "Side", "bbox": {"min": [0, 0, 0], "max": [18, 300, 600]}}]}));
        show(&w, &json!({}), &mut run).unwrap()
    }

    fn small_program() -> String {
        let (s, size, panels) = sheet();
        let marked = crate::gcode::Opts { marks: true, bit_change: crate::gcode::BitChange::Rezero, ..crate::gcode::Opts::default() };
        crate::gcode::sheet_nc(&s, size, &panels, &tools(), &marked).unwrap().0
    }

    fn list_of(p: &Picture) -> String {
        String::from_utf8(p.files.iter().find(|f| f.0 == INDEX).unwrap().1.clone()).unwrap()
    }

    /// The lowest y of a file's first mesh, in mm.
    fn low_y(glb: &[u8]) -> f64 {
        let n = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let doc: Value = serde_json::from_slice(&glb[20..20 + n]).unwrap();
        doc["accessors"][0]["min"][1].as_f64().unwrap() * 1000.0
    }

    #[test]
    fn every_sheet_is_drawn_in_its_own_row_and_one_can_be_picked() {
        let nc = small_program();
        let all = picture(0, &[1, 2, 3], &nc);
        assert!(all.message.starts_with("cut paths of sheets 1, 2, 3 made"), "{}", all.message);
        assert_eq!(all.files.len(), 4);
        assert!(list_of(&all).starts_with("#drawn sheets 1, 2, 3\ncutwork_cut_paths.glb\ncutwork_cut_paths_2.glb\n"), "{}", list_of(&all));
        // a board and a gap apart, so no two lie on each other
        let y: Vec<f64> = all.files[..3].iter().map(|f| low_y(&f.1)).collect();
        assert!((y[0] - y[1] - 910.0).abs() < 0.01 && (y[1] - y[2] - 910.0).abs() < 0.01, "{y:?}");
        let one = picture(2, &[1, 2, 3], &nc);
        assert!(one.message.starts_with("cut paths of sheet 2 only, as Sheet to show asks"), "{}", one.message);
        assert_eq!(one.files.len(), 2);
        assert!((low_y(&one.files[0].1) - y[1]).abs() < 0.01);
    }

    #[test]
    fn sheets_that_do_not_fit_one_picture_are_named() {
        let nc = small_program();
        let sheets: Vec<u64> = (1..=43).collect();
        let p = picture(0, &sheets, &nc);
        assert_eq!(p.files.len(), FILES_MOST + 1);
        assert!(p.message.starts_with("NOT DRAWN: sheets 41, 42, 43 (more than one picture can hold); put one of those numbers in Sheet to show"), "{}", p.message);
        assert!(list_of(&p).contains("#missing sheets 41, 42, 43\n"));
        let mut run = |cmd: &str, _: Value| Ok(if cmd == "inspect.measure" { json!({"bodies": []}) } else { json!({}) });
        let said = insert(&mut run, &mut |_| Ok(Some(list_of(&p).into_bytes()))).unwrap();
        assert!(said["message"].as_str().unwrap().starts_with("NOT DRAWN: sheets 41, 42, 43. cut paths of sheets 1, 2,"), "{said}");
        // too much program text, and nothing to draw at all
        let long = format!("{nc}{}", "(a comment)\n".repeat(PROGRAM_MOST / 24));
        let p = picture(0, &[1, 2, 3], &long);
        assert!(p.message.starts_with("NOT DRAWN: sheets 2, 3 (more"), "{}", p.message);
        let none = picture(7, &[1, 2], &nc);
        assert!(none.message.contains("there is no sheet 7"), "{}", none.message);
        assert_eq!(list_of(&none), "");
    }
}
