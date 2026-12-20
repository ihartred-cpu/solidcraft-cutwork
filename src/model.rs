//! The nest drawn in the design, as PYTHA does it: each sheet an outline on the XY plane with
//! its material written over it, and a copy of each part laid flat on it where the nest put it.
//! The parts are copies (`solid.move` with `copy`), named `NEST S01 <part>`; the originals stay
//! where they are. Laid out below the model, one sheet under another. A copy is made from the
//! body's definition, the only name `solid.move` knows a body by, so both placings of a cabinet
//! pasted twice are copied from the same body, each to its own place on the sheet.

use crate::{cix, geom, nest, Run};
use serde_json::{json, Value};

/// What every body and sketch this makes is named with first. Lay flat and nest leave such
/// bodies out, so the copies never nest again.
pub const PREFIX: &str = "NEST ";

type P3 = [f64; 3];

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn p3(v: &Value) -> Option<P3> {
    Some([v[0].as_f64()?, v[1].as_f64()?, v[2].as_f64()?])
}

/// A laid board's frame in its mesh's own axes: its x, y and up directions, and where its
/// panel x and y start and its up face lies along them, so that a mesh point `p` is at panel
/// `(x·p - low.x, y·p - low.y)`, `top - up·p` below the face that lies up.
pub fn frame(mesh: &Value, laid: &geom::Laid) -> Value {
    let pts: Vec<P3> = mesh["positions"].as_array().into_iter().flatten().filter_map(p3).collect();
    let low = |a: P3| pts.iter().map(|&p| dot(a, p)).fold(f64::MAX, f64::min);
    let top = pts.iter().map(|&p| dot(laid.up, p)).fold(f64::MIN, f64::max);
    json!({"x": laid.x_axis, "y": laid.y_axis, "up": laid.up,
           "low": [low(laid.x_axis), low(laid.y_axis)], "top": top})
}

/// The rigid move, rows of a 3 × 4 matrix, that takes a part's copy to where the nest put it:
/// lying flat on the sheet whose corner is `corner` (world), its up face at the sheet's
/// `thickness`. Measured in SolidCraft 0.66 on a Woodwork kitchen (2026-12-17): a copy a plugin
/// makes with `solid.move` lands in the design itself, built from the body's component-local
/// geometry, and the move is then applied to that. So the move is `S`, which takes a point of the
/// mesh (component-local) straight to the sheet; the component's own placement plays no part.
/// None when the part has no frame, or the move would mirror it.
pub fn part_move(panel: &Value, pl: &nest::Placement, corner: [f64; 2], thickness: f64) -> Option<[[f64; 4]; 3]> {
    let f = &panel["frame"];
    let (x, y, up) = (p3(&f["x"])?, p3(&f["y"])?, p3(&f["up"])?);
    let (x0, y0, top) = (f["low"][0].as_f64()?, f["low"][1].as_f64()?, f["top"].as_f64()?);
    // S: a mesh point p to the sheet, as rows (direction, constant)
    let o = nest::to_sheet(pl, [0.0, 0.0]);
    let ex = nest::to_sheet(pl, [1.0, 0.0]);
    let ey = nest::to_sheet(pl, [0.0, 1.0]);
    let a = [[ex[0] - o[0], ey[0] - o[0]], [ex[1] - o[1], ey[1] - o[1]]];
    let srow = |i: usize, off: f64| -> [f64; 4] {
        let d = [0, 1, 2].map(|k| a[i][0] * x[k] + a[i][1] * y[k]);
        [d[0], d[1], d[2], a[i][0] * -x0 + a[i][1] * -y0 + o[i] + off]
    };
    // the up face lands at the sheet's thickness, the board below it
    let m = [srow(0, corner[0]), srow(1, corner[1]), [up[0], up[1], up[2], thickness - top]];
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    ((det - 1.0).abs() < 1e-6).then_some(m)
}

