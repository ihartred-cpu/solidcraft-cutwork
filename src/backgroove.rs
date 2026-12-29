//! Case back grooves narrower than every router: cut at the next bit up, the extra taken toward
//! the back of the cabinet so the front wall stays where it is drawn.
//!
//! `mark` says, while the part is laid flat, which grooves hold a cabinet's Back and which way
//! the back of the cabinet lies. `widen` widens those the job's routers cannot cut. A groove that
//! cannot be told to be a case back groove, or whose wider cut would meet something, is left as
//! drawn, and the post then leaves it out with its own `NOT CUT` line. Drawer box bottom grooves
//! are never marked.

use crate::cix::{fmt_pt, narrow_groove, num_short};
use crate::tooling::Tooling;
use serde_json::{json, Value};

type P = [f64; 2];

/// The most a groove is widened, mm.
const MOST: f64 = 0.5;
/// A back groove lies no further than this from the board's back edge, mm.
const FROM_BACK: f64 = 100.0;
/// Wood left between a widened groove and the back edge, at least, mm.
const LAND: f64 = 3.0;

fn pt(v: &Value) -> Option<P> {
    Some([v[0].as_f64()?, v[1].as_f64()?])
}

fn ring(v: &Value) -> Vec<P> {
    v.as_array().into_iter().flatten().filter_map(pt).collect()
}

/// Puts `"back": [x, y]`, the way to the cabinet's back on the flat part, on the cuts that are its
/// case back grooves: on a side, top or bottom whose front edge is known (`banding`), as wide as
/// the cabinet's Back is thick (`back`), along the front edge and near the back one.
pub fn mark(ops: &mut [Value], banding: &Value, size: P, back: f64) {
    if !matches!(banding["part"].as_str(), Some("Side L" | "Side R" | "Top" | "Bottom")) {
        return;
    }
    let Some([front]) = banding["sides"].as_array().map(Vec::as_slice) else { return };
    let (axis, way): (usize, f64) = match front.as_str() {
        Some("x0") => (0, 1.0),
        Some("x1") => (0, -1.0),
        Some("y0") => (1, 1.0),
        Some("y1") => (1, -1.0),
        _ => return,
    };
    for op in ops {
        if op["kind"] != "pocket" || op["through"] == true || op["face"] != "ref" || !op["islands"].is_null() {
            continue;
        }
        let Some((a, b, width)) = narrow_groove(&ring(&op["outline"])) else { continue };
        let c = (a[axis] + b[axis]) / 2.0;
        let (to_back, to_front) = if way > 0.0 { (size[axis] - c, c) } else { (c, size[axis] - c) };
        if (width - back).abs() > 0.1 || (a[axis] - b[axis]).abs() > 0.01 || to_back >= to_front || to_back > FROM_BACK {
            continue;
        }
        let mut dir = [0.0; 2];
        dir[axis] = way;
        op["back"] = json!(dir);
    }
}

fn boxed(p: &[P]) -> (P, P) {
    p.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), q| {
        ([lo[0].min(q[0]), lo[1].min(q[1])], [hi[0].max(q[0]), hi[1].max(q[1])])
    })
}

/// Whether two boxes share more than an edge.
fn overlap(a: (P, P), b: (P, P)) -> bool {
    (0..2).all(|i| a.0[i] < b.1[i] - 1e-6 && b.0[i] < a.1[i] - 1e-6)
}

