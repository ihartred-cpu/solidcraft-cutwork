//! Shop paperwork that goes in the CIX export's zip beside the programs: the CNC operator's nest
//! sheets (`nest_sheets.html`, one printed page per sheet) and the part labels (`labels.html`, one
//! label per printed page, for a label printer). Plain HTML with inline SVG, so any browser prints
//! it and `cargo test` covers it.
//!
//! First version (2026-12-17). Guesses, to check with the shop:
//! - nest sheets print on Letter, landscape; labels are 2 × 2 in, one label per page;
//! - sizes in inches to the nearest 1/32, length first: the grain direction when the part has
//!   grain, else its longer side;
//! - the layout is drawn with the sheet's origin at the lower left (x to the right along the
//!   sheet's length), as the CIX has it;
//! - "program #" is the CIX file's name, without `.cix`.

use crate::nest;
use serde_json::Value;
use std::fmt::Write as _;

type P2 = [f64; 2];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Units {
    Inch,
    Mm,
}

/// What the paperwork takes from the export form.
#[derive(Debug, Clone)]
pub struct Opts {
    pub units: Units,
    /// Job name or number, printed on every sheet and label. Empty leaves it off.
    pub job: String,
    /// Label size in inches.
    pub label_w: f64,
    pub label_h: f64,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { units: Units::Inch, job: String::new(), label_w: 2.0, label_h: 2.0 }
    }
}

impl Opts {
    pub fn from_options(o: &Value) -> Opts {
        let d = Opts::default();
        Opts {
            units: if o["units"] == "mm" { Units::Mm } else { Units::Inch },
            job: o["job"].as_str().unwrap_or("").trim().to_string(),
            label_w: o["label_width"].as_f64().filter(|v| *v >= 0.75).unwrap_or(d.label_w),
            label_h: o["label_height"].as_f64().filter(|v| *v >= 0.75).unwrap_or(d.label_h),
        }
    }
}

