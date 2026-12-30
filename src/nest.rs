//! Nesting: the laid-flat panels packed onto sheets, kept `spacing` apart (the cutter's diameter)
//! and inside the sheet's `margin`. The sheet's grain runs along its length (x). A part whose
//! grain must not turn keeps it along the sheet's length; any other part may be turned 90°.
//!
//! Rectangular parts nest by their boxes (MaxRects, best short side fit). A group with a shaped or
//! curved part is also nested by true shape (`shape`), and the better of the two is kept.
//!
//! A placement says where a part's box lands: `(x, y)` is the sheet corner of the part's footprint
//! and `rotation` 0, 90, 180 or 270 (counter-clockwise; 180 and 270 only from true-shape
//! nesting, where a part may turn half way round and keep its grain). `to_sheet` maps a point of
//! the part's laid-flat frame onto the sheet, for the CIX writer.

use crate::offcut::Offcut;
use serde_json::{json, Value};

const EPS: f64 = 1e-6;

/// How a part may lie on the sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    /// Either way.
    Free,
    /// Its x along the sheet's length only (rotation 0).
    Along,
    /// Its x across the sheet only (rotation 90): its grain runs along its y.
    Across,
}

/// A part to nest: its box in its laid-flat frame (length along x, width along y).
#[derive(Clone, Debug)]
pub struct Part {
    pub id: String,
    pub length: f64,
    pub width: f64,
    pub turn: Turn,
}

/// The sheet: its sides, the trim kept clear at each edge, and the gap between parts, in mm.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    pub length: f64,
    pub width: f64,
    pub margin: f64,
    pub spacing: f64,
}

/// Where a part lies on a sheet. `length` and `width` are its footprint along the sheet's x and y;
/// `origin` is the corner of its box in its own laid-flat frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub rotation: u32,
    pub length: f64,
    pub width: f64,
    pub origin: [f64; 2],
}

/// The sheets, each with its placements, and the parts that fit on none, with why.
#[derive(Debug, Default)]
pub struct Nesting {
    pub sheets: Vec<Vec<Placement>>,
    pub unplaced: Vec<(String, String)>,
}

/// A point of a part, in its laid-flat frame, on the sheet.
pub fn to_sheet(pl: &Placement, p: [f64; 2]) -> [f64; 2] {
    let (u, v) = (p[0] - pl.origin[0], p[1] - pl.origin[1]);
    // turned counter-clockwise about the box corner, then back onto the footprint
    match pl.rotation % 360 {
        90 => [pl.x + pl.length - v, pl.y + u],
        180 => [pl.x + pl.length - u, pl.y + pl.width - v],
        270 => [pl.x + v, pl.y + pl.width - u],
        _ => [pl.x + u, pl.y + v],
    }
}

#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    fn contains(&self, o: &Rect) -> bool {
        o.x >= self.x - EPS
            && o.y >= self.y - EPS
            && o.x + o.w <= self.x + self.w + EPS
            && o.y + o.h <= self.y + self.h + EPS
    }

    fn overlaps(&self, o: &Rect) -> bool {
        o.x < self.x + self.w - EPS
            && o.x + o.w > self.x + EPS
            && o.y < self.y + self.h - EPS
            && o.y + o.h > self.y + EPS
    }
}

/// One sheet's free space as MaxRects keeps it: every largest empty rectangle.
struct Bin {
    free: Vec<Rect>,
}

impl Bin {
    fn new(w: f64, h: f64) -> Self {
        Bin { free: vec![Rect { x: 0.0, y: 0.0, w, h }] }
    }

    /// The best spot for a `w` × `h` box, by best short side fit, then long side, then lowest
    /// and leftmost; with its score.
    fn best(&self, w: f64, h: f64) -> Option<(Rect, [f64; 4])> {
        let mut best: Option<(Rect, [f64; 4])> = None;
        for f in &self.free {
            if w <= f.w + EPS && h <= f.h + EPS {
                let (dw, dh) = (f.w - w, f.h - h);
                let score = [dw.min(dh), dw.max(dh), f.y, f.x];
                if best.as_ref().is_none_or(|(_, b)| score < *b) {
                    best = Some((Rect { x: f.x, y: f.y, w, h }, score));
                }
            }
        }
        best
    }

    /// Takes `r` out of the free space.
    fn place(&mut self, r: Rect) {
        let mut next = Vec::new();
        for f in self.free.drain(..) {
            if !f.overlaps(&r) {
                next.push(f);
                continue;
            }
            if r.x > f.x + EPS {
                next.push(Rect { x: f.x, y: f.y, w: r.x - f.x, h: f.h });
            }
            if r.x + r.w < f.x + f.w - EPS {
                next.push(Rect { x: r.x + r.w, y: f.y, w: f.x + f.w - r.x - r.w, h: f.h });
            }
            if r.y > f.y + EPS {
                next.push(Rect { x: f.x, y: f.y, w: f.w, h: r.y - f.y });
            }
            if r.y + r.h < f.y + f.h - EPS {
                next.push(Rect { x: f.x, y: r.y + r.h, w: f.w, h: f.y + f.h - r.y - r.h });
            }
        }
        // a free rectangle inside another is not a largest one (of two equal, keep the first)
        let keep: Vec<Rect> = (0..next.len())
            .filter(|&i| {
                !(0..next.len()).any(|j| {
                    j != i && next[j].contains(&next[i]) && (!next[i].contains(&next[j]) || j < i)
                })
            })
            .map(|i| next[i])
            .collect();
        self.free = keep;
    }
}

