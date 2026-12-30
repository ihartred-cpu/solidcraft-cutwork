//! The `dxf` post: each nested sheet as a drawing for a CAM program (CamCraft and the like),
//! which picks the tools, offsets, tabs and feeds itself. Geometry is the finished shape, in mm,
//! X along the sheet's length, with 0,0 at the middle of the sheet (or panel): CamCraft centres
//! its stock there, so the drawing lands on it as imported and is never moved by hand.
//!
//! A DXF carries no depths, so the layer name does: `KIND_D<depth mm>`, one layer per operation.
//! `OUTSIDE` part outlines, `INSIDE` cut-outs, `POCKET` pockets, grooves and rabbets (closed, with
//! raised parts as inner loops), `HOLE_<dia>_D<depth>` circles, `ENGRAVE` fine shallow cuts and
//! `VCARVE` recesses. The file is plain R12 (POLYLINE, CIRCLE), which everything reads.

use crate::cix::{is_box, narrow_groove, num_short, over_edge, placement, pt, pts, trim_ends};
use crate::nest;
use crate::tooling::Tooling;
use serde_json::Value;
use std::fmt::Write as _;

type P2 = [f64; 2];

/// How far short of half a router an open groove end stops past the edge, mm: two parts facing
/// each other across a gap one router wide would otherwise touch on the same layer.
const SHY: f64 = 0.05;

enum Shape {
    Loop(Vec<P2>),
    Circle(P2, f64),
}

/// One drawing's shapes, each on its layer, and what was left out of it.
#[derive(Default)]
struct Drawing {
    shapes: Vec<(String, Shape)>,
    skipped: Vec<String>,
}

impl Drawing {
    fn outline(&mut self, layer: String, p: Vec<P2>) {
        if p.len() >= 3 {
            self.shapes.push((layer, Shape::Loop(p)));
        }
    }

    fn note(&mut self, line: String) {
        if !self.skipped.contains(&line) {
            self.skipped.push(line);
        }
    }

    fn part(&mut self, panel: &Value, place: Option<&nest::Placement>, tools: &Tooling) {
        let map = |p: P2| match place {
            Some(pl) => nest::to_sheet(pl, p),
            None => p,
        };
        let mapped = |v: &Value| pts(v).into_iter().map(map).collect::<Vec<P2>>();
        let name = panel["name"].as_str().unwrap_or("?");
        let t = panel["thickness"].as_f64().unwrap_or(0.0);
        let through_layer = |kind: &str| format!("{kind}_D{}", num_short(t));
        for op in panel["ops"].as_array().into_iter().flatten() {
            let kind = op["kind"].as_str().unwrap_or("");
            let on_top = op["face"] == "ref";
            let at = || crate::cix::fmt_pt(map(pt(&op["center"]).unwrap_or([0.0, 0.0])));
            let through = op["through"] == true;
            let depth = if through { t } else { op["depth"].as_f64().unwrap_or(0.0) };
            match kind {
                "bore" if on_top => {
                    let Some(c) = pt(&op["center"]) else { continue };
                    let model = op["diameter"].as_f64().unwrap_or(0.0);
                    let dia = tools.bore_dia(model);
                    if (dia - model).abs() > 0.001 {
                        self.note(format!("Ø{} holes in the model are drawn Ø{} (bore map)", num_short(model), num_short(dia)));
                    }
                    let layer = format!("HOLE_{}_D{}", num_short(dia), num_short(depth));
                    self.shapes.push((layer, Shape::Circle(map(c), dia / 2.0)));
                }
                "pocket" if on_top => self.pocket(panel, op, &map, depth, tools),
                "fold" => self.note(format!("{name}: fold line at {} is not in the DXF: program it by hand, {} deep", at(), num_short(depth))),
                "bevel" => self.note(format!("{name}: mitre at {} is not in the DXF: that end is drawn square", at())),
                _ => {
                    let what = match kind {
                        "bore" => format!("Ø{} hole", num_short(op["diameter"].as_f64().unwrap_or(0.0))),
                        k => k.to_string(),
                    };
                    let face = match op["face"].as_str() {
                        Some("edge") => "an edge",
                        Some("ref") => "the top face",
                        _ => "the underside",
                    };
                    self.note(format!("{name}: {what} at {} on {face} not written", at()));
                }
            }
        }
        for region in crate::carve::of_panel(panel) {
            for ring in std::iter::once(&region.outer).chain(&region.holes) {
                self.outline("VCARVE".into(), ring.iter().map(|&p| map(p)).collect());
            }
        }
        for hole in panel["holes"].as_array().into_iter().flatten() {
            self.outline(through_layer("INSIDE"), mapped(hole));
        }
        let size = pt(&panel["size"]).unwrap_or([0.0, 0.0]);
        let mut outline = pts(&panel["outline"]);
        if outline.len() < 3 || is_box(&outline, size) {
            outline = vec![[0.0, 0.0], [size[0], 0.0], size, [0.0, size[1]]];
        }
        self.outline(through_layer("OUTSIDE"), outline.into_iter().map(map).collect());
    }