/// The `nest-model` entry: nests as `nest` does, then draws each sheet below the model and lays
/// a copy of each of its parts on it. Refuses while an earlier nest is still in the design, and
/// when the run would need more app commands than one run may send.
pub fn entry(params: &Value, run: Run) -> Result<Value, String> {
    let mut sent = 0usize;
    let mut count = |c: &str, a: Value| {
        sent += 1;
        run(c, a)
    };
    let names = count("inspect.measure", json!({"names_only": true}))?;
    let all: Vec<String> = names["bodies"].as_array().into_iter().flatten().filter_map(|b| b["name"].as_str().map(String::from)).collect();
    if let Some(old) = all.iter().find(|n| n.starts_with(PREFIX)) {
        return Err(format!(
            "an earlier nest is still in the design (`{old}`): delete the NEST bodies and sketches first"
        ));
    }
    let out = nest::entry(params, &mut count)?;
    let panels = out["panels"].as_array().cloned().unwrap_or_default();
    if panels.is_empty() {
        return Err("nothing to nest: nothing matched, or none could be laid flat".into());
    }
    let sheets = out["sheets"].as_array().cloned().unwrap_or_default();
    let parts: usize = sheets.iter().map(|s| s["parts"].as_array().map_or(0, Vec::len)).sum();
    // one run may send 256 commands: those sent so far (laying flat, a free-form body's coarse
    // mesh among them), then the model's box, per sheet a sketch (4), per part a copy
    let needed = 1 + 4 * sheets.len() + parts;
    if sent + needed > 256 {
        return Err(format!(
            "{} sheets and {parts} parts need {needed} more app commands than the {} left in one run: \
             narrow it with Name contains",
            sheets.len(), 256 - sent
        ));
    }
    let (length, width) = (out["sheet"]["length"].as_f64().unwrap_or(0.0), out["sheet"]["width"].as_f64().unwrap_or(0.0));
    let gap = params["gap"].as_f64().unwrap_or(300.0).max(0.0);
    // below the model, its left side lined up with the model's
    let names: Vec<&Value> = panels.iter().map(|p| &p["name"]).collect();
    let boxes = run("inspect.measure", json!({"bodies": names}))?;
    let (mut lo_x, mut lo_y) = (f64::MAX, f64::MAX);
    for b in boxes["bodies"].as_array().into_iter().flatten() {
        lo_x = lo_x.min(b["bbox"]["min"][0].as_f64().unwrap_or(f64::MAX));
        lo_y = lo_y.min(b["bbox"]["min"][1].as_f64().unwrap_or(f64::MAX));
    }
    if lo_x == f64::MAX {
        (lo_x, lo_y) = (0.0, 0.0);
    }
    let (mut copies, mut drawn, mut warnings) = (Vec::new(), Vec::new(), Vec::new());
    for (k, sheet) in sheets.iter().enumerate() {
        let index = sheet["index"].as_u64().unwrap_or(k as u64 + 1);
        let t = sheet["thickness"].as_f64().unwrap_or(0.0);
        let material = sheet["material"].as_str().unwrap_or("no material");
        let corner = [lo_x, lo_y - gap - width - k as f64 * (width + gap)];
        let name = format!("{PREFIX}Sheet {index:02}");
        let on = sheet["parts"].as_array().map_or(0, Vec::len);
        let label = format!("Sheet {index:02}   {material}   {} mm   {on} parts", fmt(t));
        run("sketch.create", json!({"plane": "XY", "name": name}))?;
        let (x0, y0) = (corner[0], corner[1]);
        run("sketch.line", json!({"points": [[x0, y0], [x0 + length, y0], [x0 + length, y0 + width], [x0, y0 + width]], "closed": true}))?;
        run("sketch.text", json!({"text": label, "at": [x0, y0 + width + 0.25 * gap.min(200.0)], "height": (0.25 * gap).clamp(10.0, 60.0)}))?;
        run("sketch.finish", json!({}))?;
        drawn.push(json!({"sketch": name, "label": label, "corner": corner}));
        for v in sheet["parts"].as_array().into_iter().flatten() {
            let Some(pl) = cix::placement(v) else { continue };
            let Some(panel) = panels.iter().find(|p| p["name"] == pl.id.as_str()) else { continue };
            let copy = format!("{PREFIX}S{index:02} {}", pl.id);
            let Some(m) = part_move(panel, &pl, corner, t) else {
                warnings.push(format!("{}: it could not be laid flat without mirroring it: not copied", pl.id));
                continue;
            };
            let body = panel["definition"].as_str().unwrap_or(&pl.id);
            match run("solid.move", json!({"bodies": [body], "copy": true, "matrix": m, "tolerance": 1e-6, "body_name": copy})) {
                Ok(_) => copies.push(copy),
                Err(e) => warnings.push(format!("{}: not copied: {e}", pl.id)),
            }
        }
    }
    for u in out["unplaced"].as_array().into_iter().flatten() {
        warnings.push(format!("NOT NESTED {}: {}", u["id"].as_str().unwrap_or("?"), u["reason"].as_str().unwrap_or("")));
    }
    let message = format!("{} sheets drawn below the model, {} parts laid on them", drawn.len(), copies.len());
    Ok(json!({"sheets": drawn, "copies": copies, "warnings": warnings, "message": message}))
}