/// Nests the parts, largest first, each on the first sheet it fits, opening a sheet when it fits
/// on none.
pub fn nest(parts: &[Part], sheet: &Sheet) -> Nesting {
    let s = sheet.spacing.max(0.0);
    // every part is grown by the spacing, so the usable area is too
    let (uw, uh) = (sheet.length - 2.0 * sheet.margin + s, sheet.width - 2.0 * sheet.margin + s);
    let mut order: Vec<&Part> = parts.iter().collect();
    order.sort_by(|a, b| {
        (b.length * b.width)
            .total_cmp(&(a.length * a.width))
            .then(b.length.max(b.width).total_cmp(&a.length.max(a.width)))
            .then(a.id.cmp(&b.id))
    });
    let mut bins: Vec<Bin> = Vec::new();
    let mut out = Nesting::default();
    for p in order {
        if !(p.length > 0.0 && p.width > 0.0 && p.length.is_finite() && p.width.is_finite()) {
            out.unplaced.push((p.id.clone(), "the part has no size".to_string()));
            continue;
        }
        let turns: &[u32] = match p.turn {
            Turn::Free => &[0, 90],
            Turn::Along => &[0],
            Turn::Across => &[90],
        };
        let foot = |rot: u32| if rot == 0 { (p.length, p.width) } else { (p.width, p.length) };
        let fit = |bin: &Bin| -> Option<(Rect, u32)> {
            let mut best: Option<(Rect, [f64; 4], u32)> = None;
            for &rot in turns {
                let (l, w) = foot(rot);
                if let Some((r, score)) = bin.best(l + s, w + s) {
                    if best.as_ref().is_none_or(|(_, b, _)| score < *b) {
                        best = Some((r, score, rot));
                    }
                }
            }
            best.map(|(r, _, rot)| (r, rot))
        };
        let found = bins.iter().enumerate().find_map(|(i, b)| fit(b).map(|f| (i, f)));
        let spot = match found {
            Some(spot) => spot,
            None => {
                let bin = Bin::new(uw, uh);
                match fit(&bin) {
                    Some(f) => {
                        bins.push(bin);
                        out.sheets.push(Vec::new());
                        (bins.len() - 1, f)
                    }
                    None => {
                        let why = match p.turn {
                            Turn::Free => "larger than the sheet inside its margin",
                            _ => "larger than the sheet inside its margin, the way its grain must run",
                        };
                        out.unplaced.push((p.id.clone(), why.to_string()));
                        continue;
                    }
                }
            }
        };
        let (i, (r, rot)) = spot;
        bins[i].place(r);
        let (l, w) = foot(rot);
        out.sheets[i].push(Placement {
            id: p.id.clone(),
            x: sheet.margin + r.x,
            y: sheet.margin + r.y,
            rotation: rot,
            length: l,
            width: w,
            origin: [0.0, 0.0],
        });
    }
    out
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// A laid panel as a part: its outline's box (or its `size`), the corner of that box, its outline
/// (empty when it has none), and how it may turn; with a warning when its grain is locked but not
/// square to it.
#[allow(clippy::type_complexity)]
fn part_of(panel: &Value, rotate: bool) -> Option<(Part, [f64; 2], Vec<[f64; 2]>, Option<String>)> {
    let id = panel["name"].as_str()?.to_string();
    let pts: Vec<[f64; 2]> = (panel["outline"].as_array().into_iter().flatten())
        .filter_map(|q| Some([q[0].as_f64()?, q[1].as_f64()?]))
        .collect();
    let (origin, length, width) = if pts.len() >= 3 {
        let lo = [0, 1].map(|i| pts.iter().map(|q| q[i]).fold(f64::MAX, f64::min));
        let hi = [0, 1].map(|i| pts.iter().map(|q| q[i]).fold(f64::MIN, f64::max));
        (lo, hi[0] - lo[0], hi[1] - lo[1])
    } else {
        ([0.0, 0.0], panel["size"][0].as_f64()?, panel["size"][1].as_f64()?)
    };
    let mut warning = None;
    let turn = match (panel["no_turn"] == true, panel["grain"].as_str()) {
        (true, Some("y")) => Turn::Across,
        (true, Some("x")) => Turn::Along,
        (true, _) => {
            warning = Some(format!("{id}: its grain is not square to it, laid with its length along the sheet's"));
            Turn::Along
        }
        (false, _) if rotate => Turn::Free,
        (false, _) => Turn::Along,
    };
    let outline = if pts.len() >= 3 { pts } else { Vec::new() };
    Some((Part { id, length, width, turn }, origin, outline, warning))
}

/// The part's own area: its outline's, or its box's when it has none.
fn area_of(part: &Part, outline: &[[f64; 2]]) -> f64 {
    if outline.len() >= 3 {
        crate::shape::area2(outline).abs() / 2.0
    } else {
        part.length * part.width
    }
}

/// The parts of one material and thickness.
struct Group {
    material: Value,
    thickness: f64,
    parts: Vec<Part>,
    outlines: Vec<Vec<[f64; 2]>>,
    origins: Vec<(String, [f64; 2])>,
}

/// A part is shaped when its outline fills less of its box than a rectangle does.
fn is_shaped(p: &Part, outline: &[[f64; 2]]) -> bool {
    outline.len() >= 3 && area_of(p, outline) < 0.999 * p.length * p.width
}

fn shapes_of(parts: &[Part], outlines: &[Vec<[f64; 2]>]) -> Vec<crate::shape::ShapePart> {
    parts
        .iter()
        .zip(outlines)
        .map(|(p, o)| {
            let outline = if o.len() >= 3 { o.clone() } else { vec![[0.0, 0.0], [p.length, 0.0], [p.length, p.width], [0.0, p.width]] };
            crate::shape::ShapePart { id: p.id.clone(), outline, turn: p.turn }
        })
        .collect()
}

/// One sheet of `g` as `nest` gives it, `area` mm² of stock under its placements.
fn sheet_json_of(g: &Group, placed: &[Placement], index: usize, area: f64) -> Value {
    let used: f64 = placed
        .iter()
        .map(|p| {
            let k = g.parts.iter().position(|q| q.id == p.id);
            k.map_or(p.length * p.width, |k| area_of(&g.parts[k], &g.outlines[k]))
        })
        .sum();
    let parts: Vec<Value> = placed
        .iter()
        .map(|p| {
            let origin = g.origins.iter().find(|(id, _)| *id == p.id).map_or([0.0, 0.0], |o| o.1);
            json!({"id": p.id, "x": round3(p.x), "y": round3(p.y), "rotation": p.rotation,
                   "length": round3(p.length), "width": round3(p.width),
                   "origin": origin.map(round3)})
        })
        .collect();
    json!({
        "index": index, "material": g.material, "thickness": g.thickness,
        "used": round3(if area > 0.0 { used / area } else { 0.0 }), "parts": parts,
    })
}

/// Nests `flatten`'s output: its panels grouped by material and thickness, each group on its own
/// sheets. A group with a shaped part is nested both by boxes and by true shape (when
/// `true_shape`), and the better is kept. The laid panels come back too, so one run gives a CIX
/// writer all it needs.
///
/// `offcuts`, with the trim to keep clear at their edges, are filled before new sheets (router
/// only): the smallest first, each as full as the parts of its material and thickness make it.
#[cfg(test)]
pub fn nest_flat(laid: &Value, sheet: &Sheet, rotate: bool, true_shape: bool) -> Value {
    nest_flat_by(laid, sheet, rotate, true_shape, None, (&[], 0.0))
}

/// A nested sheet's length and width: its own when it is an offcut, else the job's sheet.
pub fn size_of(out: &Value, sheet: &Value) -> [f64; 2] {
    let of = |k: usize, name: &str| sheet["size"][k].as_f64().or_else(|| out["sheet"][name].as_f64()).unwrap_or(0.0);
    [of(0, "length"), of(1, "width")]
}

/// `nest_flat`, or with `saw` the rip-cut patterns a beam saw follows (`saw::nest`): every
/// part by its box, each sheet with its cuts. A shaped part is cut to its box and warned of.
pub fn nest_flat_by(
    laid: &Value,
    sheet: &Sheet,
    rotate: bool,
    true_shape: bool,
    saw: Option<&crate::saw::Saw>,
    offcuts: (&[Offcut], f64),
) -> Value {
    let mut groups: Vec<Group> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut unplaced: Vec<Value> = Vec::new();
    for panel in laid["panels"].as_array().into_iter().flatten() {
        let Some((part, origin, outline, warning)) = part_of(panel, rotate) else {
            unplaced.push(json!({"id": panel["name"], "reason": "the panel has no outline or size"}));
            continue;
        };
        warnings.extend(warning);
        let material = panel["material"].clone();
        let thickness = round3(panel["thickness"].as_f64().unwrap_or(0.0));
        let at = groups.iter().position(|g| g.material == material && (g.thickness - thickness).abs() < 0.05);
        let g = match at {
            Some(i) => &mut groups[i],
            None => {
                groups.push(Group { material, thickness, parts: Vec::new(), outlines: Vec::new(), origins: Vec::new() });
                groups.last_mut().unwrap()
            }
        };
        g.origins.push((part.id.clone(), origin));
        g.outlines.push(outline);
        g.parts.push(part);
    }
    let area = sheet.length * sheet.width;
    let mut sheets: Vec<Value> = Vec::new();
    let mut shaped_groups = 0;
    let (offcuts, offcut_margin) = offcuts;
    // the offcuts smallest first, to use up the small ones; each is loaded once
    let mut rack: Vec<usize> = (0..offcuts.len()).collect();
    rack.sort_by(|&a, &b| (offcuts[a].length * offcuts[a].width).total_cmp(&(offcuts[b].length * offcuts[b].width)));
    let mut used_offcuts = vec![false; offcuts.len()];
    for g in &groups {
        let mut parts = g.parts.clone();
        let mut outlines = g.outlines.clone();
        for &n in &rack {
            let stock = &offcuts[n];
            if used_offcuts[n] || parts.is_empty() || !stock.takes(&g.material, g.thickness) {
                continue;
            }
            let on = Sheet { length: stock.length, width: stock.width, margin: offcut_margin.max(sheet.margin), spacing: sheet.spacing };
            if !(on.length > 2.0 * on.margin && on.width > 2.0 * on.margin) {
                continue;
            }
            let covered = |placed: &[Placement]| -> f64 {
                placed.iter().filter_map(|p| parts.iter().position(|q| q.id == p.id)).map(|k| area_of(&parts[k], &outlines[k])).sum()
            };
            let mut placed = nest(&parts, &on).sheets.into_iter().next().unwrap_or_default();
            let mut by_shape = false;
            if true_shape && parts.iter().zip(&outlines).any(|(p, o)| is_shaped(p, &crate::shape::fill(o))) {
                match crate::shape::nest(&shapes_of(&parts, &outlines), &on) {
                    Ok(n) => {
                        let shaped = n.sheets.into_iter().next().unwrap_or_default();
                        if covered(&shaped) > covered(&placed) + EPS {
                            (placed, by_shape) = (shaped, true);
                        }
                    }
                    Err(e) => warnings.push(format!("true-shape nesting failed its check ({e}): nested by boxes")),
                }
            }
            if placed.is_empty() {
                continue;
            }
            used_offcuts[n] = true;
            shaped_groups += usize::from(by_shape);
            let mut out = sheet_json_of(g, &placed, sheets.len() + 1, stock.length * stock.width);
            out["size"] = json!([stock.length, stock.width]);
            out["offcut"] = json!({"id": stock.id, "margin": on.margin});
            sheets.push(out);
            for k in (0..parts.len()).rev() {
                if placed.iter().any(|p| p.id == parts[k].id) {
                    parts.remove(k);
                    outlines.remove(k);
                }
            }
        }
        if parts.is_empty() {
            continue;
        }
        let mut cuts_of: Vec<Option<(Vec<crate::saw::Cut>, bool)>> = Vec::new();
        // true-shape nesting fills shallow dents, so a part with only those is a box to it
        let shaped = parts.iter().zip(&outlines).any(|(p, o)| is_shaped(p, &crate::shape::fill(o)));
        let (mut placed_sheets, mut left) = match saw {
            Some(saw) => {
                for (p, o) in parts.iter().zip(&outlines) {
                    if is_shaped(p, o) {
                        warnings.push(format!("{}: shaped, cut to its box on the saw; its shape is left for the CNC", p.id));
                    }
                }
                let n = crate::saw::nest(&parts, saw);
                let mut placed = Vec::new();
                for s in n.sheets {
                    cuts_of.push(Some((s.cuts, s.rip_along)));
                    placed.push(s.parts);
                }
                (placed, n.unplaced)
            }
            None => {
                let boxes = nest(&parts, sheet);
                (boxes.sheets, boxes.unplaced)
            }
        };
        if saw.is_none() && true_shape && shaped {
            let shapes = shapes_of(&parts, &outlines);
            match crate::shape::nest(&shapes, sheet) {
                Ok(n) if crate::shape::cost(&n.sheets, n.unplaced.len()) < crate::shape::cost(&placed_sheets, left.len()) => {
                    shaped_groups += 1;
                    placed_sheets = n.sheets;
                    left = n.unplaced;
                }
                Ok(_) => {}
                Err(e) => warnings.push(format!("true-shape nesting failed its check ({e}): nested by boxes")),
            }
        }
        for (id, why) in left {
            // a part the size of the whole sheet (a cladding's full backer sheet) needs no cutting
            let whole = g.parts.iter().find(|p| p.id == id).is_some_and(|p| {
                let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
                (near(p.length, sheet.length) && near(p.width, sheet.width)) || (near(p.length, sheet.width) && near(p.width, sheet.length))
            });
            let why = if whole { "a whole sheet: use it as it comes, no cutting".to_string() } else { why.to_string() };
            unplaced.push(json!({"id": id, "material": g.material, "thickness": g.thickness, "reason": why}));
        }
        for (k, placed) in placed_sheets.into_iter().enumerate() {
            let mut out = sheet_json_of(g, &placed, sheets.len() + 1, area);
            if let Some(Some((cuts, along))) = cuts_of.get(k) {
                out["rip"] = json!(if *along { "along" } else { "across" });
                out["cuts"] = cuts
                    .iter()
                    .map(|c| {
                        json!({"label": c.label, "level": c.level, "along": if c.along_x { "x" } else { "y" },
                               "at": round3(c.at), "from": round3(c.from), "to": round3(c.to),
                               "size": round3(c.size), "trim": c.trim})
                    })
                    .collect();
            }
            sheets.push(out);
        }
    }
    let message = format!(
        "{} sheets, {} parts nested, {} did not fit",
        sheets.len(),
        sheets.iter().map(|s| s["parts"].as_array().map_or(0, Vec::len)).sum::<usize>(),
        unplaced.len()
    );
    let mut sheet_json = json!({"length": sheet.length, "width": sheet.width, "margin": sheet.margin,
                                "spacing": sheet.spacing, "grain": "x"});
    if let Some(saw) = saw {
        sheet_json["spacing"] = json!(saw.kerf);
        sheet_json["kerf"] = json!(saw.kerf);
        sheet_json["saw_levels"] = json!(saw.levels);
    }
    let mut result = json!({
        "count": sheets.len(),
        "method": if saw.is_some() { "saw" } else { "router" },
        "sheet": sheet_json,
        "sheets": sheets, "unplaced": unplaced, "warnings": warnings, "true_shape_groups": shaped_groups,
        "panels": laid["panels"], "failed": laid["failed"], "bent": laid["bent"],
        "left_out": laid["left_out"], "notes": laid["notes"], "checks": laid["checks"], "message": message,
    });
    if !offcuts.is_empty() {
        let mut used = Vec::new();
        let mut unused = Vec::new();
        for (n, o) in offcuts.iter().enumerate() {
            if used_offcuts[n] {
                used.push(json!(o.id));
            } else {
                let matched = groups.iter().any(|g| o.takes(&g.material, g.thickness));
                let why = if matched { "nothing left to cut fits on it" } else { "no part in this job has its material and thickness" };
                unused.push(json!({"id": o.id, "material": o.material, "thickness": o.thickness, "why": why}));
            }
        }
        if !used.is_empty() {
            let note = format!(", {} of them offcuts", used.len());
            result["message"] = json!(result["message"].as_str().unwrap_or("").replacen(" sheets", &format!(" sheets{note}"), 1));
        }
        let stock: Vec<Value> = groups.iter().map(|g| json!({"material": g.material, "thickness": g.thickness})).collect();
        result["offcuts"] = json!({"used": used, "unused": unused, "job_stock": stock});
    }
    result
}

/// Automatic sheet sizing: the sheet asked for, grown just enough that every part fits inside its
/// margin, each turned only as its grain allows (a part that fits turned is turned, not grown
/// for). The sides are minimums: of the sheets that fit every part, the smallest in area, then
/// the shorter. Without parts, or when all fit, the sheet comes back as asked.
pub fn grow(sheet: &Sheet, parts: &[Part]) -> Sheet {
    let m2 = 2.0 * sheet.margin;
    let ways = |p: &Part| -> Vec<(f64, f64)> {
        match p.turn {
            Turn::Along => vec![(p.length, p.width)],
            Turn::Across => vec![(p.width, p.length)],
            Turn::Free => vec![(p.length, p.width), (p.width, p.length)],
        }
    };
    let mut lengths: Vec<f64> = vec![sheet.length];
    for p in parts {
        for (dx, _) in ways(p) {
            if dx + m2 > sheet.length {
                lengths.push(dx + m2);
            }
        }
    }
    let mut best: Option<(f64, f64)> = None;
    for &len in &lengths {
        let mut width = sheet.width;
        let mut fits = true;
        for p in parts {
            match ways(p).into_iter().filter(|(dx, _)| dx + m2 <= len + EPS).map(|(_, dy)| dy + m2).reduce(f64::min) {
                Some(dy) => width = width.max(dy),
                None => {
                    fits = false;
                    break;
                }
            }
        }
        if !fits {
            continue;
        }
        let better = best.is_none_or(|(l, w)| {
            let (a, b) = (len * width, l * w);
            a < b - EPS || ((a - b).abs() <= EPS && len < l)
        });
        if better {
            best = Some((len, width));
        }
    }
    let (length, width) = best.unwrap_or((sheet.length, sheet.width));
    Sheet { length, width, ..*sheet }
}

/// The sheet from the entry's parameters, with the shop's defaults (TM 2026-12-17): a 4 × 8 ft
/// board (2438.4 × 1219.2) cut with the 1/2 in (12.7 mm) router.
pub fn sheet_of(params: &Value) -> Result<Sheet, String> {
    let num = |k: &str, d: f64| params[k].as_f64().unwrap_or(d);
    let sheet = Sheet {
        length: num("sheet_length", 2438.4),
        width: num("sheet_width", 1219.2),
        margin: num("margin", 10.0),
        spacing: num("spacing", 12.7),
    };
    if !(sheet.margin >= 0.0 && sheet.spacing >= 0.0) {
        return Err("the margin and spacing must not be negative".to_string());
    }
    if !(sheet.length - 2.0 * sheet.margin > 0.0 && sheet.width - 2.0 * sheet.margin > 0.0) {
        return Err("the sheet has no room inside its margin".to_string());
    }
    Ok(sheet)
}

/// The `nest` entry: lays the panels flat as `flatten` does, then nests them, for the router or,
/// with `cut_by` `saw`, as rip-cut patterns for a beam saw.
/// `sheet_sizing` `fixed` (the default) cuts the sheet as given; `automatic` grows it to fit the
/// largest part (`grow`). Every nest carries its `review` (`review::review`).
pub fn entry(params: &Value, run: crate::Run) -> Result<Value, String> {
    let asked = sheet_of(params)?;
    // a miterfold must know the sheet it is to fit, given or not
    let mut known = params.clone();
    if known.is_object() {
        (known["sheet_length"], known["sheet_width"]) = (json!(asked.length), json!(asked.width));
    }
    let laid = crate::flatten(&known, run)?;
    let rotate = params["rotate"].as_bool().unwrap_or(true);
    let automatic = match params["sheet_sizing"].as_str().unwrap_or("fixed") {
        "fixed" | "" => false,
        "automatic" => true,
        other => return Err(format!("unknown sheet sizing `{other}`: fixed or automatic")),
    };
    let sheet = if automatic {
        let parts: Vec<Part> = laid["panels"].as_array().into_iter().flatten().filter_map(|p| part_of(p, rotate)).map(|p| p.0).collect();
        grow(&asked, &parts)
    } else {
        asked
    };
    let mut saw = if crate::saw::wanted(params) { Some(crate::saw::saw_of(params)?) } else { None };
    if let Some(s) = saw.as_mut() {
        s.length = sheet.length;
        s.width = sheet.width;
    }
    // the offcut list, read and checked by `write_cix`
    let offcuts: Vec<Offcut> = params["offcuts_list"].as_array().into_iter().flatten().filter_map(Offcut::from_json).collect();
    if !offcuts.is_empty() && saw.is_some() {
        return Err("Offcuts are nested for the router only: turn off Use offcuts, or cut by router".into());
    }
    let margin = params["offcut_margin"].as_f64().unwrap_or(crate::offcut::MARGIN);
    let mut out = nest_flat_by(&laid, &sheet, rotate, params["true_shape"].as_bool().unwrap_or(true), saw.as_ref(), (&offcuts, margin));
    out["sheet"]["sizing"] = json!(if automatic { "automatic" } else { "fixed" });
    if (sheet.length, sheet.width) != (asked.length, asked.width) {
        out["sheet"]["requested"] = json!([asked.length, asked.width]);
        let note = format!(
            "Sheet sizing automatic: the {} x {} mm sheet was grown to {} x {} mm to fit every part",
            round3(asked.length), round3(asked.width), round3(sheet.length), round3(sheet.width)
        );
        if !out["checks"].is_object() {
            out["checks"] = json!({});
        }
        let mut notes = out["checks"]["notes"].as_array().cloned().unwrap_or_default();
        notes.push(json!(note));
        out["checks"]["notes"] = json!(notes);
    }
    let review = crate::review::review(&out);
    let summary = crate::review::summary(&review);
    out["message"] = json!(format!("{}; {summary}", out["message"].as_str().unwrap_or("")));
    out["review"] = review;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: Sheet = Sheet { length: 2800.0, width: 2070.0, margin: 10.0, spacing: 12.0 };

    fn part(id: &str, length: f64, width: f64, turn: Turn) -> Part {
        Part { id: id.to_string(), length, width, turn }
    }

    /// Every placement inside the margin, `spacing` clear of every other, turned as allowed.
    fn check(parts: &[Part], sheet: &Sheet, n: &Nesting) {
        let placed: usize = n.sheets.iter().map(Vec::len).sum();
        assert_eq!(placed + n.unplaced.len(), parts.len());
        for pls in &n.sheets {
            for (i, a) in pls.iter().enumerate() {
                assert!(a.x >= sheet.margin - EPS && a.y >= sheet.margin - EPS, "{a:?}");
                assert!(a.x + a.length <= sheet.length - sheet.margin + EPS, "{a:?}");
                assert!(a.y + a.width <= sheet.width - sheet.margin + EPS, "{a:?}");
                let p = parts.iter().find(|p| p.id == a.id).unwrap();
                match p.turn {
                    Turn::Along => assert_eq!(a.rotation, 0),
                    Turn::Across => assert_eq!(a.rotation, 90),
                    Turn::Free => {}
                }
                let want = if a.rotation == 0 { (p.length, p.width) } else { (p.width, p.length) };
                assert_eq!((a.length, a.width), want);
                for b in &pls[i + 1..] {
                    let s = sheet.spacing;
                    let apart = a.x + a.length + s <= b.x + EPS
                        || b.x + b.length + s <= a.x + EPS
                        || a.y + a.width + s <= b.y + EPS
                        || b.y + b.width + s <= a.y + EPS;
                    assert!(apart, "{a:?} and {b:?} are closer than {s}");
                }
            }
        }
    }

    #[test]
    fn automatic_sizing_turns_before_it_grows_and_grows_no_more_than_it_must() {
        let sheet = Sheet { length: 1000.0, width: 600.0, margin: 10.0, spacing: 6.0 };
        // fits turned: no growth
        let s = grow(&sheet, &[part("free", 500.0, 900.0, Turn::Free)]);
        assert_eq!((s.length, s.width), (1000.0, 600.0));
        // grain-locked along: the sheet grows across to 900 + 2 x 10
        let s = grow(&sheet, &[part("locked", 500.0, 900.0, Turn::Along)]);
        assert_eq!((s.length, s.width), (1000.0, 920.0));
        // too long either way: grows along, the smaller sheet of the two
        let s = grow(&sheet, &[part("long", 1500.0, 300.0, Turn::Free), part("ok", 100.0, 100.0, Turn::Free)]);
        assert_eq!((s.length, s.width), (1520.0, 600.0));
        assert_eq!(grow(&sheet, &[]).length, 1000.0);
    }

    #[test]
    fn fixed_sizing_leaves_a_big_part_off_and_automatic_fits_it() {
        let board = |l: f64, w: f64| json!({"positions": [[0,0,0],[l,0,0],[l,w,0],[0,w,0],[0,0,18],[l,0,18],[l,w,18],[0,w,18]],
            "triangles": [[0,2,1],[0,3,2],[4,5,6],[4,6,7],[0,1,5],[0,5,4],[1,2,6],[1,6,5],[2,3,7],[2,7,6],[3,0,4],[3,4,7]]});
        let mut run = |command: &str, args: Value| match command {
            "inspect.measure" if args["names_only"] == true => Ok(json!({"bodies": [{"name": "Top"}]})),
            "inspect.measure" => Ok(json!({"bodies": [{"name": "Top", "material": "Oak", "bbox": {"min": [0,0,0], "max": [3000, 900, 18]}}]})),
            "model.mesh" => Ok(board(3000.0, 900.0)),
            _ => Ok(json!({})),
        };
        let fixed = entry(&json!({}), &mut run).unwrap();
        assert_eq!(fixed["unplaced"].as_array().unwrap().len(), 1);
        assert_eq!(fixed["sheet"]["sizing"], "fixed");
        assert_eq!(fixed["review"]["critical"].as_array().unwrap().len(), 1);
        let auto = entry(&json!({"sheet_sizing": "automatic"}), &mut run).unwrap();
        assert!(auto["unplaced"].as_array().unwrap().is_empty());
        assert_eq!(auto["sheet"]["length"], 3020.0);
        assert_eq!(auto["sheet"]["requested"], json!([2438.4, 1219.2]));
        assert!(auto["review"]["notes"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("grown")));
        assert!(entry(&json!({"sheet_sizing": "huge"}), &mut run).is_err());
    }

    #[test]
    fn two_parts_share_a_sheet_apart_by_the_spacing() {
        let parts = [part("A", 1000.0, 500.0, Turn::Free), part("B", 1000.0, 500.0, Turn::Free)];
        let n = nest(&parts, &SHEET);
        assert_eq!(n.sheets.len(), 1);
        assert_eq!(n.sheets[0][0].x, 10.0);
        assert_eq!(n.sheets[0][0].y, 10.0);
        check(&parts, &SHEET, &n);
    }

    #[test]
    fn a_grain_locked_part_never_turns_and_a_free_one_turns_to_fit() {
        let sheet = Sheet { length: 1000.0, width: 600.0, margin: 0.0, spacing: 0.0 };
        // 500 × 900 fits only turned
        let free = [part("free", 500.0, 900.0, Turn::Free)];
        let n = nest(&free, &sheet);
        assert_eq!(n.sheets[0][0].rotation, 90);
        let locked = [part("locked", 500.0, 900.0, Turn::Along)];
        let n = nest(&locked, &sheet);
        assert!(n.sheets.is_empty());
        assert_eq!(n.unplaced[0].0, "locked");
        let across = [part("across", 500.0, 300.0, Turn::Across)];
        let n = nest(&across, &sheet);
        assert_eq!((n.sheets[0][0].rotation, n.sheets[0][0].length, n.sheets[0][0].width), (90, 300.0, 500.0));
    }

    #[test]
    fn a_part_larger_than_the_sheet_is_left_out() {
        let parts = [part("huge", 3000.0, 100.0, Turn::Free), part("ok", 100.0, 100.0, Turn::Free)];
        let n = nest(&parts, &SHEET);
        assert_eq!(n.unplaced.len(), 1);
        assert_eq!(n.unplaced[0].0, "huge");
        assert_eq!(n.sheets.len(), 1);
    }

    #[test]
    fn a_full_sheet_opens_the_next() {
        // two 1400 × 2000 boards fill a 2800 × 2070 sheet with no spacing; the third needs another
        let sheet = Sheet { spacing: 0.0, margin: 0.0, ..SHEET };
        let parts: Vec<Part> = (0..3).map(|i| part(&format!("P{i}"), 1400.0, 2000.0, Turn::Along)).collect();
        let n = nest(&parts, &sheet);
        assert_eq!(n.sheets.iter().map(Vec::len).collect::<Vec<_>>(), vec![2, 1]);
        check(&parts, &sheet, &n);
    }

    #[test]
    fn many_mixed_parts_never_overlap() {
        let mut seed: u64 = 12345;
        let mut rnd = |lo: f64, hi: f64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            lo + (hi - lo) * ((seed >> 33) as f64 / (1u64 << 31) as f64)
        };
        let parts: Vec<Part> = (0..80)
            .map(|i| {
                let turn = [Turn::Free, Turn::Along, Turn::Across][i % 3];
                part(&format!("P{i}"), rnd(60.0, 1500.0).round(), rnd(40.0, 700.0).round(), turn)
            })
            .collect();
        let n = nest(&parts, &SHEET);
        assert!(n.unplaced.is_empty());
        check(&parts, &SHEET, &n);
    }

    #[test]
    fn to_sheet_turns_a_point_with_its_part() {
        let pl = Placement { id: "A".into(), x: 100.0, y: 50.0, rotation: 90, length: 300.0, width: 600.0, origin: [0.0, 0.0] };
        // the part is 600 × 300: its corners land on the footprint's
        assert_eq!(to_sheet(&pl, [0.0, 0.0]), [400.0, 50.0]);
        assert_eq!(to_sheet(&pl, [600.0, 300.0]), [100.0, 650.0]);
        let flat = Placement { rotation: 0, length: 600.0, width: 300.0, origin: [5.0, 5.0], ..pl };
        assert_eq!(to_sheet(&flat, [5.0, 5.0]), [100.0, 50.0]);
    }

    #[test]
    fn flatten_output_is_grouped_by_material_and_thickness_and_grain_is_kept() {
        let sq = |l: f64, w: f64| json!([[0, 0], [l, 0], [l, w], [0, w]]);
        let laid = json!({"panels": [
            {"name": "Side", "material": "Oak", "thickness": 18.0, "outline": sq(700.0, 500.0),
             "size": [700, 500], "grain": "x", "no_turn": true},
            {"name": "Shelf", "material": "Oak", "thickness": 18.0, "outline": sq(560.0, 480.0),
             "size": [560, 480], "grain": "y", "no_turn": true},
            {"name": "Back", "material": "MDF", "thickness": 6.0, "outline": sq(700.0, 560.0),
             "size": [700, 560], "grain": null, "no_turn": false}
        ], "failed": []});
        let out = nest_flat(&laid, &SHEET, true, true);
        assert_eq!(out["count"], 2);
        assert_eq!(out["sheets"][0]["material"], "Oak");
        assert_eq!(out["sheets"][0]["parts"].as_array().unwrap().len(), 2);
        assert_eq!(out["sheets"][1]["material"], "MDF");
        let rot = |id: &str| {
            out["sheets"][0]["parts"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap()["rotation"].clone()
        };
        assert_eq!(rot("Side"), 0);
        assert_eq!(rot("Shelf"), 90);
        assert_eq!(out["panels"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn the_nest_entry_lays_flat_then_nests() {
        let mut run = |command: &str, args: Value| match command {
            "inspect.measure" if args["names_only"] == true => Ok(json!({"bodies": [{"name": "Side"}]})),
            "inspect.measure" => Ok(json!({"bodies": [{"name": "Side", "material": "MDF"}]})),
            _ => Ok(json!({
                "positions": [[0,0,0],[600,0,0],[600,300,0],[0,300,0],[0,0,18],[600,0,18],[600,300,18],[0,300,18]],
                "triangles": [[0,2,1],[0,3,2],[4,5,6],[4,6,7]]})),
        };
        let out = crate::execute("nest", &json!({"sheet_length": 1000, "sheet_width": 500}), &mut run).unwrap();
        assert_eq!(out["count"], 1);
        let p = &out["sheets"][0]["parts"][0];
        assert_eq!((p["id"].clone(), p["x"].clone(), p["y"].clone()), (json!("Side"), json!(10.0), json!(10.0)));
    }

    #[test]
    fn to_sheet_turns_a_point_half_and_three_quarters_round() {
        let pl = Placement { id: "A".into(), x: 100.0, y: 50.0, rotation: 180, length: 600.0, width: 300.0, origin: [0.0, 0.0] };
        assert_eq!(to_sheet(&pl, [0.0, 0.0]), [700.0, 350.0]);
        assert_eq!(to_sheet(&pl, [600.0, 300.0]), [100.0, 50.0]);
        let pl = Placement { rotation: 270, length: 300.0, width: 600.0, ..pl };
        assert_eq!(to_sheet(&pl, [0.0, 0.0]), [100.0, 650.0]);
        assert_eq!(to_sheet(&pl, [600.0, 300.0]), [400.0, 50.0]);
    }

    #[test]
    fn shaped_parts_nest_by_their_outlines_unless_told_not_to() {
        // two right triangles: one sheet by shape (one turned half round), two by boxes
        let tri = json!([[0, 0], [1000, 0], [0, 600]]);
        let laid = json!({"panels": [
            {"name": "T1", "material": "MDF", "thickness": 18.0, "outline": tri, "grain": null, "no_turn": false},
            {"name": "T2", "material": "MDF", "thickness": 18.0, "outline": tri, "grain": null, "no_turn": false}
        ], "failed": []});
        let sheet = Sheet { length: 1030.0, width: 620.0, margin: 0.0, spacing: 12.0 };
        let out = nest_flat(&laid, &sheet, true, true);
        assert_eq!(out["count"], 1);
        assert_eq!(out["true_shape_groups"], 1);
        assert!((out["sheets"][0]["used"].as_f64().unwrap() - 600_000.0 / (1030.0 * 620.0)).abs() < 1e-3);
        let off = nest_flat(&laid, &sheet, true, false);
        assert_eq!(off["count"], 2);
        assert_eq!(off["true_shape_groups"], 0);
    }

    #[test]
    fn a_sheet_with_no_room_is_refused() {
        assert!(sheet_of(&json!({"sheet_width": 15, "margin": 10})).is_err());
        assert!(sheet_of(&json!({"spacing": -1})).is_err());
        assert!(sheet_of(&json!({})).is_ok());
    }
}