    fn pocket(&mut self, panel: &Value, op: &Value, map: &dyn Fn(P2) -> P2, depth: f64, tools: &Tooling) {
        let d = tools.router_dia;
        let t = panel["thickness"].as_f64().unwrap_or(0.0);
        let mouth = pts(&op["outline"]);
        if mouth.len() < 3 {
            return;
        }
        let through = op["through"] == true;
        // already drawn with the holes
        if through && crate::cix::also_a_hole(panel, &mouth) {
            return;
        }
        let islands: Vec<Vec<P2>> = op["islands"].as_array().into_iter().flatten().map(pts).collect();
        let engraved = !panel["kerf"].is_object() && crate::carve::engraving(op, d).is_some();
        let layer = if through {
            format!("INSIDE_D{}", num_short(t))
        } else {
            format!("{}_D{}", if engraved { "ENGRAVE" } else { "POCKET" }, num_short(depth))
        };
        let size = pt(&panel["size"]);
        let shape = if through || engraved {
            mouth
        } else if !islands.is_empty() {
            crate::pocket::over_edges(&mouth, size, d / 2.0)
        } else if let Some((a, b, width)) = narrow_groove(&mouth) {
            let edge = pts(&panel["outline"]);
            // a rabbet or a shoulder is drawn out over the panel's edge, so no lip is left
            let over = over_edge(a, b, width, d, size, &edge);
            let (a, b, width, _) = over.unwrap_or((a, b, width, false));
            if width < d - 0.01 {
                self.note(format!(
                    "{}: groove {} wide is narrower than the Ø{} router: give its layer a smaller bit",
                    panel["name"].as_str().unwrap_or("?"), num_short(width), num_short(d)
                ));
            }
            // an end trim_ends leaves alone is open: run it out past the edge
            let (ta, tb, _) = trim_ends(a, b, d, size, &edge);
            let len = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-9);
            let dir = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
            let out = (d / 2.0 - SHY).max(0.0);
            let a2 = if ta == a { [a[0] - dir[0] * out, a[1] - dir[1] * out] } else { a };
            let b2 = if tb == b { [b[0] + dir[0] * out, b[1] + dir[1] * out] } else { b };
            let side = [-dir[1] * width / 2.0, dir[0] * width / 2.0];
            vec![
                [a2[0] - side[0], a2[1] - side[1]],
                [b2[0] - side[0], b2[1] - side[1]],
                [b2[0] + side[0], b2[1] + side[1]],
                [a2[0] + side[0], a2[1] + side[1]],
            ]
        } else {
            mouth
        };
        self.outline(layer.clone(), shape.into_iter().map(map).collect());
        if !through {
            for ring in islands {
                self.outline(layer.clone(), ring.into_iter().map(map).collect());
            }
        }
    }

    /// Layer names in the order first drawn.
    fn layers(&self) -> Vec<&str> {
        let mut names: Vec<&str> = Vec::new();
        for (layer, _) in &self.shapes {
            if !names.contains(&layer.as_str()) {
                names.push(layer);
            }
        }
        names
    }

    fn text(&self) -> String {
        let mut s = String::new();
        let mut put = |code: u16, value: &str| {
            let _ = writeln!(s, "{code}\n{value}");
        };
        let n = |v: f64| format!("{:.4}", if v.abs() < 5e-5 { 0.0 } else { v });
        put(0, "SECTION");
        put(2, "HEADER");
        put(9, "$ACADVER");
        put(1, "AC1009");
        put(9, "$INSUNITS");
        put(70, "4");
        put(0, "ENDSEC");
        put(0, "SECTION");
        put(2, "TABLES");
        put(0, "TABLE");
        put(2, "LAYER");
        let layers = self.layers();
        put(70, &layers.len().to_string());
        for (k, layer) in layers.iter().enumerate() {
            put(0, "LAYER");
            put(2, layer);
            put(70, "0");
            // AutoCAD colours 1 to 6, so layers tell apart on screen
            put(62, &(k % 6 + 1).to_string());
            put(6, "CONTINUOUS");
        }
        put(0, "ENDTAB");
        put(0, "ENDSEC");
        put(0, "SECTION");
        put(2, "ENTITIES");
        for (layer, shape) in &self.shapes {
            match shape {
                Shape::Circle(c, r) => {
                    put(0, "CIRCLE");
                    put(8, layer);
                    put(10, &n(c[0]));
                    put(20, &n(c[1]));
                    put(40, &n(*r));
                }
                Shape::Loop(p) => {
                    put(0, "POLYLINE");
                    put(8, layer);
                    put(66, "1");
                    put(70, "1");
                    for q in p {
                        put(0, "VERTEX");
                        put(8, layer);
                        put(10, &n(q[0]));
                        put(20, &n(q[1]));
                    }
                    put(0, "SEQEND");
                    put(8, layer);
                }
            }
        }
        put(0, "ENDSEC");
        put(0, "EOF");
        s
    }

    /// The drawing centred for a `size` sheet `t` thick, and the report's lines for it: the stock
    /// to make, then each layer's operation, side and depth in the order to cut them.
    fn finish(mut self, size: P2, t: f64) -> (String, Vec<String>) {
        let mid = |p: &mut P2| *p = [p[0] - size[0] / 2.0, p[1] - size[1] / 2.0];
        for (_, shape) in &mut self.shapes {
            match shape {
                Shape::Circle(c, _) => mid(c),
                Shape::Loop(p) => p.iter_mut().for_each(mid),
            }
        }
        // cut order: what holds a part last
        self.shapes.sort_by_key(|(layer, _)| rank(layer));
        let text = self.text();
        let mut lines = vec![format!(
            "STOCK {} x {} x {} mm. Import the DXF and do not move it.",
            num_short(size[0]), num_short(size[1]), num_short(t)
        )];
        lines.extend(self.layers().iter().map(|layer| step(layer, t)));
        lines.append(&mut self.skipped);
        (text, lines)
    }
}