/// One label: which laid panel, the program that cuts it, and where it sits.
pub struct Label {
    pub panel: String,
    pub program: String,
    /// The part's number on its nest sheet; 0 for none.
    pub number: usize,
    /// The sheet's index; 0 for none.
    pub sheet: u64,
    /// The mark on the offcut it is cut from, when it is not a new sheet.
    pub offcut: Option<String>,
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A length for the shop: `23 5/8"` or `600`.
pub fn len(mm: f64, units: Units) -> String {
    match units {
        Units::Mm => {
            let s = format!("{mm:.1}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        }
        Units::Inch => {
            let n = (mm / 25.4 * 32.0).round() as i64;
            let (whole, mut num, mut den) = (n / 32, n % 32, 32);
            while num > 0 && num % 2 == 0 {
                num /= 2;
                den /= 2;
            }
            match (whole, num) {
                (w, 0) => format!("{w}\""),
                (0, f) => format!("{f}/{den}\""),
                (w, f) => format!("{w} {f}/{den}\""),
            }
        }
    }
}

/// The panel's size as `length × width`, length along the grain when it has one.
fn size_of(panel: &Value) -> (f64, f64) {
    let s = [panel["size"][0].as_f64().unwrap_or(0.0), panel["size"][1].as_f64().unwrap_or(0.0)];
    match panel["grain"].as_str() {
        Some("y") => (s[1], s[0]),
        Some("x") => (s[0], s[1]),
        _ => (s[0].max(s[1]), s[0].min(s[1])),
    }
}

fn size_text(panel: &Value, units: Units) -> String {
    let (l, w) = size_of(panel);
    let t = panel["thickness"].as_f64().unwrap_or(0.0);
    format!("{} × {} × {}", len(l, units), len(w, units), len(t, units))
}

fn sides(panel: &Value) -> Vec<&str> {
    panel["banding"]["sides"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

/// Banding as text: `2L 1S` (long and short edges), or `none`.
fn banding_text(panel: &Value) -> String {
    let s = sides(panel);
    let size = [panel["size"][0].as_f64().unwrap_or(0.0), panel["size"][1].as_f64().unwrap_or(0.0)];
    // x0/x1 are the ends across x: as long as the panel is wide (size[1])
    let x_long = size[1] > size[0];
    let (mut long, mut short) = (0, 0);
    for e in &s {
        let is_x = e.starts_with('x');
        if is_x == x_long { long += 1 } else { short += 1 }
    }
    match (long, short) {
        (0, 0) => "none".into(),
        (l, 0) => format!("{l}L"),
        (0, s) => format!("{s}S"),
        (l, s) => format!("{l}L {s}S"),
    }
}

/// The part's name without its cabinet's, and the cabinet: from the banding plan when there is one.
fn names(panel: &Value) -> (String, String) {
    let full = panel["name"].as_str().unwrap_or("?").to_string();
    match (panel["banding"]["part"].as_str(), panel["banding"]["cabinet"].as_str()) {
        (Some(p), Some(c)) => (p.to_string(), c.to_string()),
        _ => (full, String::new()),
    }
}

/// A small drawing of the panel as laid (x to the right): a heavy line on each banded edge and the
/// grain as an arrow. `w` × `h` is the box it fits in, in the SVG's own units.
fn part_icon(panel: &Value, w: f64, h: f64) -> String {
    let size = [panel["size"][0].as_f64().unwrap_or(1.0).max(1.0), panel["size"][1].as_f64().unwrap_or(1.0).max(1.0)];
    // keep a long thin part readable: never thinner than a quarter of its length
    let aspect = (size[1] / size[0]).clamp(0.25, 4.0);
    let pad = 0.12 * w.min(h);
    let (bw, bh) = {
        let (mw, mh) = (w - 2.0 * pad, h - 2.0 * pad);
        if mh / mw > aspect { (mw, mw * aspect) } else { (mh / aspect, mh) }
    };
    let (x0, y0) = ((w - bw) / 2.0, (h - bh) / 2.0);
    let (x1, y1) = (x0 + bw, y0 + bh);
    let thin = 0.02 * w.min(h);
    let thick = 0.08 * w.min(h);
    let mut s = format!(
        "<svg viewBox=\"0 0 {w} {h}\" class=\"icon\"><rect x=\"{x0:.2}\" y=\"{y0:.2}\" width=\"{bw:.2}\" height=\"{bh:.2}\" \
         fill=\"none\" stroke=\"#000\" stroke-width=\"{thin:.2}\"/>"
    );
    // panel y up, SVG y down: y0 is the bottom edge
    for e in sides(panel) {
        let (a, b) = match e {
            "x0" => ([x0, y0], [x0, y1]),
            "x1" => ([x1, y0], [x1, y1]),
            "y0" => ([x0, y1], [x1, y1]),
            "y1" => ([x0, y0], [x1, y0]),
            _ => continue,
        };
        let _ = write!(
            s,
            "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#000\" stroke-width=\"{thick:.2}\" stroke-linecap=\"square\"/>",
            a[0], a[1], b[0], b[1]
        );
    }
    if let Some(g) = panel["grain"].as_str() {
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let r = 0.32 * if g == "x" { bw } else { bh };
        let hd = 0.06 * w.min(h);
        let (a, b, h1, h2) = if g == "x" {
            ([cx - r, cy], [cx + r, cy], [cx + r - hd, cy - hd], [cx + r - hd, cy + hd])
        } else {
            ([cx, cy + r], [cx, cy - r], [cx - hd, cy - r + hd], [cx + hd, cy - r + hd])
        };
        let _ = write!(
            s,
            "<polyline points=\"{:.2},{:.2} {:.2},{:.2}\" fill=\"none\" stroke=\"#000\" stroke-width=\"{thin:.2}\"/>\
             <polyline points=\"{:.2},{:.2} {:.2},{:.2} {:.2},{:.2}\" fill=\"none\" stroke=\"#000\" stroke-width=\"{thin:.2}\"/>",
            a[0], a[1], b[0], b[1], h1[0], h1[1], b[0], b[1], h2[0], h2[1]
        );
    }
    s.push_str("</svg>");
    s
}

fn find<'a>(panels: &'a [Value], name: &str) -> Option<&'a Value> {
    panels.iter().find(|p| p["name"] == name)
}

fn placement(v: &Value) -> Option<nest::Placement> {
    Some(nest::Placement {
        id: v["id"].as_str()?.to_string(),
        x: v["x"].as_f64()?,
        y: v["y"].as_f64()?,
        rotation: v["rotation"].as_u64()? as u32,
        length: v["length"].as_f64()?,
        width: v["width"].as_f64()?,
        origin: [v["origin"][0].as_f64().unwrap_or(0.0), v["origin"][1].as_f64().unwrap_or(0.0)],
    })
}

const SHEET_CSS: &str = "\
@page { size: letter landscape; margin: 0.35in; }
* { box-sizing: border-box; }
body { font-family: Arial, Helvetica, sans-serif; font-size: 9pt; margin: 0; color: #000; }
.page { page-break-after: always; break-after: page; }
.page:last-child { page-break-after: auto; break-after: auto; }
.head { display: flex; justify-content: space-between; align-items: flex-end; border-bottom: 2px solid #000; padding-bottom: 4px; }
.prog { font-size: 20pt; font-weight: bold; }
.prog small { font-size: 9pt; font-weight: normal; display: block; }
.facts { text-align: right; font-size: 10pt; line-height: 1.35; }
.layout { width: 100%; height: 4.3in; margin: 6px 0; }
table { border-collapse: collapse; width: 100%; }
th, td { border: 1px solid #888; padding: 1px 4px; text-align: left; vertical-align: middle; }
th { background: #eee; }
td.n { text-align: center; font-weight: bold; width: 3em; }
td.i { width: 0.45in; padding: 0; }
.icon { width: 0.42in; height: 0.3in; display: block; }
.cols { columns: 2; column-gap: 12px; }
.cols table { break-inside: auto; }
.time { margin-top: 4px; font-size: 10pt; font-weight: bold; }
.warn { margin-top: 6px; font-size: 8pt; }
.byhand { margin: 6px 0; padding: 4px 8px; border: 3px solid #000; font-size: 9pt; font-weight: bold; break-inside: avoid; }
.foldbox { margin-top: 8px; font-size: 8pt; break-inside: avoid; }
.folds { width: 100%; max-height: 4.6in; display: block; }
.cuts { font-size: 8pt; margin: 2px 0 6px; }
.cuts ol { margin: 2px 0 0; padding-left: 0; list-style: none; columns: 2; column-gap: 12px; }
.cuts li { break-inside: avoid; }
";

/// The nest sheets: one page per sheet of `nest`'s output `out`, its program name from `programs`
/// (one per sheet, in order). `panels` are flatten's laid panels.
pub fn nest_sheets(out: &Value, programs: &[String], panels: &[Value], o: &Opts) -> String {
    let u = o.units;
    let sheets: Vec<&Value> = out["sheets"].as_array().into_iter().flatten().collect();
    let mut h = String::from("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>Nest sheets");
    if !o.job.is_empty() {
        let _ = write!(h, " – {}", esc(&o.job));
    }
    let _ = write!(h, "</title><style>{SHEET_CSS}</style></head><body>\n");
    for (i, sheet) in sheets.iter().enumerate() {
        let program = programs.get(i).map(String::as_str).unwrap_or("?");
        let parts: Vec<(nest::Placement, Option<&Value>)> = sheet["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(placement)
            .map(|pl| {
                let p = find(panels, &pl.id);
                (pl, p)
            })
            .collect();
        let size = nest::size_of(out, sheet);
        let material = sheet["material"].as_str().unwrap_or("");
        let t = sheet["thickness"].as_f64().unwrap_or(0.0);
        let used = sheet["used"].as_f64().unwrap_or(0.0);
        let cuts: Vec<&Value> = sheet["cuts"].as_array().into_iter().flatten().collect();
        let sawn = !sheet["cuts"].is_null();
        let _ = write!(
            h,
            "<section class=\"page\">\n<div class=\"head\"><div class=\"prog\"><small>{}</small>",
            if sawn { "Saw pattern" } else { "Program #" }
        );
        let _ = write!(h, "{}</div><div class=\"facts\">", esc(program));
        if !o.job.is_empty() {
            let _ = write!(h, "Job <b>{}</b> · ", esc(&o.job));
        }
        let _ = write!(
            h,
            "Sheet <b>{}</b> of {}<br><b>{}</b> · {} thick<br>Sheet {} × {} · {} parts · {:.0}% used</div></div>\n",
            i + 1, sheets.len(), esc(material), len(t, u), len(size[0], u), len(size[1], u), parts.len(), used * 100.0
        );
        if let Some(id) = sheet["offcut"]["id"].as_str() {
            let _ = writeln!(
                h,
                "<div class=\"byhand\"><b>OFFCUT {0}</b>: load the piece marked <b>{0}</b>, its {1} side (with the grain) along X. Check it is flat, {1} × {2} or larger, and held.</div>",
                esc(id), len(size[0], u), len(size[1], u)
            );
        }
        if let Some(time) = sheet["run_time"].as_str() {
            let _ = writeln!(h, "<div class=\"time\">Cut time {}. Moves only, no tool changes or loading.</div>", esc(time));
        }
        if let Some(line) = sheet["by_hand"].as_str() {
            let _ = writeln!(h, "<div class=\"byhand\">{}.</div>", esc(line));
        }
        h.push_str(&layout_svg(size, &parts, &cuts_svg(size, &cuts)));
        if sawn {
            h.push_str(&cut_sequence(sheet, &cuts, u));
        }
        h.push_str("<div class=\"cols\"><table><tr><th>#</th><th></th><th>Part</th><th>Cabinet</th><th>Size</th><th>Band</th></tr>\n");
        for (k, (pl, panel)) in parts.iter().enumerate() {
            let Some(panel) = panel else {
                let _ = writeln!(h, "<tr><td class=\"n\">{}</td><td></td><td colspan=\"4\">{}</td></tr>", k + 1, esc(&pl.id));
                continue;
            };
            let (part, cabinet) = names(panel);
            let _ = writeln!(
                h,
                "<tr><td class=\"n\">{}</td><td class=\"i\">{}</td><td>{}{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                k + 1,
                part_icon(panel, 42.0, 30.0),
                esc(&part),
                if panel["fold"].is_object() { " <i>(inside up)</i>" } else if panel["kerf"].is_object() { " <i>(kerf bend, inside up)</i>" } else if panel["flipped"] == true { " <i>(face down)</i>" } else { "" },
                esc(&cabinet),
                size_text(panel, u),
                banding_text(panel)
            );
        }
        h.push_str("</table></div>\n");
        for (k, (_, panel)) in parts.iter().enumerate() {
            if let Some(panel) = panel.filter(|p| p["fold"].is_object()) {
                h.push_str(&fold_drawing(k + 1, panel, u));
            }
        }
        h.push_str("</section>\n");
    }
    let unplaced: Vec<&Value> = out["unplaced"].as_array().into_iter().flatten().collect();
    if !unplaced.is_empty() {
        h.push_str("<section class=\"page\"><div class=\"head\"><div class=\"prog\">Not nested</div></div><ul class=\"warn\">");
        for u in unplaced {
            let _ = write!(h, "<li><b>{}</b>: {}</li>", esc(u["id"].as_str().unwrap_or("?")), esc(u["reason"].as_str().unwrap_or("")));
        }
        h.push_str("</ul></section>\n");
    }
    h.push_str("</body></html>\n");
    h
}

/// The sheet drawn to scale with each part's outline and its number: origin lower left.
fn layout_svg(size: P2, parts: &[(nest::Placement, Option<&Value>)], extra: &str) -> String {
    let (sw, sh) = (size[0].max(1.0), size[1].max(1.0));
    let stroke = sw.max(sh) / 800.0;
    let flip = |p: P2| [p[0], sh - p[1]];
    let mut s = format!(
        "<svg class=\"layout\" viewBox=\"{} {} {} {}\" preserveAspectRatio=\"xMidYMid meet\">\
         <rect x=\"0\" y=\"0\" width=\"{sw}\" height=\"{sh}\" fill=\"#f4f4f4\" stroke=\"#000\" stroke-width=\"{:.2}\"/>",
        -stroke * 30.0, -stroke * 4.0, sw + stroke * 34.0, sh + stroke * 8.0, stroke * 2.0
    );
    for (k, (pl, panel)) in parts.iter().enumerate() {
        let outline: Vec<P2> = panel
            .map(|p| p["outline"].as_array().into_iter().flatten().filter_map(|q| Some([q[0].as_f64()?, q[1].as_f64()?])).collect())
            .unwrap_or_default();
        let pts: Vec<P2> = if outline.len() >= 3 {
            outline.iter().map(|&q| flip(nest::to_sheet(pl, q))).collect()
        } else {
            [[pl.x, pl.y], [pl.x + pl.length, pl.y], [pl.x + pl.length, pl.y + pl.width], [pl.x, pl.y + pl.width]]
                .map(flip)
                .to_vec()
        };
        s.push_str("<polygon points=\"");
        for p in &pts {
            let _ = write!(s, "{:.1},{:.1} ", p[0], p[1]);
        }
        let _ = write!(s, "\" fill=\"#fff\" stroke=\"#000\" stroke-width=\"{stroke:.2}\"/>");
        // the cuts across a bent part's inside face, each down its middle
        let kerfed = panel.is_some_and(|p| p["kerf"].is_object());
        if kerfed {
            for op in panel.into_iter().flat_map(|p| p["ops"].as_array().into_iter().flatten()).filter(|o| o["kind"] == "pocket") {
                let Some((a, b, _)) = crate::cix::narrow_groove(&crate::cix::pts(&op["outline"])) else { continue };
                let (a, b) = (flip(nest::to_sheet(pl, a)), flip(nest::to_sheet(pl, b)));
                let _ = write!(
                    s,
                    "<line class=\"kerf\" x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#666\" stroke-width=\"{stroke:.2}\"/>",
                    a[0], a[1], b[0], b[1]
                );
            }
        }
        for op in panel.into_iter().flat_map(|p| p["ops"].as_array().into_iter().flatten()).filter(|o| o["kind"] == "fold") {
            let q = crate::cix::pts(&op["outline"]);
            let [a, b] = q[..] else { continue };
            let (a, b) = (flip(nest::to_sheet(pl, a)), flip(nest::to_sheet(pl, b)));
            let _ = write!(
                s,
                "<line class=\"fold\" x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#06c\" stroke-width=\"{:.2}\" stroke-dasharray=\"{:.1} {:.1}\"/>",
                a[0], a[1], b[0], b[1], stroke * 1.6, stroke * 9.0, stroke * 5.0
            );
        }
        let kerfed = kerfed || panel.is_some_and(|p| p["fold"].is_object());
        let c = flip([pl.x + pl.length / 2.0, pl.y + pl.width / 2.0]);
        let fs = (pl.length.min(pl.width) * 0.45).clamp(sh / 60.0, sh / 12.0);
        let _ = write!(
            s,
            "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"{fs:.1}\" font-weight=\"bold\" text-anchor=\"middle\" dominant-baseline=\"central\"{}>{}</text>",
            c[0],
            c[1],
            // the number stays readable over the kerfs
            if kerfed { format!(" stroke=\"#fff\" stroke-width=\"{:.1}\" paint-order=\"stroke\"", fs * 0.3) } else { String::new() },
            k + 1
        );
    }
    s.push_str(extra);
    // origin marker: the CIX's X0 Y0
    let m = sh / 25.0;
    let _ = write!(
        s,
        "<polyline points=\"0,{} 0,{sh} {m},{sh}\" fill=\"none\" stroke=\"#c00\" stroke-width=\"{:.2}\"/>\
         <text x=\"{:.1}\" y=\"{:.1}\" font-size=\"{:.1}\" fill=\"#c00\" text-anchor=\"end\">0,0</text></svg>\n",
        sh - m, stroke * 4.0, -stroke * 6.0, sh, sh / 40.0
    );
    s
}

/// A miterfold drawn by itself, inside face up, for the operator: its outline, each fold line dashed
/// and named, and dimensions from edge to fold to edge, then the outline's own corners. Under it,
/// the boards it is made of.
fn fold_drawing(number: usize, panel: &Value, u: Units) -> String {
    let outline = crate::cix::pts(&panel["outline"]);
    let size = [panel["size"][0].as_f64().unwrap_or(0.0), panel["size"][1].as_f64().unwrap_or(0.0)];
    let folds: Vec<(&str, [P2; 2], f64)> = (panel["fold"]["folds"].as_array().into_iter().flatten())
        .filter_map(|f| {
            let q = |v: &Value| Some([v[0].as_f64()?, v[1].as_f64()?]);
            Some((f["label"].as_str()?, [q(&f["from"])?, q(&f["to"])?], f["angle"].as_f64()?))
        })
        .collect();
    let mut h = format!("<div class=\"foldbox\"><b>#{number} {}</b> · miterfold, inside face up", esc(panel["name"].as_str().unwrap_or("?")));
    // both units: the fold is programmed in mm whatever the shop measures in
    let dim = |v: f64| if u == Units::Inch { format!("{} ({})", len(v, u), len(v, Units::Mm)) } else { len(v, u) };
    let big = size[0].max(size[1] * 2.6).max(1.0);
    let fs = big / 62.0;
    let stroke = big / 900.0;
    let flip = |p: P2| [p[0], size[1] - p[1]];
    // room for two rows of dimensions on each side
    let (px, py) = (fs * 13.0, fs * 4.5);
    let _ = write!(
        h, "<svg class=\"folds\" viewBox=\"{:.1} {:.1} {:.1} {:.1}\" preserveAspectRatio=\"xMidYMid meet\"><polygon points=\"",
        -px, -py, size[0] + 2.0 * px, size[1] + 2.0 * py
    );
    for p in &outline {
        let p = flip(*p);
        let _ = write!(h, "{:.1},{:.1} ", p[0], p[1]);
    }
    let _ = write!(h, "\" fill=\"#fff\" stroke=\"#000\" stroke-width=\"{:.2}\"/>", stroke * 1.6);
    for (label, s, angle) in &folds {
        let (a, b) = (flip(s[0]), flip(s[1]));
        let _ = write!(
            h,
            "<line class=\"fold\" x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#06c\" stroke-width=\"{:.2}\" stroke-dasharray=\"{:.1} {:.1}\"/>\
             <text x=\"{:.1}\" y=\"{:.1}\" font-size=\"{fs:.1}\" fill=\"#06c\" font-weight=\"bold\">{} · {}°</text>",
            a[0], a[1], b[0], b[1], stroke * 1.8, stroke * 12.0, stroke * 6.0,
            a[0] + (b[0] - a[0]) * 0.08 + fs * 0.4, a[1] + (b[1] - a[1]) * 0.08 - fs * 0.35, esc(label), len(*angle, Units::Mm)
        );
    }
    let level = |s: &[P2; 2], k: usize| (s[0][k] - s[1][k]).abs() < 0.05;
    let stops = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 0.05);
        v
    };
    // folds across y are dimensioned down the left, folds across x along the bottom
    for k in [1usize, 0] {
        let at: Vec<f64> = folds.iter().filter(|f| level(&f.1, k)).map(|f| f.1[0][k]).collect();
        if !at.is_empty() {
            h.push_str(&dimensions(&stops(at.into_iter().chain([0.0, size[k]]).collect()), k, size, fs, stroke, false, &dim));
        }
        // the outline's corners on the other two sides, unless it is a plain rectangle or curved
        let corners = stops(outline.iter().map(|p| p[k]).collect());
        if (3..=9).contains(&corners.len()) {
            h.push_str(&dimensions(&corners, k, size, fs, stroke, true, &dim));
        }
    }
    h.push_str("</svg><div>Boards: ");
    let boards: Vec<String> = (panel["members"].as_array().into_iter().flatten())
        .map(|m| {
            let band = if sides(m).is_empty() { String::new() } else { format!(", band {}", banding_text(m)) };
            let s = [m["size"][0].as_f64().unwrap_or(0.0), m["size"][1].as_f64().unwrap_or(0.0)];
            format!("{} ({} × {}{band})", esc(m["name"].as_str().unwrap_or("?")), len(s[0], u), len(s[1], u))
        })
        .collect();
    let _ = writeln!(h, "{}</div></div>", boards.join("; "));
    h
}

/// A chain of dimensions between `stops` along x (`k` 0) or y (`k` 1), beside the part: at its left
/// and bottom, or with `far` at its right and top.
fn dimensions(stops: &[f64], k: usize, size: P2, fs: f64, stroke: f64, far: bool, dim: &dyn Fn(f64) -> String) -> String {
    let off = match (far, k) {
        (true, 1) => size[0] + fs * 1.2,
        (true, _) => -fs * 1.6,
        (false, 1) => -fs * 1.2,
        (false, _) => size[1] + fs * 1.6,
    };
    let at = |v: f64| if k == 1 { [off, size[1] - v] } else { [v, off] };
    let mut s = String::new();
    let line = |s: &mut String, a: P2, b: P2| {
        let _ = write!(s, "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#000\" stroke-width=\"{stroke:.2}\"/>", a[0], a[1], b[0], b[1]);
    };
    let tick = fs * 0.45;
    for v in stops {
        let p = at(*v);
        let (a, b) = if k == 1 { ([p[0] - tick, p[1]], [p[0] + tick, p[1]]) } else { ([p[0], p[1] - tick], [p[0], p[1] + tick]) };
        line(&mut s, a, b);
    }
    for w in stops.windows(2) {
        let (a, b) = (at(w[0]), at(w[1]));
        line(&mut s, a, b);
        let (x, y, anchor) = match (k, far) {
            (1, false) => (a[0] - fs * 0.6, (a[1] + b[1]) / 2.0 + fs * 0.35, "end"),
            (1, true) => (a[0] + fs * 0.6, (a[1] + b[1]) / 2.0 + fs * 0.35, "start"),
            (_, false) => ((a[0] + b[0]) / 2.0, a[1] + fs * 1.4, "middle"),
            _ => ((a[0] + b[0]) / 2.0, a[1] - fs * 0.6, "middle"),
        };
        let _ = write!(s, "<text x=\"{x:.1}\" y=\"{y:.1}\" font-size=\"{fs:.1}\" text-anchor=\"{anchor}\">{}</text>", esc(&dim(w[1] - w[0])));
    }
    s
}

/// What a saw cut is called on the sheet, by its level.
fn cut_name(c: &Value) -> &'static str {
    match (c["trim"] == true, c["level"].as_u64().unwrap_or(0)) {
        (true, _) => "Trim",
        (_, 1) => "Rip",
        (_, 2) => "Cross",
        (_, 3) => "Recut",
        _ => "Trim to size",
    }
}

const CUT_COLOURS: [&str; 5] = ["#000", "#d00", "#06c", "#090", "#e80"];

/// The saw's cuts drawn on the sheet (origin lower left, as `layout_svg`), each with its number
/// at its start: rips red, cross-cuts blue, recuts green, trims to size orange; edge trims dashed.
fn cuts_svg(size: P2, cuts: &[&Value]) -> String {
    let (sw, sh) = (size[0].max(1.0), size[1].max(1.0));
    let stroke = sw.max(sh) / 800.0;
    let mut s = String::new();
    for c in cuts {
        let (at, from, to) = (c["at"].as_f64().unwrap_or(0.0), c["from"].as_f64().unwrap_or(0.0), c["to"].as_f64().unwrap_or(0.0));
        let level = c["level"].as_u64().unwrap_or(1).min(4) as usize;
        let colour = CUT_COLOURS[level];
        let along_x = c["along"] == "x";
        // the kerf's near side, y flipped for the SVG
        let (a, b) = if along_x { ([from, sh - at], [to, sh - at]) } else { ([at, sh - from], [at, sh - to]) };
        let width = stroke * if level == 1 { 2.5 } else { 1.6 };
        let dash = if c["trim"] == true { format!(" stroke-dasharray=\"{:.1} {:.1}\"", stroke * 8.0, stroke * 5.0) } else { String::new() };
        let _ = write!(
            s,
            "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{colour}\" stroke-width=\"{width:.2}\"{dash}/>",
            a[0], a[1], b[0], b[1]
        );
        if c["trim"] != true {
            let fs = sh / 55.0;
            let (tx, ty) = (a[0] + fs * 0.3, a[1] - fs * 0.3);
            let _ = write!(
                s,
                "<text x=\"{tx:.1}\" y=\"{ty:.1}\" font-size=\"{fs:.1}\" fill=\"{colour}\">{}</text>",
                esc(c["label"].as_str().unwrap_or(""))
            );
        }
    }
    s
}

/// The cuts in the order the saw makes them, a line per strip: its rip, then its cross-cuts and
/// their recuts, each with the size it cuts off.
fn cut_sequence(sheet: &Value, cuts: &[&Value], u: Units) -> String {
    let mut h = String::from("<div class=\"cuts\"><b>Cut sequence</b>");
    if let Some(r) = sheet["rip"].as_str() {
        let _ = write!(h, " · rips run {} the sheet", if r == "along" { "along" } else { "across" });
    }
    h.push_str("<ol>");
    let mut open = false;
    for c in cuts {
        let label = c["label"].as_str().unwrap_or("");
        let size = len(c["size"].as_f64().unwrap_or(0.0), u);
        if c["level"] == 1 {
            if open {
                h.push_str("</li>");
            }
            let _ = write!(h, "<li><b>{} {}</b> {size}", cut_name(c), esc(label));
            open = true;
        } else {
            if !open {
                h.push_str("<li>");
                open = true;
            }
            let _ = write!(h, " · {} {} {size}", cut_name(c), esc(label));
        }
    }
    if open {
        h.push_str("</li>");
    }
    h.push_str("</ol></div>\n");
    h
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

fn mm(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Every saw cut of every pattern, in order, in mm: for the saw operator or to check a saw
/// optimiser's patterns against.
pub fn saw_cuts_csv(out: &Value, patterns: &[String]) -> String {
    let mut s = String::from("pattern,material,thickness_mm,cut,level,type,direction,size_mm,at_mm,from_mm,to_mm\n");
    for (i, sheet) in out["sheets"].as_array().into_iter().flatten().enumerate() {
        let name = patterns.get(i).cloned().unwrap_or_else(|| format!("{}", i + 1));
        for c in sheet["cuts"].as_array().into_iter().flatten() {
            let _ = writeln!(
                s,
                "{},{},{},{},{},{},{},{},{},{},{}",
                csv_field(&name),
                csv_field(sheet["material"].as_str().unwrap_or("")),
                mm(sheet["thickness"].as_f64().unwrap_or(0.0)),
                csv_field(c["label"].as_str().unwrap_or("")),
                c["level"].as_u64().unwrap_or(0),
                cut_name(c),
                if c["along"] == "x" { "along" } else { "across" },
                mm(c["size"].as_f64().unwrap_or(0.0)),
                mm(c["at"].as_f64().unwrap_or(0.0)),
                mm(c["from"].as_f64().unwrap_or(0.0)),
                mm(c["to"].as_f64().unwrap_or(0.0)),
            );
        }
    }
    s
}

/// A decimal size for a spreadsheet or optimiser: inches to 1/10000, or mm to 1/100.
fn decimal(v: f64, units: Units) -> String {
    let s = match units {
        Units::Inch => format!("{:.4}", v / 25.4),
        Units::Mm => format!("{v:.2}"),
    };
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The parts the saw cuts, one row each, for a cutting optimiser's parts import (the shop uses
/// Optimalon) or a spreadsheet: length (along the grain when it has one), width, quantity 1, a
/// label naming the part, whether it may turn, then material, thickness, cabinet and where this
/// nest put it (`S1 #3`, as on the nest sheets and labels). Sizes are decimal, in `o.units`.
pub fn saw_parts_csv(out: &Value, patterns: &[String], panels: &[Value], o: &Opts) -> String {
    let unit = if o.units == Units::Mm { "mm" } else { "in" };
    let mut s = format!("Length ({unit}),Width ({unit}),Quantity,Label,Can rotate,Material,Thickness ({unit}),Cabinet,Ref,Pattern\n");
    for (i, sheet) in out["sheets"].as_array().into_iter().flatten().enumerate() {
        let name = patterns.get(i).cloned().unwrap_or_else(|| format!("{}", i + 1));
        let index = sheet["index"].as_u64().unwrap_or(i as u64 + 1);
        for (k, p) in sheet["parts"].as_array().into_iter().flatten().enumerate() {
            let id = p["id"].as_str().unwrap_or("");
            let panel = find(panels, id);
            let (l, w) = panel.map_or((p["length"].as_f64().unwrap_or(0.0), p["width"].as_f64().unwrap_or(0.0)), size_of);
            let (_, cabinet) = panel.map_or((id.to_string(), String::new()), names);
            let turns = panel.is_none_or(|p| p["no_turn"] != true);
            let _ = writeln!(
                s,
                "{},{},1,{},{},{},{},{},S{index} #{},{}",
                decimal(l, o.units),
                decimal(w, o.units),
                csv_field(id),
                if turns { "Yes" } else { "No" },
                csv_field(sheet["material"].as_str().unwrap_or("")),
                decimal(sheet["thickness"].as_f64().unwrap_or(0.0), o.units),
                csv_field(&cabinet),
                k + 1,
                csv_field(&name),
            );
        }
    }
    s
}

#[cfg(test)]
#[test]
fn saw_parts_csv_lists_each_part_in_the_shops_units() {
    let out = serde_json::json!({"sheets": [{"index": 1, "material": "Birch plywood", "thickness": 19.05, "parts": [
        {"id": "Base Side L", "x": 10.0, "y": 10.0, "rotation": 0, "length": 762.0, "width": 584.2}]}]});
    let mut panel = serde_json::json!({"name": "Base Side L", "size": [762.0, 584.2], "grain": "x", "no_turn": true,
        "banding": {"cabinet": "Base", "part": "Side L", "sides": []}});
    let csv = saw_parts_csv(&out, &["Saw01".into()], std::slice::from_ref(&panel), &Opts::default());
    assert_eq!(csv.lines().nth(1).unwrap(), "30,23,1,Base Side L,No,Birch plywood,0.75,Base,S1 #1,Saw01");
    panel["no_turn"] = serde_json::json!(false);
    let csv = saw_parts_csv(&out, &["Saw01".into()], &[panel], &Opts { units: Units::Mm, ..Opts::default() });
    assert!(csv.starts_with("Length (mm),Width (mm)"));
    assert_eq!(csv.lines().nth(1).unwrap(), "762,584.2,1,Base Side L,Yes,Birch plywood,19.05,Base,S1 #1,Saw01");
}

/// The labels, one per printed page of `o.label_w` × `o.label_h` inches.
pub fn labels(items: &[Label], panels: &[Value], o: &Opts) -> String {
    let (w, h) = (o.label_w, o.label_h);
    // type scaled for the label: 7.5 pt on a 2 in square
    let base = 7.5 * w.min(h) / 2.0;
    let mut s = String::from("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>Labels");
    if !o.job.is_empty() {
        let _ = write!(s, " – {}", esc(&o.job));
    }
    let _ = write!(
        s,
        "</title><style>\n@page {{ size: {w}in {h}in; margin: 0; }}\n\
         * {{ box-sizing: border-box; }}\n\
         body {{ margin: 0; font-family: Arial, Helvetica, sans-serif; font-size: {base:.2}pt; color: #000; }}\n\
         .label {{ width: {w}in; height: {h}in; padding: 0.06in; overflow: hidden; display: flex; flex-direction: column; \
         page-break-after: always; break-after: page; }}\n\
         .label:last-child {{ page-break-after: auto; break-after: auto; }}\n\
         .part {{ font-size: {:.2}pt; font-weight: bold; line-height: 1.1; max-height: 2.2em; overflow: hidden; }}\n\
         .cab {{ font-size: {:.2}pt; }}\n\
         .size {{ font-size: {:.2}pt; font-weight: bold; margin-top: 0.03in; white-space: nowrap; }}\n\
         .row {{ display: flex; flex: 1; align-items: stretch; margin-top: 0.03in; min-height: 0; }}\n\
         .row .icon {{ width: 45%; height: 100%; }}\n\
         .row .facts {{ flex: 1; padding-left: 0.05in; line-height: 1.25; overflow: hidden; }}\n\
         .prog {{ border-top: 1px solid #000; padding-top: 0.02in; font-weight: bold; display: flex; justify-content: space-between; \
         word-break: break-all; }}\n\
         .face {{ font-weight: bold; }}\n\
         </style></head><body>\n",
        base * 1.45, base * 1.1, base * 1.3
    );
    for it in items {
        let Some(panel) = find(panels, &it.panel) else { continue };
        let (part, cabinet) = names(panel);
        let grain = match panel["grain"].as_str() {
            Some(_) => "Grain along length",
            None => "No grain",
        };
        s.push_str("<div class=\"label\">");
        let _ = write!(s, "<div class=\"part\">{}</div>", esc(&part));
        let mut cab = esc(&cabinet);
        if !o.job.is_empty() {
            cab = if cab.is_empty() { esc(&o.job) } else { format!("{cab} · {}", esc(&o.job)) };
        }
        let _ = write!(s, "<div class=\"cab\">{cab}</div>");
        let _ = write!(s, "<div class=\"size\">{}</div>", size_text(panel, o.units));
        s.push_str("<div class=\"row\">");
        s.push_str(&part_icon(panel, 100.0, 100.0));
        let _ = write!(
            s,
            "<div class=\"facts\">{}<br>{grain}<br>Band: {}{}</div></div>",
            esc(panel["material"].as_str().unwrap_or("")),
            banding_text(panel),
            match panel["kerf"]["radius"].as_f64() {
                Some(r) => format!("<br><span class=\"face\">Kerf bend R {}</span>", len(r, o.units)),
                None if panel["fold"].is_object() => format!(
                    "<br><span class=\"face\">Miterfold, {} folds</span>",
                    panel["fold"]["folds"].as_array().map_or(0, Vec::len)
                ),
                None if panel["flipped"] == true => "<br><span class=\"face\">Face down</span>".into(),
                None => String::new(),
            }
        );
        let place = match (it.sheet, it.number) {
            (0, _) | (_, 0) => String::new(),
            (s, n) => match &it.offcut {
                Some(id) => format!("OFFCUT {} #{n}", esc(id)),
                None => format!("S{s} #{n}"),
            },
        };
        let _ = write!(s, "<div class=\"prog\"><span>{}</span><span>{place}</span></div>", esc(&it.program));
        s.push_str("</div>\n");
    }
    s.push_str("</body></html>\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn panel() -> Value {
        json!({"name": "Base Side L", "material": "Birch plywood", "thickness": 19.05,
               "size": [762.0, 584.2], "grain": "x", "flipped": false,
               "outline": [[0, 0], [762, 0], [762, 584.2], [0, 584.2]],
               "banding": {"cabinet": "Base", "part": "Side L", "sides": ["y1"], "notes": []}})
    }

    #[test]
    fn inches_are_fractions_to_a_32nd() {
        assert_eq!(len(762.0, Units::Inch), "30\"");
        assert_eq!(len(19.05, Units::Inch), "3/4\"");
        assert_eq!(len(600.0, Units::Inch), "23 5/8\"");
        assert_eq!(len(600.0, Units::Mm), "600");
        assert_eq!(len(18.5, Units::Mm), "18.5");
    }

    #[test]
    fn size_runs_along_the_grain_and_banding_counts_edges() {
        let mut p = panel();
        assert_eq!(size_text(&p, Units::Inch), "30\" × 23\" × 3/4\"");
        assert_eq!(banding_text(&p), "1L");
        p["grain"] = json!("y");
        p["banding"]["sides"] = json!(["x0", "y0", "y1"]);
        assert_eq!(size_text(&p, Units::Inch), "23\" × 30\" × 3/4\"");
        assert_eq!(banding_text(&p), "2L 1S");
        p["banding"]["sides"] = json!([]);
        assert_eq!(banding_text(&p), "none");
    }

    #[test]
    fn a_nest_sheet_has_its_program_layout_and_parts() {
        let out = json!({"sheet": {"length": 2800.0, "width": 2070.0},
            "sheets": [{"index": 1, "material": "Birch plywood", "thickness": 19.05, "used": 0.15, "parts": [
                {"id": "Base Side L", "x": 10.0, "y": 10.0, "rotation": 0, "length": 762.0, "width": 584.2, "origin": [0, 0]},
                {"id": "Gone", "x": 800.0, "y": 10.0, "rotation": 90, "length": 100.0, "width": 200.0, "origin": [0, 0]}]}],
            "unplaced": [{"id": "Big", "reason": "larger than the sheet"}]});
        let o = Opts { job: "J-104".into(), ..Opts::default() };
        let h = nest_sheets(&out, &["Sheet01_Birch_plywood_19_05".into()], &[panel()], &o);
        assert!(h.contains("Sheet01_Birch_plywood_19_05"));
        assert!(h.contains("Job <b>J-104</b>"));
        assert!(h.contains("Sheet <b>1</b> of 1"));
        assert_eq!(h.matches("<polygon").count(), 2);
        assert!(h.contains("<td>Side L</td><td>Base</td><td>30\" × 23\" × 3/4\"</td><td>1L</td>"));
        assert!(h.contains("Not nested") && h.contains("<b>Big</b>"));
        // the first part's box, y flipped: its top edge at 2070 - 594.2
        assert!(h.contains("10.0,2060.0 772.0,2060.0 772.0,1475.8 10.0,1475.8"));
    }

    #[test]
    fn a_label_per_part_with_program_and_place() {
        let items = [Label { panel: "Base Side L".into(), program: "Sheet01_X".into(), number: 3, sheet: 1, offcut: None },
                     Label { panel: "Missing".into(), program: "P".into(), number: 1, sheet: 1, offcut: None }];
        let h = labels(&items, &[panel()], &Opts::default());
        assert_eq!(h.matches("class=\"label\"").count(), 1);
        assert!(h.contains("@page { size: 2in 2in; margin: 0; }"));
        assert!(h.contains("<div class=\"part\">Side L</div><div class=\"cab\">Base</div>"));
        assert!(h.contains("<span>Sheet01_X</span><span>S1 #3</span>"));
        assert!(h.contains("Band: 1L"));
        // the banded long edge drawn heavy
        assert_eq!(h.matches("stroke-linecap=\"square\"").count(), 1);
    }

    #[test]
    fn html_is_escaped() {
        assert_eq!(esc("A<b>&\""), "A&lt;b&gt;&amp;&quot;");
    }
}
