//! Layflat-nest: lays woodwork panels flat and nests them on sheets. The modules are plain Rust
//! over app commands, so `cargo test` covers them; only `guest` touches the wasm bindings.

pub mod cix;
mod geom;
mod nest;
pub mod paper;
mod role;

use serde_json::{json, Value};
use std::collections::HashMap;

/// Runs one app command with its JSON arguments and returns its JSON reply.
pub type Run<'a> = &'a mut dyn FnMut(&str, Value) -> Result<Value, String>;

/// Hardware models (hinges, slides) are not panels, nor a Woodwork face frame's parts: solid
/// wood cut on the saw from timber (Woodwork's cut list buys them by length), never on a sheet.
fn is_hardware(name: &str) -> bool {
    name.starts_with("HW ") || name.contains(" Face frame ")
}

/// A body's box from `inspect.measure`'s `bbox`, as its three sides, longest first.
fn sides(body: &Value) -> Option<[f64; 3]> {
    let mut s = [0.0; 3];
    for (i, side) in s.iter_mut().enumerate() {
        *side = body["bbox"]["max"][i].as_f64()? - body["bbox"]["min"][i].as_f64()?;
    }
    s.sort_by(|a, b| b.total_cmp(a));
    Some(s)
}

/// The names of the panels of the open design (hardware left out) containing `wanted`.
fn panel_names(wanted: &str, run: Run) -> Result<Vec<String>, String> {
    let names = run("inspect.measure", json!({"names_only": true}))?;
    let mut keep: Vec<String> = Vec::new();
    for body in names["bodies"].as_array().into_iter().flatten() {
        let Some(name) = body["name"].as_str() else { continue };
        if !is_hardware(name) && name.contains(wanted) && !keep.iter().any(|k| k == name) {
            keep.push(name.to_string());
        }
    }
    Ok(keep)
}

/// The panels of the open design: every body that is not hardware, with its sides (length,
/// width, thickness, in the design's axes) and material, optionally only names containing `match`.
fn panels(params: &Value, run: Run) -> Result<Value, String> {
    let keep = panel_names(params["match"].as_str().unwrap_or_default(), run)?;
    if keep.is_empty() {
        return Ok(json!({"count": 0, "panels": [], "message": "no panels"}));
    }
    let measured = run("inspect.measure", json!({"bodies": keep}))?;
    let found: Vec<Value> = measured["bodies"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|b| json!({"name": b["name"], "sides": sides(b), "material": b["material"]}))
        .collect();
    Ok(json!({"count": found.len(), "panels": found, "message": format!("{} panels", found.len())}))
}

/// A coordinate triple or pair, as JSON.
fn cut(op: &geom::Op) -> Value {
    if op.kind == "bore" {
        json!({"kind": "bore", "face": op.face, "center": op.center, "diameter": op.diameter,
               "depth": op.depth, "through": op.through, "axis": op.axis})
    } else {
        json!({"kind": "pocket", "face": op.face, "center": op.center, "outline": op.outline,
               "depth": op.depth, "through": op.through, "axis": op.axis})
    }
}