/// Where a layer comes in the cut order.
fn rank(layer: &str) -> usize {
    ["HOLE", "POCKET", "ENGRAVE", "VCARVE", "INSIDE"].iter().position(|k| layer.starts_with(k)).unwrap_or(5)
}

/// One layer's line to tick off: the operation, its side and how deep, on a sheet `t` thick.
fn step(layer: &str, t: f64) -> String {
    let (name, depth) = layer.rsplit_once("_D").unwrap_or((layer, ""));
    let deep = match depth.parse::<f64>() {
        Ok(d) if d >= t - 0.005 => format!("{depth} mm deep, THROUGH the sheet"),
        Ok(_) => format!("{depth} mm deep, NOT through"),
        Err(_) => "depth by the V-bit, NOT through".into(),
    };
    let op = match name.split_once('_').unwrap_or((name, "")) {
        ("HOLE", dia) => format!("2D Pocket, bit smaller than {dia} mm"),
        ("POCKET", _) => "2D Pocket".into(),
        ("ENGRAVE", _) => "V-bit".into(),
        ("VCARVE", _) => "V-Carve".into(),
        ("INSIDE", _) => "2D Contour, side INSIDE".into(),
        _ => "2D Contour, side OUTSIDE, with tabs".into(),
    };
    format!("[ ] {layer}: {op}, {deep}")
}

/// The DXF post.
pub struct Dxf;

