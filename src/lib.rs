//! Cutwork: lays woodwork panels flat and nests them on sheets. The modules are plain Rust
//! over app commands, so `cargo test` covers them; only `guest` touches the wasm bindings.

mod backgroove;
mod camcraft;
mod carve;
pub mod cix;
mod floors;
mod fold;
mod geom;
mod kerf;
mod mesh;
mod model;
mod nest;
mod offcut;
mod review;
mod slablabs;
mod slots;
pub mod saw;
pub mod paper;
pub mod pocket;
pub mod gcode;
pub mod dxf;
pub mod post;
mod role;
pub mod safety;
mod section;
pub mod setup;
mod shape;
mod surfaces;
pub mod time;
pub mod tooling;
pub mod view;
mod woodwork;

use serde_json::{json, Value};
use std::collections::HashMap;

/// Runs one app command with its JSON arguments and returns its JSON reply.
pub type Run<'a> = &'a mut dyn FnMut(&str, Value) -> Result<Value, String>;

/// The bodies that are not panels: Woodwork's hardware models (hinges, slides, fasteners, shelf
/// clips, pilaster strips), aluminium door bars, glass, legs and casters, and its face frames'
/// parts, solid wood cut on the saw (`woodwork::not_a_board`); and the plugin's own nest copies.
fn is_hardware(name: &str) -> bool {
    woodwork::not_a_board(name) || view::made_here(name)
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

/// A body of the design by its two names in `inspect.measure`: `name` is this placing's own and
/// `definition` the body it is a placing of. They differ for a component placed more than once
/// (Paste (Instance)): the second cabinet's side is `Base Side L (Base:2)`, a placing of `Base
/// Side L`. The name is the part's own everywhere (lists, nests, labels, CIX). `model.mesh`,
/// `model.faces` and `solid.move` know a body only by its definition, and so do the naming rules.
#[derive(Clone, Debug, PartialEq)]
struct Named {
    name: String,
    definition: String,
}

impl Named {
    /// What its name adds to its definition's: ` (Base:2)`, or nothing.
    fn suffix(&self) -> &str {
        self.name.strip_prefix(self.definition.as_str()).unwrap_or("")
    }

    /// The placing it is in: the path in its name's brackets (`Base:2`, `Base:2/Base Door L:1`)
    /// up to the first component that is not placed first (`Base:2`). A body placed first all
    /// the way up has a plain name, so every such body is in placing "".
    fn placing(&self) -> &str {
        let path = self.suffix().strip_prefix(" (").and_then(|p| p.strip_suffix(')')).unwrap_or("");
        let mut end = 0;
        for step in path.split('/') {
            end += step.len();
            if !step.ends_with(":1") {
                return &path[..end];
            }
            end += 1;
        }
        ""
    }
}

/// How near placing `p` is to placing `at`: 0 the same, then the placings `at` is inside,
/// nearest first, then the rest. A body's own cabinet is read before another placing of it.
fn nearness(at: &str, p: &str) -> usize {
    if p == at {
        0
    } else if p.is_empty() || at.strip_prefix(p).is_some_and(|rest| rest.starts_with('/')) {
        1 + at.len() - p.len()
    } else {
        usize::MAX
    }
}

/// The bodies' own names, as `inspect.measure` takes them.
fn names_of(bodies: &[Named]) -> Vec<&str> {
    bodies.iter().map(|b| b.name.as_str()).collect()
}

/// The panels of the open design (hardware left out, by its definition) whose name contains
/// `wanted`. A body the app gives no definition for is its own.
fn panel_names(wanted: &str, run: Run) -> Result<Vec<Named>, String> {
    let names = run("inspect.measure", json!({"names_only": true}))?;
    let mut keep: Vec<Named> = Vec::new();
    for body in names["bodies"].as_array().into_iter().flatten() {
        let Some(name) = body["name"].as_str() else { continue };
        let definition = body["definition"].as_str().filter(|d| !d.is_empty()).unwrap_or(name);
        if !is_hardware(definition) && name.contains(wanted) && !keep.iter().any(|k| k.name == name) {
            keep.push(Named { name: name.to_string(), definition: definition.to_string() });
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
    let measured = run("inspect.measure", json!({"bodies": names_of(&keep)}))?;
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
        let mut out = json!({"kind": op.kind, "face": op.face, "center": op.center, "outline": op.outline,
               "depth": op.depth, "through": op.through, "axis": op.axis});
        if !op.islands.is_empty() {
            out["islands"] = json!(op.islands);
        }
        out
    }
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

/// The grain direction and the banded sides of a laid panel, by its definition's name as
/// Woodwork's cut list reads it. The grain is `(panel side it runs along, must not be turned on
/// the sheet)`; the banding is `{cabinet, part, sides, note}`, the cabinet named as this placing
/// of it is (`Base (Base:2)`). Parts of no cabinet get neither. `boxes` are named by definition,
/// the body's own placing first.
fn grain_and_banding(
    body: &Named,
    material: &Value,
    mesh_size: [f64; 3],
    laid: &geom::Laid,
    boxes: &[role::Body],
    cabinets: &[&str],
    turn: &Turned,
) -> ((Value, bool), Value) {
    // Every material is grained (TM, M-020): no part may be turned on the sheet. A part whose
    // grain axis is not known has its grain along its longest side, as laid (x).
    let _ = material;
    let grained = true;
    let name = body.definition.as_str();
    let Some(plan) = role::plan(name, boxes, cabinets) else {
        let note = "the part is in no cabinet: no banding; grain along its longest side";
        return ((json!("x"), true), json!({"note": note}));
    };
    let cabinet = format!("{}{}", plan.cabinet, body.suffix());
    // the board's axes in the design's: from its component's placement, else by matching the
    // mesh's sides to the body's box (which cannot tell a turned board's directions)
    let frame = match turn {
        Turned::Known(r) => role::Frame {
            x: role::turned(r, laid.x_axis),
            y: role::turned(r, laid.y_axis),
            signed: true,
        },
        Turned::Unknown | Turned::Several => {
            let world = boxes.iter().find(|b| b.name == name).map(|b| [0, 1, 2].map(|i| b.hi[i] - b.lo[i]));
            let Some((perm, signed)) = world.and_then(|w| role::mesh_axes(mesh_size, w)) else {
                let note = "the mesh's axes could not be matched to the design's: grain along its longest side";
                return ((json!("x"), true), json!({"cabinet": cabinet, "part": plan.part, "note": note}));
            };
            // a board placed turned several ways may be turned half round, which its box hides
            role::frame(laid.x_axis, laid.y_axis, perm, signed && matches!(turn, Turned::Unknown))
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
    let banding = json!({"cabinet": cabinet, "part": plan.part, "sides": sides, "notes": notes});
    ((json!(grain), grained), banding)
}

/// A Millwork Surfaces part's grain and label: a panel's grain runs up the wall (the cladding's
/// z, which its mesh keeps), so a wall of panels matches; a strip's along its length. Its label
/// names its cladding (as this placing of it) and its part; it has no banding.
fn cladding_grain(part: &surfaces::Part, body: &Named, laid: &geom::Laid) -> ((Value, bool), Value) {
    let frame = role::Frame { x: laid.x_axis, y: laid.y_axis, signed: true };
    let up = matches!(part.kind, surfaces::Kind::Sheet { up: true });
    let (along, notes) = match up.then(|| role::grain_along(&frame, 2)) {
        None => ("x", vec![]),
        Some(Some(axis)) => (axis, vec![]),
        // the panel lies square to the wall's height (a coffer's soffit): along its length
        Some(None) => ("x", vec!["the wall's height is not along the panel: grain along its longest side".to_string()]),
    };
    let banding = json!({"cabinet": format!("{}{}", part.cladding, body.suffix()), "part": part.part,
                         "sides": [], "notes": notes});
    ((json!(along), true), banding)
}

/// A placing in the world: (turn, shift), so a point `p` of the mesh is at `turn · p + shift`.
type Place = (role::Turn, [f64; 3]);

/// How a board is turned in the design, as `component.list` tells it.
enum Turned {
    /// Its turn: world = turn × mesh.
    Known(role::Turn),
    /// Not told (no list, or a parent that cannot be followed).
    Unknown,
    /// Its component is placed turned more than one way, and which way this board is could not
    /// be told.
    Several,
}

impl Turned {
    fn known(&self) -> Option<&role::Turn> {
        match self {
            Turned::Known(r) => Some(r),
            _ => None,
        }
    }
}

/// Every placing of each body in the world, from `component.list`, by its definition: its
/// component's placement after each parent's up to the top, once for each way down from the
/// top (a cabinet pasted twice has two). A body whose parents cannot be followed is left out.
fn body_placings(list: &Value) -> HashMap<String, Vec<Place>> {
    let comps: Vec<&Value> = list["components"].as_array().into_iter().flatten().collect();
    let by_id: HashMap<i64, &Value> = comps.iter().filter_map(|c| Some((c["id"].as_i64()?, *c))).collect();
    let mut out = HashMap::new();
    for c in &comps {
        let names: Vec<&str> = c["bodies"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if let (false, Some(p)) = (names.is_empty(), placings_of(c, &by_id, 64)) {
            out.extend(names.into_iter().map(|n| (n.to_string(), p.clone())));
        }
    }
    out
}

/// Every placing of component `c` in the world, going at most `depth` parents up. None when a
/// parent is missing, a transform cannot be read, or there are more than 64.
fn placings_of(c: &Value, by_id: &HashMap<i64, &Value>, depth: usize) -> Option<Vec<Place>> {
    const ONE: role::Turn = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let occ = c["occurrences"].as_array()?;
    if occ.is_empty() {
        return Some(vec![(ONE, [0.0; 3])]);
    }
    let mut out = Vec::new();
    for o in occ {
        let m = &o["transform"];
        let (mut lr, mut lt) = (ONE, [0.0; 3]);
        if m.is_array() {
            // column-major: m[column][row]
            for (row, line) in lr.iter_mut().enumerate() {
                for (col, v) in line.iter_mut().enumerate() {
                    *v = m[col][row].as_f64()?;
                }
            }
            lt = [0, 1, 2].map(|i| m[3][i].as_f64().unwrap_or(0.0));
        }
        let parent = by_id.get(&o["parent"].as_i64()?)?;
        for (r, t) in placings_of(parent, by_id, depth.checked_sub(1)?)? {
            // this placement first, then the parent's
            let turn = [0, 1, 2].map(|i| [0, 1, 2].map(|j| (0..3).map(|k| r[i][k] * lr[k][j]).sum()));
            let shift = [0, 1, 2].map(|i| (0..3).map(|k| r[i][k] * lt[k]).sum::<f64>() + t[i]);
            out.push((turn, shift));
        }
        if out.len() > 64 {
            return None;
        }
    }
    Some(out)
}

/// A board's turn from its component's placings: theirs when they are all turned the same way,
/// else the one placing that lays its mesh on its own box (`own`, from `inspect.measure`). Its
/// name says which placing it is, but not how that placing lies.
fn turn_of(placings: Option<&Vec<Place>>, mesh: &Value, own: Option<([f64; 3], [f64; 3])>) -> Turned {
    let Some(places) = placings.filter(|p| !p.is_empty()) else { return Turned::Unknown };
    let same = |a: &role::Turn, b: &role::Turn| (0..3).all(|i| (0..3).all(|j| (a[i][j] - b[i][j]).abs() < 1e-6));
    let (first, _) = &places[0];
    if places.iter().all(|(r, _)| same(r, first)) {
        return Turned::Known(*first);
    }
    let Some((lo, hi)) = own else { return Turned::Several };
    let pts: Vec<[f64; 3]> = (mesh["positions"].as_array().into_iter().flatten())
        .filter_map(|p| Some([p[0].as_f64()?, p[1].as_f64()?, p[2].as_f64()?]))
        .collect();
    let lands = |(r, t): &&Place| {
        let moved: Vec<[f64; 3]> = pts.iter().map(|&p| role::turned(r, p)).map(|q| [0, 1, 2].map(|i| q[i] + t[i])).collect();
        let near = |i: usize| {
            let (a, b) = moved.iter().fold((f64::MAX, f64::MIN), |(a, b), q| (a.min(q[i]), b.max(q[i])));
            (a - lo[i]).abs() < 1.0 && (b - hi[i]).abs() < 1.0
        };
        !moved.is_empty() && (0..3).all(near)
    };
    let fits: Vec<&Place> = places.iter().filter(lands).collect();
    match fits.first() {
        Some((r, _)) if fits.iter().all(|(q, _)| same(q, r)) => Turned::Known(*r),
        _ => Turned::Several,
    }
}

/// The faces picked in `field` (`up_faces` or `carve_faces`, selection references
/// `{type: face, body, index}`), as each picked body's face normal, read with `model.faces` (by
/// its definition). A pick that is not a flat face, or names a body twice for `up_faces` (several
/// carve picks on one body count once), says why instead. Only bodies in `keep` are looked at.
fn face_picks(params: &Value, field: &str, keep: &[Named], run: Run) -> Result<HashMap<String, Result<[f64; 3], String>>, String> {
    let mut out: HashMap<String, Result<[f64; 3], String>> = HashMap::new();
    for pick in params[field].as_array().into_iter().flatten() {
        let Some(body) = pick["body"].as_str() else { continue };
        let Some(named) = keep.iter().find(|k| k.name == body) else { continue };
        if out.contains_key(body) {
            if field == "carve_faces" {
                continue;
            }
            out.insert(body.to_string(), Err("more than one face was picked to lie up".into()));
            continue;
        }
        let Some(index) = pick["index"].as_i64() else {
            out.insert(body.to_string(), Err("the picked face has no index".into()));
            continue;
        };
        let faces = run("model.faces", json!({"body": named.definition}))?;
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

/// The blind recesses in the face lying up, taken over from the cuts already read there, so
/// that a letter is carved and not also routed, cleared or cut through.
fn carve_recesses(l: &mut geom::Laid) -> Vec<carve::Region> {
    let beneath = |p: [f64; 2]| l.faces[1].iter().any(|t| floors::inside(p, t));
    let regions: Vec<carve::Region> =
        carve::regions(&l.faces[0]).into_iter().filter(|r| r.sample().is_some_and(beneath)).collect();
    if regions.is_empty() {
        return regions;
    }
    let of = |p: [f64; 2]| {
        regions.iter().any(|r| {
            r.holds(p) || std::iter::once(&r.outer).chain(&r.holes).any(|g| floors::to_ring(p, g) < 0.05)
        })
    };
    l.ops.retain(|o| {
        let cut = o.face == "ref" && !o.through && matches!(o.kind, "pocket" | "bore" | "countersink");
        let taken = if o.outline.is_empty() {
            of([o.center[0], o.center[1]])
        } else {
            o.outline.iter().all(|q| of([q[0], q[1]]))
        };
        !(cut && taken)
    });
    // a C or an L read as a hole through the board is a mouth here
    l.flat.holes.retain(|h| {
        !regions.iter().any(|r| {
            (floors::area2(h).abs() - floors::area2(&r.outer).abs()).abs() < 0.01 * floors::area2(&r.outer).abs()
                && h.iter().all(|q| floors::to_ring(*q, &r.outer) < 0.05)
        })
    });
    l.warnings.retain(|w| !w.contains("goes round a raised part"));
    regions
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
/// be read, or is too big for the app to give, is listed under `failed`, the rest still come.
/// A free-form body too detailed for the tolerance asked is meshed coarser, with a warning.
fn flatten(params: &Value, run: Run) -> Result<Value, String> {
    let mut keep = panel_names(params["match"].as_str().unwrap_or_default(), run)?;
    let tolerance = params["tolerance"].as_f64().unwrap_or(0.05);
    let face_up = params["face_up"].as_str().unwrap_or("auto");
    let kerfing = kerf::Settings::from_params(params)?;
    // how each cabinet is turned in the design; without it a turned cabinet's fronts are unknown.
    // It also names the components that may be Millwork Surfaces claddings.
    let list = if keep.is_empty() {
        Value::Null
    } else {
        run("component.list", json!({"compact": true, "bodies": true})).unwrap_or(Value::Null)
    };
    let mut claddings = Vec::new();
    for c in surfaces::candidates(&list) {
        if surfaces::is_cladding(&run("component.metadata", json!({"component": c}))?) {
            claddings.push(c);
        }
    }
    let cladding_part = |body: &Named| surfaces::part_of(&body.definition, &claddings);
    // a cladding's hardware, mouldings and profiled boards are not cut from a flat sheet: left
    // out before they are meshed, counted by cladding and role
    let mut left_out: Vec<(String, usize, &str)> = Vec::new();
    let leave_out = |left_out: &mut Vec<(String, usize, &'static str)>, group: String, note: &'static str| {
        match left_out.iter_mut().find(|(g, _, _)| *g == group) {
            Some(entry) => entry.1 += 1,
            None => left_out.push((group, 1, note)),
        }
    };
    // SlabLabs' newest output is cut; its working copies and earlier outputs (which it hid) are not
    let slab = slablabs::read(&list);
    if let Some(job) = &slab {
        keep.retain(|body| {
            let note = if slablabs::is_working_copy(&body.definition) {
                "SlabLabs working copy (the scaled or hollowed source it sliced, hidden)"
            } else if job.older.contains(&body.definition) {
                "earlier SlabLabs output (Generate as new hid it): only the newest output is cut"
            } else {
                return true;
            };
            leave_out(&mut left_out, body.name.clone(), note);
            false
        });
    }
    keep.retain(|body| {
        let Some(part) = cladding_part(body) else { return true };
        let Some(note) = surfaces::left_out_note(part.kind) else { return true };
        leave_out(&mut left_out, format!("{} {}{}", part.cladding, part.role, body.suffix()), note);
        false
    });
    // one run may send 256 commands: the lists, a mesh per body (the placings of one body share
    // it; a free-form body's coarse one too) and a face list per picked body
    let picked_bodies: usize = ["up_faces", "carve_faces"]
        .iter()
        .map(|field| {
            (params[*field].as_array().into_iter().flatten())
                .filter_map(|p| p["body"].as_str())
                .filter(|b| keep.iter().any(|k| k.name == *b))
                .collect::<std::collections::HashSet<_>>()
                .len()
        })
        .sum();
    // the boxes of every panel, not only the picked: a cabinet's back and side say which way
    // its width and its front run
    let every = panel_names("", run)?;
    let measured = if keep.is_empty() {
        json!({"bodies": []})
    } else {
        run("inspect.measure", json!({"bodies": names_of(&every)}))?
    };
    // the body SlabLabs sliced, which its Run hid: the solid round the middle of the slices
    if let Some(job) = &slab {
        let corner = |b: &Value, k: &str| [0, 1, 2].map(|i| b["bbox"][k][i].as_f64().unwrap_or(f64::NAN));
        let measured_boxes: Vec<(&str, [f64; 3], [f64; 3])> = (measured["bodies"].as_array().into_iter().flatten())
            .filter_map(|b| {
                let named = every.iter().find(|n| b["name"] == n.name.as_str())?;
                Some((named.definition.as_str(), corner(b, "min"), corner(b, "max")))
            })
            .collect();
        let sources: Vec<String> = slablabs::sources(job, &measured_boxes).into_iter().map(String::from).collect();
        keep.retain(|body| {
            if sources.contains(&body.definition) {
                leave_out(&mut left_out, body.name.clone(), "the body SlabLabs sliced (its Run hid it): its slices are cut instead");
                false
            } else {
                true
            }
        });
    }
    // the router the slots are checked against and relieved for: the tooling's when the machine
    // files are written, else the part spacing (the router's width when nesting for one)
    let router = (params["router_dia"].as_f64().filter(|d| *d > 0.0))
        .or_else(|| params["spacing"].as_f64().filter(|d| *d > 0.0))
        .unwrap_or(12.7);
    let dogbones = params["dogbones"].as_str().unwrap_or("slablabs");
    let sheet = if params["sheet_length"].is_number() || params["sheet_width"].is_number() { Some(nest::sheet_of(params)?) } else { None };
    let folding = fold::Settings::from_params(params, sheet, router)?;
    let mut stands: Vec<Option<fold::Stand>> = Vec::new();
    let (mut critical, mut checks_warn) = (Vec::<String>::new(), Vec::<String>::new());
    let mut slab_parts = 0;
    let mut kerf_parts = 0;
    // each panel as measured: its faces say how its mesh is read
    let body_of = |name: &str| (measured["bodies"].as_array().into_iter().flatten()).find(|b| b["name"] == name).unwrap_or(&Value::Null);
    // lettering to carve is meshed finer than other free-form bodies (see `mesh`)
    let lettered: std::collections::HashSet<&str> = (params["carve_faces"].as_array().into_iter().flatten())
        .filter_map(|p| keep.iter().find(|k| p["body"] == k.name.as_str()))
        .map(|k| k.definition.as_str())
        .collect();
    // one mesh read per definition, however many placings it has
    let mut seen = std::collections::HashSet::new();
    let calls: usize = (keep.iter())
        .filter(|k| seen.insert(k.definition.as_str()))
        .map(|k| mesh::calls(body_of(&k.name), tolerance, lettered.contains(k.definition.as_str())))
        .sum();
    if calls + picked_bodies + claddings.len() > 240 {
        return Err(format!(
            "{} panels need {} app commands, more than one run can send (240): narrow it with Name contains",
            keep.len(),
            calls + picked_bodies + claddings.len()
        ));
    }
    // each box named by its body's definition, as the naming rules read it, with the body
    let boxes: Vec<(role::Body, &Named)> = measured["bodies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| {
            let named = every.iter().find(|n| b["name"] == n.name.as_str())?;
            let corner = |k: &str| -> Option<[f64; 3]> {
                Some([0, 1, 2].map(|i| b["bbox"][k][i].as_f64().unwrap_or(f64::NAN)))
                    .filter(|c| c.iter().all(|v| v.is_finite()))
            };
            Some((role::Body { name: &named.definition, lo: corner("min")?, hi: corner("max")? }, named))
        })
        .collect();
    let cabinets = role::cabinet_names(&boxes.iter().map(|b| b.0).collect::<Vec<_>>());
    // the boxes the naming rules read for a body: its own placing's first, so a cabinet pasted
    // twice reads its own back and sides
    let boxes_for = |body: &Named| -> Vec<role::Body> {
        let mut near: Vec<&(role::Body, &Named)> = boxes.iter().collect();
        near.sort_by_key(|(_, n)| nearness(body.placing(), n.placing()));
        near.into_iter().map(|b| b.0).collect()
    };
    let own_box = |name: &str| boxes.iter().find(|(_, n)| n.name == name).map(|(b, _)| (b.lo, b.hi));
    let placings = body_placings(&list);
    let picks = face_picks(params, "up_faces", &keep, run)?;
    let carves = face_picks(params, "carve_faces", &keep, run)?;
    let material = |name: &str| {
        (measured["bodies"].as_array().into_iter().flatten())
            .find(|b| b["name"] == name)
            .map_or(Value::Null, |b| b["material"].clone())
    };
    let mut meshes: HashMap<&str, Result<(Value, Option<String>), String>> = HashMap::new();
    let (mut done, mut failed, mut bent) = (Vec::new(), Vec::new(), Vec::new());
    // claddings whose parts have no material of their own (nested as "Default")
    let mut unset: Vec<String> = Vec::new();
    for body in &keep {
        let name = body.name.as_str();
        let read = meshes.entry(&body.definition).or_insert_with(|| mesh::read(&body.definition, body_of(name), tolerance, lettered.contains(body.definition.as_str()), run));
        // a bent part (a bowed run's front) is made on a form or bought, not laid flat, unless
        // kerfs to bend it by are asked for
        let mut kerfed: Option<kerf::Kerfed> = None;
        if let Ok((mesh, _)) = read {
            let is_bent = geom::bent(mesh);
            if let Some(set) = &kerfing {
                match kerf::shape(mesh) {
                    // one with long flat legs lies on them like a board, so its shape decides
                    Ok(shape) if is_bent || shape.upright() => match shape.kerfed(set) {
                        Ok(k) => kerfed = Some(k),
                        Err(why) => {
                            checks_warn.push(format!("{name}: bent part not kerfed and not in the files: {why}"));
                            bent.push(json!({"name": name, "note": format!("bent part, not kerfed: {why}")}));
                            continue;
                        }
                    },
                    Err(why) if is_bent => {
                        checks_warn.push(format!("{name}: bent part not kerfed and not in the files: {why}"));
                        bent.push(json!({"name": name, "note": format!("bent part, not kerfed: {why}")}));
                        continue;
                    }
                    _ => {}
                }
            } else if is_bent {
                bent.push(json!({"name": name, "note": "bent part: made on a form or bought, not cut from a flat sheet"}));
                continue;
            }
        }
        let mut kerf_json = Value::Null;
        let mut runs = "";
        let laid = read.as_ref().map_err(String::clone).and_then(|(mesh, note)| {
            let size = mesh_size(mesh);
            match kerfed {
                Some(k) => {
                    runs = k.runs;
                    kerf_json = json!({"count": k.count, "pitch": k.pitch, "width": kerfing.as_ref().map(|s| s.width), "depth": k.depth,
                                       "left": kerfing.as_ref().map(|s| s.left), "radius": k.radius.round(), "angle": (k.angle * 10.0).round() / 10.0,
                                       "runs": k.runs});
                    Ok((k.laid, size, mesh, note.clone()))
                }
                None => geom::lay(mesh).map(|l| (l, size, mesh, note.clone())),
            }
        });
        let is_kerfed = kerf_json.is_object();
        match laid {
            Ok((mut l, mesh_size, mesh, note)) => {
                let cladding = cladding_part(body);
                // a cladding's part that is not a flat slab (a wave slat's sloped face, a
                // pyramid tile) is shaped on another machine
                if cladding.as_ref().is_some_and(|_| !is_kerfed && !surfaces::flat(mesh, &l.flat.outline, &l.flat.holes, l.flat.thickness)) {
                    let part = cladding.unwrap();
                    leave_out(&mut left_out, format!("{} {}{}", part.cladding, part.role, body.suffix()),
                              "shaped part (not a flat slab): made on the moulder or shaper, not cut from a flat sheet");
                    continue;
                }
                l.warnings.extend(note);
                let turn = turn_of(placings.get(&body.definition), mesh, own_box(name));
                let (top, back) = geom::faces_used(&l);
                // which face goes up: the one picked, else the one most of the drilling opens on
                let picked = match picks.get(name) {
                    None => None,
                    Some(_) if is_kerfed => {
                        l.warnings.push("the inside of the bend is up, for the kerfs: the face picked to lie up was not used".into());
                        None
                    }
                    Some(Ok(normal)) => {
                        // the face was read on the definition, the placing named as it is: its turn
                        let named = turn_of(placings.get(&body.definition), mesh, own_box(&body.definition));
                        let flip = flip_for_pick(l.up, *normal, named.known());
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
                // the normal of the face to carve, and which way up that puts the board
                let carve = match carves.get(name) {
                    None => None,
                    Some(_) if is_kerfed => {
                        checks_warn.push(format!("{name}: NOT CARVED, a kerf-bent part cannot be V-carved"));
                        None
                    }
                    Some(Ok(normal)) => {
                        let named = turn_of(placings.get(&body.definition), mesh, own_box(&body.definition));
                        let flip = flip_for_pick(l.up, *normal, named.known());
                        if flip.is_none() {
                            checks_warn.push(format!("{name}: NOT CARVED, the face picked to V-carve is an edge"));
                        }
                        flip
                    }
                    Some(Err(why)) => {
                        checks_warn.push(format!("{name}: NOT CARVED, {why}"));
                        None
                    }
                };
                let picked = picked.or(carve);
                let flipped = match (picked, face_up) {
                    (Some(flip), _) => flip,
                    _ if is_kerfed => false,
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
                let mut regions = Vec::new();
                if let Some(flip) = carve {
                    if flip != flipped {
                        checks_warn.push(format!("{name}: NOT CARVED, the face picked to V-carve is not the one picked to lie up"));
                    } else {
                        regions = carve_recesses(&mut l);
                        if regions.is_empty() {
                            checks_warn.push(format!("{name}: NOT CARVED, no blind recess in the face picked to V-carve"));
                        }
                    }
                }
                // a groove, rabbet or shoulder left underneath is a joint that will not go together
                let below = l.ops.iter().filter(|o| o.face == "back" && o.kind == "pocket").count();
                if below > 0 {
                    l.warnings.push(format!(
                        "{below} groove(s), rabbet(s) or pocket(s) on the underside: NOT CUT, turn the board over for them"
                    ));
                }
                let sliced = slab.as_ref().is_some_and(|j| j.is_part(&body.definition));
                // slots for interlocking parts: checked, and relieved where asked
                let mut slot_json = Value::Null;
                if sliced || dogbones == "all" {
                    let (pts, found) = slots::find(&l.flat.outline, slots::widest(l.flat.thickness));
                    if !found.is_empty() {
                        let relieve = match dogbones {
                            "all" => true,
                            "slablabs" => sliced,
                            _ => false,
                        };
                        let c = slots::check(name, &found, l.flat.thickness, router, relieve);
                        let cuttable = c.critical.is_empty();
                        critical.extend(c.critical);
                        checks_warn.extend(c.warnings);
                        if relieve && cuttable {
                            l.flat.outline = slots::dogbone(&pts, &found, slots::relief_radius(router), tolerance.max(0.05));
                        }
                        slot_json = json!({"slots": slots::to_json(&found), "dogboned": relieve && cuttable});
                    }
                }
                if sliced {
                    slab_parts += 1;
                }
                let (grain, banding) = match &cladding {
                    // a sliced sculpture has no grain rule and no banding: free to turn
                    _ if sliced => ((json!("x"), false), json!({"note": "SlabLabs part: no banding, free to turn"})),
                    Some(part) => {
                        let m = material(name);
                        if m.as_str().is_none_or(|m| m.is_empty() || m.eq_ignore_ascii_case("default")) && !unset.contains(&part.cladding) {
                            unset.push(part.cladding.clone());
                        }
                        cladding_grain(part, body, &l)
                    }
                    None => grain_and_banding(body, &material(name), mesh_size, &l, &boxes_for(body), &cabinets, &turn),
                };
                if is_kerfed {
                    // a skin left with its grain along the kerfs splits there; across them it bends
                    let m = material(name);
                    if grain.0 == runs && !kerf::no_grain(m.as_str().unwrap_or("")) {
                        l.warnings.push("its grain runs along the kerfs, where the thin wood left can split: bend a scrap first, or turn its grain".into());
                    }
                    kerf_parts += 1;
                }
                let mut ops: Vec<Value> = l.ops.iter().map(cut).collect();
                // the cabinet's Back, whose grooves a wider router may widen toward the back
                let boxes_here = boxes_for(body);
                if let Some(plan) = role::plan(&body.definition, &boxes_here, &cabinets) {
                    let back = format!("{} Back", plan.cabinet);
                    if let Some(back) = boxes_here.iter().find(|b| b.name == back) {
                        let thick = (0..3).map(|i| back.hi[i] - back.lo[i]).fold(f64::MAX, f64::min);
                        backgroove::mark(&mut ops, &banding, l.flat.size, thick);
                    }
                }
                stands.push(folding.as_ref().and_then(|_| fold::stand(mesh, &l, placings.get(&body.definition), own_box(name))));
                done.push(json!({
                    "name": name, "definition": body.definition, "material": material(name), "thickness": l.flat.thickness,
                    "size": l.flat.size, "outline": l.flat.outline, "holes": l.flat.holes,
                    "flipped": flipped, "up_picked": picked.is_some(), "other_side_cuts": under,
                    "grain": grain.0, "no_turn": grain.1, "banding": banding,
                    "ops": ops, "warnings": l.warnings,
                    "slots": slot_json, "slablabs": sliced, "kerf": kerf_json,
                    "carve": regions.iter().map(carve::Region::to_json).collect::<Vec<_>>(),
                    // a bent body cannot be moved to lie flat, so Nest in model makes no copy of it
                    "frame": if is_kerfed { Value::Null } else { model::frame(mesh, &l) },
                    // where solid.move copies it from (its definition's first placing), so Nest
                    // in model can take that placing off before laying the copy on a sheet
                    "place": placings.get(&body.definition).and_then(|p| p.first())
                        .map(|(r, t)| json!({"turn": r, "shift": t})),
                }));
            }
            Err(reason) => failed.push(json!({"name": name, "reason": reason})),
        }
    }
    let laid_count = done.len();
    let mut fold_notes = Vec::new();
    let mut blanks = 0;
    if let Some(set) = &folding {
        let joined = fold::join(done, &stands, set);
        (done, fold_notes, blanks) = (joined.panels, joined.notes, joined.blanks);
    }
    let mut message = format!("{} panels laid flat, {} failed", laid_count, failed.len());
    if blanks > 0 {
        message.push_str(&format!(", {} of them folded into {blanks} miterfolds", laid_count + blanks - done.len()));
    }
    if kerf_parts > 0 {
        message.push_str(&format!(", {kerf_parts} of them bent parts with kerfs"));
    }
    if !bent.is_empty() {
        message.push_str(&format!(", {} bent parts left out", bent.len()));
    }
    let left: usize = left_out.iter().map(|l| l.1).sum();
    if left > 0 {
        message.push_str(&format!(", {left} cladding parts not cut from sheets left out"));
    }
    let left_out: Vec<Value> = (left_out.into_iter())
        .map(|(name, count, note)| json!({"name": name, "count": count, "note": note}))
        .collect();
    let mut notes: Vec<String> = (unset.iter())
        .map(|c| format!("{c}: its parts have no material (set the materials in Edit cladding), so they nest as Default"))
        .collect();
    if let (Some(job), true) = (&slab, slab_parts > 0) {
        notes.push(format!("{slab_parts} parts sliced by SlabLabs ({}), nested free to turn", job.output));
        notes.push(slablabs::KERF_NOTE.to_string());
    }
    if kerf_parts > 0 {
        notes.push(format!(
            "{kerf_parts} bent parts laid flat with kerfs to bend them by, inside face up, at their outside face's length: \
             cut and bend a scrap of the same board with these settings before a real part"
        ));
    }
    notes.extend(fold_notes);
    Ok(json!({"count": done.len(), "panels": done, "failed": failed, "bent": bent, "left_out": left_out,
              "notes": notes, "checks": {"critical": critical, "warnings": checks_warn}, "message": message}))
}

/// Writes one file into the plugin's output folder: (path inside it, bytes).
pub type Write<'a> = &'a mut dyn FnMut(&str, &[u8]) -> Result<(), String>;

/// The `cix` entry: what the chosen post makes (by default a CIX per sheet or panel), the shop
/// paperwork and `report.txt`, written straight into the output folder, each name led by the
/// job's (`Job_`), or as one zip with `zip`. Tooling comes from `tooling.json` in that folder when
/// it is there, else the form; `save_tooling` writes the form's tooling to that file. A nest whose
/// parts are closer than the router is wide is refused and nothing is written (`post::files`).
pub fn write_cix(params: &Value, run: Run, read: tooling::Read, write: Write) -> Result<Value, String> {
    let post = post::by_id(params["post"].as_str().unwrap_or(""), params)?;
    let post = post.as_ref();
    carve::reset();
    let (mut tools, source) = tooling::resolve(params, &mut *read)?;
    // the named bits' sizes from a CamCraft library, when one is given
    let from_library = params["camtools_file"].as_str().unwrap_or("").trim().to_string();
    let library_note = if from_library.is_empty() {
        None
    } else {
        // the export below must never land on the library the shop keeps its real lengths in
        if params["camcraft_tools"].as_bool().unwrap_or(false) && from_library.eq_ignore_ascii_case(camcraft::FILE) {
            return Err(format!(
                "Save CamCraft tool library would overwrite {from_library}: turn it off, or give your own library another name"
            ));
        }
        let bytes = read(&from_library)?.ok_or_else(|| {
            format!("{from_library} was not read: put it in the output folder, and allow the plugin to read that folder")
        })?;
        Some(camcraft::import(&bytes, &from_library, &gcode::Opts::from_options(params)?, &mut tools)?)
    };
    // slots are checked against, and relieved for, the router that cuts them
    let mut params = params.clone();
    params["router_dia"] = json!(tools.router_dia);
    // the offcuts on the rack, only when asked: a read the folder does not allow ends the run
    if let Some(o) = params.as_object_mut() {
        o.remove("offcuts_list");
    }
    if params["use_offcuts"].as_bool().unwrap_or(false) && params["layout"].as_str().unwrap_or("sheets") == "sheets" {
        let file = params["offcut_file"].as_str().map(str::trim).filter(|f| !f.is_empty()).unwrap_or(offcut::FILE).to_string();
        let bytes = read(&file)?.ok_or_else(|| {
            format!("{file} was not read: put it in the output folder, and allow the plugin to read that folder")
        })?;
        let list = offcut::parse(&bytes, &file, params["units"] != "mm")?;
        params["offcuts_list"] = list.iter().map(offcut::Offcut::to_json).collect();
    }
    let params = &params;
    // the cut paths drawn as solids: the sheets' programs are then made with each kind of cut
    // named, kept for the picture, and written to the machine's files without the names
    let show = params["show_paths"].as_bool().unwrap_or(false);
    let draw = show
        && params["layout"].as_str().unwrap_or("sheets") == "sheets"
        && !saw::wanted(params)
        && matches!(post.id(), "gcode" | "biesse-cix");
    let marked: Box<dyn post::Post> = match post.id() {
        "gcode" => Box::new(gcode::GCode(gcode::Opts { marks: true, ..gcode::Opts::from_options(params)? })),
        id => post::by_id(id, params)?,
    };
    let marked_tools = tooling::Tooling { marks: true, ..tools.clone() };
    let mut wanted = view::Wanted {
        sheet: params["show_sheet"].as_u64().unwrap_or(0),
        post: post.id(),
        tools: tools.clone(),
        programs: Vec::new(),
        kept: 0,
        parts: Vec::new(),
        stock: [0.0, 0.0],
    };
    // the job's name, put on the front of every file
    let job = params["job"].as_str().unwrap_or("").trim();
    let prefix = if job.is_empty() { String::new() } else { format!("{}_", cix::file_stem(job)) };
    let mut files = if draw {
        post::files(params, &mut *run, marked.as_ref(), &marked_tools, &source, Some(&mut wanted), &prefix)?
    } else {
        post::files(params, &mut *run, post, &tools, &source, None, &prefix)?
    };
    if carve::gave_up() {
        return Err(carve::TOO_BIG.into());
    }
    // a picture that cannot be drawn is noted in the report and never costs the machine files
    let picture = show.then(|| {
        view::show(&wanted, params, run).unwrap_or_else(|e| view::Picture::none(&e))
    });
    if let (Some(p), Some((_, report))) = (&picture, files.iter_mut().find(|f| f.0 == "report.txt")) {
        report.extend_from_slice(format!("\n{}", p.message).as_bytes());
    }
    if let (Some(note), Some((_, report))) = (&library_note, files.iter_mut().find(|f| f.0 == "report.txt")) {
        report.extend_from_slice(format!("\n{note}").as_bytes());
    }
    // the same tools for CamCraft, kept beside the tooling file under one name whatever the job
    let library = if params["camcraft_tools"].as_bool().unwrap_or(false) {
        let (text, note) = camcraft::library(&tools, &gcode::Opts::from_options(params)?, (post.id() == "gcode").then_some(1));
        if let Some((_, report)) = files.iter_mut().find(|f| f.0 == "report.txt") {
            report.extend_from_slice(format!("\n{note}").as_bytes());
        }
        Some(text)
    } else {
        None
    };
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
    if let Some(text) = library {
        written.push((camcraft::FILE.to_string(), text.into_bytes()));
    }
    // SolidCraft ends the whole run on a bigger file, with no word of which or why
    if let Some((name, bytes)) = written.iter().find(|f| f.1.len() > FILE_MOST) {
        let mb = bytes.len() as f64 / 1_048_576.0;
        return Err(format!(
            "Nothing written: {name} would be {mb:.1} MB and SolidCraft lets a plugin write 1 MB to a file. \
             Write fewer boards at a time (Name contains); for V-carved lettering, use smaller letters or a shorter word."
        ));
    }
    let mut names = Vec::new();
    for (name, bytes) in &written {
        write(name, bytes).map_err(|e| format!("could not write {name}: {e}"))?;
        names.push(name.clone());
    }
    let programs = post.ext().map_or(0, |ext| names.iter().filter(|n| n.ends_with(&format!(".{ext}"))).count());
    // sheets with no program are the first thing to know
    let empty = written.iter().filter(|f| f.0.ends_with("report.txt")).flat_map(|f| String::from_utf8_lossy(&f.1).lines().filter(|l| l.trim_start().starts_with(post::NO_PROGRAM)).map(|_| ()).collect::<Vec<_>>()).count();
    let mut message = if zipped {
        format!("wrote {} to the output folder", names[0])
    } else {
        format!(
            "wrote {programs} {} files and {} others to the output folder; read {prefix}report.txt first",
            post.ext().unwrap_or("program").to_uppercase(),
            names.len() - programs
        )
    };
    if empty > 0 {
        message = format!("{empty} NO PROGRAM (nothing could be cut): {message}");
    }
    // what was not checked is said in the message too, so silence never reads as a pass
    let unchecked = written.iter().filter(|f| f.0.ends_with("report.txt")).find_map(|f| {
        String::from_utf8_lossy(&f.1).lines().find(|l| l.starts_with(safety::HEAD) && l.contains("NOT DONE")).map(String::from)
    });
    if let Some(line) = unchecked {
        let n = line.split_whitespace().nth(2).and_then(|n| n.parse::<u32>().ok());
        message = match n {
            Some(n) => format!("{message}. {n} safety check{} NOT DONE (see report.txt)", if n == 1 { "" } else { "s" }),
            None => format!("{message}. Safety checks NOT DONE (see report.txt)"),
        };
    }
    // more tools than the machine holds: a warning, said up front
    let short = written.iter().filter(|f| f.0.ends_with("report.txt")).find_map(|f| {
        String::from_utf8_lossy(&f.1).lines().find(|l| l.starts_with(safety::SHORT)).map(String::from)
    });
    if let Some(line) = short {
        message = format!("{line}. {message}");
    }
    if params[setup::FROM].is_string() {
        message = format!("{message}. {} from the machine setup", setup::router_line(&tools));
    }
    let Some(picture) = picture else {
        return Ok(json!({"written": names, "message": message}));
    };
    for (name, bytes) in &picture.files {
        write(name, bytes).map_err(|e| format!("could not write {name}: {e}"))?;
        names.push(name.clone());
    }
    message = format!("{message}. {}", picture.message);
    Ok(json!({"written": names, "message": message, "cut_path_notes": picture.notes}))
}

/// The biggest file SolidCraft lets a plugin write.
const FILE_MOST: usize = 1_048_576;

/// The entry point both the wasm guest and the tests call.
pub fn execute(entry: &str, params: &Value, run: Run) -> Result<Value, String> {
    match entry {
        "panels" => panels(params, run),
        "flatten" => flatten(params, run),
        "nest" => nest::entry(params, run),
        "nest-model" => model::entry(params, run),
        "section" => section::entry(params, run),
        "cix" => Err("`cix` writes files: call write_cix".into()),
        "paths" => Err("`paths` reads files: call view::insert".into()),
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
    fn show_paths_writes_the_same_files_and_the_solids_go_in_on_their_own_run() {
        let mesh = kerf::tests::bowed_door();
        for post in ["gcode", "biesse-cix"] {
            let job = |show: bool| {
                let mut inserted = Vec::new();
                let mut run = |cmd: &str, a: Value| -> Result<Value, String> {
                    match cmd {
                        "inspect.measure" => Ok(json!({"bodies": [{"name": "Front", "material": "Ply",
                            "bbox": {"min": [0, 0, 0], "max": [600, 60, 700]}}]})),
                        "component.list" => Ok(Value::Null),
                        "model.mesh" => Ok(mesh.clone()),
                        "file.insert_mesh" => {
                            inserted.push(a);
                            Ok(json!({}))
                        }
                        other => Err(format!("unexpected {other}")),
                    }
                };
                let p = json!({"router_tool": "R1", "review": "critical_only", "post": post, "worklist": "none",
                    "kerf_bend": true, "show_paths": show});
                let mut files = Vec::new();
                let out = write_cix(&p, &mut run, &mut |_| Ok(None), &mut |n, b| {
                    files.push((n.to_string(), b.to_vec()));
                    Ok(())
                })
                .unwrap();
                (out, files, inserted)
            };
            let (_, plain, none) = job(false);
            let (out, shown, mut inserted) = job(true);
            // nothing is inserted in the run that writes: its files are not in the folder yet
            assert!(none.is_empty() && inserted.is_empty(), "{out}");
            let mut read = |name: &str| Ok(shown.iter().find(|f| f.0 == name).map(|f| f.1.clone()));
            let mut run = |cmd: &str, a: Value| -> Result<Value, String> {
                if cmd == "inspect.measure" {
                    return Ok(json!({"bodies": [{"name": "Front"}]}));
                }
                assert_eq!(cmd, "file.insert_mesh");
                inserted.push(a);
                Ok(json!({}))
            };
            view::insert(&mut run, &mut read).unwrap();
            // a second run would draw over the first
            let mut again = |_: &str, _: Value| Ok(json!({"bodies": [{"name": "TOOLPATH S01 board"}]}));
            assert!(view::insert(&mut again, &mut read).unwrap_err().contains("delete the TOOLPATH components"));
            assert!(view::insert(&mut run, &mut |_| Ok(None)).unwrap_err().contains("Show cut paths ticked"));
            assert_eq!(inserted.len(), 1, "{out}");
            assert_eq!(inserted[0]["path"], "grant:output/cutwork_cut_paths.glb");
            assert_eq!(inserted[0]["up"], "z");
            // the machine's files are what they are without the picture, which is written after them
            // (the report alone also says where the picture went)
            for (a, b) in plain.iter().zip(&shown) {
                assert_eq!(a.0, b.0);
                assert!(a.1 == b.1 || (a.0 == "report.txt" && b.1.starts_with(&a.1)), "{post} {}", a.0);
            }
            assert_eq!(shown.len(), plain.len() + 2);
            assert!(shown.iter().all(|f| !String::from_utf8_lossy(&f.1).contains("#CUT ") || f.0.ends_with(".glb")));
            assert!(shown.iter().any(|f| f.0 == "report.txt" && String::from_utf8_lossy(&f.1).contains("cut paths of sheet 1")));
        }
    }

    #[test]
    fn a_picture_that_cannot_be_drawn_is_noted_and_the_machine_files_still_written() {
        let mesh = kerf::tests::bowed_door();
        let mut meshed = false;
        let mut run = |cmd: &str, a: Value| -> Result<Value, String> {
            match cmd {
                // the picture's own measure, after the parts are read, fails
                "inspect.measure" if meshed && a["names_only"] != true && a["bodies"].is_array() => Err("inspect.measure: no body".into()),
                "inspect.measure" => Ok(json!({"bodies": [{"name": "Front", "material": "Ply", "bbox": {"min": [0, 0, 0], "max": [600, 60, 700]}}]})),
                "component.list" => Ok(Value::Null),
                "model.mesh" => {
                    meshed = true;
                    Ok(mesh.clone())
                }
                other => Err(format!("unexpected {other}")),
            }
        };
        let p = json!({"router_tool": "R1", "review": "critical_only", "post": "gcode", "gcode_bit_change": "measures", "worklist": "none", "kerf_bend": true, "show_paths": true});
        let mut files = Vec::new();
        let out = write_cix(&p, &mut run, &mut |_| Ok(None), &mut |n, b| {
            files.push((n.to_string(), String::from_utf8_lossy(b).into_owned()));
            Ok(())
        })
        .unwrap();
        assert!(files.iter().any(|f| f.0.ends_with(".nc")), "{out}");
        assert!(files.iter().all(|f| !f.0.ends_with(".glb")));
        assert!(files.iter().any(|f| f.0 == "report.txt" && f.1.contains("cut paths not drawn: inspect.measure: no body")), "{out}");
    }

    /// One bent door (radius 1500 round 600, 700 high, 19 thick) written by `post`.
    fn bent_job(material: &str, more: Value) -> Result<Vec<(String, String)>, String> {
        let door = kerf::tests::bowed_door();
        let mut run = |cmd: &str, _: Value| -> Result<Value, String> {
            match cmd {
                "inspect.measure" => Ok(json!({"bodies": [{"name": "Front", "material": material,
                    "bbox": {"min": [0, 0, 0], "max": [600, 60, 700]}}]})),
                "component.list" => Ok(Value::Null),
                "model.mesh" => Ok(door.clone()),
                other => Err(format!("unexpected {other}")),
            }
        };
        let mut p = json!({"router_tool": "R1", "review": "critical_only", "post": "biesse-cix", "worklist": "none"});
        for (k, v) in more.as_object().unwrap() {
            p[k] = v.clone();
        }
        let mut files = Vec::new();
        write_cix(&p, &mut run, &mut |_| Ok(None), &mut |n, b| {
            files.push((n.to_string(), String::from_utf8_lossy(b).into_owned()));
            Ok(())
        })?;
        Ok(files)
    }

    fn file<'a>(files: &'a [(String, String)], end: &str) -> &'a str {
        &files.iter().find(|f| f.0.ends_with(end)).unwrap_or_else(|| panic!("no {end}")).1
    }

    #[test]
    fn a_bent_part_is_left_out_unless_kerfs_are_asked_for() {
        assert!(bent_job("MDF", json!({})).unwrap_err().contains("no panels"));
        // sawn: a blade cut per kerf, 16 deep, before the outline
        let files = bent_job("MDF", json!({"kerf_bend": true, "saw_tool": "SAW4", "spacing": 45})).unwrap();
        let (cix, report) = (file(&files, ".cix"), file(&files, "report.txt"));
        assert_eq!(cix.matches("NAME=CUT_GEO").count(), 24, "{cix}");
        assert!(report.contains("KERF BEND  Front: 24 kerfs 4 wide, 16 deep (3 left), 25 apart"), "{report}");
        assert!(report.contains("scrap") && !report.contains("grain runs along") && !report.contains("BENT PART"), "{report}");
        assert!(file(&files, "labels.html").contains("Kerf bend R"));
        assert_eq!(file(&files, "nest_sheets.html").matches("class=\"kerf\"").count(), 24, "each kerf is drawn on its sheet");
        // routed with a 4 mm router, in G-code with the only router that wide
        let files = bent_job("MDF", json!({"kerf_bend": true, "groove_tools": "R4:4"})).unwrap();
        assert!(file(&files, ".cix").matches("\"R4\"").count() >= 24);
        let files = bent_job("MDF", json!({"kerf_bend": true, "post": "gcode", "router_dia": 4})).unwrap();
        assert!(!file(&files, "report.txt").contains("NOT CUT"));
    }

    #[test]
    fn kerfs_no_tool_fits_and_a_grain_that_splits_stop_for_review() {
        let err = bent_job("Red oak", json!({"kerf_bend": true, "review": "acknowledge"})).unwrap_err();
        assert_eq!(err.matches("NOT CUT").count(), 1, "said once for all the kerfs: {err}");
        assert!(err.contains("its bending kerfs") && err.contains("grain runs along the kerfs"), "{err}");
        let err = bent_job("MDF", json!({"kerf_bend": true, "kerf_bend_min_radius": 2000, "review": "acknowledge"})).unwrap_err();
        assert!(err.contains("no panels") || err.contains("tighter"), "{err}");
    }

    /// A cabinet side (876.3 x 600 x 19) with a 6.35 back groove 12 from the back, a rabbet 10 wide
    /// along the front and a 19 mm dado, all running out of its edges, written by `post`.
    fn edge_cuts_job(more: Value) -> Result<Vec<(String, String)>, String> {
        let side = geom::tests::blocks(
            &[0.0, 400.0, 419.0, 876.3], &[0.0, 12.0, 18.35, 590.0, 600.0], &[0.0, 9.5, 13.0, 19.0],
            |x, y, z| !((y > 12.0 && y < 18.35 && z > 9.5) || (y > 590.0 && z > 9.5) || (x > 400.0 && x < 419.0 && z > 13.0)),
        );
        let mut run = |cmd: &str, _: Value| -> Result<Value, String> {
            match cmd {
                "inspect.measure" => Ok(json!({"bodies": [{"name": "Side", "material": "Ply",
                    "bbox": {"min": [0, 0, 0], "max": [876.3, 600, 19]}}]})),
                "model.mesh" => Ok(side.clone()),
                other => Err(format!("unexpected {other}")),
            }
        };
        let mut params = json!({"layout": "panels", "paperwork": false, "worklist": "none"});
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let mut files = Vec::new();
        write_cix(&params, &mut run, &mut |_| Err("none".into()), &mut |name, bytes| {
            files.push((name.to_string(), String::from_utf8_lossy(bytes).into_owned()));
            Ok(())
        })?;
        Ok(files)
    }

    #[test]
    fn a_camcraft_library_gives_the_routers_size() {
        let lib = serde_json::to_vec(&json!({"format": "camcraft-tools", "version": 1, "tools": [
            {"name": "BIG", "definition": {"kind": "end_mill", "diameter": 19.05}}
        ]}))
        .unwrap();
        // the form's 12.7 would pass the spacing check; the library's 19.05 does not
        let form = json!({"router_dia": 12.7, "router_tool": "BIG", "camtools_file": "shop.camtools"});
        let (out, wrote) = cix_run_with(form.clone(), "shop.camtools", Some(lib.clone()));
        let e = out.unwrap_err();
        assert!(e.contains("narrower than the 19.05 mm router"), "{e}");
        assert!(wrote.is_empty());
        let (out, wrote) = cix_run_with(form, "shop.camtools", None);
        assert!(out.unwrap_err().contains("was not read") && wrote.is_empty());
        let own = json!({"camtools_file": "Cutwork.camtools", "camcraft_tools": true});
        assert!(cix_run_with(own, camcraft::FILE, Some(lib)).0.unwrap_err().contains("would overwrite"));
    }

    #[test]
    fn the_camcraft_library_is_written_only_when_asked() {
        let plain = edge_cuts_job(json!({"post": "gcode", "router_dia": 6.35})).unwrap();
        assert!(!plain.iter().any(|f| f.0.ends_with(".camtools")));
        let files = edge_cuts_job(json!({"post": "gcode", "router_dia": 6.35, "job": "Kitchen", "camcraft_tools": true})).unwrap();
        let library = &files.iter().find(|f| f.0 == "cutwork.camtools").unwrap().1;
        assert!(library.contains("\"Router 6.35 mm - SET LENGTHS\"") && library.contains("\"number\": 1"), "{library}");
        assert!(files.iter().find(|f| f.0.ends_with("report.txt")).unwrap().1.contains("CamCraft tool library"));
    }

    /// A 300 x 100 x 12 drawer side with a 6 mm notch 20 into one end, written by `post`.
    fn notched_job(more: Value) -> (Value, Vec<(String, String)>) {
        let side = geom::tests::blocks(&[0.0, 280.0, 300.0], &[0.0, 47.0, 53.0, 100.0], &[0.0, 12.0],
            |x, y, _| !(x > 280.0 && y > 47.0 && y < 53.0));
        let mut run = |cmd: &str, _: Value| -> Result<Value, String> {
            match cmd {
                "inspect.measure" => Ok(json!({"bodies": [{"name": "Drawer Left", "material": "Ply",
                    "bbox": {"min": [0, 0, 0], "max": [300, 100, 12]}}]})),
                "model.mesh" => Ok(side.clone()),
                other => Err(format!("unexpected {other}")),
            }
        };
        let mut params = json!({"review": "critical_only", "worklist": "none"});
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let mut files = Vec::new();
        let out = write_cix(&params, &mut run, &mut |_| Err("none".into()), &mut |name, bytes| {
            files.push((name.to_string(), String::from_utf8_lossy(bytes).into_owned()));
            Ok(())
        })
        .unwrap();
        (out, files)
    }

    #[test]
    fn a_sheet_with_nothing_cut_gets_no_program() {
        let (out, files) = notched_job(json!({"post": "gcode"}));
        assert!(!files.iter().any(|f| f.0.ends_with(".nc")), "{files:?}");
        assert!(out["message"].as_str().unwrap().starts_with("1 NO PROGRAM"), "{out}");
        assert!(file(&files, "report.txt").contains("1 of 1 parts are NOT CUT OUT: Drawer Left"));
        assert!(file(&files, "nest_sheets.html").contains("NO PROGRAM: nothing on this sheet is cut"));
        assert!(file(&files, "labels.html").contains("NO PROGRAM") || file(&files, "labels.html").contains("NOT CUT OUT"));
        // a router that fits the notch cuts it and writes the program
        let (_, files) = notched_job(json!({"post": "gcode", "router_dia": 4}));
        assert!(files.iter().any(|f| f.0.ends_with(".nc")));
        assert!(!file(&files, "report.txt").contains("NOT CUT OUT"));
    }

    #[test]
    fn nest_sheets_and_report_give_a_cut_time() {
        for (post, more, at) in [
            ("gcode", json!({"router_dia": 6.35}), "at the program's feeds"),
            ("biesse-cix", json!({"groove_tools": "T6:6.35", "time_feed": 8000}), "at an assumed 8000 mm/min"),
        ] {
            let mut params = json!({"post": post, "layout": "sheets", "paperwork": true});
            params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            let files = edge_cuts_job(params.clone()).or_else(|e| {
                // the review's warnings are passed with the code it names
                let code = e.split("review_code").nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_alphanumeric()).find(|w| !w.is_empty())).unwrap_or("").to_string();
                params["review_code"] = code.into();
                params["review"] = "critical_only".into();
                edge_cuts_job(params.clone())
            }).unwrap();
            let text = |name: &str| files.iter().find(|f| f.0.ends_with(name)).unwrap().1.clone();
            assert!(text("nest_sheets.html").contains("Cut time about "), "{post}");
            assert!(text("nest_sheets.html").contains(at), "{post}");
            assert!(text("report.txt").contains(&format!("for all sheets, {at}")), "{post}");
        }
    }

    #[test]
    fn cuts_that_run_out_of_an_edge_reach_the_g_code_where_they_are() {
        let files = edge_cuts_job(json!({"post": "gcode", "router_dia": 6.35})).unwrap();
        let nc = &files.iter().find(|f| f.0.ends_with(".nc")).unwrap().1;
        // turned groove side up: the groove is 581.65..588 across, 9.5 deep, end to end
        assert!(nc.contains("G0 X876.3 Y584.825\n"), "{nc}");
        assert!(nc.contains("G1 Z-9.5 F600\nG1 X876.3 Y584.825 F2500"), "{nc}");
        // the rabbet's wall is at 10: the router's centre stops 3.175 short of it
        assert!(nc.contains("Y6.825\n") && !nc.contains("Y7") && !nc.contains("Y8."), "{nc}");
        // the dado is 457.3..476.3 along, 6 deep, right across
        assert!(nc.contains("X460.475 Y0") && nc.contains("X473.125 Y600") && nc.contains("G1 Z-6 F600"), "{nc}");
        assert!(files.iter().any(|f| f.1.contains("clear: no critical problems or warnings")));
    }

    #[test]
    fn cuts_that_run_out_of_an_edge_reach_the_cix_where_they_are() {
        let files = edge_cuts_job(json!({"post": "biesse-cix", "groove_tools": "T6:6.35"})).unwrap();
        let cix = files.iter().find(|f| f.0.ends_with(".cix")).unwrap().1.replace("\r\n", "\n");
        let starts: Vec<(f64, f64)> = (cix.split("NAME=START_POINT").skip(1))
            .map(|m| {
                let v = |k: &str| m.split(k).nth(1).unwrap().lines().next().unwrap().parse().unwrap();
                (v("NAME=X,VALUE="), v("NAME=Y,VALUE="))
            })
            .collect();
        // the rabbet 10 wide with the 12.7 router hanging over the edge, the groove with its own
        // router (first, as a smaller bit's grooves are), the dado in two passes
        assert_eq!(starts, vec![(876.3, 584.825), (876.3, 3.65), (469.95, 0.0), (463.65, 0.0)]);
        assert_eq!(cix.matches("TNM,VALUE=\"T6\"").count(), 1);
    }

    #[test]
    fn a_groove_no_router_fits_must_be_read_before_anything_is_written() {
        let err = edge_cuts_job(json!({"post": "gcode"})).unwrap_err();
        assert!(err.contains("Nothing written: 1 warning") && err.contains("groove 6.35 wide"), "{err}");
        let code = err.split("review code ").nth(1).unwrap()[..6].to_string();
        let files = edge_cuts_job(json!({"post": "gcode", "review_code": code})).unwrap();
        assert!(files.iter().any(|f| f.0.ends_with(".nc")));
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
    fn flatten_lays_each_panel_flat_and_reports_a_bad_mesh() {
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
        let out = execute("flatten", &json!({"match": ""}), &mut run).unwrap();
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
        let out = execute("flatten", &json!({"match": "Side"}), &mut run).unwrap();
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
        let p = body_placings(&list);
        assert_eq!(p["Base Side L"], vec![([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], [0.0; 3])]);
        // local x runs along world -y
        assert_eq!(role::turned(&p["Return Side L"][0].0, [1.0, 0.0, 0.0]), [0.0, -1.0, 0.0]);
        assert_eq!(p["Return Side L"][0].1, [2290.0, -995.0, 0.0]);
        // a component placed twice has a placing each
        assert_eq!(p["Twice"].len(), 2);
    }

    #[test]
    fn a_board_placed_turned_two_ways_takes_the_placing_its_box_fits() {
        const ONE: role::Turn = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        // a side 18 × 500 × 700 at the component's origin; the copy turned half round about z
        // and moved 2000 along x, so it lies from (1982, -500) to (2000, 0)
        let mesh = json!({"positions": [[0, 0, 0], [18, 500, 700]]});
        let half: role::Turn = [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]];
        let two = vec![(ONE, [0.0; 3]), (half, [2000.0, 0.0, 0.0])];
        let copy = ([1982.0, -500.0, 0.0], [2000.0, 0.0, 700.0]);
        assert_eq!(turn_of(Some(&two), &mesh, Some(copy)).known(), Some(&half));
        assert_eq!(turn_of(Some(&two), &mesh, Some(([0.0; 3], [18.0, 500.0, 700.0]))).known(), Some(&ONE));
        // its box fits neither, or there is no box: not told
        assert!(matches!(turn_of(Some(&two), &mesh, Some(([5.0; 3], [9.0; 3]))), Turned::Several));
        assert!(matches!(turn_of(Some(&two), &mesh, None), Turned::Several));
        // placings all turned the same way need no box; none at all is unknown
        let moved = vec![(half, [0.0; 3]), (half, [3000.0, 0.0, 0.0])];
        assert_eq!(turn_of(Some(&moved), &mesh, None).known(), Some(&half));
        assert!(matches!(turn_of(None, &mesh, None), Turned::Unknown));
    }

    #[test]
    fn a_placing_is_named_by_its_first_component_not_placed_first() {
        let named = |name: &str, definition: &str| Named { name: name.into(), definition: definition.into() };
        assert_eq!(named("Base Side L", "Base Side L").placing(), "");
        assert_eq!(named("Base Side L (Base:2)", "Base Side L").placing(), "Base:2");
        assert_eq!(named("Base Door L (Base:2/Base Door L:1)", "Base Door L").placing(), "Base:2");
        assert_eq!(named("Base Shelf (Base:1/Shelf:2)", "Base Shelf").placing(), "Base:1/Shelf:2");
        assert_eq!(named("Base Side L (Base:11)", "Base Side L").suffix(), " (Base:11)");
        // a cabinet's own placing first, then the placings it is inside, then the rest
        assert_eq!(nearness("Base:2", "Base:2"), 0);
        assert!(nearness("Base:2/Shelf:2", "Base:2") < nearness("Base:2/Shelf:2", ""));
        assert!(nearness("Base:2", "") < nearness("Base:2", "Base:3"));
        assert_eq!(nearness("", "Base:2"), usize::MAX);
    }

    /// A box's mesh, as `model.mesh` gives it.
    fn box_mesh(lo: [f64; 3], hi: [f64; 3]) -> Value {
        let at = |i: usize, far: bool| if far { hi[i] } else { lo[i] };
        let corners: Vec<Value> = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0), (0, 0, 1), (1, 0, 1), (1, 1, 1), (0, 1, 1)]
            .iter()
            .map(|&(x, y, z)| json!([at(0, x == 1), at(1, y == 1), at(2, z == 1)]))
            .collect();
        json!({"positions": corners, "triangles": [[0,1,5],[0,5,4],[1,2,6],[1,6,5],[2,3,7],[2,7,6],[3,0,4],[3,4,7],
                                                   [0,3,2],[0,2,1],[4,5,6],[4,6,7]]})
    }

    /// A cabinet (a side and a back, 18 and 6 thick, its front toward +y) and its copy pasted with
    /// Paste (Instance) 1000 along x, or with `half_round` turned half round about z and moved 2000
    /// along x (its front toward -y), with a hinge in the copy's door. Like SolidCraft, the app
    /// meshes a body only by its definition and answers any other name with "unknown body". Every
    /// command goes into `sent`.
    fn two_cabinets(sent: &mut Vec<(String, Value)>, half_round: bool) -> impl FnMut(&str, Value) -> Result<Value, String> + '_ {
        let local = |definition: &str| match definition {
            "Base Side L" => Some(([0.0, 0.0, 0.0], [18.0, 500.0, 700.0])),
            "Base Back" => Some(([18.0, 0.0, 0.0], [582.0, 6.0, 700.0])),
            _ => None,
        };
        move |command: &str, args: Value| {
            sent.push((command.to_string(), args.clone()));
            match command {
                "inspect.measure" if args["names_only"] == true => Ok(json!({"bodies": [
                    {"name": "Base Side L", "definition": "Base Side L"},
                    {"name": "Base Back", "definition": "Base Back"},
                    {"name": "Base Side L (Base:2)", "definition": "Base Side L"},
                    {"name": "Base Back (Base:2)", "definition": "Base Back"},
                    {"name": "HW hinge (Base:2/Base Door L:1/HW hinge:2)", "definition": "HW hinge"}]})),
                "inspect.measure" => {
                    let bodies: Vec<Value> = (args["bodies"].as_array().unwrap().iter().map(|n| {
                        let name = n.as_str().unwrap();
                        let copy = name.ends_with(" (Base:2)");
                        let (lo, hi) = local(name.trim_end_matches(" (Base:2)")).expect("only panels are measured");
                        let (lo, hi) = match (copy, half_round) {
                            (false, _) => (lo, hi),
                            (true, false) => ([lo[0] + 1000.0, lo[1], lo[2]], [hi[0] + 1000.0, hi[1], hi[2]]),
                            (true, true) => ([2000.0 - hi[0], -hi[1], lo[2]], [2000.0 - lo[0], -lo[1], hi[2]]),
                        };
                        json!({"name": name, "material": "Birch plywood", "bbox": {"min": lo, "max": hi}})
                    }))
                    .collect();
                    Ok(json!({"bodies": bodies}))
                }
                "model.mesh" => match args["body"].as_str().and_then(local) {
                    Some((lo, hi)) => Ok(box_mesh(lo, hi)),
                    None => Err("invalid parameters for model.mesh: unknown body".to_string()),
                },
                "component.list" => Ok(json!({"components": [
                    {"id": 0, "bodies": [], "occurrences": []},
                    {"id": 1, "bodies": ["Base Side L", "Base Back"], "occurrences": [
                        {"id": 2, "parent": 0},
                        {"id": 3, "parent": 0, "transform": if half_round {
                            json!([[-1.0, 0.0, 0.0, 0.0], [0.0, -1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [2000.0, 0.0, 0.0, 1.0]])
                        } else {
                            json!([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [1000.0, 0.0, 0.0, 1.0]])
                        }}]},
                    {"id": 4, "bodies": ["HW hinge"], "occurrences": [{"id": 5, "parent": 1}, {"id": 6, "parent": 1}]}]})),
                // the side's outer face, as the definition (the first placing) has it
                "model.faces" => Ok(json!({"faces": [{"index": 1, "surface_type": "plane", "plane_normal": [-1.0, 0.0, 0.0]}]})),
                _ => Ok(json!({})),
            }
        }
    }

    /// Whether a command named a body by a placing's own name where the app knows only
    /// definitions, or named the hardware at all.
    fn a_command_would_fail(sent: &[(String, Value)]) -> bool {
        sent.iter().any(|(c, a)| match c.as_str() {
            "model.mesh" | "model.faces" => a["body"].as_str().is_some_and(|b| b.contains(" (")),
            "solid.move" => a["bodies"].to_string().contains(" ("),
            _ => a.to_string().contains("HW hinge"),
        })
    }

    /// A Millwork Surfaces cladding on a wall along x (its frame: x along, z up, y out): a
    /// backer, two panels taller than wide, a slat, a wave slat sloped on its face, two Star Zero
    /// inserts and a rib; and a component "Odd" whose `Odd Rail` is named like a cladding's part
    /// but has no cladding record. `material` is the cladding's parts' material.
    fn cladding<'a>(sent: &'a mut Vec<(String, Value)>, material: &'static str) -> impl FnMut(&str, Value) -> Result<Value, String> + 'a {
        let boxes = |name: &str| match name {
            "Cladding 1 Backer" => Some(([0.0, -19.05, 0.0], [1200.0, 0.0, 2400.0])),
            "Cladding 1 Panel" => Some(([0.0, -38.1, 0.0], [600.0, -19.05, 1500.0])),
            "Cladding 1 Panel (2)" => Some(([600.0, -38.1, 0.0], [1200.0, -19.05, 1500.0])),
            "Cladding 1 Slat" => Some(([0.0, -38.1, 1500.0], [1200.0, -19.05, 1550.0])),
            "Odd Rail" => Some(([0.0, 0.0, 0.0], [700.0, 18.0, 100.0])),
            _ => None,
        };
        // a Star Zero clip behind the middle of each panel, 3/4 up: 1 in round, 0.51 in into the wall
        let star = |x: f64| ([x - 12.7, -19.05, 750.0 - 12.7], [x + 12.7, -19.05 + 12.954, 750.0 + 12.7]);
        move |command: &str, args: Value| {
            sent.push((command.to_string(), args.clone()));
            match command {
                "inspect.measure" if args["names_only"] == true => {
                    let names = ["Cladding 1 Backer", "Cladding 1 Panel", "Cladding 1 Panel (2)", "Cladding 1 Slat",
                        "Cladding 1 Wave slat", "Cladding 1 Star Zero", "Cladding 1 Star Zero (2)", "Cladding 1 Rib", "Odd Rail"];
                    Ok(json!({"bodies": names.iter().map(|n| json!({"name": n})).collect::<Vec<_>>()}))
                }
                "inspect.measure" => {
                    let bodies: Vec<Value> = (args["bodies"].as_array().unwrap().iter().map(|n| {
                        let (lo, hi) = match n.as_str().unwrap() {
                            "Cladding 1 Star Zero" => star(300.0),
                            "Cladding 1 Star Zero (2)" => star(900.0),
                            other => boxes(other).unwrap_or(([0.0; 3], [100.0, 20.0, 1000.0])),
                        };
                        let m = if n.as_str().unwrap().starts_with("Odd") { "Birch plywood" } else { material };
                        json!({"name": n, "material": m, "bbox": {"min": lo, "max": hi}})
                    }))
                    .collect();
                    Ok(json!({"bodies": bodies}))
                }
                "model.mesh" => {
                    let name = args["body"].as_str().unwrap();
                    assert!(!name.contains("Star Zero") && !name.contains("Rib"), "{name} is meshed");
                    match boxes(name) {
                        Some((lo, hi)) => Ok(box_mesh(lo, hi)),
                        // the wave slat: 100 wide, 1000 up, 20 deep at one edge and 0 at the other
                        None => Ok(json!({"positions": [[0,0,0],[100,0,0],[100,0,1000],[0,0,1000],[0,20,0],[0,20,1000]],
                            "triangles": [[0,1,2],[0,2,3],[0,4,1],[3,2,5],[1,5,2],[1,4,5],[0,3,5],[0,5,4]]})),
                    }
                }
                "component.list" => Ok(json!({"components": [
                    {"id": 0, "name": "wall", "bodies": [], "occurrences": []},
                    {"id": 1, "name": "Cladding 1", "bodies": ["Cladding 1 Backer", "Cladding 1 Panel", "Cladding 1 Panel (2)",
                        "Cladding 1 Slat", "Cladding 1 Wave slat", "Cladding 1 Star Zero", "Cladding 1 Star Zero (2)", "Cladding 1 Rib"],
                     "occurrences": [{"id": 2, "parent": 0}]},
                    {"id": 3, "name": "Odd", "bodies": ["Odd Rail"], "occurrences": [{"id": 4, "parent": 0}]}]})),
                "component.metadata" => Ok(if args["component"] == "Cladding 1" {
                    json!({"metadata": {"plugin.surfaces": {"spec": 1}}})
                } else {
                    json!({"metadata": {}})
                }),
                _ => Ok(json!({})),
            }
        }
    }

    #[test]
    fn a_claddings_panels_lay_flat_with_their_grain_up_the_wall() {
        let mut sent = Vec::new();
        let out = execute("flatten", &json!({"match": ""}), &mut cladding(&mut sent, "Walnut veneer MDF")).unwrap();
        let by = |n: &str| out["panels"].as_array().unwrap().iter().find(|p| p["name"] == n).cloned().unwrap_or(Value::Null);
        let names: Vec<&str> = out["panels"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Cladding 1 Backer", "Cladding 1 Panel", "Cladding 1 Panel (2)", "Odd Rail"]);
        // a panel 600 wide and 1500 up the wall: its long side (x) is up the wall, and so is its grain
        let panel = by("Cladding 1 Panel (2)");
        assert_eq!(panel["size"], json!([1500.0, 600.0]));
        assert_eq!((panel["grain"].clone(), panel["no_turn"].clone()), (json!("x"), json!(true)));
        assert_eq!(panel["banding"]["cabinet"], "Cladding 1");
        assert_eq!(panel["banding"]["part"], "Panel (2)");
        assert_eq!(panel["material"], "Walnut veneer MDF");
        // no clip holes: Star Zero bores belong to the Joinery plugin
        for p in ["Cladding 1 Panel", "Cladding 1 Panel (2)", "Cladding 1 Backer"] {
            assert!(by(p)["ops"].as_array().unwrap().is_empty(), "{p}: {:?}", by(p)["ops"]);
        }
        // a component with a part named like a cladding's but no record is no cladding
        assert!(by("Odd Rail")["banding"]["note"].as_str().unwrap().contains("no cabinet"));
        let left: Vec<(String, u64)> = (out["left_out"].as_array().unwrap().iter())
            .map(|l| (l["name"].as_str().unwrap().to_string(), l["count"].as_u64().unwrap()))
            .collect();
        assert_eq!(left, [("Cladding 1 Slat".to_string(), 1), ("Cladding 1 Wave slat".to_string(), 1),
                          ("Cladding 1 Star Zero".to_string(), 2), ("Cladding 1 Rib".to_string(), 1)]);
        assert!(out["left_out"][0]["note"].as_str().unwrap().contains("lumber"));
        assert!(out["left_out"][2]["note"].as_str().unwrap().contains("hardware"));
        assert!(out["notes"].as_array().unwrap().is_empty(), "{}", out["notes"]);
        assert!(out["message"].as_str().unwrap().contains("5 cladding parts"), "{}", out["message"]);
    }

    #[test]
    fn a_panel_wider_than_tall_keeps_its_grain_up_the_wall() {
        let mut sent = Vec::new();
        let out = execute("flatten", &json!({"match": "Backer"}), &mut cladding(&mut sent, "")).unwrap();
        // the backer, 1200 x 2400: along its longest side (up the wall too here)
        assert_eq!(out["panels"][0]["grain"], "x");
        assert!(out["notes"][0].as_str().unwrap().starts_with("Cladding 1: its parts have no material"));
        // a wide panel (the slat's box read as a panel) gets its grain across, up the wall
        let laid = geom::lay(&box_mesh([0.0, -38.1, 0.0], [1200.0, -19.05, 500.0])).unwrap();
        let part = surfaces::part_of("Cladding 1 Panel", &["Cladding 1".to_string()]).unwrap();
        let named = Named { name: "Cladding 1 Panel".into(), definition: "Cladding 1 Panel".into() };
        let ((grain, no_turn), _) = cladding_grain(&part, &named, &laid);
        assert_eq!((grain, no_turn), (json!("y"), true));
    }

    #[test]
    fn a_claddings_left_out_parts_are_in_the_report() {
        let mut sent = Vec::new();
        let mut run = cladding(&mut sent, "Walnut veneer MDF");
        let out = crate::nest::entry(&json!({"match": "Cladding"}), &mut run).unwrap();
        assert_eq!(out["left_out"].as_array().unwrap().len(), 4);
        // the 1200 x 2400 backer is no whole sheet of the default 1219.2 x 2438.4, and does not fit
        // inside its margin; on a 1200 x 2400 sheet it is a whole sheet
        assert_eq!(out["unplaced"].as_array().unwrap().len(), 1);
        let whole = crate::nest::entry(&json!({"match": "Backer", "sheet_length": 2400.0, "sheet_width": 1200.0}), &mut run).unwrap();
        assert_eq!(whole["unplaced"][0]["reason"], "a whole sheet: use it as it comes, no cutting");
        // two 600 wide panels and the spacing are wider than the sheet inside its margin
        assert_eq!(out["sheets"].as_array().unwrap().len(), 2);
        drop(run);
        let mut run = cladding(&mut sent, "");
        let (res, wrote) = {
            let mut wrote: Vec<(String, String)> = Vec::new();
            let mut write = |path: &str, bytes: &[u8]| {
                wrote.push((path.to_string(), String::from_utf8_lossy(bytes).into_owned()));
                Ok(())
            };
            let res = write_cix(&json!({"match": "Cladding", "post": "none", "sheet_sizing": "automatic", "review": "critical_only"}), &mut run, &mut no_file(), &mut write);
            (res, wrote)
        };
        res.unwrap();
        let report = report_of(&wrote);
        assert!(report.contains("LEFT OUT  Cladding 1 Star Zero x2: hanging hardware"), "{report}");
        assert!(report.contains("NOTE  Cladding 1: its parts have no material"), "{report}");
    }

    #[test]
    fn a_cabinet_pasted_twice_lays_flat_as_two_cabinets() {
        let mut sent = Vec::new();
        let out = execute("flatten", &json!({"match": "Side"}), &mut two_cabinets(&mut sent, false)).unwrap();
        assert!(!a_command_would_fail(&sent), "{sent:?}");
        // one mesh for both placings of the side
        assert_eq!(sent.iter().filter(|(c, _)| c == "model.mesh").count(), 1);
        assert_eq!(out["failed"], json!([]));
        let names: Vec<&str> = out["panels"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Base Side L", "Base Side L (Base:2)"]);
        let (first, copy) = (&out["panels"][0], &out["panels"][1]);
        assert_eq!(copy["definition"], "Base Side L");
        // the copy's side is a cabinet's side as the first is: banded on its front, grain up
        assert_eq!(copy["banding"]["part"], "Side L");
        assert_eq!(copy["banding"]["cabinet"], "Base (Base:2)");
        assert_eq!(first["banding"]["cabinet"], "Base");
        assert_eq!(copy["banding"]["sides"].as_array().unwrap().len(), 1);
        assert_eq!(copy["banding"]["sides"], first["banding"]["sides"]);
        assert_eq!((copy["grain"].clone(), copy["no_turn"].clone()), (json!("x"), json!(true)));
    }

    #[test]
    fn a_cabinet_pasted_turned_half_round_is_banded_on_its_own_front() {
        let mut sent = Vec::new();
        let out = execute("flatten", &json!({"match": "Side"}), &mut two_cabinets(&mut sent, true)).unwrap();
        assert!(!a_command_would_fail(&sent), "{sent:?}");
        let (first, copy) = (&out["panels"][0], &out["panels"][1]);
        assert_eq!(copy["name"], "Base Side L (Base:2)");
        // the same edge of the same board is each cabinet's front, though they face apart
        assert_eq!(first["banding"]["sides"].as_array().unwrap().len(), 1);
        assert_eq!(copy["banding"]["sides"], first["banding"]["sides"]);
        assert_eq!(copy["banding"]["notes"], json!([]));
    }

    #[test]
    fn a_face_picked_on_either_placing_is_the_same_face() {
        let mut sent = Vec::new();
        let pick = |body: &str| json!({"type": "face", "body": body, "index": 1});
        let params = json!({"match": "Side", "up_faces": [pick("Base Side L"), pick("Base Side L (Base:2)")]});
        let out = execute("flatten", &params, &mut two_cabinets(&mut sent, true)).unwrap();
        assert!(!a_command_would_fail(&sent), "{sent:?}");
        let (first, copy) = (&out["panels"][0], &out["panels"][1]);
        assert_eq!((first["up_picked"].clone(), copy["up_picked"].clone()), (json!(true), json!(true)));
        assert_eq!(first["flipped"], copy["flipped"]);
    }

    #[test]
    fn a_cabinet_pasted_twice_nests_and_writes_both() {
        let mut sent = Vec::new();
        let out = execute("nest", &json!({"match": ""}), &mut two_cabinets(&mut sent, false)).unwrap();
        assert!(!a_command_would_fail(&sent), "{sent:?}");
        let mut ids: Vec<&str> = (out["sheets"].as_array().unwrap().iter())
            .flat_map(|s| s["parts"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()))
            .collect();
        ids.sort();
        assert_eq!(ids, ["Base Back", "Base Back (Base:2)", "Base Side L", "Base Side L (Base:2)"]);
        // the cix entry: each placing in the report and on its own label
        let mut sent = Vec::new();
        let (mut report, mut labels) = (String::new(), String::new());
        let mut write = |path: &str, data: &[u8]| {
            match path {
                "report.txt" => report = String::from_utf8_lossy(data).into_owned(),
                "labels.html" => labels = String::from_utf8_lossy(data).into_owned(),
                _ => {}
            }
            Ok(())
        };
        write_cix(&json!({"match": ""}), &mut two_cabinets(&mut sent, false), &mut no_file(), &mut write).unwrap();
        assert!(!a_command_would_fail(&sent), "{sent:?}");
        assert!(report.contains("Base Side L (Base:2)") && report.contains("Base Back (Base:2)"), "{report}");
        assert_eq!(labels.matches("class=\"label\"").count(), 4);
        assert!(labels.contains("<div class=\"cab\">Base (Base:2)</div>"));
    }

    #[test]
    fn a_cabinet_pasted_twice_is_copied_into_the_model_from_its_definition() {
        let mut sent = Vec::new();
        let out = model::entry(&json!({"match": "Side"}), &mut two_cabinets(&mut sent, false)).unwrap();
        assert!(!a_command_would_fail(&sent), "{sent:?}");
        let moves: Vec<&Value> = sent.iter().filter(|(c, _)| c == "solid.move").map(|(_, a)| a).collect();
        assert_eq!(moves.len(), 2, "{out}");
        let copy = moves.iter().find(|a| a["body_name"].as_str().unwrap().ends_with(" Base Side L (Base:2)")).unwrap();
        assert_eq!(copy["bodies"], json!(["Base Side L"]));
        assert!(copy["body_name"].as_str().unwrap().starts_with("NEST S01 "));
    }

    #[test]
    fn a_name_with_no_definition_is_its_own() {
        let mut run = |_: &str, _: Value| Ok(json!({"bodies": [{"name": "Top"}, {"name": "Shelf", "definition": ""}, {"name": "HW screw"}]}));
        let names = panel_names("", &mut run).unwrap();
        assert_eq!(names.iter().map(|n| (n.name.as_str(), n.definition.as_str())).collect::<Vec<_>>(), [("Top", "Top"), ("Shelf", "Shelf")]);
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
            let form = json!({"match": "Side", "router_tool": "R12", "groove_tools": "R6:6.35", "bore_map": "7=8", "save_tooling": true, "post": "biesse-cix"});
            write_cix(&form, &mut run, &mut no_file(), &mut write).unwrap();
        }
        let saved = saved.expect("tooling.json written");
        let file: Value = serde_json::from_slice(&saved).unwrap();
        assert_eq!(file["router"]["name"], "R12");
        assert_eq!(file["bore_map"][0]["machine"], 8.0);
        // a later run with empty tool fields and Use tooling file on cuts with the file's tools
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
        write_cix(&json!({"match": "Side", "use_tooling_file": true, "post": "biesse-cix"}), &mut run, &mut read, &mut write).unwrap();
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

    #[test]
    fn post_gcode_writes_an_nc_per_sheet_and_no_worklist() {
        let mut run = board_with_face([0.0, 0.0, 1.0]);
        let mut wrote: Vec<(String, String)> = Vec::new();
        let mut write = |path: &str, data: &[u8]| {
            wrote.push((path.to_string(), String::from_utf8_lossy(data).into_owned()));
            Ok(())
        };
        let params = json!({"match": "Side", "post": "gcode", "router_dia": 6.35, "spacing": 6.35, "gcode_units": "inch"});
        let out = write_cix(&params, &mut run, &mut no_file(), &mut write).unwrap();
        let nc: Vec<&(String, String)> = wrote.iter().filter(|(n, _)| n.ends_with(".nc")).collect();
        assert_eq!(nc.len(), 1, "{wrote:?}");
        assert!(nc[0].1.contains("G20") && nc[0].1.trim_end().ends_with("M30"));
        assert!(!wrote.iter().any(|(n, _)| n.ends_with(".bwkl") || n.ends_with(".cix")));
        let report = &wrote.iter().find(|(n, _)| n == "report.txt").unwrap().1;
        assert!(report.starts_with("G-code export"), "{report}");
        assert!(out["message"].as_str().unwrap().contains("1 NC files"));
        let mut write = |_: &str, _: &[u8]| Ok(());
        assert!(write_cix(&json!({"post": "gcode", "gcode_units": "cubits"}), &mut run, &mut no_file(), &mut write).unwrap_err().contains("mm or inch"));
    }

    #[test]
    fn a_safety_limit_stops_every_file_and_a_passing_job_keeps_its_programs() {
        for post in ["gcode", "biesse-cix"] {
            let job = json!({"post": post, "review": "critical_only"});
            let mut plain = machine();
            plain.as_object_mut().unwrap().extend(job.as_object().unwrap().clone());
            let mut limited = plain.clone();
            limited["limit_x"] = json!(5000);
            limited["limit_y"] = json!(3000);
            limited["limit_x_back"] = json!(100);
            limited["limit_y_back"] = json!(100);
            let (_, before) = setup_job(None, &plain, true).unwrap();
            let (out, after) = setup_job(None, &limited, true).unwrap();
            let programs = |f: &[(String, String)]| f.iter().filter(|x| !x.0.ends_with("report.txt")).cloned().collect::<Vec<_>>();
            assert_eq!(programs(&before), programs(&after), "{post}");
            assert!(out["message"].as_str().unwrap().contains("NOT DONE (see report.txt)"), "{out}");
            let report = &after.iter().find(|f| f.0 == "report.txt").unwrap().1;
            assert!(report.contains("SAFETY CHECKS: ") && report.contains("NOT CHECKED  tool reach"), "{report}");
            // from the machine setup, too narrow: nothing at all is written
            let mut saved = machine();
            saved["limit_x"] = json!(100);
            let e = setup_job(Some(&saved), &job, false).unwrap_err();
            assert!(e.contains("safety problem") && e.contains("outside the travel"), "{e}");
        }
    }

    /// The cabinet side of `edge_cuts_job`, written by `write_machine_files` with `saved` as the
    /// setup (`None`: none yet), or by `write_cix` with `params` alone when `direct`.
    fn setup_job(saved: Option<&Value>, params: &Value, direct: bool) -> Result<(Value, Vec<(String, String)>), String> {
        let side = geom::tests::blocks(
            &[0.0, 400.0, 419.0, 876.3], &[0.0, 12.0, 18.35, 590.0, 600.0], &[0.0, 9.5, 13.0, 19.0],
            |x, y, z| !((y > 12.0 && y < 18.35 && z > 9.5) || (y > 590.0 && z > 9.5) || (x > 400.0 && x < 419.0 && z > 13.0)),
        );
        let mut run = |cmd: &str, _: Value| -> Result<Value, String> {
            match cmd {
                "inspect.measure" => Ok(json!({"bodies": [{"name": "Side", "material": "Ply",
                    "bbox": {"min": [0, 0, 0], "max": [876.3, 600, 19]}}]})),
                "model.mesh" => Ok(side.clone()),
                other => Err(format!("unexpected {other}")),
            }
        };
        let saved = saved.map(Value::to_string);
        let mut files = Vec::new();
        let mut write = |name: &str, bytes: &[u8]| {
            files.push((name.to_string(), String::from_utf8_lossy(bytes).into_owned()));
            Ok(())
        };
        let mut read = |_: &str| Ok(None);
        let out = if direct {
            write_cix(params, &mut run, &mut read, &mut write)?
        } else {
            setup::write_machine_files(params, saved.as_deref(), &mut run, &mut read, &mut write)?
        };
        Ok((out, files))
    }

    fn machine() -> Value {
        json!({"router_tool": "R11", "router_dia": 11.2, "groove_tools": "R6:6.35", "saw_tool": "SAW", "saw_kerf": 3.2,
               "bore_map": "7=8", "pass_depth": 7, "onion_skin": 0.5, "gcode_bit_change": "rezero", "gcode_feed": 3100,
               "worklist": "none", "units": "mm", "v_tool": ""})
    }

    #[test]
    fn a_saved_setup_writes_the_same_programs_as_typing_it_all_in() {
        for post in ["gcode", "biesse-cix", "dxf"] {
            let job = json!({"post": post, "layout": "sheets", "review": "critical_only"});
            let mut typed = machine();
            typed.as_object_mut().unwrap().extend(job.as_object().unwrap().clone());
            let (_, flat) = setup_job(None, &typed, true).unwrap();
            let (out, from_setup) = setup_job(Some(&machine()), &job, false).unwrap();
            let programs = |f: &[(String, String)]| f.iter().filter(|x| !x.0.ends_with("report.txt")).cloned().collect::<Vec<_>>();
            assert_eq!(programs(&flat), programs(&from_setup), "{post}");
            assert!(out["message"].as_str().unwrap().contains("Router: Ø11.2 mm (R11) from the machine setup"), "{out}");
            let report = &from_setup.iter().find(|f| f.0 == "report.txt").unwrap().1;
            assert!(report.contains("Tooling from the machine setup:\n  router R11 Ø11.2\n"), "{report}");
        }
    }

    /// SolidCraft starts a new dropdown at every field that names a section, so only the first
    /// field of each group may name it.
    #[test]
    fn each_form_section_is_named_once() {
        let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
        for entry in manifest["runtime"]["entries"].as_array().unwrap() {
            let mut seen = Vec::new();
            for (key, field) in entry["input_schema"]["properties"].as_object().into_iter().flatten() {
                if let Some(title) = field["x-solidcraft-section"].as_str().filter(|t| !t.is_empty()) {
                    assert!(!seen.contains(&title), "{}: {key} opens `{title}` again", entry["name"]);
                    seen.push(title);
                }
            }
        }
    }

    #[test]
    fn no_setup_writes_nothing_unless_no_programs_are_made() {
        let e = setup_job(None, &json!({"post": "gcode"}), false).unwrap_err();
        assert!(e.contains("run Cutwork > Machine setup"), "{e}");
        assert!(setup_job(None, &json!({}), false).is_err());
        setup_job(None, &json!({"post": "none", "review": "critical_only"}), false).unwrap();
        // a setup that relies on a tooling file that is not there says so
        let e = setup_job(Some(&json!({"use_tooling_file": true})), &json!({"post": "gcode"}), false).unwrap_err();
        assert!(e.contains("the tooling file was not read"), "{e}");
    }

    #[test]
    fn saving_the_setup_needs_a_router_size_and_says_what_changed() {
        let mut none = |_: &str| Ok(None);
        let mut nowhere = |_: &str, _: &[u8]| -> Result<(), String> { panic!("wrote without Also save tooling.json") };
        let e = setup::save(&json!({"router_dia": 0}), None, &mut none, &mut nowhere).unwrap_err();
        assert!(e.contains("router's diameter"), "{e}");
        let (saved, out) = setup::save(&machine(), None, &mut none, &mut nowhere).unwrap();
        assert!(out["message"].as_str().unwrap().starts_with("Machine setup saved. Router: Ø11.2 mm (R11)."), "{out}");
        // one setting changed: the rest stays, and the change is named
        let (saved, out) = setup::save(&json!({"router_dia": 12.7}), Some(&saved), &mut none, &mut nowhere).unwrap();
        assert!(out["message"].as_str().unwrap().contains("Changed: Router diameter: 11.2 → 12.7."), "{out}");
        let kept = setup::saved_values(Some(&saved));
        assert_eq!((&kept["groove1_tool"], &kept["groove1_dia"], &kept["groove_tools"]), (&json!("R6"), &json!(6.35), &json!("")));
        // the form starts with what was saved
        assert_eq!(setup::hook(Some(&saved))["router_dia"], json!({"default": 12.7}));
        assert_eq!(setup::hook(None), json!({}));
        // a value the form no longer takes is not offered back, and does not stop the rest
        assert_eq!(setup::hook(Some(r#"{"router_dia": 900, "units": "furlongs", "v_angle": 90, "gone": 1}"#)), json!({"v_angle": {"default": 90}}));
    }

    /// `machine()` as the form's own groove router fields save it.
    fn machine_in_fields() -> Value {
        let mut m = machine();
        m["groove_tools"] = json!("");
        m["groove1_tool"] = json!("R6");
        m["groove1_dia"] = json!(6.35);
        m["groove2_tool"] = json!("");
        m["groove2_dia"] = json!(0);
        m
    }

    #[test]
    fn groove_routers_in_their_own_fields_write_what_the_list_did() {
        for post in ["gcode", "biesse-cix", "dxf"] {
            let job = json!({"post": post, "review": "critical_only"});
            let (_, list) = setup_job(Some(&machine()), &job, false).unwrap();
            let (_, fields) = setup_job(Some(&machine_in_fields()), &job, false).unwrap();
            assert_eq!(list, fields, "{post}");
        }
        // two in the fields, more in the list, one named twice counted once
        let t = tooling::Tooling::from_options(&json!({"groove1_tool": "A", "groove1_dia": 6.35, "groove2_tool": "B",
            "groove2_dia": 4, "groove_tools": "A:6.35, C:3"})).unwrap();
        assert_eq!(t.groove_tools, vec![("A".to_string(), 6.35), ("B".to_string(), 4.0), ("C".to_string(), 3.0)]);
    }

    #[test]
    fn half_a_groove_router_is_named_and_refused() {
        let mut none = |_: &str| Ok(None);
        let mut nowhere = |_: &str, _: &[u8]| -> Result<(), String> { Ok(()) };
        let mut save = |p: Value| setup::save(&p, None, &mut none, &mut nowhere).unwrap_err();
        let e = save(json!({"router_dia": 11.2, "groove1_tool": "R6", "groove1_dia": 0}));
        assert!(e.contains("Groove router 1 (R6) has no diameter"), "{e}");
        let e = save(json!({"router_dia": 11.2, "groove2_tool": "", "groove2_dia": 6.35}));
        assert!(e.contains("Groove router 2 has a diameter (6.35) but no name"), "{e}");
    }

    #[test]
    fn a_setup_saved_with_the_list_shows_in_the_fields() {
        let old = json!({"router_dia": 11.2, "groove_tools": "R6:6.35, R4:4, R3:3"}).to_string();
        let shown = setup::hook(Some(&old));
        assert_eq!(shown["groove1_tool"], json!({"default": "R6"}));
        assert_eq!(shown["groove2_dia"], json!({"default": 4.0}));
        assert_eq!(shown["groove_tools"], json!({"default": "R3:3"}));
        // saved again from the form, nothing is lost and nothing is called a change
        let mut none = |_: &str| Ok(None);
        let mut nowhere = |_: &str, _: &[u8]| -> Result<(), String> { Ok(()) };
        let form = Value::Object(shown.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v["default"].clone())).collect());
        let (saved, out) = setup::save(&form, Some(&old), &mut none, &mut nowhere).unwrap();
        assert!(out["message"].as_str().unwrap().contains("Nothing changed"), "{out}");
        let t = tooling::Tooling::from_options(&Value::Object(setup::saved_values(Some(&saved)))).unwrap();
        assert_eq!(t.groove_tools.len(), 3);
        // a script that gives only the list means that to be all of them
        let (saved, _) = setup::save(&json!({"groove_tools": "T9:9"}), Some(&saved), &mut none, &mut nowhere).unwrap();
        let t = tooling::Tooling::from_options(&Value::Object(setup::saved_values(Some(&saved)))).unwrap();
        assert_eq!(t.groove_tools, vec![("T9".to_string(), 9.0)]);
    }

    #[test]
    fn a_job_needing_more_tools_than_the_machine_holds_is_warned_not_refused() {
        {
            // this board takes one bit in G-code: a one spindle router has room for it
            let mut saved = machine();
            saved["tool_positions"] = json!(1);
            let (out, files) = setup_job(Some(&saved), &json!({"post": "gcode", "review": "critical_only"}), false).unwrap();
            assert!(!out["message"].as_str().unwrap().contains("TOOLS:"), "{out}");
            assert!(files.iter().any(|f| f.0 == "report.txt" && f.1.contains("Tool positions: 1 of 1 used: R11 Ø11.2 mm router")), "{files:?}");
        }
        for (post, what) in [("biesse-cix", "R11 (Ø11.2)")] {
            let job = json!({"post": post, "review": "critical_only"});
            let run = |positions: u64| {
                let mut saved = machine();
                saved["tool_positions"] = json!(positions);
                let (out, files) = setup_job(Some(&saved), &job, false).unwrap();
                let report = files.iter().find(|f| f.0 == "report.txt").unwrap().1.clone();
                let programs: Vec<_> = files.into_iter().filter(|f| f.0 != "report.txt").collect();
                (out["message"].as_str().unwrap().to_string(), report, programs)
            };
            let (unchecked, plain, programs) = run(0);
            assert!(!unchecked.contains("TOOLS:") && !plain.contains("Tool positions"), "{plain}");
            let (short, report, same) = run(1);
            assert!(short.starts_with("TOOLS: this job wants ") && short.contains(what), "{post} {short}");
            assert!(report.contains("and your machine holds 1"), "{report}");
            assert_eq!(programs, same, "{post}: the warning changes no machine file");
            let (fine, report, _) = run(40);
            assert!(!fine.contains("TOOLS:") && report.contains(" of 40 used"), "{report}");
        }
    }

    #[test]
    fn what_the_form_puts_away_is_kept_and_not_used() {
        let tools = |v: Value| tooling::Tooling::from_options(&v).unwrap();
        let base = json!({"v_tool": "V90", "groove1_tool": "A", "groove1_dia": 6, "groove2_tool": "B", "groove2_dia": 4, "groove_tools": "C:3"});
        let with = |k: &str, v: Value| {
            let mut s = base.clone();
            s[k] = v;
            tools(s)
        };
        assert_eq!(tools(base.clone()).v_tool, "V90");
        assert_eq!(with("has_vbit", json!(false)).v_tool, "");
        assert_eq!(with("has_vbit", json!(true)).v_tool, "V90");
        for (positions, used) in [(0, 3), (1, 0), (2, 1), (3, 3), (14, 3)] {
            assert_eq!(with("tool_positions", json!(positions)).groove_tools.len(), used, "{positions}");
        }
        // a setup from before the tick shows it ticked, and one that unticks it keeps the name
        let mut none = |_: &str| Ok(None);
        let mut nowhere = |_: &str, _: &[u8]| -> Result<(), String> { Ok(()) };
        assert_eq!(setup::hook(Some(r#"{"v_tool": "V90"}"#))["has_vbit"], json!({"default": true}));
        let (saved, _) = setup::save(&json!({"router_dia": 11.2, "v_tool": "V90"}), None, &mut none, &mut nowhere).unwrap();
        let (saved, out) = setup::save(&json!({"has_vbit": false, "tool_positions": 1, "groove1_tool": "A", "groove1_dia": 6}), Some(&saved), &mut none, &mut nowhere).unwrap();
        assert!(out["message"].as_str().unwrap().contains("saved but not used: A."), "{out}");
        assert_eq!(setup::saved_values(Some(&saved))["v_tool"], "V90");
        // carving with no V-bit says so before anything is made
        let e = setup_job(Some(&serde_json::from_str(&saved).unwrap()), &json!({"post": "gcode", "carve_faces": [{"body": "Side"}]}), false).unwrap_err();
        assert!(e.contains("V-bit is not ticked"), "{e}");
    }

    #[test]
    fn the_routers_cutting_length_is_one_number_wherever_it_was_typed() {
        let mut none = |_: &str| Ok(None);
        let mut nowhere = |_: &str, _: &[u8]| -> Result<(), String> { Ok(()) };
        // a setup from before the box: the list's router= moves into it
        let old = json!({"router_dia": 11.2, "limit_depth": "router=26, saw=90"}).to_string();
        let shown = setup::hook(Some(&old));
        assert_eq!((&shown["router_cut_length"]["default"], &shown["limit_depth"]["default"]), (&json!(26.0), &json!("saw=90")));
        // two different lengths are refused, the same one twice is not
        let form = |list: &str| json!({"router_cut_length": 26, "limit_depth": list});
        let e = setup::save(&form("router=30"), Some(&old), &mut none, &mut nowhere);
        assert!(e.unwrap_err().contains("says 26 mm and Deepest cut per tool says router=30"));
        setup::save(&form("router=26"), Some(&old), &mut none, &mut nowhere).unwrap();
        // a script that knows only the list still changes it
        let (saved, _) = setup::save(&form("saw=90"), Some(&old), &mut none, &mut nowhere).unwrap();
        let (saved, _) = setup::save(&json!({"limit_depth": "router=40"}), Some(&saved), &mut none, &mut nowhere).unwrap();
        assert_eq!(setup::hook(Some(&saved))["router_cut_length"]["default"], 40.0);
        // and it stops a job that cuts deeper, as the list did
        for saved in [json!({"router_cut_length": 10}), json!({"limit_depth": "router=10"})] {
            let mut all = machine();
            all.as_object_mut().unwrap().extend(saved.as_object().unwrap().clone());
            let e = setup_job(Some(&all), &json!({"post": "gcode", "review": "critical_only"}), false).unwrap_err();
            assert!(e.contains("10 mm"), "{e}");
        }
    }

    #[test]
    fn a_decimal_router_size_is_saved_shown_and_used_as_typed() {
        let mut none = |_: &str| Ok(None);
        let mut nowhere = |_: &str, _: &[u8]| -> Result<(), String> { Ok(()) };
        // the design's units do not come into it: the field has no unit, so the number is sent as typed
        for (units, dia) in [("mm", 11.2), ("in", 11.2), ("in", 11.95), ("in", 6.35)] {
            let (saved, out) = setup::save(&json!({"router_dia": dia, "units": units}), None, &mut none, &mut nowhere).unwrap();
            assert!(out["message"].as_str().unwrap().contains(&format!("Router: Ø{dia} mm")), "{out}");
            assert_eq!(setup::hook(Some(&saved))["router_dia"]["default"].as_f64(), Some(dia));
            // and what the dialog sends back saves unchanged
            let (again, _) = setup::save(&json!({"router_dia": dia}), Some(&saved), &mut none, &mut nowhere).unwrap();
            assert_eq!(setup::saved_values(Some(&again))["router_dia"].as_f64(), Some(dia));
            assert_eq!(setup::merge(&json!({}), Some(&again))["router_dia"].as_f64(), Some(dia));
        }
    }

    #[test]
    fn saving_tooling_json_writes_the_file_a_run_reads() {
        let mut none = |_: &str| Ok(None);
        let mut wrote = None;
        let mut params = machine();
        params["save_tooling"] = json!(true);
        let (saved, out) = setup::save(&params, None, &mut none, &mut |name, bytes| {
            wrote = Some((name.to_string(), bytes.to_vec()));
            Ok(())
        }).unwrap();
        assert_eq!(out["written"], json!(["tooling.json"]));
        let (name, bytes) = wrote.unwrap();
        assert_eq!(name, "tooling.json");
        let tools = tooling::Tooling::from_json(&serde_json::from_slice(&bytes).unwrap(), &tooling::Tooling::default()).unwrap();
        assert_eq!((tools.router_dia, tools.router_tool.as_str()), (11.2, "R11"));
        // the action is not a setting: the next save writes nothing
        assert!(!setup::saved_values(Some(&saved)).contains_key("save_tooling"));
    }

    #[test]
    fn a_tooling_file_from_before_still_sizes_the_router() {
        let old = serde_json::to_vec(&json!({"router": {"name": "R12", "dia": 12.7}})).unwrap();
        let mut run = board_with_face([0.0, 0.0, 1.0]);
        let mut read = |p: &str| Ok((p == "tooling.json").then(|| old.clone()));
        let mut wrote = Vec::new();
        let mut write = |n: &str, _: &[u8]| {
            wrote.push(n.to_string());
            Ok(())
        };
        let saved = json!({"use_tooling_file": true}).to_string();
        let params = json!({"post": "biesse-cix"});
        setup::write_machine_files(&params, Some(&saved), &mut run, &mut read, &mut write).unwrap();
        assert!(!wrote.is_empty());
    }

    #[test]
    fn every_setup_field_has_one_home() {
        let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
        let of = |entry: &str| {
            let e = manifest["runtime"]["entries"].as_array().unwrap().iter().find(|e| e["name"] == entry).unwrap().clone();
            e["input_schema"]["properties"].as_object().unwrap().keys().cloned().collect::<Vec<_>>()
        };
        let (setup, job) = (of("setup"), of("cix"));
        assert!(setup.iter().all(|k| !job.contains(k)));
        assert!(job.len() < 40, "{}", job.len());
    }

    /// `write_cix` over two 600 x 300 boards with `form`, and `file` as tooling.json when given:
    /// its result and the files it wrote, as (name, text).
    fn cix_run(form: Value, file: Option<Value>) -> (Result<Value, String>, Vec<(String, String)>) {
        cix_run_with(form, tooling::FILE, file.map(|t| serde_json::to_vec(&t).unwrap()))
    }

    /// `cix_run` with `bytes` in the output folder under `name`.
    fn cix_run_with(form: Value, name: &str, bytes: Option<Vec<u8>>) -> (Result<Value, String>, Vec<(String, String)>) {
        let mut run = board_with_face([0.0, 0.0, 1.0]);
        let mut read = |path: &str| Ok(if path == name { bytes.clone() } else { None });
        let mut wrote = Vec::new();
        let mut write = |path: &str, data: &[u8]| {
            wrote.push((path.to_string(), String::from_utf8_lossy(data).into_owned()));
            Ok(())
        };
        // the Biesse CIX post unless the form names another
        let mut form = form;
        if form["post"].is_null() {
            form["post"] = json!("biesse-cix");
        }
        let out = write_cix(&form, &mut run, &mut read, &mut write);
        (out, wrote)
    }

    fn report_of(wrote: &[(String, String)]) -> &str {
        &wrote.iter().find(|(n, _)| n == "report.txt").expect("report.txt written").1
    }

    /// Two 600 x 300 MDF 18 boards written with `list` as offcuts.csv.
    fn offcut_run(mut form: Value, list: &str) -> (Result<Value, String>, Vec<(String, String)>) {
        form["use_offcuts"] = json!(true);
        cix_run_with(form, offcut::FILE, Some(list.as_bytes().to_vec()))
    }

    const HEAD: &str = "id,length,width,thickness,material\n";

    #[test]
    fn a_part_goes_on_an_offcut_of_its_own_material_with_its_own_program() {
        let list = format!("{HEAD}A,700mm,350mm,18mm,MDF\nB,900mm,900mm,12mm,MDF\nC,900mm,900mm,18mm,Ply\n");
        let (out, wrote) = offcut_run(json!({"units": "mm"}), &list);
        out.unwrap();
        let cix: Vec<&(String, String)> = wrote.iter().filter(|f| f.0.ends_with(".cix")).collect();
        let names: Vec<&str> = cix.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(names, ["Offcut01_A_MDF_18.cix", "Sheet02_MDF_18.cix"]);
        assert!(cix[0].1.contains("LPX=700") && cix[0].1.contains("LPY=350"), "{}", cix[0].1);
        assert!(cix[1].1.contains("LPX=2438.4"), "the other part is on a full sheet");
        let report = report_of(&wrote);
        assert!(report.contains("OFFCUT A, 700 x 350 mm: load the piece marked A, its 700 mm side along X"), "{report}");
        assert!(report.contains("used: A.") && report.contains("not used: B (12 MDF): no part in this job"), "{report}");
        assert!(report.contains("not used: C (18 Ply)") && report.contains("to copy into the list (mm): 18 MDF"), "{report}");
        assert!(file(&wrote, "nest_sheets.html").contains("<b>OFFCUT A</b>"));
        let labels = file(&wrote, "labels.html");
        assert!(labels.contains("OFFCUT A #1") && labels.contains("S2 #1"), "{labels}");
    }

    #[test]
    fn offcuts_keep_their_trim_and_the_grain() {
        // 600 x 300 needs 625.4 x 325.4 with the offcut's 12.7 trim, though the sheet's trim is 10
        let (out, wrote) = offcut_run(json!({}), &format!("{HEAD}A,625mm,400mm,18mm,MDF\n"));
        out.unwrap();
        assert!(report_of(&wrote).contains("none used"), "{}", report_of(&wrote));
        // the trim asked for
        let (out, wrote) = offcut_run(json!({"offcut_margin": 10.0}), &format!("{HEAD}A,625mm,400mm,18mm,MDF\n"));
        out.unwrap();
        assert!(wrote.iter().any(|f| f.0.starts_with("Offcut01_A")));
        // both on one piece, and no new sheet at all
        let (out, wrote) = offcut_run(json!({}), &format!("{HEAD}A,700mm,700mm,18mm,MDF\n"));
        out.unwrap();
        let cix: Vec<&str> = wrote.iter().map(|f| f.0.as_str()).filter(|n| n.ends_with(".cix")).collect();
        assert_eq!(cix, ["Offcut01_A_MDF_18.cix"]);
    }

    #[test]
    fn a_list_that_cannot_be_trusted_stops_the_files() {
        let (out, wrote) = offcut_run(json!({}), &format!("{HEAD}A,wide,700,18,MDF\n"));
        assert!(out.unwrap_err().contains("line 2"));
        assert!(wrote.is_empty());
        let (out, wrote) = cix_run_with(json!({"use_offcuts": true}), "other.csv", None);
        assert!(out.unwrap_err().contains("offcuts.csv was not read"));
        assert!(wrote.is_empty());
        let (out, _) = offcut_run(json!({"cut_by": "saw"}), &format!("{HEAD}A,48,48,18mm,MDF\n"));
        assert!(out.unwrap_err().contains("router only"));
        // unticked, the file is never read
        let mut run = board_with_face([0.0, 0.0, 1.0]);
        let mut never = |_: &str| -> Result<Option<Vec<u8>>, String> { panic!("read without use_offcuts") };
        write_cix(&json!({"post": "gcode", "router_dia": 6.35}), &mut run, &mut never, &mut |_, _| Ok(())).unwrap();
    }

    #[test]
    fn offcuts_reach_every_post() {
        for post in ["gcode", "dxf", "none"] {
            let (out, wrote) = offcut_run(json!({"post": post, "router_dia": 6.35}), &format!("{HEAD}A,30,30,18mm,MDF\n"));
            out.unwrap();
            assert!(report_of(&wrote).contains("load the piece marked A"), "{post}");
            assert_eq!(wrote.iter().any(|f| f.0.starts_with("Offcut01_A_MDF_18.")), post != "none", "{post}");
        }
    }

    #[test]
    fn spacing_narrower_than_the_router_is_refused() {
        // parts 6 apart, outlines routed outside the line with a 19.05 router: each cut would
        // reach 13 mm into the next part
        let (out, wrote) = cix_run(json!({"spacing": 6.0, "router_dia": 19.05, "router_tool": "R19"}), None);
        assert_eq!(
            out.unwrap_err(),
            "Part spacing 6 mm is narrower than the 19.05 mm router (from the form): each outline would cut \
             into the part beside it. Set Part spacing to at least 19.05 mm."
        );
        assert!(wrote.is_empty(), "nothing is written: {wrote:?}");
    }

    #[test]
    fn spacing_equal_to_the_router_passes_and_is_reported() {
        let (out, wrote) = cix_run(json!({"spacing": 19.05, "router_dia": 19.05, "router_tool": "R19"}), None);
        out.unwrap();
        assert!(wrote.iter().any(|(n, _)| n.ends_with(".cix")));
        assert!(report_of(&wrote).contains("Tooling from the form:\n  router R19 Ø19.05\n  part spacing 19.05 mm\n"), "{}", report_of(&wrote));
        // a hair under is rounding, not a gap
        let (out, _) = cix_run(json!({"spacing": 19.045, "router_dia": 19.05}), None);
        out.unwrap();
    }

    #[test]
    fn sheets_cut_by_saw_get_patterns_and_a_program_per_part() {
        // a 6 mm kerf would be refused as router spacing; the saw takes it
        let form = json!({"cut_by": "saw", "kerf": 4.4, "spacing": 6.0, "router_dia": 19.05, "router_tool": "R19"});
        let (out, wrote) = cix_run(form, None);
        out.unwrap();
        let names: Vec<&str> = wrote.iter().map(|(n, _)| n.as_str()).collect();
        let cix: Vec<&&str> = names.iter().filter(|n| n.ends_with(".cix")).collect();
        assert_eq!(cix.len(), 2, "a program per part, none per sheet: {names:?}");
        assert!(!cix.iter().any(|n| n.starts_with("Saw")));
        let cuts = &wrote.iter().find(|(n, _)| n == "saw_cuts.csv").unwrap().1;
        assert!(cuts.starts_with("pattern,material,thickness_mm,cut,level,type"));
        assert!(cuts.contains(",Rip,") && cuts.contains(",Cross,"), "{cuts}");
        let parts = &wrote.iter().find(|(n, _)| n == "saw_parts.csv").unwrap().1;
        assert_eq!(parts.lines().count(), 3, "{parts}");
        let sheets = &wrote.iter().find(|(n, _)| n == "nest_sheets.html").unwrap().1;
        assert!(sheets.contains("<small>Saw pattern</small>Saw01_") && sheets.contains("Cut sequence"));
        let report = report_of(&wrote);
        assert!(report.contains("Sheets cut on the beam saw") && report.contains("kerf 4.4 mm"), "{report}");
        assert!(!report.contains("part spacing"), "{report}");
        // paperwork only: no programs, the patterns still drawn
        let (out, wrote) = cix_run(json!({"cut_by": "saw", "post": "none"}), None);
        out.unwrap();
        assert!(!wrote.iter().any(|(n, _)| n.ends_with(".cix")));
        assert!(wrote.iter().any(|(n, _)| n == "saw_cuts.csv"));
    }

    #[test]
    fn the_nest_entry_cuts_by_saw_when_asked() {
        let mut sent = Vec::new();
        let out = execute("nest", &json!({"match": "", "cut_by": "saw", "first_cut": "along"}), &mut two_cabinets(&mut sent, false)).unwrap();
        assert_eq!(out["method"], "saw");
        assert_eq!(out["sheet"]["kerf"], 4.4);
        let sheet = &out["sheets"][0];
        assert_eq!(sheet["rip"], "along");
        assert!(sheet["cuts"].as_array().unwrap().iter().any(|c| c["level"] == 1 && c["along"] == "x"));
        let routed = execute("nest", &json!({"match": ""}), &mut two_cabinets(&mut sent, false)).unwrap();
        assert_eq!(routed["method"], "router");
        assert!(routed["sheets"][0]["cuts"].is_null());
    }

    #[test]
    fn a_router_from_the_tooling_file_is_named() {
        // the form's spacing and router agree; the file's router, which the form does not show, is wider
        let file = json!({"router": {"name": "R19", "dia": 19.05}});
        let (out, wrote) = cix_run(json!({"router_dia": 12.7, "use_tooling_file": true}), Some(file));
        let e = out.unwrap_err();
        assert!(e.starts_with("Part spacing 12.7 mm is narrower than the 19.05 mm router (from tooling.json)"), "{e}");
        assert!(wrote.is_empty());
    }

    #[test]
    fn paperwork_only_is_not_refused_but_the_report_says() {
        let (out, wrote) = cix_run(json!({"spacing": 6.0, "router_dia": 19.05, "post": "none"}), None);
        out.unwrap();
        assert!(report_of(&wrote).contains("  part spacing 6 mm, narrower than the router"), "{}", report_of(&wrote));
    }

    #[test]
    fn a_panel_per_program_is_not_refused() {
        // nothing is nested: each panel is its own program
        let (out, wrote) = cix_run(json!({"spacing": 6.0, "router_dia": 19.05, "layout": "panels"}), None);
        out.unwrap();
        assert!(wrote.iter().any(|(n, _)| n.ends_with(".cix")));
        assert!(!report_of(&wrote).contains("part spacing"));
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
        let out = execute("flatten", &pick(4), &mut board_with_face([0.0, 0.0, -1.0])).unwrap();
        let side = out["panels"].as_array().unwrap().iter().find(|p| p["name"] == "Side").unwrap();
        let top = out["panels"].as_array().unwrap().iter().find(|p| p["name"] == "Top").unwrap();
        assert_eq!((side["flipped"].clone(), side["up_picked"].clone()), (json!(true), json!(true)));
        assert_eq!((top["flipped"].clone(), top["up_picked"].clone()), (json!(false), json!(false)));
        // the top face picked, even with Face up `back`
        let mut params = pick(4);
        params["face_up"] = json!("back");
        let out = execute("flatten", &params, &mut board_with_face([0.0, 0.0, 1.0])).unwrap();
        let side = out["panels"].as_array().unwrap().iter().find(|p| p["name"] == "Side").unwrap();
        assert_eq!(side["flipped"], false);
        // an edge, or a curved face: Face up decides, with a warning
        let out = execute("flatten", &pick(4), &mut board_with_face([1.0, 0.0, 0.0])).unwrap();
        let side = &out["panels"][0];
        assert_eq!(side["up_picked"], false);
        assert!(side["warnings"].to_string().contains("is an edge"));
        let out = execute("flatten", &pick(3), &mut board_with_face([0.0, 0.0, 1.0])).unwrap();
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
        let out = write_cix(&json!({"job": "Smith Kitchen #12", "match": "Side", "post": "biesse-cix"}), &mut run, &mut no_file(), &mut write).unwrap();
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
        write_cix(&json!({"zip": true, "match": "Side", "post": "biesse-cix"}), &mut run, &mut no_file(), &mut write).unwrap();
        assert_eq!(wrote, vec!["cix.zip".to_string()]);
        // the default post is G-code: its zip is named for it
        let mut wrote = Vec::new();
        let mut write = |path: &str, _: &[u8]| {
            wrote.push(path.to_string());
            Ok(())
        };
        write_cix(&json!({"zip": true, "match": "Side", "router_dia": 6.35, "spacing": 12.7}), &mut run, &mut no_file(), &mut write).unwrap();
        assert_eq!(wrote, vec!["nc.zip".to_string()]);
        // a refused write fails the run
        let mut write = |_: &str, _: &[u8]| Err("permission denied".to_string());
        assert!(write_cix(&json!({}), &mut run, &mut no_file(), &mut write).unwrap_err().contains("permission denied"));
    }

    #[test]
    fn the_job_name_leads_a_program_wherever_it_is_named() {
        for params in [
            json!({"job": "007", "match": "Side", "post": "biesse-cix"}),
            json!({"job": "007", "match": "Side", "post": "gcode", "router_dia": 6.35, "spacing": 12.7}),
            json!({"job": "007", "match": "Side", "post": "gcode", "router_dia": 6.35, "layout": "panels"}),
        ] {
            let mut run = board_with_face([0.0, 0.0, 1.0]);
            let mut wrote: Vec<(String, String)> = Vec::new();
            write_cix(&params, &mut run, &mut no_file(), &mut |path, data| {
                wrote.push((path.to_string(), String::from_utf8_lossy(data).into_owned()));
                Ok(())
            })
            .unwrap();
            // the program's name as written, without job or ending
            let program = wrote.iter().find(|f| f.0.ends_with(".cix") || f.0.ends_with(".nc")).unwrap();
            let stem = program.0.strip_prefix("007_").unwrap().rsplit_once('.').unwrap().0;
            for name in ["007_report.txt", "007_labels.html", "007_nest_sheets.html"] {
                let Some((_, text)) = wrote.iter().find(|f| f.0 == name) else {
                    assert_eq!((name, params["layout"].as_str()), ("007_nest_sheets.html", Some("panels")));
                    continue;
                };
                let (all, led) = match name {
                    // the report lists the file, ending and all
                    "007_report.txt" => (text.matches(&format!("{stem}.")).count(), text.matches(&format!("007_{stem}.")).count()),
                    _ => (text.matches(stem).count(), text.matches(&format!("007_{stem}")).count()),
                };
                assert!(led > 0 && (led == all || params["layout"] == "panels"), "{name}: {led} of {all} `{stem}` carry the job: {text}");
            }
        }
    }

    /// A closed prism: `poly` (counter-clockwise, in x and z) made `t` thick along y from `y0`.
    fn prism(poly: &[[f64; 2]], y0: f64, t: f64) -> Value {
        let n = poly.len();
        let mut pos: Vec<Value> = Vec::new();
        for p in poly {
            pos.push(json!([p[0], y0, p[1]]));
        }
        for p in poly {
            pos.push(json!([p[0], y0 + t, p[1]]));
        }
        // ear clipping, for the two caps
        let mut idx: Vec<usize> = (0..n).collect();
        let mut caps: Vec<[usize; 3]> = Vec::new();
        let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
        while idx.len() > 3 {
            let m = idx.len();
            let ear = (0..m).find(|&k| {
                let (a, b, c) = (poly[idx[(k + m - 1) % m]], poly[idx[k]], poly[idx[(k + 1) % m]]);
                cross(a, b, c) > 1e-9
                    && idx.iter().all(|&j| {
                        let p = poly[j];
                        if p == a || p == b || p == c {
                            return true;
                        }
                        !(cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0)
                    })
            });
            let k = ear.expect("an ear");
            caps.push([idx[(k + m - 1) % m], idx[k], idx[(k + 1) % m]]);
            idx.remove(k);
        }
        caps.push([idx[0], idx[1], idx[2]]);
        let mut tris: Vec<Value> = Vec::new();
        // x,z counter-clockwise looks along -y: the y0 face faces -y with that winding... flip one
        for c in &caps {
            tris.push(json!([c[0], c[1], c[2]]));
            tris.push(json!([c[2] + n, c[1] + n, c[0] + n]));
        }
        for i in 0..n {
            let j = (i + 1) % n;
            tris.push(json!([i, i + n, j + n]));
            tris.push(json!([i, j + n, j]));
        }
        json!({"positions": pos, "triangles": tris})
    }

    /// What SlabLabs leaves: the hidden source `Cat`, its working copy and two slices in
    /// `SlabLabs Output (2)`, an earlier `SlabLabs Output` with its slice, and a shelf elsewhere.
    fn slab_design() -> impl FnMut(&str, Value) -> Result<Value, String> {
        // A-1: 300 x 200, 6 thick at y 47, two 6.2 wide slots 100 up from its bottom
        let slotted: Vec<[f64; 2]> = vec![
            [0.0, 0.0], [71.9, 0.0], [71.9, 100.0], [78.1, 100.0], [78.1, 0.0],
            [221.9, 0.0], [221.9, 100.0], [228.1, 100.0], [228.1, 0.0],
            [300.0, 0.0], [300.0, 200.0], [0.0, 200.0],
        ];
        let boxes = |name: &str| -> ([f64; 3], [f64; 3]) {
            match name {
                "Cat" | "SlabLabs working copy" => ([0.0, 0.0, 0.0], [300.0, 200.0, 200.0]),
                "A-1" => ([0.0, 47.0, 0.0], [300.0, 53.0, 200.0]),
                "B-1" => ([72.0, 0.0, 0.0], [78.0, 200.0, 200.0]),
                "Old A-1" => ([0.0, 97.0, 0.0], [300.0, 103.0, 200.0]),
                _ => ([1000.0, 0.0, 0.0], [1600.0, 18.0, 300.0]),
            }
        };
        move |command: &str, args: Value| match command {
            "inspect.measure" if args["names_only"] == true => Ok(json!({"bodies":
                (["Cat", "SlabLabs working copy", "A-1", "B-1", "Old A-1", "Shelf"].iter().map(|n| json!({"name": n})).collect::<Vec<_>>())})),
            "inspect.measure" => Ok(json!({"bodies": args["bodies"].as_array().unwrap().iter().map(|n| {
                let (lo, hi) = boxes(n.as_str().unwrap());
                json!({"name": n, "material": "Birch 6", "bbox": {"min": lo, "max": hi}})
            }).collect::<Vec<_>>()})),
            "component.list" => Ok(json!({"components": [
                {"id": 0, "name": "Design", "bodies": ["Cat", "Shelf"], "occurrences": []},
                {"id": 3, "name": "SlabLabs Output", "bodies": ["Old A-1"], "occurrences": [{"id": 4, "parent": 0}]},
                {"id": 5, "name": "SlabLabs Output (2)", "bodies": ["A-1", "B-1", "SlabLabs working copy"], "occurrences": [{"id": 6, "parent": 0}]}]})),
            "component.metadata" => Ok(json!({"metadata": {}})),
            "model.mesh" => {
                let name = args["body"].as_str().unwrap();
                assert!(!["Cat", "SlabLabs working copy", "Old A-1"].contains(&name), "{name} is meshed");
                if name == "A-1" {
                    Ok(prism(&slotted, 47.0, 6.0))
                } else {
                    let (lo, hi) = boxes(name);
                    Ok(box_mesh(lo, hi))
                }
            }
            other => Err(format!("unexpected {other}")),
        }
    }

    #[test]
    fn slablabs_slices_are_cut_and_its_source_copies_and_old_output_are_not() {
        let mut run = slab_design();
        let out = execute("flatten", &json!({"spacing": 3.175}), &mut run).unwrap();
        let names: Vec<&str> = out["panels"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(names, vec!["A-1", "B-1", "Shelf"], "{out}");
        let left: Vec<&str> = out["left_out"].as_array().unwrap().iter().map(|l| l["name"].as_str().unwrap()).collect();
        assert_eq!(left.len(), 3, "{left:?}");
        assert!(left.contains(&"Cat") && left.contains(&"SlabLabs working copy") && left.contains(&"Old A-1"));
        let a1 = &out["panels"][0];
        assert_eq!(a1["slablabs"], true);
        assert_eq!(a1["no_turn"], false);
        assert_eq!(a1["slots"]["slots"].as_array().unwrap().len(), 2);
        assert_eq!(a1["slots"]["dogboned"], true);
        assert!(a1["outline"].as_array().unwrap().len() > 12 + 4 * 4, "{}", a1["outline"]);
        // the shelf is not SlabLabs': grain kept, no slots looked for
        assert_eq!(out["panels"][2]["slablabs"], false);
        assert!(out["notes"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("Kerf handling to External")));
        assert!(out["checks"]["critical"].as_array().unwrap().is_empty());
    }

    #[test]
    fn slots_narrower_than_the_router_block_the_machine_files() {
        let mut run = slab_design();
        // the shop's 1/2 in router cannot enter a 6.2 slot
        let nested = crate::nest::entry(&json!({"spacing": 12.7}), &mut run).unwrap();
        let review = &nested["review"];
        assert_eq!(review["critical"].as_array().unwrap().len(), 1, "{review}");
        assert!(nested["message"].as_str().unwrap().contains("review: 1 critical"));
        let mut wrote: Vec<String> = Vec::new();
        let mut write = |path: &str, _: &[u8]| {
            wrote.push(path.to_string());
            Ok(())
        };
        let err = write_cix(&json!({"spacing": 12.7, "router_dia": 12.7}), &mut run, &mut no_file(), &mut write).unwrap_err();
        assert!(err.contains("Nothing written") && err.contains("narrower than the 12.7 mm router"), "{err}");
        // with an 1/8 in router the slots are cut and relieved; dogbones off leaves a warning to review
        let err = write_cix(&json!({"spacing": 3.175, "router_dia": 3.175, "dogbones": "off"}), &mut run, &mut no_file(), &mut write).unwrap_err();
        assert!(err.contains("square inner corners") && err.contains("enter review code"), "{err}");
        let code = err.split("enter review code ").nth(1).unwrap()[..6].to_string();
        write_cix(&json!({"spacing": 3.175, "router_dia": 3.175, "dogbones": "off", "review_code": code}), &mut run, &mut no_file(), &mut write).unwrap();
        drop(write);
        // only the last, acknowledged run wrote anything
        assert!(wrote.iter().any(|w| w == "report.txt"), "{wrote:?}");
        assert_eq!(wrote.iter().filter(|w| *w == "report.txt").count(), 1);
    }

    #[test]
    fn unknown_entry_is_an_error() {
        let mut run = |_: &str, _: Value| Ok(Value::Null);
        assert!(execute("nope", &json!({}), &mut run).is_err());
    }
}

#[cfg(all(target_arch = "wasm32", feature = "guest"))]
mod guest {
    wit_bindgen::generate!({ path: "wit", world: "cutwork" });

    use craft::plugin::types::{FieldFailure, PluginError};

    struct Cutwork;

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

    impl exports::craft::plugin::entry::Guest for Cutwork {
        fn execute(entry: String, params: String) -> Result<String, PluginError> {
            let params = serde_json::from_str(&params).map_err(|e| invalid(e.to_string()))?;
            let result = if entry == "cix" || entry == "setup" {
                let saved = craft::plugin::user_storage::get(crate::setup::KEY).map_err(|e| invalid(format!("{e:?}")))?;
                let mut write = |path: &str, data: &[u8]| {
                    craft::plugin::files::write_file(OUTPUT, path, data).map_err(|e| format!("{e:?}"))
                };
                // only with use_tooling_file: a read the grant refuses cancels the whole run
                let mut read = |path: &str| Ok(craft::plugin::files::read_file(OUTPUT, path).ok());
                if entry == "cix" {
                    crate::setup::write_machine_files(&params, saved.as_deref(), &mut run, &mut read, &mut write)
                } else {
                    crate::setup::save(&params, saved.as_deref(), &mut read, &mut write).and_then(|(keep, result)| {
                        craft::plugin::user_storage::set(crate::setup::KEY, &keep).map_err(|e| format!("could not save the setup: {e:?}"))?;
                        Ok(result)
                    })
                }
            } else if entry == "paths" {
                // a missing file is an answer, not a failed run
                let mut read = |path: &str| Ok(craft::plugin::files::read_file(OUTPUT, path).ok());
                crate::view::insert(&mut run, &mut read)
            } else {
                crate::execute(&entry, &params, &mut run)
            }
            .map_err(invalid)?;
            Ok(result.to_string())
        }
    }

    impl exports::craft::plugin::dialog_provider::Guest for Cutwork {
        fn update_fields(_entry: String, _values: String) -> Result<String, PluginError> {
            let saved = craft::plugin::user_storage::get(crate::setup::KEY).map_err(|e| invalid(format!("{e:?}")))?;
            Ok(crate::setup::hook(saved.as_deref()).to_string())
        }
    }

    export!(Cutwork);
}

#[cfg(test)]
mod carve_e2e {
    use super::*;

    #[test]
    fn rezero_writes_a_numbered_file_per_bit_and_an_unchosen_change_writes_nothing() {
        let params = json!({"v_tool": "V90", "match": "", "router_tool": "R", "review": "critical_only", "post": "gcode", "worklist": "none"});
        let job = |change: &str| {
            let mut p = params.clone();
            p["gcode_bit_change"] = json!(change);
            let mut files = Vec::new();
            let out = write_cix(&p, &mut sign, &mut |_| Ok(None), &mut |n, b| {
                files.push((n.to_string(), String::from_utf8_lossy(b).into_owned()));
                Ok(())
            });
            (out, files)
        };
        let (out, files) = job("choose");
        assert!(out.unwrap_err().contains("not written") && files.is_empty());
        let (out, files) = job("rezero");
        out.unwrap();
        let nc: Vec<&str> = files.iter().map(|f| f.0.as_str()).filter(|n| n.ends_with(".nc")).collect();
        assert!(nc.len() > 1 && nc[0].contains("_1of") && files.iter().all(|f| !f.1.contains('\u{c}')), "{nc:?}");
        let report = &files.iter().find(|f| f.0 == "report.txt").unwrap().1;
        assert!(report.contains("one per bit"), "{report}");
    }

    /// A 200 x 100 x 18 sign: a square O, a C, a fine line 0.6 wide and 0.5 deep, and a hole right through.
    fn sign(command: &str, _: Value) -> Result<Value, String> {
        let b = |x: f64, y: f64, x0: f64, y0: f64, x1: f64, y1: f64| x > x0 && x < x1 && y > y0 && y < y1;
        Ok(match command {
            "inspect.measure" => json!({"bodies": [{"name": "Sign", "material": "MDF"}]}),
            "model.faces" => json!({"faces": [{"index": 1, "surface_type": "plane", "plane_normal": [0, 0, 1]}]}),
            "component.list" => json!({"components": []}),
            _ => geom::tests::blocks(
                &[0.0, 20.0, 28.0, 52.0, 60.0, 80.0, 88.0, 110.0, 130.0, 160.0, 160.6, 180.0, 200.0],
                &[0.0, 20.0, 28.0, 62.0, 70.0, 80.0, 90.0, 100.0],
                &[0.0, 15.0, 17.5, 18.0],
                move |x, y, z| {
                    let o = b(x, y, 20.0, 20.0, 60.0, 70.0) && !b(x, y, 28.0, 28.0, 52.0, 62.0);
                    let c = b(x, y, 80.0, 20.0, 110.0, 70.0) && !b(x, y, 88.0, 28.0, 110.0, 62.0);
                    let line = b(x, y, 160.0, 20.0, 160.6, 70.0);
                    let through = b(x, y, 130.0, 80.0, 160.0, 90.0);
                    !(through || ((o || c) && z > 15.0) || (line && z > 17.5))
                },
            ),
        })
    }

    #[test]
    fn a_carved_face_is_carved_and_nothing_on_it_is_routed_or_cut_through() {
        let pick = json!([{"type": "face", "body": "Sign", "index": 1}]);
        let params = json!({"match": "", "carve_faces": pick, "v_tool": "V90", "router_tool": "R", "review": "critical_only"});
        let out = execute("flatten", &params, &mut sign).unwrap();
        let panel = &out["panels"][0];
        assert_eq!(panel["carve"].as_array().unwrap().len(), 3, "{panel}");
        assert!(panel["ops"].as_array().unwrap().iter().all(|o| o["through"] == true), "{panel}");
        assert_eq!(panel["holes"].as_array().unwrap().len(), 1);
        let mut inner: Vec<usize> = panel["carve"].as_array().unwrap().iter().map(|r| r["holes"].as_array().unwrap().len()).collect();
        inner.sort();
        assert_eq!(inner, [0, 0, 1]);
        let tools = tooling::Tooling::from_options(&params).unwrap();
        let nc = gcode::Opts::from_options(&params).unwrap();
        let (text, notes) = gcode::panel_nc(panel, &tools, &nc).unwrap();
        assert!(text.contains("V-bit") && notes.iter().any(|n| n.starts_with("V-CARVE")), "{text}\n{notes:?}");
        // the O's strokes are 8 wide: 4 deep with a 90 degree bit
        assert!(text.contains("Z-4 ") || text.contains("Z-4\n"), "{text}");
        let (cix, _) = cix::panel_cix(panel, &tools);
        assert!(cix.contains("TNM,VALUE=\"V90\""), "{cix}");
        assert!(!cix.contains("NAME=ISO"));
        let iso = tooling::Tooling { carve_iso: true, ..tools.clone() };
        let (cix, _) = cix::panel_cix(panel, &iso);
        assert!(cix.contains("VALUE=\"G179\"") && cix.contains("G01 X"), "{cix}");
        let none = tooling::Tooling { v_tool: String::new(), ..tools };
        assert!(cix::panel_cix(panel, &none).1.iter().any(|n| n.starts_with("NOT CUT")));
    }

    #[test]
    fn a_fine_line_nobody_picked_is_engraved_when_a_v_tool_is_named() {
        let params = json!({"match": "", "v_tool": "V90", "router_tool": "R", "review": "critical_only", "gcode_bit_change": "measures"});
        let out = execute("flatten", &params, &mut sign).unwrap();
        let panel = &out["panels"][0];
        let tools = tooling::Tooling::from_options(&params).unwrap();
        let nc = gcode::Opts::from_options(&params).unwrap();
        let (text, notes) = gcode::panel_nc(panel, &tools, &nc).unwrap();
        assert!(notes.iter().any(|n| n.starts_with("ENGRAVE  Sign: 1 fine")), "{notes:?}");
        // 0.6 wide with a 90 degree bit: 0.3 deep, so the line keeps its width
        assert!(text.contains("V-bit") && (text.contains("Z-0.3 ") || text.contains("Z-0.3\n")), "{text}");
        assert!(!notes.iter().any(|n| n.contains("0.6 wide") || n.contains("0.6000 wide")), "{notes:?}");
        let (cix, notes) = cix::panel_cix(panel, &tools);
        assert!(cix.contains("TNM,VALUE=\"V90\"") && notes.iter().any(|n| n.starts_with("ENGRAVE")), "{notes:?}");
        assert!(!notes.iter().any(|n| n.contains("0.6 wide") || n.contains("0.6000 wide")), "{notes:?}");
        let none = tooling::Tooling { v_tool: String::new(), ..tools };
        for notes in [gcode::panel_nc(panel, &none, &nc).unwrap().1, cix::panel_cix(panel, &none).1] {
            assert!(notes.iter().any(|n| n.starts_with("NOT CUT") && (n.contains("0.6 wide") || n.contains("0.6000 wide"))), "{notes:?}");
            assert!(notes.iter().any(|n| n.contains("tick V-bit in Machine setup and name it")), "{notes:?}");
        }
    }
}

#[cfg(test)]
mod manifest {
    use serde_json::Value;

    /// The commands `source` runs, from its `run("family.name"` calls outside its tests.
    fn commands(source: &str) -> impl Iterator<Item = &str> {
        let code = source.split("#[cfg(test)]").next().unwrap_or("");
        code.split("run(").skip(1).filter_map(|rest| rest.trim_start().strip_prefix('"')?.split('"').next())
    }

    /// SolidCraft refuses a command that `runtime.commands` does not name, and the whole run with
    /// it. Mocked tests cannot see that, so the source is read.
    #[test]
    fn every_command_the_code_runs_is_listed_in_the_manifest() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        // the exporter has no menu commands: these modules are only reached from those
        for (manifest, not_in) in [("plugin.json", &[][..]), ("cix-export/plugin.json", &["model.rs", "section.rs", "view.rs"][..])] {
            let text = std::fs::read_to_string(src.parent().unwrap().join(manifest)).unwrap();
            let listed: Value = serde_json::from_str(&text).unwrap();
            let listed: Vec<&str> = listed["runtime"]["commands"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
            let mut found = 0;
            for file in std::fs::read_dir(&src).unwrap().map(|f| f.unwrap().path()) {
                if not_in.iter().any(|n| file.ends_with(n)) {
                    continue;
                }
                for command in commands(&std::fs::read_to_string(&file).unwrap()) {
                    found += 1;
                    assert!(listed.contains(&command), "{} runs `{command}`, which {manifest} does not list", file.display());
                }
            }
            assert!(found > 3, "{manifest}: {found}");
        }
    }
}
