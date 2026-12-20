//! Section lines: cut solid bodies into sheet parts along lines drawn in a sketch, as Pytha's
//! section lines do, so a block drawn as a worktop or carcass becomes boards to lay flat and nest.
//!
//! Each chain of joined sketch curves (lines, arcs, splines; construction curves left out) cuts
//! through every body it is drawn over, with SolidCraft's own Split Body (`solid.split_body`).
//! A line must reach the edge (or another line that has cut) unless `extend` is on, which
//! continues open ends along their tangents: off by default, since an end continued past where it
//! was drawn also cuts pieces it was never drawn over. The pieces are renamed after the body they came from,
//! `Worktop 1`, `Worktop 2`..., in order along the sketch's x then y, keep its material (Split
//! Body keeps it), and each is checked to be one even thickness. They are then ordinary panels to
//! `layflat` and `nest`.
//!
//! SolidCraft cancels the whole run when any command a plugin calls fails, so a split is only
//! asked for where it will go through: each piece's mesh is projected onto the sketch, and a
//! chain cuts a piece when it passes over the piece's inside and (unless `extend`) both its ends
//! lie outside the piece or on its edge.

use crate::Run;
use serde_json::{json, Value};

/// Points closer than this (mm) are one point when curves are joined into chains.
const JOIN: f64 = 0.01;
/// How far inside a body's box (mm) a drawn point must be to count as drawn over the body.
const INSIDE: f64 = 0.5;

type P3 = [f64; 3];

fn p2(v: &Value) -> Option<[f64; 2]> {
    Some([v[0].as_f64()?, v[1].as_f64()?])
}

fn p3(v: &Value) -> Option<P3> {
    Some([v[0].as_f64()?, v[1].as_f64()?, v[2].as_f64()?])
}

/// The sketch's plane: origin, x and y directions, in the world.
struct Plane {
    origin: P3,
    x: P3,
    y: P3,
}

impl Plane {
    fn of(sketch: &Value) -> Option<Plane> {
        let w = if sketch["world_plane"].is_object() { &sketch["world_plane"] } else { &sketch["plane"] };
        Some(Plane { origin: p3(&w["origin"])?, x: p3(&w["x_dir"])?, y: p3(&w["y_dir"])? })
    }

    fn world(&self, p: [f64; 2]) -> P3 {
        [0, 1, 2].map(|i| self.origin[i] + p[0] * self.x[i] + p[1] * self.y[i])
    }

    /// The world axis closest to the sketch's normal: a body's box is tested on the other two.
    fn normal_axis(&self) -> usize {
        let n = [
            self.x[1] * self.y[2] - self.x[2] * self.y[1],
            self.x[2] * self.y[0] - self.x[0] * self.y[2],
            self.x[0] * self.y[1] - self.x[1] * self.y[0],
        ];
        (0..3).max_by(|&a, &b| n[a].abs().total_cmp(&n[b].abs())).unwrap_or(2)
    }

    /// Where a world point lies along the sketch's x and y, for ordering pieces.
    fn local(&self, p: P3) -> [f64; 2] {
        let d = [0, 1, 2].map(|i| p[i] - self.origin[i]);
        let dot = |a: P3| d[0] * a[0] + d[1] * a[1] + d[2] * a[2];
        [dot(self.x), dot(self.y)]
    }
}

/// One drawn curve: its id, its ends (sketch point ids and positions) and points along it.
#[derive(Clone, Debug)]
struct Curve {
    id: String,
    ends: [(String, [f64; 2]); 2],
    samples: Vec<[f64; 2]>,
}