impl crate::post::Post for Dxf {
    fn id(&self) -> &'static str {
        "dxf"
    }

    fn ext(&self) -> Option<&'static str> {
        Some("dxf")
    }

    fn notes(&self, _: &Tooling) -> String {
        "DXF drawings for a CAM program (CamCraft and the like), in mm, 0,0 at the middle of the sheet.\n\
         NO DEPTHS, SIDES, TOOL PATHS, TABS OR FEEDS are in a DXF: you set every one in the CAM program.\n\
         Each layer is one operation. Do them in the order listed under each file and tick them off.\n\
         Check every depth against its line, then SIMULATE before cutting.\n"
            .into()
    }

    fn cuts(&self, program: &str) -> bool {
        program.contains("\nPOLYLINE\n") || program.contains("\nCIRCLE\n")
    }

    fn panel(&self, panel: &Value, tools: &Tooling) -> Result<(String, Vec<String>), String> {
        let mut drawing = Drawing::default();
        drawing.part(panel, None, tools);
        let size = pt(&panel["size"]).unwrap_or([0.0, 0.0]);
        Ok(drawing.finish(size, panel["thickness"].as_f64().unwrap_or(0.0)))
    }

    fn sheet(&self, sheet: &Value, size: [f64; 2], panels: &[Value], tools: &Tooling) -> Result<(String, Vec<String>), String> {
        let mut drawing = Drawing::default();
        for v in sheet["parts"].as_array().into_iter().flatten() {
            let pl = placement(v).ok_or_else(|| format!("a part on the sheet is not a placement: {v}"))?;
            let panel = panels
                .iter()
                .find(|p| p["name"] == pl.id.as_str())
                .ok_or_else(|| format!("the sheet places `{}`, which was not laid flat", pl.id))?;
            drawing.part(panel, Some(&pl), tools);
        }
        Ok(drawing.finish(size, sheet["thickness"].as_f64().unwrap_or(0.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::post::Post;
    use serde_json::json;

    fn tools() -> Tooling {
        Tooling { router_dia: 6.0, ..Tooling::default() }
    }

    /// A 300 x 200 x 18 panel with a shelf-pin hole, a through groove and a rabbet.
    fn panel() -> Value {
        json!({
            "name": "Side", "thickness": 18.0, "size": [300.0, 200.0],
            "outline": [[0.0, 0.0], [300.0, 0.0], [300.0, 200.0], [0.0, 200.0]],
            "ops": [
                {"kind": "bore", "face": "ref", "center": [40.0, 50.0], "diameter": 5.0, "depth": 12.0},
                {"kind": "pocket", "face": "ref", "depth": 6.0, "center": [150.0, 100.0],
                 "outline": [[0.0, 96.0], [300.0, 96.0], [300.0, 104.0], [0.0, 104.0]]},
                {"kind": "bore", "face": "back", "center": [10.0, 10.0], "diameter": 8.0, "depth": 10.0},
            ],
        })
    }

    #[test]
    fn each_cut_is_on_a_layer_that_names_its_depth() {
        let (text, lines) = Dxf.panel(&panel(), &tools()).unwrap();
        assert_eq!(lines[..4], [
            "STOCK 300 x 200 x 18 mm. Import the DXF and do not move it.",
            "[ ] HOLE_5_D12: 2D Pocket, bit smaller than 5 mm, 12 mm deep, NOT through",
            "[ ] POCKET_D6: 2D Pocket, 6 mm deep, NOT through",
            "[ ] OUTSIDE_D18: 2D Contour, side OUTSIDE, with tabs, 18 mm deep, THROUGH the sheet",
        ]);
        assert!(lines[4].contains("on the underside") && lines[4].ends_with("not written"), "{lines:?}");
        assert!(text.contains("9\n$INSUNITS\n70\n4\n"));
        assert!(text.contains("0\nCIRCLE\n8\nHOLE_5_D12\n10\n-110.0000\n20\n-50.0000\n40\n2.5000\n"));
        assert!(text.ends_with("0\nEOF\n"));
    }

    #[test]
    fn a_through_groove_runs_out_past_both_edges() {
        let (text, _) = Dxf.panel(&panel(), &tools()).unwrap();
        for x in ["-152.9500", "152.9500"] {
            assert!(text.contains(&format!("8\nPOCKET_D6\n10\n{x}\n")), "{x}: {text}");
        }
    }

    #[test]
    fn a_cut_out_is_drawn_once() {
        let ring = json!([[50.0, 50.0], [150.0, 50.0], [150.0, 120.0], [50.0, 120.0]]);
        let mut p = panel();
        p["holes"] = json!([ring]);
        p["ops"] = json!([{"kind": "pocket", "face": "ref", "depth": 18.0, "through": true, "outline": ring}]);
        let (text, _) = Dxf.panel(&p, &tools()).unwrap();
        // on the INSIDE layer, one shape
        assert_eq!(text.matches("POLYLINE\n8\nINSIDE_D18").count(), 1, "{text}");
    }

    #[test]
    fn a_sheet_places_its_parts() {
        let sheet = json!({"thickness": 18.0, "parts": [{"id": "Side", "x": 10.0, "y": 20.0, "rotation": 0, "length": 300.0, "width": 200.0}]});
        let (text, lines) = Dxf.sheet(&sheet, [2440.0, 1220.0], &[panel()], &tools()).unwrap();
        assert!(text.contains("10\n-1170.0000\n20\n-540.0000\n"), "the hole moves with its part");
        assert!(lines[0].starts_with("STOCK 2440 x 1220 x 18 mm"), "{lines:?}");
        assert!(Dxf.sheet(&sheet, [2440.0, 1220.0], &[], &tools()).is_err());
    }
}