/// The mesh of a body, finer first: a body with too many triangles for the app is asked again
/// at a coarser tolerance.
fn mesh_of(name: &str, tolerance: f64, run: Run) -> Result<Value, String> {
    let mut last = String::new();
    for t in [tolerance, tolerance * 10.0, tolerance * 100.0] {
        match run("model.mesh", json!({"body": name, "tolerance": t.min(5.0)})) {
            Ok(mesh) => return Ok(mesh),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// The sheet materials whose grain must run along the length (Woodwork's `GRAINED`).
const GRAINED: [&str; 2] = ["Birch plywood", "Oak"];

/// The sides of a mesh's box along its own axes.
fn mesh_size(mesh: &Value) -> [f64; 3] {
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for p in mesh["positions"].as_array().into_iter().flatten() {
        for i in 0..3 {
            let v = p[i].as_f64().unwrap_or(0.0);
            lo[i] = lo[i].min(v);
            hi[i] = hi[i].max(v);
        }
    }
    [0, 1, 2].map(|i| (hi[i] - lo[i]).max(0.0))
}

/// The grain direction and the banded sides of a laid panel, by its name as Woodwork's cut list
/// reads it. The grain is `(panel side it runs along, must not be turned on the sheet)`; the
/// banding is `{cabinet, part, sides, note}`. Parts of no cabinet get neither.
fn grain_and_banding(
    name: &str,
    material: &Value,
    mesh_size: [f64; 3],
    laid: &geom::Laid,
    boxes: &[role::Body],
    cabinets: &[&str],
    turn: Option<&role::Turn>,
) -> ((Value, bool), Value) {
    let grained = material.as_str().is_some_and(|m| GRAINED.contains(&m));
    let Some(plan) = role::plan(name, boxes, cabinets) else {
        return ((Value::Null, false), json!({"note": "the part is in no cabinet: no banding"}));
    };
    // the board's axes in the design's: from its component's placement, else by matching the
    // mesh's sides to the body's box (which cannot tell a turned board's directions)
    let frame = match turn {
        Some(r) => role::Frame {
            x: role::turned(r, laid.x_axis),
            y: role::turned(r, laid.y_axis),
            signed: true,
        },
        None => {
            let world = boxes.iter().find(|b| b.name == name).map(|b| [0, 1, 2].map(|i| b.hi[i] - b.lo[i]));
            let Some((perm, signed)) = world.and_then(|w| role::mesh_axes(mesh_size, w)) else {
                let note = "the mesh's axes could not be matched to the design's";
                return ((Value::Null, false), json!({"cabinet": plan.cabinet, "part": plan.part, "note": note}));
            };
            role::frame(laid.x_axis, laid.y_axis, perm, signed)
        }
    };
    let fallback = role::side_front(&plan.cabinet, boxes, name);
    let (sides, note) = role::banded(plan.edges, plan.front, fallback, &frame);
    let along = match plan.grain {
        // no grain axis: the longest side
        None => Some("x"),
        Some(axis) => role::grain_along(&frame, axis),
    };
    let grain = if grained { along } else { None };
    let mut notes: Vec<String> = note.into_iter().collect();
    if grained && along.is_none() {
        notes.push("the grain axis is not square to the board".to_string());
    }
    let banding = json!({"cabinet": plan.cabinet, "part": plan.part, "sides": sides, "notes": notes});
    ((json!(grain), grained), banding)
}

/// Each body's turn in the world, from `component.list`: its component's placement times each
/// parent's up to the top. A body whose component, or a parent, is placed more than once is
/// left out.
fn body_turns<'a>(list: &'a Value) -> HashMap<String, role::Turn> {
    const ONE: role::Turn = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let comps: Vec<&'a Value> = list["components"].as_array().into_iter().flatten().collect();
    let by_id: HashMap<i64, &'a Value> = comps.iter().filter_map(|c| Some((c["id"].as_i64()?, *c))).collect();
    let turn_of = |mut c: &'a Value| -> Option<role::Turn> {
        let mut r = ONE;
        for _ in 0..64 {
            let occ = c["occurrences"].as_array()?;
            match occ.len() {
                0 => return Some(r),
                1 => {}
                _ => return None,
            }
            let m = &occ[0]["transform"];
            let mut local = ONE;
            if m.is_array() {
                // column-major: m[column][row]
                for (row, line) in local.iter_mut().enumerate() {
                    for (col, v) in line.iter_mut().enumerate() {
                        *v = m[col][row].as_f64()?;
                    }
                }
            }
            r = [0, 1, 2].map(|i| [0, 1, 2].map(|j| (0..3).map(|k| local[i][k] * r[k][j]).sum()));
            c = by_id.get(&occ[0]["parent"].as_i64()?)?;
        }
        None
    };
    let mut out = HashMap::new();
    for c in &comps {
        let names: Vec<&str> = c["bodies"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if names.is_empty() {
            continue;
        }
        if let Some(r) = turn_of(c) {
            out.extend(names.into_iter().map(|n| (n.to_string(), r)));
        }
    }
    out
}

/// Each panel laid flat with what is cut into it: its outline and holes seen from its larger
/// face (long side along x), then its drill holes and pockets, in mm. A body whose mesh cannot
/// be read is listed under `failed`, the rest still come.
fn layflat(params: &Value, run: Run) -> Result<Value, String> {
    let keep = panel_names(params["match"].as_str().unwrap_or_default(), run)?;
    let tolerance = params["tolerance"].as_f64().unwrap_or(0.05);
    let face_up = params["face_up"].as_str().unwrap_or("auto");
    // one run may send 256 commands: the two lists and a mesh each
    if keep.len() > 240 {
        return Err(format!(
            "{} panels are more than one run can read (240): narrow it with Name contains",
            keep.len()
        ));
    }
    // the boxes of every panel, not only the picked: a cabinet's back and side say which way
    // its width and its front run
    let every = panel_names("", run)?;
    let measured = if keep.is_empty() {
        json!({"bodies": []})
    } else {
        run("inspect.measure", json!({"bodies": every}))?
    };
    let boxes: Vec<role::Body> = measured["bodies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| {
            let corner = |k: &str| -> Option<[f64; 3]> {
                Some([0, 1, 2].map(|i| b["bbox"][k][i].as_f64().unwrap_or(f64::NAN)))
                    .filter(|c| c.iter().all(|v| v.is_finite()))
            };
            Some(role::Body { name: b["name"].as_str()?, lo: corner("min")?, hi: corner("max")? })
        })
        .collect();
    let cabinets = role::cabinet_names(&boxes);
    // how each cabinet is turned in the design; without it a turned cabinet's fronts are unknown
    let turns = if keep.is_empty() {
        HashMap::new()
    } else {
        run("component.list", json!({"compact": true, "bodies": true}))
            .map(|l| body_turns(&l))
            .unwrap_or_default()
    };
    let material = |name: &str| {
        (measured["bodies"].as_array().into_iter().flatten())
            .find(|b| b["name"] == name)
            .map_or(Value::Null, |b| b["material"].clone())
    };
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for name in &keep {
        let laid = mesh_of(name, tolerance, run).and_then(|mesh| {
            let size = mesh_size(&mesh);
            geom::lay(&mesh).map(|l| (l, size))
        });
        match laid {
            Ok((mut l, mesh_size)) => {
                let (top, back) = geom::faces_used(&l);
                // which face goes up: the one most of the drilling opens on
                let flipped = match face_up {
                    "ref" => false,
                    "back" => true,
                    _ => {
                        let (flip, note) = geom::auto_flip(&l);
                        l.warnings.extend(note);
                        flip
                    }
                };
                if flipped {
                    geom::flip(&mut l);
                }
                let under = if flipped { top } else { back };
                let (grain, banding) = grain_and_banding(name, &material(name), mesh_size, &l, &boxes, &cabinets, turns.get(name.as_str()));
                done.push(json!({
                    "name": name, "material": material(name), "thickness": l.flat.thickness,
                    "size": l.flat.size, "outline": l.flat.outline, "holes": l.flat.holes,
                    "flipped": flipped, "other_side_cuts": under,
                    "grain": grain.0, "no_turn": grain.1, "banding": banding,
                    "ops": l.ops.iter().map(cut).collect::<Vec<_>>(), "warnings": l.warnings,
                }));
            }
            Err(reason) => failed.push(json!({"name": name, "reason": reason})),
        }
    }
    let message = format!("{} panels laid flat, {} failed", done.len(), failed.len());
    Ok(json!({"count": done.len(), "panels": done, "failed": failed, "message": message}))
}

/// The entry point both the wasm guest and the tests call.
pub fn execute(entry: &str, params: &Value, run: Run) -> Result<Value, String> {
    match entry {
        "panels" => panels(params, run),
        "layflat" => layflat(params, run),
        "nest" => nest::entry(params, run),
        other => Err(format!("unknown entry `{other}`")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(command: &str, args: Value) -> Result<Value, String> {
        assert_eq!(command, "inspect.measure");
        if args["names_only"] == true {
            return Ok(json!({"bodies": [{"name": "Box Side L"}, {"name": "HW hinge"}, {"name": "Box Face frame stile L"}, {"name": "Top"}]}));
        }
        let wanted = args["bodies"].as_array().unwrap();
        assert!(wanted.iter().all(|w| w != "HW hinge" && w != "Box Face frame stile L"));
        Ok(json!({"bodies": wanted.iter().map(|n| json!({
            "name": n, "material": "Birch plywood",
            "bbox": {"min": [0, 0, 0], "max": [18, 560, 720]}})).collect::<Vec<_>>()}))
    }

    #[test]
    fn hardware_is_left_out_and_sides_are_longest_first() {
        let out = execute("panels", &json!({"match": ""}), &mut fake).unwrap();
        assert_eq!(out["count"], 2);
        assert_eq!(out["panels"][0]["sides"], json!([720.0, 560.0, 18.0]));
    }

    #[test]
    fn panels_filters_by_name() {
        let out = execute("panels", &json!({"match": "Side"}), &mut fake).unwrap();
        assert_eq!(out["count"], 1);
    }

    #[test]
    fn layflat_lays_each_panel_flat_and_reports_a_bad_mesh() {
        let mut run = |command: &str, args: Value| match command {
            "inspect.measure" if args["names_only"] == true => {
                Ok(json!({"bodies": [{"name": "Side"}, {"name": "Broken"}, {"name": "HW hinge"}]}))
            }
            "inspect.measure" => Ok(json!({"bodies": [{"name": "Side", "material": "Birch plywood"}]})),
            "model.mesh" if args["body"] == "Side" => Ok(json!({
                "positions": [[0,0,0],[600,0,0],[600,300,0],[0,300,0],[0,0,18],[600,0,18],[600,300,18],[0,300,18]],
                "triangles": [[0,2,1],[0,3,2],[4,5,6],[4,6,7]]})),
            _ => Ok(json!({"positions": [], "triangles": []})),
        };
        let out = execute("layflat", &json!({"match": ""}), &mut run).unwrap();
        assert_eq!(out["count"], 1);
        assert_eq!(out["panels"][0]["size"], json!([600.0, 300.0]));
        assert_eq!(out["panels"][0]["material"], "Birch plywood");
        assert_eq!(out["failed"][0]["name"], "Broken");
        assert_eq!(out["panels"][0]["ops"], json!([]));
    }

    #[test]
    fn a_side_gets_its_grain_up_and_its_front_banded() {
        // a cabinet 600 wide, 500 deep (back at y 0), 700 high; its Side L is 18 thick
        let bbox = |lo: [f64; 3], hi: [f64; 3]| json!({"min": lo, "max": hi});
        let mut run = |command: &str, args: Value| match command {
            "inspect.measure" if args["names_only"] == true => {
                Ok(json!({"bodies": [{"name": "Base Side L"}, {"name": "Base Back"}]}))
            }
            "inspect.measure" => Ok(json!({"bodies": [
                {"name": "Base Side L", "material": "Birch plywood",
                 "bbox": bbox([0.0, 0.0, 0.0], [18.0, 500.0, 700.0])},
                {"name": "Base Back", "material": "Birch plywood",
                 "bbox": bbox([18.0, 0.0, 0.0], [582.0, 6.0, 700.0])}]})),
            _ => Ok(json!({
                "positions": [[0,0,0],[18,0,0],[18,500,0],[0,500,0],[0,0,700],[18,0,700],[18,500,700],[0,500,700]],
                "triangles": [[0,1,5],[0,5,4],[1,2,6],[1,6,5],[2,3,7],[2,7,6],[3,0,4],[3,4,7],
                              [0,3,2],[0,2,1],[4,5,6],[4,6,7]]})),
        };
        let out = execute("layflat", &json!({"match": "Side"}), &mut run).unwrap();
        let side = &out["panels"][0];
        assert_eq!(side["grain"], "x");
        assert_eq!(side["no_turn"], true);
        assert_eq!(side["banding"]["part"], "Side L");
        assert_eq!(side["banding"]["sides"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_turned_cabinets_boards_get_its_turn() {
        let list = json!({"components": [
            {"id": 0, "bodies": [], "occurrences": []},
            {"id": 13, "bodies": ["Base Side L"], "occurrences": [{"id": 14, "parent": 0}]},
            {"id": 363, "bodies": ["Return Side L"], "occurrences": [{"id": 364, "parent": 0,
             "transform": [[0.0, -1.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [2290.0, -995.0, 0.0, 1.0]]}]},
            {"id": 5, "bodies": ["Twice"], "occurrences": [{"id": 6, "parent": 0}, {"id": 7, "parent": 0}]}]});
        let t = body_turns(&list);
        assert_eq!(t["Base Side L"], [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        // local x runs along world -y
        assert_eq!(role::turned(&t["Return Side L"], [1.0, 0.0, 0.0]), [0.0, -1.0, 0.0]);
        assert!(!t.contains_key("Twice"));
    }

    #[test]
    fn unknown_entry_is_an_error() {
        let mut run = |_: &str, _: Value| Ok(Value::Null);
        assert!(execute("nope", &json!({}), &mut run).is_err());
    }
}

#[cfg(all(target_arch = "wasm32", feature = "guest"))]
mod guest {
    wit_bindgen::generate!({ path: "wit", world: "layflat-nest" });

    use craft::plugin::types::{FieldFailure, PluginError};

    struct LayflatNest;

    fn invalid(reason: String) -> PluginError {
        PluginError::InvalidInput(FieldFailure { field: "params".into(), reason })
    }

    fn run(command: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
        let reply = craft::plugin::commands::run(command, &args.to_string()).map_err(|e| match e {
            PluginError::CommandFailed(f) => format!("{}: {}", f.command, f.reason),
            other => format!("{command}: {other:?}"),
        })?;
        serde_json::from_str(&reply).map_err(|e| format!("{command}: bad reply: {e}"))
    }

    impl exports::craft::plugin::entry::Guest for LayflatNest {
        fn execute(entry: String, params: String) -> Result<String, PluginError> {
            let params = serde_json::from_str(&params).map_err(|e| invalid(e.to_string()))?;
            let result = crate::execute(&entry, &params, &mut run).map_err(invalid)?;
            Ok(result.to_string())
        }
    }

    export!(LayflatNest);
}