/// Whether the wood added by widening op `k` (the box `strip`, beside the groove's box `groove`)
/// holds anything else, or leaves the part.
fn in_the_way(panel: &Value, k: usize, groove: (P, P), strip: (P, P)) -> bool {
    // a cut that already runs into the groove is open there whatever its width
    let new = |other: (P, P)| overlap(other, strip) && !overlap(other, groove);
    let cut = panel["ops"].as_array().into_iter().flatten().enumerate().any(|(i, op)| {
        if i == k || (op["face"] != "ref" && op["through"] != true) {
            return false;
        }
        match (pt(&op["center"]), op["diameter"].as_f64()) {
            (Some(c), Some(d)) => {
                let from = |(lo, hi): (P, P)| {
                    let q = [c[0].clamp(lo[0], hi[0]), c[1].clamp(lo[1], hi[1])];
                    (q[0] - c[0]).hypot(q[1] - c[1])
                };
                // a hole within half a mm of the new wall counts; one already in the groove does not
                from(strip) < d / 2.0 + 0.5 && from(groove) >= d / 2.0
            }
            _ => new(boxed(&ring(&op["outline"]))),
        }
    });
    let hole = panel["holes"].as_array().into_iter().flatten().any(|h| new(boxed(&ring(h))));
    let edge = ring(&panel["outline"]);
    // every point of the strip is on the part where the groove beside it is
    let off = edge.len() > 2
        && (0..=16).any(|n| {
            let f = 0.01 + 0.98 * n as f64 / 16.0;
            let along = usize::from(strip.1[1] - strip.0[1] > strip.1[0] - strip.0[0]);
            let mid = |b: (P, P)| {
                let mut q = [(b.0[0] + b.1[0]) / 2.0, (b.0[1] + b.1[1]) / 2.0];
                q[along] = b.0[along] + (b.1[along] - b.0[along]) * f;
                q
            };
            let on = |q: P| crate::floors::inside(q, &edge) || crate::floors::to_ring(q, &edge) < 0.02;
            on(mid(groove)) && !on(mid(strip))
        });
    cut || hole || off
}