/// A size for a label: `19.05`, `6.5`.
fn fmt(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(xs: f64, ys: f64, zs: f64, at: P3) -> Value {
        let mut pos = Vec::new();
        for z in [0.0, zs] {
            for (x, y) in [(0.0, 0.0), (xs, 0.0), (xs, ys), (0.0, ys)] {
                pos.push(json!([at[0] + x, at[1] + y, at[2] + z]));
            }
        }
        json!({"positions": pos, "triangles": [[0,2,1],[0,3,2],[4,5,6],[4,6,7],[0,1,5],[0,5,4],[1,2,6],[1,6,5],[2,3,7],[2,7,6],[3,0,4],[3,4,7]]})
    }

    fn apply(m: &[[f64; 4]; 3], p: P3) -> P3 {
        [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3])
    }

    /// A cabinet side standing up (18 thick along x, 500 deep along y, 700 high along z) lands
    /// flat on the sheet where the nest put it, for every turn the nest may give it.
    #[test]
    fn a_standing_side_lies_flat_where_the_nest_put_it() {
        let mesh = board(18.0, 500.0, 700.0, [100.0, 50.0, 0.0]);
        let laid = geom::lay(&mesh).unwrap();
        let panel = json!({"frame": frame(&mesh, &laid), "place": {"turn": [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], "shift": [0.0, 0.0, 0.0]}, "size": laid.flat.size});
        let (l, w) = (laid.flat.size[0], laid.flat.size[1]);
        assert!((l - 700.0).abs() < 1e-6 && (w - 500.0).abs() < 1e-6);
        for rotation in [0, 90, 180, 270] {
            let (fl, fw) = if rotation % 180 == 0 { (l, w) } else { (w, l) };
            let pl = nest::Placement { id: "S".into(), x: 10.0, y: 20.0, rotation, length: fl, width: fw, origin: [0.0, 0.0] };
            let m = part_move(&panel, &pl, [1000.0, -3000.0], 18.0).expect("a rigid move");
            let moved: Vec<P3> = mesh["positions"].as_array().unwrap().iter().map(|p| apply(&m, p3(p).unwrap())).collect();
            let span = |i: usize| {
                let v = moved.iter().map(|p| p[i]);
                (v.clone().fold(f64::MAX, f64::min), v.fold(f64::MIN, f64::max))
            };
            let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
            let ((x0, x1), (y0, y1), (z0, z1)) = (span(0), span(1), span(2));
            assert!(near(x0, 1010.0) && near(x1, 1010.0 + fl), "{rotation}: x {x0}..{x1}");
            assert!(near(y0, -2980.0) && near(y1, -2980.0 + fw), "{rotation}: y {y0}..{y1}");
            assert!(near(z0, 0.0) && near(z1, 18.0), "{rotation}: z {z0}..{z1}");
        }
    }

    /// A board in a component that is turned and moved: its world placement is undone first.
    #[test]
    fn a_board_in_a_turned_component_lies_flat_too() {
        let mesh = board(600.0, 300.0, 18.0, [0.0, 0.0, 0.0]);
        let laid = geom::lay(&mesh).unwrap();
        // the component is turned a quarter about z and moved to (5000, 200, 900)
        let place = json!({"turn": [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]], "shift": [5000.0, 200.0, 900.0]});
        let panel = json!({"frame": frame(&mesh, &laid), "place": place});
        let pl = nest::Placement { id: "B".into(), x: 10.0, y: 10.0, rotation: 0, length: 600.0, width: 300.0, origin: [0.0, 0.0] };
        let m = part_move(&panel, &pl, [0.0, 0.0], 18.0).unwrap();
        // the copy is built from the component-local mesh in the design itself, then moved: the
        // component's placement does not count
        let moved: Vec<P3> = mesh["positions"].as_array().unwrap().iter().map(|p| apply(&m, p3(p).unwrap())).collect();
        let lo = |i: usize| moved.iter().map(|p| p[i]).fold(f64::MAX, f64::min);
        let hi = |i: usize| moved.iter().map(|p| p[i]).fold(f64::MIN, f64::max);
        assert!((lo(0) - 10.0).abs() < 1e-6 && (hi(0) - 610.0).abs() < 1e-6);
        assert!((lo(1) - 10.0).abs() < 1e-6 && (hi(1) - 310.0).abs() < 1e-6);
        assert!(lo(2).abs() < 1e-6 && (hi(2) - 18.0).abs() < 1e-6);
    }

    #[test]
    fn the_entry_draws_each_sheet_and_copies_each_part_onto_it() {
        let mut calls: Vec<(String, Value)> = Vec::new();
        let mesh = board(600.0, 300.0, 18.0, [0.0, 0.0, 0.0]);
        let mut run = |c: &str, a: Value| -> Result<Value, String> {
            calls.push((c.to_string(), a.clone()));
            match c {
                "inspect.measure" if a["names_only"] == true => Ok(json!({"bodies": [{"name": "Top"}, {"name": "Deck"}, {"name": "HW screw"}]})),
                "inspect.measure" => Ok(json!({"bodies": a["bodies"].as_array().unwrap().iter().map(|n| json!({
                    "name": n, "material": "3/4 ACX Plywood", "bbox": {"min": [0, 0, 0], "max": [600, 300, 18]}})).collect::<Vec<_>>()})),
                "model.mesh" => Ok(mesh.clone()),
                "component.list" => Ok(json!({"components": [{"id": 0, "bodies": ["Top", "Deck"], "occurrences": []}]})),
                _ => Ok(json!({})),
            }
        };
        let out = entry(&json!({"match": ""}), &mut run).unwrap();
        let mut copies: Vec<&str> = out["copies"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        copies.sort();
        assert_eq!(copies, ["NEST S01 Deck", "NEST S01 Top"], "{out}");
        assert_eq!(out["sheets"][0]["label"], "Sheet 01   3/4 ACX Plywood   18 mm   2 parts");
        let names: Vec<&str> = calls.iter().map(|(c, _)| c.as_str()).collect();
        let first_copy = names.iter().position(|c| *c == "solid.move").unwrap();
        assert!(names[..first_copy].ends_with(&["sketch.create", "sketch.line", "sketch.text", "sketch.finish"]));
        let mv = &calls[first_copy].1;
        assert_eq!(mv["copy"], true);
        assert_eq!(mv["body_name"], format!("NEST S01 {}", mv["bodies"][0].as_str().unwrap()));
        assert_eq!(mv["matrix"].as_array().unwrap().len(), 3);
        // the sheet sits below the model: its top edge 300 under the model's lowest y
        let line = &calls.iter().find(|(c, _)| c == "sketch.line").unwrap().1;
        assert_eq!(line["points"][3], json!([0.0, -300.0]));
    }

    /// A free-form part's coarse mesh (see `mesh`) counts against the commands one run may send:
    /// 40 parts, a sheet each, fit in one run as boards but not as free-form bodies.
    #[test]
    fn a_free_form_parts_coarse_mesh_counts_toward_the_run() {
        let mesh = board(600.0, 300.0, 18.0, [0.0, 0.0, 0.0]);
        let names: Vec<Value> = (0..40).map(|i| json!({"name": format!("Top {i}")})).collect();
        let nest = |kind: &str| {
            let mut run = |c: &str, a: Value| -> Result<Value, String> {
                match c {
                    "inspect.measure" if a["names_only"] == true => Ok(json!({"bodies": names})),
                    "inspect.measure" => Ok(json!({"bodies": a["bodies"].as_array().unwrap().iter().map(|n| json!({
                        "name": n, "material": "Oak", "face_types": {kind: 1},
                        "bbox": {"min": [0, 0, 0], "max": [600, 300, 18]}})).collect::<Vec<_>>()})),
                    "model.mesh" => Ok(mesh.clone()),
                    _ => Ok(json!({})),
                }
            };
            entry(&json!({"sheet_length": 640, "sheet_width": 340}), &mut run)
        };
        assert_eq!(nest("plane").unwrap()["copies"].as_array().unwrap().len(), 40);
        let e = nest("bspline_surface").unwrap_err();
        assert!(e.contains("left in one run"), "{e}");
    }

    #[test]
    fn an_earlier_nest_must_go_first() {
        let mut run = |c: &str, a: Value| -> Result<Value, String> {
            assert_eq!(c, "inspect.measure");
            assert_eq!(a["names_only"], true);
            Ok(json!({"bodies": [{"name": "Top"}, {"name": "NEST S01 Top"}]}))
        };
        let e = entry(&json!({}), &mut run).unwrap_err();
        assert!(e.contains("earlier nest"), "{e}");
    }
}
#[cfg(test)]
mod frame_check {
    use super::*;
    fn l_board(turn_deg: f64, tilt: bool) -> Value {
        // an L in x-y, 18 thick, turned about z, optionally stood up (y -> z)
        let ring = [[0.0,0.0],[600.0,0.0],[600.0,200.0],[200.0,200.0],[200.0,450.0],[0.0,450.0]];
        let (s,c) = turn_deg.to_radians().sin_cos();
        let mut pos = Vec::new();
        for z in [0.0, 18.0] { for p in ring { let (x,y) = (p[0]*c - p[1]*s + 37.0, p[0]*s + p[1]*c - 11.0);
            let q = if tilt { [x, z, y] } else { [x, y, z] }; pos.push(json!(q)); } }
        // fan triangles: L as 4 tris per face
        let t = [[0,1,2],[0,2,3],[0,3,4],[0,4,5]];
        let mut tri = Vec::new();
        for f in t { tri.push(json!([f[0],f[2],f[1]])); tri.push(json!([6+f[0],6+f[1],6+f[2]])); }
        json!({"positions": pos, "triangles": tri})
    }
    #[test]
    fn frame_maps_mesh_points_onto_the_outline() {
        for (deg, tilt, flip) in [(0.0,false,false),(30.0,false,false),(123.0,true,false),(0.0,false,true),(77.0,true,true)] {
            let mesh = l_board(deg, tilt);
            let mut laid = geom::lay(&mesh).unwrap();
            if flip { geom::flip(&mut laid); }
            let f = frame(&mesh, &laid);
            let x = p3(&f["x"]).unwrap(); let y = p3(&f["y"]).unwrap(); let up = p3(&f["up"]).unwrap();
            let (x0, y0, top) = (f["low"][0].as_f64().unwrap(), f["low"][1].as_f64().unwrap(), f["top"].as_f64().unwrap());
            let pts: Vec<P3> = mesh["positions"].as_array().unwrap().iter().filter_map(p3).collect();
            for o in &laid.flat.outline {
                let hit = pts.iter().any(|&p| (dot(x,p)-x0-o[0]).abs() < 0.01 && (dot(y,p)-y0-o[1]).abs() < 0.01 && (top - dot(up,p)).abs() < 0.01);
                assert!(hit, "deg {deg} tilt {tilt} flip {flip}: outline point {o:?} has no mesh point on the up face");
            }
        }
    }
}