fn curve_of(c: &Value) -> Option<Curve> {
    if c["construction"] == true {
        return None;
    }
    // A spline lists no start or end of its own: its first and last fit points are its ends.
    let fit: Vec<[f64; 2]> = c["points_at"].as_array().into_iter().flatten().filter_map(p2).collect();
    let fit_names: Vec<&str> = c["points"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let a = p2(&c["start_at"]).or_else(|| fit.first().copied())?;
    let b = p2(&c["end_at"]).or_else(|| fit.last().copied())?;
    let mut samples = Vec::new();
    match (c["type"].as_str(), p2(&c["center_at"]), c["radius"].as_f64()) {
        (Some("arc"), Some(m), Some(r)) => {
            // Arcs run counter-clockwise from start to end.
            let t0 = (a[1] - m[1]).atan2(a[0] - m[0]);
            let mut t1 = (b[1] - m[1]).atan2(b[0] - m[0]);
            while t1 <= t0 {
                t1 += std::f64::consts::TAU;
            }
            for k in 0..=16 {
                let t = t0 + (t1 - t0) * k as f64 / 16.0;
                samples.push([m[0] + r * t.cos(), m[1] + r * t.sin()]);
            }
        }
        _ => {
            // Lines, and the chord of anything else: fit points when the sketch lists them.
            samples.push(a);
            samples.extend(fit.iter().copied());
            samples.push(b);
            samples.dedup_by(|p, q| (p[0] - q[0]).abs() < JOIN && (p[1] - q[1]).abs() < JOIN);
            let mut fine = vec![samples[0]];
            for w in samples.windows(2) {
                for k in 1..=8 {
                    let t = k as f64 / 8.0;
                    fine.push([w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t]);
                }
            }
            samples = fine;
        }
    }
    let name = |key: &str, or: Option<&&str>| c[key].as_str().or(or.copied()).unwrap_or_default().to_string();
    let ends = [(name("start", fit_names.first()), a), (name("end", fit_names.last()), b)];
    Some(Curve { id: c["id"].as_str()?.to_string(), ends, samples })
}

fn same(a: &(String, [f64; 2]), b: &(String, [f64; 2])) -> bool {
    (!a.0.is_empty() && a.0 == b.0) || ((a.1[0] - b.1[0]).abs() < JOIN && (a.1[1] - b.1[1]).abs() < JOIN)
}

/// The curves joined end to end into chains, each in order along itself. Where three or more
/// curves meet at a point (a T), that group cannot be one chain, so each of its curves cuts on
/// its own.
fn chains(curves: &[Curve]) -> Vec<Vec<Curve>> {
    let n = curves.len();
    let meets = |i: usize, j: usize| curves[i].ends.iter().any(|a| curves[j].ends.iter().any(|b| same(a, b)));
    // Groups of touching curves.
    let mut group: Vec<usize> = (0..n).collect();
    fn root(g: &mut Vec<usize>, i: usize) -> usize {
        let mut r = i;
        while g[r] != r {
            r = g[r];
        }
        g[i] = r;
        r
    }
    for i in 0..n {
        for j in i + 1..n {
            if meets(i, j) {
                let (a, b) = (root(&mut group, i), root(&mut group, j));
                group[a] = b;
            }
        }
    }
    let mut out = Vec::new();
    let mut seen = vec![false; n];
    for i in 0..n {
        if seen[i] {
            continue;
        }
        let r = root(&mut group, i);
        let members: Vec<usize> = (0..n).filter(|&k| root(&mut group, k) == r).collect();
        members.iter().for_each(|&k| seen[k] = true);
        // How many curve ends meet at each end of each member.
        let degree = |k: usize, e: usize| members.iter().filter(|&&m| curves[m].ends.iter().any(|b| same(&curves[k].ends[e], b))).count();
        let branched = members.iter().any(|&k| degree(k, 0) > 2 || degree(k, 1) > 2);
        if branched {
            out.extend(members.iter().map(|&k| vec![curves[k].clone()]));
            continue;
        }
        // Walk from a free end (an open chain) or from any member (a closed loop).
        let start = members.iter().copied().find(|&k| degree(k, 0) == 1 || degree(k, 1) == 1).unwrap_or(members[0]);
        let mut chain = vec![curves[start].clone()];
        let mut used = vec![start];
        let mut tip = if degree(start, 1) == 1 && degree(start, 0) > 1 { 0 } else { 1 };
        loop {
            let at = &curves[*used.last().unwrap()].ends[tip];
            let Some((k, e)) = members
                .iter()
                .filter(|k| !used.contains(k))
                .find_map(|&k| (0..2).find(|&e| same(at, &curves[k].ends[e])).map(|e| (k, e)))
            else {
                break;
            };
            chain.push(curves[k].clone());
            used.push(k);
            tip = 1 - e;
        }
        out.push(chain);
    }
    out
}

/// Whether any drawn point of the chain lies over the body's box (seen along the sketch normal).
fn drawn_over(chain: &[Curve], plane: &Plane, body: &Value) -> bool {
    let (Some(lo), Some(hi)) = (p3(&body["bbox"]["min"]), p3(&body["bbox"]["max"])) else { return false };
    let skip = plane.normal_axis();
    chain.iter().flat_map(|c| c.samples.iter()).any(|&p| {
        let w = plane.world(p);
        (0..3).filter(|&i| i != skip).all(|i| w[i] > lo[i] + INSIDE && w[i] < hi[i] - INSIDE)
    })
}

/// A piece seen along the sketch's normal: its mesh triangles in sketch coordinates.
struct Shadow {
    tris: Vec<[[f64; 2]; 3]>,
}

impl Shadow {
    /// From `model.mesh` (component-local) and the body's world box from `inspect.measure`: the
    /// mesh is moved onto the box. None when the two boxes differ in size (a turned component).
    fn of(mesh: &Value, body: &Value, plane: &Plane, tolerance: f64) -> Option<Shadow> {
        let pts: Vec<P3> = mesh["positions"].as_array()?.iter().filter_map(p3).collect();
        let (lo, hi) = (p3(&body["bbox"]["min"])?, p3(&body["bbox"]["max"])?);
        let mut mlo = [f64::MAX; 3];
        let mut mhi = [f64::MIN; 3];
        for p in &pts {
            for i in 0..3 {
                mlo[i] = mlo[i].min(p[i]);
                mhi[i] = mhi[i].max(p[i]);
            }
        }
        // A mesh's corners lie on the body, so its box can fall short of the body's by up to the
        // mesh tolerance.
        if (0..3).any(|i| ((mhi[i] - mlo[i]) - (hi[i] - lo[i])).abs() > 0.05 + tolerance) {
            return None;
        }
        let shift = [0, 1, 2].map(|i| lo[i] - mlo[i]);
        let at = |k: u64| -> Option<[f64; 2]> {
            let p = pts.get(k as usize)?;
            Some(plane.local([p[0] + shift[0], p[1] + shift[1], p[2] + shift[2]]))
        };
        let tris = mesh["triangles"]
            .as_array()?
            .iter()
            .filter_map(|t| Some([at(t[0].as_u64()?)?, at(t[1].as_u64()?)?, at(t[2].as_u64()?)?]))
            .filter(|t| ((t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[1][1] - t[0][1]) * (t[2][0] - t[0][0])).abs() > 1e-6)
            .collect();
        Some(Shadow { tris })
    }

    fn covers(&self, p: [f64; 2]) -> bool {
        self.tris.iter().any(|t| {
            let d = |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
            let (d1, d2, d3) = (d(t[0], t[1]), d(t[1], t[2]), d(t[2], t[0]));
            let e = 1e-9;
            (d1 >= -e && d2 >= -e && d3 >= -e) || (d1 <= e && d2 <= e && d3 <= e)
        })
    }

    /// Inside the piece by more than INSIDE every way, not on or near its edge.
    fn inside(&self, p: [f64; 2]) -> bool {
        // Eight ways round, so the inner corner of an L (where a line that cut it turned) is
        // not inside.
        (0..9).all(|k| {
            let (dx, dy) = ((k % 3) as f64 - 1.0, (k / 3) as f64 - 1.0);
            self.covers([p[0] + dx * INSIDE, p[1] + dy * INSIDE])
        })
    }
}

/// Whether Split Body will cut this piece with this chain, judged before asking it.
fn will_cut(chain: &[Curve], shadow: &Shadow, extend: bool) -> bool {
    let crosses = chain.iter().flat_map(|c| c.samples.iter()).any(|&p| shadow.inside(p));
    if !crosses || extend {
        return crosses;
    }
    let first = &chain[0];
    let last = &chain[chain.len() - 1];
    let closed = chain.len() > 1 && first.ends.iter().any(|a| last.ends.iter().any(|b| same(a, b)))
        || chain.len() == 1 && same(&first.ends[0], &first.ends[1]);
    if closed {
        return true;
    }
    // The chain's two free ends: the ends of the first and last curves not shared with a neighbour.
    let free = |c: &Curve, other: Option<&Curve>| -> Vec<[f64; 2]> {
        c.ends.iter().filter(|e| other.map_or(true, |o| !o.ends.iter().any(|b| same(e, b)))).map(|e| e.1).collect()
    };
    let ends: Vec<[f64; 2]> = if chain.len() == 1 {
        vec![first.ends[0].1, first.ends[1].1]
    } else {
        let mut v = free(first, chain.get(1));
        v.extend(free(last, chain.get(chain.len() - 2)));
        v
    };
    ends.iter().all(|&p| !shadow.inside(p))
}

/// The mesh tolerance for a body: fine for flat and round faces, coarse for free-form ones (a
/// sculpted or textured top), whose fine mesh runs past the app's limit on what a plugin may read
/// (16384 triangles). The shadow only has to tell inside from outside.
fn mesh_tolerance(body: &Value) -> f64 {
    if crate::mesh::free_form(body) {
        1.0
    } else {
        0.1
    }
}

fn mesh_shadow(name: &str, body: &Value, plane: &Plane, run: Run) -> Result<Option<Shadow>, String> {
    let tolerance = mesh_tolerance(body);
    let mesh = run("model.mesh", json!({"body": name, "tolerance": tolerance}))?;
    Ok(Shadow::of(&mesh, body, plane, tolerance))
}

/// The `section` entry: params `sketch` (name or id; empty: the sketch being edited) and
/// `match` (only bodies whose name contains it; empty: every body the lines are drawn over) and
/// `extend` (continue lines past their ends; default false).
pub fn entry(params: &Value, run: Run) -> Result<Value, String> {
    let wanted = params["sketch"].as_str().map(str::trim).unwrap_or_default();
    let ask = match (wanted.parse::<i64>(), wanted.is_empty()) {
        (_, true) => json!({}),
        (Ok(id), _) => json!({"sketch": id}),
        (Err(_), _) => json!({"sketch": wanted}),
    };
    let sketch = run("sketch.inspect", ask).map_err(|e| {
        if wanted.is_empty() {
            format!("Name the sketch with the section lines, or open it for editing first ({e})")
        } else {
            format!("No sketch `{wanted}`: {e}")
        }
    })?;
    let sketch_id = sketch["id"].as_i64().ok_or("the sketch has no id")?;
    let sketch_name = sketch["name"].as_str().unwrap_or(wanted).to_string();
    let plane = Plane::of(&sketch).ok_or("the sketch has no plane: section lines need a flat sketch")?;
    let curves: Vec<Curve> = sketch["curves"].as_array().into_iter().flatten().filter_map(curve_of).collect();
    if curves.is_empty() {
        return Err(format!("Sketch `{sketch_name}` has no lines to cut along (construction lines are left out)"));
    }
    let chains = chains(&curves);

    let only = params["match"].as_str().unwrap_or_default();
    let names = crate::panel_names(only, run)?;
    if names.is_empty() {
        return Err("no bodies to cut".into());
    }
    let measured = run("inspect.measure", json!({"bodies": crate::names_of(&names)}))?;
    let bodies: Vec<Value> = measured["bodies"].as_array().cloned().unwrap_or_default();

    let extend = params["extend"] == true;
    let mut warnings: Vec<String> = Vec::new();
    let mut results = Vec::new();
    for body in &bodies {
        let Some(base) = body["name"].as_str() else { continue };
        if !chains.iter().any(|c| drawn_over(c, &plane, body)) {
            continue;
        }
        // A second placing of a component (Paste (Instance)) is read and cut by its definition
        // only, which every placing shares: it is not cut here.
        if let Some(b) = names.iter().find(|n| n.name == base && n.name != n.definition) {
            warnings.push(format!("{base} is another placing of {} (Paste (Instance)), so it was left uncut", b.definition));
            continue;
        }
        // The body's pieces as it is cut, each with its measure and its shadow on the sketch. A
        // line that ends on another (a T) only reaches the edge once that one has cut, so go
        // round again while anything still cuts.
        let Some(first) = mesh_shadow(base, body, &plane, run)? else {
            warnings.push(format!("{base} is in a turned component, so it was left uncut"));
            continue;
        };
        let mut pieces: Vec<(Value, Shadow)> = vec![(body.clone(), first)];
        let mut cuts = 0;
        let mut cut_by = vec![false; chains.len()];
        for _ in 0..=chains.len() {
            let before = cuts;
            for (n, chain) in chains.iter().enumerate() {
                let ids: Vec<&str> = chain.iter().map(|c| c.id.as_str()).collect();
                let mut k = 0;
                while k < pieces.len() {
                    let name = pieces[k].0["name"].as_str().unwrap_or_default().to_string();
                    if !drawn_over(chain, &plane, &pieces[k].0) || !will_cut(chain, &pieces[k].1, extend) {
                        k += 1;
                        continue;
                    }
                    let args = json!({"body": name, "sketch": sketch_id, "curves": ids, "extend": extend});
                    let done = run("solid.split_body", args)?;
                    cuts += 1;
                    cut_by[n] = true;
                    let mut fresh = vec![name.clone()];
                    fresh.extend(done["created_bodies"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from));
                    let m = run("inspect.measure", json!({"bodies": fresh}))?;
                    pieces.remove(k);
                    for b in m["bodies"].as_array().cloned().unwrap_or_default() {
                        let nm = b["name"].as_str().unwrap_or_default().to_string();
                        match mesh_shadow(&nm, &b, &plane, run)? {
                            Some(sh) => pieces.push((b, sh)),
                            None => return Err(format!("{nm}: could not read its mesh after the cut")),
                        }
                    }
                }
            }
            if cuts == before {
                break;
            }
        }
        let mut pieces: Vec<Value> = pieces.into_iter().map(|(b, _)| b).collect();
        for (n, chain) in chains.iter().enumerate() {
            if !cut_by[n] && drawn_over(chain, &plane, body) {
                let ids: Vec<&str> = chain.iter().map(|c| c.id.as_str()).collect();
                warnings.push(format!(
                    "{base}: line {} stops short of an edge, so it cut nothing. Draw it to the edge or past it, or turn on Extend lines",
                    ids.join("+")
                ));
            }
        }
        if cuts == 0 || pieces.len() < 2 {
            continue;
        }
        // Order along the sketch's x, then y (1 mm rows), and name them after the body.
        let at = |p: &Value| p3(&p["center_of_mass"]).map(|c| plane.local(c)).unwrap_or([0.0, 0.0]);
        pieces.sort_by(|a, b| {
            let (pa, pb) = (at(a), at(b));
            let dx = pa[0] - pb[0];
            if dx.abs() > 1.0 { dx.total_cmp(&0.0) } else { pa[1].total_cmp(&pb[1]) }
        });
        let old: Vec<String> = pieces.iter().filter_map(|p| p["name"].as_str().map(String::from)).collect();
        // Two passes so no new name meets an old one still in use.
        for (k, name) in old.iter().enumerate() {
            run("body.rename", json!({"body": name, "name": format!("{base} ~section {}", k + 1)}))?;
        }
        let mut parts = Vec::new();
        for k in 0..old.len() {
            let name = format!("{base} {}", k + 1);
            run("body.rename", json!({"body": format!("{base} ~section {}", k + 1), "name": name}))?;
            let thickness = pieces[k]["bbox"].clone();
            let thickness = (|| {
                let ax = plane.normal_axis();
                Some(thickness["max"][ax].as_f64()? - thickness["min"][ax].as_f64()?)
            })()
            .map(|t| (t * 1000.0).round() / 1000.0);
            parts.push(json!({"name": name, "thickness": thickness}));
        }
        results.push(json!({"body": base, "pieces": parts}));
    }

    let count: usize = results.iter().map(|r| r["pieces"].as_array().map_or(0, Vec::len)).sum();
    let message = if results.is_empty() {
        format!("The lines of `{sketch_name}` are not drawn over any body, so nothing was cut")
    } else {
        format!("Cut {} bodies into {count} parts along `{sketch_name}`", results.len())
    };
    Ok(json!({"sketch": sketch_name, "cut": results, "warnings": warnings, "message": message}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: &str, a: [f64; 2], b: [f64; 2], start: &str, end: &str) -> Value {
        json!({"id": id, "type": "line", "start": start, "end": end, "start_at": a, "end_at": b, "construction": false})
    }

    #[test]
    fn joined_lines_are_one_chain_in_order_and_a_t_cuts_on_its_own() {
        let cs: Vec<Curve> = [
            line("l3", [1600.0, 300.0], [2450.0, 300.0], "l2.end", "l3.end"),
            line("l1", [800.0, -50.0], [800.0, 650.0], "l1.start", "l1.end"),
            line("l2", [1600.0, -50.0], [1600.0, 300.0], "l2.start", "l2.end"),
        ]
        .iter()
        .filter_map(curve_of)
        .collect();
        let ch = chains(&cs);
        let ids: Vec<Vec<&str>> = ch.iter().map(|c| c.iter().map(|x| x.id.as_str()).collect()).collect();
        assert!(ids.contains(&vec!["l1"]));
        assert!(ids.contains(&vec!["l3", "l2"]) || ids.contains(&vec!["l2", "l3"]));

        let t: Vec<Curve> = [
            line("a", [0.0, 0.0], [100.0, 0.0], "a.s", "a.e"),
            line("b", [100.0, 0.0], [200.0, 0.0], "a.e", "b.e"),
            line("c", [100.0, 0.0], [100.0, 50.0], "c.s", "c.e"),
        ]
        .iter()
        .filter_map(curve_of)
        .collect();
        assert_eq!(chains(&t).len(), 3);
    }

    #[test]
    fn an_arc_is_sampled_counter_clockwise() {
        let c = curve_of(&json!({"id": "a1", "type": "arc", "start": "s", "end": "e", "center_at": [1922.0, 150.0],
            "radius": 178.0, "start_at": [2000.0, -10.0], "end_at": [2000.0, 310.0]}))
        .unwrap();
        let mid = c.samples[8];
        assert!((mid[0] - 2100.0).abs() < 0.5 && (mid[1] - 150.0).abs() < 0.5, "{mid:?}");
    }

    /// A box's mesh, as `model.mesh` gives it.
    fn box_mesh(lo: [f64; 3], hi: [f64; 3]) -> Value {
        let c = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
        let pos: Vec<[f64; 3]> = (0..8).map(c).collect();
        let tri = [[0, 1, 3], [0, 3, 2], [4, 7, 5], [4, 6, 7], [0, 5, 1], [0, 4, 5], [2, 3, 7], [2, 7, 6], [0, 2, 6], [0, 6, 4], [1, 5, 7], [1, 7, 3]];
        json!({"positions": pos, "triangles": tri})
    }

    #[test]
    fn a_line_must_reach_the_edge_unless_extended() {
        let plane = Plane { origin: [0.0, 0.0, 36.0], x: [1.0, 0.0, 0.0], y: [0.0, 1.0, 0.0] };
        let body = json!({"bbox": {"min": [0, 0, 0], "max": [800, 600, 36]}});
        // the mesh in its component's frame, 100 mm off: moved onto the world box
        let sh = Shadow::of(&box_mesh([100.0, 0.0, 0.0], [900.0, 600.0, 36.0]), &body, &plane, 0.1).unwrap();
        let one = |a, b| vec![curve_of(&line("l", a, b, "s", "e")).unwrap()];
        assert!(will_cut(&one([400.0, -50.0], [400.0, 650.0]), &sh, false), "drawn past both edges");
        assert!(will_cut(&one([400.0, 0.0], [400.0, 600.0]), &sh, false), "drawn edge to edge");
        assert!(!will_cut(&one([400.0, 0.0], [400.0, 300.0]), &sh, false), "stops short");
        assert!(will_cut(&one([400.0, 0.0], [400.0, 300.0]), &sh, true), "stops short, extended");
        assert!(!will_cut(&one([900.0, 0.0], [900.0, 600.0]), &sh, true), "beside the piece");
        // An L (a 2400 x 600 top with 1600..2400 x 0..300 cut away) and the chain that cut it.
        let l = json!({"positions": [[0,0,0],[1600,0,0],[1600,300,0],[2400,300,0],[2400,600,0],[0,600,0],[0,0,36],[1600,0,36],[1600,300,36],[2400,300,36],[2400,600,36],[0,600,36]],
            "triangles": [[6,7,8],[6,8,11],[8,9,10],[8,10,11]]});
        let lb = json!({"bbox": {"min": [0, 0, 0], "max": [2400, 600, 36]}});
        let lsh = Shadow::of(&l, &lb, &plane, 0.1).unwrap();
        let chain = chains(&[
            curve_of(&line("l1", [1600.0, -50.0], [1600.0, 300.0], "a", "b")).unwrap(),
            curve_of(&line("l2", [1600.0, 300.0], [2450.0, 300.0], "b", "c")).unwrap(),
        ]);
        assert!(!will_cut(&chain[0], &lsh, false), "the L's own edge");
        let turned = json!({"bbox": {"min": [0, 0, 0], "max": [600, 800, 36]}});
        assert!(Shadow::of(&box_mesh([0.0; 3], [800.0, 600.0, 36.0]), &turned, &plane, 0.1).is_none());
    }

    /// A fake design: a 2400 x 600 x 36 worktop and a sketch on its top with one line at x 800.
    #[test]
    fn a_worktop_is_cut_in_two_and_named_in_order() {
        let mut bodies: Vec<(String, [f64; 3], [f64; 3])> =
            vec![("Worktop".into(), [0.0, 0.0, 0.0], [2400.0, 600.0, 36.0]), ("HW hinge".into(), [0.0; 3], [1.0; 3])];
        let mut log = Vec::new();
        let mut run = |cmd: &str, args: Value| -> Result<Value, String> {
            log.push(cmd.to_string());
            let measure = |b: &(String, [f64; 3], [f64; 3])| {
                let c = [0, 1, 2].map(|i| (b.1[i] + b.2[i]) / 2.0);
                json!({"name": b.0, "bbox": {"min": b.1, "max": b.2}, "center_of_mass": c})
            };
            match cmd {
                "sketch.inspect" => Ok(json!({"id": 7, "name": "Joints",
                    "world_plane": {"origin": [0, 0, 36], "x_dir": [1, 0, 0], "y_dir": [0, 1, 0]},
                    "curves": [line("l1", [800.0, -50.0], [800.0, 650.0], "l1.start", "l1.end"),
                               {"id": "c9", "type": "line", "construction": true, "start_at": [0, 0], "end_at": [1, 1]}]})),
                "inspect.measure" if args["names_only"] == true => {
                    Ok(json!({"bodies": bodies.iter().map(|b| json!({"name": b.0})).collect::<Vec<_>>()}))
                }
                "inspect.measure" => {
                    let want: Vec<&str> = args["bodies"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
                    Ok(json!({"bodies": bodies.iter().filter(|b| want.contains(&b.0.as_str())).map(measure).collect::<Vec<_>>()}))
                }
                "solid.split_body" => {
                    assert_eq!(args["curves"], json!(["l1"]));
                    // Like SolidCraft: the old name keeps the far piece.
                    let i = bodies.iter().position(|b| b.0 == args["body"]).unwrap();
                    let b = bodies[i].clone();
                    bodies[i].1[0] = 800.0;
                    bodies.push((format!("{} (1)", b.0), b.1, [800.0, b.2[1], b.2[2]]));
                    Ok(json!({"created_bodies": [format!("{} (1)", b.0)]}))
                }
                "body.rename" => {
                    let b = bodies.iter_mut().find(|b| b.0 == args["body"]).unwrap();
                    b.0 = args["name"].as_str().unwrap().into();
                    Ok(json!({}))
                }
                "model.mesh" => {
                    let b = bodies.iter().find(|b| b.0 == args["body"]).unwrap();
                    Ok(box_mesh(b.1, b.2))
                }
                other => Err(format!("unexpected {other}")),
            }
        };
        let out = entry(&json!({"sketch": "Joints"}), &mut run).unwrap();
        assert_eq!(out["cut"][0]["pieces"][0]["name"], "Worktop 1");
        assert_eq!(out["cut"][0]["pieces"][1]["thickness"], 36.0);
        assert!(out["warnings"].as_array().unwrap().is_empty());
        let first = bodies.iter().find(|b| b.0 == "Worktop 1").unwrap();
        assert_eq!(first.2[0], 800.0, "piece 1 is the one at the sketch's left");
        assert_eq!(log.iter().filter(|c| *c == "solid.split_body").count(), 1);
    }

    #[test]
    fn a_line_short_of_the_edge_cuts_nothing_and_says_so() {
        let mut run = |cmd: &str, args: Value| -> Result<Value, String> {
            match cmd {
                "sketch.inspect" => Ok(json!({"id": 3, "name": "S",
                    "plane": {"origin": [0, 0, 18], "x_dir": [1, 0, 0], "y_dir": [0, 1, 0]},
                    "curves": [line("l1", [200.0, 0.0], [200.0, 300.0], "l1.start", "l1.end")]})),
                "inspect.measure" if args["names_only"] == true => Ok(json!({"bodies": [{"name": "Side"}]})),
                "inspect.measure" => Ok(json!({"bodies": [{"name": "Side", "bbox": {"min": [0, 0, 0], "max": [800, 600, 18]}}]})),
                "model.mesh" => Ok(box_mesh([0.0; 3], [800.0, 600.0, 18.0])),
                other => Err(format!("unexpected {other}")),
            }
        };
        let out = entry(&json!({"sketch": "S"}), &mut run).unwrap();
        assert!(out["cut"].as_array().unwrap().is_empty());
        assert!(out["warnings"][0].as_str().unwrap().contains("stops short"), "{out}");
    }

    #[test]
    fn a_second_placing_is_left_uncut_and_never_named_to_the_app() {
        let mut run = |cmd: &str, args: Value| -> Result<Value, String> {
            match cmd {
                "sketch.inspect" => Ok(json!({"id": 3, "name": "S",
                    "plane": {"origin": [0, 0, 18], "x_dir": [1, 0, 0], "y_dir": [0, 1, 0]},
                    "curves": [line("l1", [400.0, -50.0], [400.0, 650.0], "l1.start", "l1.end")]})),
                "inspect.measure" if args["names_only"] == true => {
                    Ok(json!({"bodies": [{"name": "Top (Base:2)", "definition": "Top"}]}))
                }
                "inspect.measure" => {
                    Ok(json!({"bodies": [{"name": "Top (Base:2)", "bbox": {"min": [0, 0, 0], "max": [800, 600, 18]}}]}))
                }
                other => Err(format!("unexpected {other} {args}")),
            }
        };
        let out = entry(&json!({"sketch": "S"}), &mut run).unwrap();
        assert!(out["cut"].as_array().unwrap().is_empty());
        assert!(out["warnings"][0].as_str().unwrap().contains("another placing of Top"), "{out}");
    }

    #[test]
    fn free_form_bodies_mesh_coarser() {
        assert_eq!(mesh_tolerance(&json!({"face_types": {"plane": 6}})), 0.1);
        assert_eq!(mesh_tolerance(&json!({"face_types": {"plane": 8, "cylinder": 2}})), 0.1);
        assert_eq!(mesh_tolerance(&json!({"face_types": {"plane": 5, "other": 12}})), 1.0);
        assert_eq!(mesh_tolerance(&json!({})), 0.1);
    }

    #[test]
    fn a_spline_is_read_from_its_fit_points() {
        let s = json!({"id": "s1", "type": "spline", "construction": false, "points": ["p1", "p2", "p3"],
            "points_at": [[230.0, -170.0], [280.0, 0.0], [220.0, 170.0]]});
        let c = curve_of(&s).expect("a spline is a section line");
        assert_eq!(c.ends[0], ("p1".to_string(), [230.0, -170.0]));
        assert_eq!(c.ends[1], ("p3".to_string(), [220.0, 170.0]));
        assert!(c.samples.iter().any(|p| p[0] == 280.0 && p[1] == 0.0));
    }
}