/// Widens the marked grooves no router is narrow enough for to the smallest bit at most `MOST`
/// wider, toward the back. Returns a report line for each, and for each it had to leave.
pub fn widen(panels: &mut [Value], tools: &Tooling) -> Vec<String> {
    let bits: Vec<(&str, f64)> = std::iter::once((tools.router_tool.as_str(), tools.router_dia))
        .chain(tools.groove_tools.iter().map(|(n, d)| (n.as_str(), *d)))
        .collect();
    let size = |p: &Value| pt(&p["size"]).unwrap_or([0.0, 0.0]);
    let mut lines = Vec::new();
    for panel in panels {
        let name = panel["name"].as_str().unwrap_or("").to_string();
        for k in 0..panel["ops"].as_array().map_or(0, Vec::len) {
            let op = &panel["ops"][k];
            let Some(dir) = pt(&op["back"]) else { continue };
            let outline = ring(&op["outline"]);
            let Some((_, _, width)) = narrow_groove(&outline) else { continue };
            if bits.iter().any(|b| b.1 <= width + 0.01) {
                continue;
            }
            let Some((tool, dia)) = bits.iter().filter(|b| b.1 <= width + MOST).min_by(|a, b| a.1.total_cmp(&b.1)).copied() else { continue };
            let extra = dia - width;
            let axis = usize::from(dir[0] == 0.0);
            let way = dir[axis];
            let groove = boxed(&outline);
            // the back wall of the groove, and where it goes
            let wall = if way > 0.0 { groove.1[axis] } else { groove.0[axis] };
            let moved = wall + way * extra;
            let mut strip = groove;
            strip.0[axis] = wall.min(moved);
            strip.1[axis] = wall.max(moved);
            let land = if way > 0.0 { size(panel)[axis] - moved } else { moved };
            let at = fmt_pt(pt(&op["center"]).unwrap_or([0.0, 0.0]));
            if land < LAND || in_the_way(panel, k, groove, strip) {
                lines.push(format!(
                    "NOT WIDENED  {name}: back groove at {at} on the part: {} wide toward the back would meet the edge or another cut; left as drawn",
                    num_short(dia)
                ));
                continue;
            }
            for q in panel["ops"][k]["outline"].as_array_mut().into_iter().flatten() {
                if q[axis].as_f64().is_some_and(|v| (v - wall).abs() < 0.01) {
                    q[axis] = json!(moved);
                }
            }
            lines.push(format!(
                "WIDENED  {name}: back groove at {at} on the part: drawn {} wide, cut {} ({}Ø{}), the extra {} toward the back, front wall as drawn",
                num_short(width),
                num_short(dia),
                if tool.is_empty() { String::new() } else { format!("{tool} ") },
                num_short(dia),
                num_short(extra)
            ));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groove(y0: f64, y1: f64) -> Value {
        json!({"kind": "pocket", "face": "ref", "through": false, "depth": 6.0, "center": [350.0, (y0 + y1) / 2.0],
               "outline": [[0.0, y0], [700.0, y0], [700.0, y1], [0.0, y1]]})
    }

    fn side(ops: Vec<Value>) -> Value {
        json!({"name": "Base Side L", "size": [700.0, 560.0], "ops": ops,
               "outline": [[0.0, 0.0], [700.0, 0.0], [700.0, 560.0], [0.0, 560.0]], "holes": []})
    }

    fn tools() -> Tooling {
        Tooling { groove_tools: vec![("1_4DS".into(), 6.35)], router_dia: 12.7, ..Default::default() }
    }

    fn marked(banding: Value, mut ops: Vec<Value>) -> Vec<Value> {
        mark(&mut ops, &banding, [700.0, 560.0], 6.0);
        ops
    }

    #[test]
    fn only_a_case_parts_groove_near_its_back_is_marked() {
        let front = json!({"part": "Side L", "sides": ["y0"]});
        assert_eq!(marked(front.clone(), vec![groove(542.0, 548.0)])[0]["back"], json!([0.0, 1.0]));
        // the other way round
        assert_eq!(marked(json!({"part": "Top", "sides": ["y1"]}), vec![groove(12.0, 18.0)])[0]["back"], json!([0.0, -1.0]));
        for (banding, op) in [
            (front.clone(), groove(12.0, 18.0)),
            (front.clone(), groove(400.0, 406.0)),
            (front, groove(542.0, 551.0)),
            (json!({"part": "Drawer 1 Left", "sides": ["y0"]}), groove(542.0, 548.0)),
            (json!({"part": "Side L", "sides": []}), groove(542.0, 548.0)),
            (json!({"part": "Side L", "sides": ["x0"]}), groove(542.0, 548.0)),
        ] {
            assert!(marked(banding, vec![op])[0]["back"].is_null());
        }
    }

    #[test]
    fn a_marked_groove_grows_toward_the_back_and_says_so() {
        let op = marked(json!({"part": "Side L", "sides": ["y0"]}), vec![groove(542.0, 548.0)]);
        let mut panels = vec![side(op)];
        let lines = widen(&mut panels, &tools());
        assert_eq!(boxed(&ring(&panels[0]["ops"][0]["outline"])), ([0.0, 542.0], [700.0, 548.35]));
        assert!(lines[0].starts_with("WIDENED  Base Side L") && lines.len() == 1, "{lines:?}");
    }

    #[test]
    fn it_stays_as_drawn_when_a_bit_fits_or_something_is_in_the_way() {
        let op = marked(json!({"part": "Side L", "sides": ["y0"]}), vec![groove(542.0, 548.0)]).remove(0);
        let mut fits = vec![side(vec![op.clone()])];
        let narrow = Tooling { groove_tools: vec![("R6".into(), 6.0)], ..tools() };
        assert!(widen(&mut fits, &narrow).is_empty());
        let bore = json!({"kind": "bore", "face": "ref", "center": [100.0, 550.7], "diameter": 5.0, "depth": 10.0});
        let mut blocked = vec![side(vec![op.clone(), bore])];
        assert!(widen(&mut blocked, &tools())[0].starts_with("NOT WIDENED"));
        assert_eq!(blocked[0]["ops"][0]["outline"], op["outline"]);
        // no bit close enough: nothing is said, the post leaves it out
        let none = Tooling { groove_tools: vec![], ..tools() };
        assert!(widen(&mut vec![side(vec![op])], &none).is_empty());
    }
}
