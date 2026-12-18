//! Layflat-nest: lays woodwork panels flat and nests them on sheets. The modules are plain Rust
//! over app commands, so `cargo test` covers them; only `guest` touches the wasm bindings.

pub mod cix;
mod geom;
mod model;
mod nest;
pub mod paper;
pub mod post;
mod role;
mod section;
mod shape;
pub mod tooling;

use serde_json::{json, Value};
use std::collections::HashMap;

/// Runs one app command with its JSON arguments and returns its JSON reply.
pub type Run<'a> = &'a mut dyn FnMut(&str, Value) -> Result<Value, String>;

/// Hardware models (hinges, slides) are not panels, nor a Woodwork face frame's parts: solid
/// wood cut on the saw from timber (Woodwork's cut list buys them by length), never on a sheet.
fn is_hardware(name: &str) -> bool {
    name.starts_with("HW ") || name.contains(" Face frame ") || name.starts_with(model::PREFIX)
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
    if op.kind == "bore" || op.kind == "countersink" {
        json!({"kind": op.kind, "face": op.face, "center": op.center, "diameter": op.diameter,
               "depth": op.depth, "through": op.through, "axis": op.axis})
    } else {
        json!({"kind": op.kind, "face": op.face, "center": op.center, "outline": op.outline,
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
    // Every material is grained (TM, M-020): no part may be turned on the sheet. A part whose
    // grain axis is not known has its grain along its longest side, as laid (x).
    let _ = material;
    let grained = true;
    let Some(plan) = role::plan(name, boxes, cabinets) else {
        let note = "the part is in no cabinet: no banding; grain along its longest side";
        return ((json!("x"), true), json!({"note": note}));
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
                let note = "the mesh's axes could not be matched to the design's: grain along its longest side";
                return ((json!("x"), true), json!({"cabinet": plan.cabinet, "part": plan.part, "note": note}));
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

/// Each body's placement in the world, from `component.list`: (turn, shift), so a point of its
/// mesh `p` is at `turn · p + shift`. Left out as `body_turns` leaves them out.
fn body_places<'a>(list: &'a Value) -> HashMap<String, (role::Turn, [f64; 3])> {
    const ONE: role::Turn = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let comps: Vec<&'a Value> = list["components"].as_array().into_iter().flatten().collect();
    let by_id: HashMap<i64, &'a Value> = comps.iter().filter_map(|c| Some((c["id"].as_i64()?, *c))).collect();
    let place_of = |mut c: &'a Value| -> Option<(role::Turn, [f64; 3])> {
        let (mut r, mut t) = (ONE, [0.0; 3]);
        for _ in 0..64 {
            let occ = c["occurrences"].as_array()?;
            match occ.len() {
                0 => return Some((r, t)),
                1 => {}
                _ => return None,
            }
            let m = &occ[0]["transform"];
            let (mut lr, mut lt) = (ONE, [0.0; 3]);
            if m.is_array() {
                for (row, line) in lr.iter_mut().enumerate() {
                    for (col, v) in line.iter_mut().enumerate() {
                        *v = m[col][row].as_f64()?;
                    }
                }
                lt = [0, 1, 2].map(|i| m[3][i].as_f64().unwrap_or(0.0));
            }
            // the parent's placement after this one's: local first
            t = [0, 1, 2].map(|i| (0..3).map(|k| lr[i][k] * t[k]).sum::<f64>() + lt[i]);
            r = [0, 1, 2].map(|i| [0, 1, 2].map(|j| (0..3).map(|k| lr[i][k] * r[k][j]).sum()));
            c = by_id.get(&occ[0]["parent"].as_i64()?)?;
        }
        None
    };
    let mut out = HashMap::new();
    for c in &comps {
        let names: Vec<&str> = c["bodies"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if let (false, Some(p)) = (names.is_empty(), place_of(c)) {
            out.extend(names.into_iter().map(|n| (n.to_string(), p)));
        }
    }
    out
}

/// The faces picked to lie up (`up_faces`, selection references `{type: face, body, index}`),
/// as each picked body's face normal, read with `model.faces`. A pick that is not a flat face,
/// or names a body twice, says why instead. Only bodies in `keep` are looked at.
fn up_picks(params: &Value, keep: &[String], run: Run) -> Result<HashMap<String, Result<[f64; 3], String>>, String> {
    let mut out: HashMap<String, Result<[f64; 3], String>> = HashMap::new();
    for pick in params["up_faces"].as_array().into_iter().flatten() {
        let Some(body) = pick["body"].as_str() else { continue };
        if !keep.iter().any(|k| k == body) {
            continue;
        }
        if out.contains_key(body) {
            out.insert(body.to_string(), Err("more than one face was picked to lie up".into()));
            continue;
        }
        let Some(index) = pick["index"].as_i64() else {
            out.insert(body.to_string(), Err("the picked face has no index".into()));
            continue;
        };
        let faces = run("model.faces", json!({"body": body}))?;
        let face = faces["faces"].as_array().into_iter().flatten().find(|f| f["index"].as_i64() == Some(index));
        let normal = face.ok_or_else(|| "the picked face is gone".to_string()).and_then(|f| {
            if f["surface_type"].as_str().is_some_and(|t| t != "plane") {
                return Err("the picked face is not flat".into());
            }
            let n: Option<Vec<f64>> = (0..3).map(|i| f["plane_normal"][i].as_f64()).collect();
            let n = n.ok_or("the picked face is not flat")?;
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if len < 1e-9 {
                return Err("the picked face has no normal".into());
            }
            Ok([n[0] / len, n[1] / len, n[2] / len])
        });
        out.insert(body.to_string(), normal);
    }
    Ok(out)
}

/// Whether a board is turned over so the picked face lies up: `normal` is the face's outward
/// direction, `up` the laid board's (in the mesh's, component-local axes) and `turn` its
/// component's turn in the design. The face's normal may be in either frame, so both are tried,
/// the design's first; `None` when the face is neither the board's face nor its back (an edge).
fn flip_for_pick(up: [f64; 3], normal: [f64; 3], turn: Option<&role::Turn>) -> Option<bool> {
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let world = turn.map(|r| dot(role::turned(r, up), normal));
    let local = dot(up, normal);
    [world, Some(local)].into_iter().flatten().find(|d| d.abs() > 0.9).map(|d| d < 0.0)
}

/// Each panel laid flat with what is cut into it: its outline and holes seen from its larger
/// face (long side along x), then its drill holes and pockets, in mm. A body whose mesh cannot
/// be read is listed under `failed`, the rest still come.
fn layflat(params: &Value, run: Run) -> Result<Value, String> {
    let keep = panel_names(params["match"].as_str().unwrap_or_default(), run)?;
    let tolerance = params["tolerance"].as_f64().unwrap_or(0.05);
    let face_up = params["face_up"].as_str().unwrap_or("auto");
    // one run may send 256 commands: the two lists, a mesh each and a face list per picked body
    let picked_bodies = (params["up_faces"].as_array().into_iter().flatten())
        .filter_map(|p| p["body"].as_str())
        .filter(|b| keep.iter().any(|k| k == b))
        .collect::<std::collections::HashSet<_>>()
        .len();
    if keep.len() + picked_bodies > 240 {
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
    let list = if keep.is_empty() {
        Value::Null
    } else {
        run("component.list", json!({"compact": true, "bodies": true})).unwrap_or(Value::Null)
    };
    let turns = body_turns(&list);
    let places = body_places(&list);
    let picks = up_picks(params, &keep, run)?;
    let material = |name: &str| {
        (measured["bodies"].as_array().into_iter().flatten())
            .find(|b| b["name"] == name)
            .map_or(Value::Null, |b| b["material"].clone())
    };
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for name in &keep {
        let laid = mesh_of(name, tolerance, run).and_then(|mesh| {
            let size = mesh_size(&mesh);
            geom::lay(&mesh).map(|l| (l, size, mesh))
        });
        match laid {
            Ok((mut l, mesh_size, mesh)) => {
                let (top, back) = geom::faces_used(&l);
                // which face goes up: the one picked, else the one most of the drilling opens on
                let picked = match picks.get(name.as_str()) {
                    None => None,
                    Some(Ok(normal)) => {
                        let flip = flip_for_pick(l.up, *normal, turns.get(name.as_str()));
                        if flip.is_none() {
                            l.warnings.push("the face picked to lie up is an edge, not the board's face or back: Face up was used".into());
                        }
                        flip
                    }
                    Some(Err(why)) => {
                        l.warnings.push(format!("{why}: Face up was used"));
                        None
                    }
                };
                let flipped = match (picked, face_up) {
                    (Some(flip), _) => flip,
                    (None, "ref") => false,
                    (None, "back") => true,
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
                    "flipped": flipped, "up_picked": picked.is_some(), "other_side_cuts": under,
                    "grain": grain.0, "no_turn": grain.1, "banding": banding,
                    "ops": l.ops.iter().map(cut).collect::<Vec<_>>(), "warnings": l.warnings,
                    "frame": model::frame(&mesh, &l), "place": places.get(name.as_str()).map(|(r, t)| json!({"turn": r, "shift": t})),
                }));
            }
            Err(reason) => failed.push(json!({"name": name, "reason": reason})),
        }
    }
    let message = format!("{} panels laid flat, {} failed", done.len(), failed.len());
    Ok(json!({"count": done.len(), "panels": done, "failed": failed, "message": message}))
}

/// Writes one file into the plugin's output folder: (path inside it, bytes).
pub type Write<'a> = &'a mut dyn FnMut(&str, &[u8]) -> Result<(), String>;

/// The `cix` entry: what the chosen post makes (by default a CIX per sheet or panel), the shop
/// paperwork and `report.txt`, written straight into the output folder, each name led by the
/// job's (`Job_`), or as one zip with `zip`. Tooling comes from `tooling.json` in that folder when
/// it is there, else the form; `save_tooling` writes the form's tooling to that file.
pub fn write_cix(params: &Value, run: Run, read: tooling::Read, write: Write) -> Result<Value, String> {
    let post = post::by_id(params["post"].as_str().unwrap_or(""))?;
    let (tools, source) = tooling::resolve(params, read)?;
    let tooling_note = match &source {
        tooling::Source::Form => "Tooling from the form:\n".to_string(),
        tooling::Source::File(f) => format!("Tooling from {f} (the form's tool fields were not used):\n"),
        tooling::Source::Saved(f) => format!("Tooling from the form, saved to {f}:\n"),
    } + &tools.summary()
        + "\n";
    let files = post::files(params, run, post, &tools, &tooling_note)?;
    let job = params["job"].as_str().unwrap_or("").trim();
    let prefix = if job.is_empty() { String::new() } else { format!("{}_", cix::file_stem(job)) };
    let mut files: Vec<(String, Vec<u8>)> = files.into_iter().map(|(name, bytes)| (format!("{prefix}{name}"), bytes)).collect();
    // what the job needs beside the programs (a worklist that loads them in order)
    if let Some(ext) = post.ext() {
        let programs: Vec<(String, String)> = files
            .iter()
            .filter(|(n, _)| n.ends_with(&format!(".{ext}")))
            .map(|(n, b)| (n.clone(), String::from_utf8_lossy(b).into_owned()))
            .collect();
        files.extend(post.job_files(&programs, params, job)?);
    }
    let zipped = params["zip"].as_bool().unwrap_or(false);
    let mut written: Vec<(String, Vec<u8>)> = if zipped {
        vec![(format!("{prefix}{}.zip", post.ext().unwrap_or("paperwork")), cix::zip(&files))]
    } else {
        files
    };
    if let tooling::Source::Saved(f) = &source {
        let text = serde_json::to_string_pretty(&tools.to_json()).unwrap_or_default();
        written.push((f.clone(), text.into_bytes()));
    }
    let mut names = Vec::new();
    for (name, bytes) in &written {
        write(name, bytes).map_err(|e| format!("could not write {name}: {e}"))?;
        names.push(name.clone());
    }
    let programs = post.ext().map_or(0, |ext| names.iter().filter(|n| n.ends_with(&format!(".{ext}"))).count());
    let message = if zipped {
        format!("wrote {} to the output folder", names[0])
    } else {
        format!(
            "wrote {programs} {} files and {} others to the output folder; read {prefix}report.txt first",
            post.ext().unwrap_or("program").to_uppercase(),
            names.len() - programs
        )
    };
    Ok(json!({"written": names, "message": message}))
}

/// The entry point both the wasm guest and the tests call.
pub fn execute(entry: &str, params: &Value, run: Run) -> Result<Value, String> {
    match entry {
        "panels" => panels(params, run),
        "layflat" => layflat(params, run),
        "nest" => nest::entry(params, run),
        "nest-model" => model::entry(params, run),
        "section" => section::entry(params, run),
        "cix" => Err("`cix` writes files: call write_cix".into()),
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
            "inspect.measure" => Ok(json!({"bodies": [{"name": "Side", "material": "3/4 ACX Plywood"}]})),
            "model.mesh" if args["body"] == "Side" => Ok(json!({
                "positions": [[0,0,0],[600,0,0],[600,300,0],[0,300,0],[0,0,18],[600,0,18],[600,300,18],[0,300,18]],
                "triangles": [[0,2,1],[0,3,2],[4,5,6],[4,6,7]]})),
            _ => Ok(json!({"positions": [], "triangles": []})),
        };
        let out = execute("layflat", &json!({"match": ""}), &mut run).unwrap();
        assert_eq!(out["count"], 1);
        assert_eq!(out["panels"][0]["size"], json!([600.0, 300.0]));
        assert_eq!(out["panels"][0]["material"], "3/4 ACX Plywood");
        assert_eq!(out["failed"][0]["name"], "Broken");
        assert_eq!(out["panels"][0]["ops"], json!([]));
        // every material is grained: a part of no cabinet keeps its grain along its length
        assert_eq!(out["panels"][0]["grain"], "x");
        assert_eq!(out["panels"][0]["no_turn"], true);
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

    /// A 600 x 300 x 18 board lying in z, and `model.faces` answering with `normal` for face 4.
    fn no_file() -> impl FnMut(&str) -> Result<Option<Vec<u8>>, String> {
        |_: &str| Ok(None)
    }

    #[test]
    fn tooling_is_saved_then_read_back_from_the_output_folder() {
        let mut run = board_with_face([0.0, 0.0, 1.0]);
        let mut saved: Option<Vec<u8>> = None;
        let mut reports: Vec<String> = Vec::new();
        {
            let mut write = |path: &str, data: &[u8]| {
                if path == "tooling.json" {
                    saved = Some(data.to_vec());
                }
                if path == "report.txt" {
                    reports.push(String::from_utf8_lossy(data).into_owned());
                }
                Ok(())
            };
            let form = json!({"match": "Side", "router_tool": "R12", "groove_tools": "R6:6.35", "bore_map": "7=8", "save_tooling": true});
            write_cix(&form, &mut run, &mut no_file(), &mut write).unwrap();
        }
        let saved = saved.expect("tooling.json written");
        let file: Value = serde_json::from_slice(&saved).unwrap();
        assert_eq!(file["router"]["name"], "R12");
        assert_eq!(file["bore_map"][0]["machine"], 8.0);
        // a later run with empty tool fields cuts with the file's tools
        let mut cix = String::new();
        let mut read = |path: &str| Ok(if path == "tooling.json" { Some(saved.clone()) } else { None });
        let mut write = |path: &str, data: &[u8]| {
            if path.ends_with(".cix") {
                cix = String::from_utf8_lossy(data).into_owned();
            }
            if path == "report.txt" {
                reports.push(String::from_utf8_lossy(data).into_owned());
            }
            Ok(())
        };
        write_cix(&json!({"match": "Side"}), &mut run, &mut read, &mut write).unwrap();
        assert!(cix.contains("VALUE=\"R12\""), "the router named in the file");
        assert!(reports[0].contains("saved to tooling.json"));
        assert!(reports[1].contains("Tooling from tooling.json"));
    }

    #[test]
    fn post_none_writes_paperwork_and_no_programs() {
        let mut run = board_with_face([0.0, 0.0, 1.0]);
        let mut wrote = Vec::new();
        let mut write = |path: &str, _: &[u8]| {
            wrote.push(path.to_string());
            Ok(())
        };
        let out = write_cix(&json!({"match": "Side", "post": "none"}), &mut run, &mut no_file(), &mut write).unwrap();
        assert!(!wrote.iter().any(|n| n.ends_with(".cix") || n.ends_with(".bwkl")), "{wrote:?}");
        assert!(wrote.contains(&"nest_sheets.html".to_string()) && wrote.contains(&"report.txt".to_string()));
        assert!(out["message"].as_str().unwrap().contains("0 PROGRAM files"));
        let mut write = |_: &str, _: &[u8]| Ok(());
        assert!(write_cix(&json!({"post": "fanuc"}), &mut run, &mut no_file(), &mut write).unwrap_err().contains("unknown post"));
    }

    fn board_with_face(normal: [f64; 3]) -> impl FnMut(&str, Value) -> Result<Value, String> {
        move |command: &str, args: Value| match command {
            "inspect.measure" if args["names_only"] == true => Ok(json!({"bodies": [{"name": "Side"}, {"name": "Top"}]})),
            "inspect.measure" => Ok(json!({"bodies": [{"name": "Side", "material": "MDF"}, {"name": "Top", "material": "MDF"}]})),
            "model.faces" => {
                assert_eq!(args["body"], "Side", "only picked bodies are read");
                Ok(json!({"faces": [
                    {"index": 3, "surface_type": "cylinder"},
                    {"index": 4, "surface_type": "plane", "plane_normal": normal}]}))
            }
            "component.list" => Ok(json!({"components": []})),
            _ => Ok(json!({
                "positions": [[0,0,0],[600,0,0],[600,300,0],[0,300,0],[0,0,18],[600,0,18],[600,300,18],[0,300,18]],
                "triangles": [[0,2,1],[0,3,2],[4,5,6],[4,6,7]]})),
        }
    }

    #[test]
    fn a_picked_face_lies_up() {
        let pick = |index: i64| json!({"up_faces": [{"type": "face", "body": "Side", "index": index, "point": [1, 1, 0]}]});
        // the underside picked: the board turns over; the unpicked one keeps Face up
        let out = execute("layflat", &pick(4), &mut board_with_face([0.0, 0.0, -1.0])).unwrap();
        let side = out["panels"].as_array().unwrap().iter().find(|p| p["name"] == "Side").unwrap();
        let top = out["panels"].as_array().unwrap().iter().find(|p| p["name"] == "Top").unwrap();
        assert_eq!((side["flipped"].clone(), side["up_picked"].clone()), (json!(true), json!(true)));
        assert_eq!((top["flipped"].clone(), top["up_picked"].clone()), (json!(false), json!(false)));
        // the top face picked, even with Face up `back`
        let mut params = pick(4);
        params["face_up"] = json!("back");
        let out = execute("layflat", &params, &mut board_with_face([0.0, 0.0, 1.0])).unwrap();
        let side = out["panels"].as_array().unwrap().iter().find(|p| p["name"] == "Side").unwrap();
        assert_eq!(side["flipped"], false);
        // an edge, or a curved face: Face up decides, with a warning
        let out = execute("layflat", &pick(4), &mut board_with_face([1.0, 0.0, 0.0])).unwrap();
        let side = &out["panels"][0];
        assert_eq!(side["up_picked"], false);
        assert!(side["warnings"].to_string().contains("is an edge"));
        let out = execute("layflat", &pick(3), &mut board_with_face([0.0, 0.0, 1.0])).unwrap();
        assert!(out["panels"][0]["warnings"].to_string().contains("not flat"));
    }

    #[test]
    fn a_pick_reads_the_turned_or_the_local_frame() {
        // a component turned a quarter about z: local x runs along world y
        let r: role::Turn = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        // a side board whose face looks along local x
        assert_eq!(flip_for_pick([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], Some(&r)), Some(false));
        assert_eq!(flip_for_pick([1.0, 0.0, 0.0], [0.0, -1.0, 0.0], Some(&r)), Some(true));
        // a normal given in the component's own axes still works
        assert_eq!(flip_for_pick([1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], Some(&r)), Some(true));
        assert_eq!(flip_for_pick([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Some(&r)), None);
        assert_eq!(flip_for_pick([0.0, 0.0, 1.0], [0.0, 0.0, -1.0], None), Some(true));
    }

    #[test]
    fn cix_writes_each_file_led_by_the_job() {
        let mut run = board_with_face([0.0, 0.0, 1.0]);
        let mut wrote: Vec<(String, usize)> = Vec::new();
        let mut write = |path: &str, data: &[u8]| {
            wrote.push((path.to_string(), data.len()));
            Ok(())
        };
        let out = write_cix(&json!({"job": "Smith Kitchen #12", "match": "Side"}), &mut run, &mut no_file(), &mut write).unwrap();
        let names: Vec<&str> = wrote.iter().map(|w| w.0.as_str()).collect();
        assert!(names.contains(&"Smith_Kitchen__12_Sheet01_MDF_18.cix"), "{names:?}");
        assert!(names.contains(&"Smith_Kitchen__12_report.txt"));
        assert!(names.contains(&"Smith_Kitchen__12_labels.html"));
        assert_eq!(out["written"].as_array().unwrap().len(), wrote.len());
        assert!(wrote.iter().all(|w| w.1 > 0));
        // one zip, no job
        let mut wrote = Vec::new();
        let mut write = |path: &str, _: &[u8]| {
            wrote.push(path.to_string());
            Ok(())
        };
        write_cix(&json!({"zip": true, "match": "Side"}), &mut run, &mut no_file(), &mut write).unwrap();
        assert_eq!(wrote, vec!["cix.zip".to_string()]);
        // a refused write fails the run
        let mut write = |_: &str, _: &[u8]| Err("permission denied".to_string());
        assert!(write_cix(&json!({}), &mut run, &mut no_file(), &mut write).unwrap_err().contains("permission denied"));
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

    /// The folder `cix` writes to: its name in the manifest's `runtime.permissions.files`.
    const OUTPUT: &str = "output";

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
            let result = if entry == "cix" {
                let mut write = |path: &str, data: &[u8]| {
                    craft::plugin::files::write_file(OUTPUT, path, data).map_err(|e| format!("{e:?}"))
                };
                // a tooling file that is not there, or a folder granted for writing only, reads as none
                let mut read = |path: &str| Ok(craft::plugin::files::read_file(OUTPUT, path).ok());
                crate::write_cix(&params, &mut run, &mut read, &mut write)
            } else {
                crate::execute(&entry, &params, &mut run)
            }
            .map_err(invalid)?;
            Ok(result.to_string())
        }
    }

    export!(LayflatNest);
}
