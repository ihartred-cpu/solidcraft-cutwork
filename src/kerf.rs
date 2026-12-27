//! Kerf bending: a bent board laid flat, with saw or router cuts (kerfs) across the inside of its
//! bend so the shop can bend it back to its shape. Off unless the form's **Kerf bent parts** is
//! on: a bent part is otherwise left out (`geom::bent`).
//!
//! The board is read by its profile, the shape of its end seen along the bend: a band of one
//! thickness, bent one way, with or without flat legs. The kerfs go in the inside face and leave
//! `left` mm whole at the outside, so the outside face sets the flat length. The inside of a bend
//! through an angle `A` is `A × thickness` shorter than the outside; that is what the kerfs must
//! take up as they close, so `width × radius / thickness` is the farthest apart they may be and
//! still reach the radius. They are put closer than that where `spacing` asks for a smoother bend.

use crate::floors;
use crate::geom::{self, Flat, Laid, Op, P2, P3};
use serde_json::Value;

/// The form's kerf bending settings, mm.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// The cut width of the blade or router the kerfs are cut with.
    pub width: f64,
    /// What is left uncut under each kerf.
    pub left: f64,
    /// The farthest apart the kerfs are put, centre to centre.
    pub spacing: f64,
    /// The tightest radius (of the outside face) that is kerfed.
    pub min_radius: f64,
}

/// The least wood left standing between two kerfs, mm.
const MIN_RIB: f64 = 3.0;

impl Settings {
    /// From the form; `None` when kerf bending is off.
    pub fn from_params(p: &Value) -> Result<Option<Settings>, String> {
        if p["kerf_bend"].as_bool() != Some(true) {
            return Ok(None);
        }
        let read = |key: &str, title: &str, or: f64| match &p[key] {
            Value::Null => Ok(or),
            v => v.as_f64().filter(|d| *d > 0.0).ok_or_else(|| format!("{title} must be above 0")),
        };
        Ok(Some(Settings {
            width: read("kerf_bend_width", "Bend kerf width", 4.0)?,
            left: read("kerf_bend_left", "Material left under kerfs", 3.0)?,
            spacing: read("kerf_bend_spacing", "Most kerf spacing", 25.0)?,
            min_radius: read("kerf_bend_min_radius", "Tightest radius to kerf", 150.0)?,
        }))
    }
}

/// A bent board's shape: its outside face unrolled, and how it bends along that.
#[derive(Debug)]
pub struct Shape {
    thickness: f64,
    /// Along the bend's axis, the way the kerfs run.
    axis: P3,
    /// Along the outside face from its start to its end, straight across the bend.
    along: P3,
    /// Out of the inside face.
    up: P3,
    /// The outside face unrolled, counter-clockwise: (distance round the bend, height along the axis).
    outline: Vec<P2>,
    length: f64,
    height: f64,
    /// The bent stretches of the outside face, each as steps (from, to, angle).
    bends: Vec<Vec<[f64; 3]>>,
    /// Something is cut into it: holes, grooves, cut-outs.
    machined: bool,
    /// An end is not square to the faces.
    mitred: bool,
}

/// A bent board laid flat with its kerfs as grooves in the face lying up.
#[derive(Debug)]
pub struct Kerfed {
    pub laid: Laid,
    pub count: usize,
    /// Between neighbouring kerfs' centres, at their closest.
    pub pitch: f64,
    pub depth: f64,
    /// The tightest radius of the outside face.
    pub radius: f64,
    /// Through which it bends in all, degrees.
    pub angle: f64,
    /// The panel axis the kerfs run along: `x` or `y`.
    pub runs: &'static str,
}

fn len(a: P2, b: P2) -> f64 {
    // not `hypot`: the plugin's run is metered, and there it costs ten times this
    let (x, y) = (a[0] - b[0], a[1] - b[1]);
    (x * x + y * y).sqrt()
}

/// How much the line `a`-`b`-`c` turns at `b`, radians, left positive.
fn turn(a: P2, b: P2, c: P2) -> f64 {
    let (p, q) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
    (p[0] * q[1] - p[1] * q[0]).atan2(p[0] * q[0] + p[1] * q[1])
}

fn chain_length(c: &[P2]) -> f64 {
    c.windows(2).map(|w| len(w[0], w[1])).sum()
}

/// The place along a chain nearest to `p`, and how far off it `p` is.
fn onto(chain: &[P2], p: P2) -> (f64, f64) {
    let (mut best, mut start) = ((0.0, f64::MAX), 0.0);
    for w in chain.windows(2) {
        let (a, b, l) = (w[0], w[1], len(w[0], w[1]));
        let k = (((p[0] - a[0]) * (b[0] - a[0]) + (p[1] - a[1]) * (b[1] - a[1])) / (l * l)).clamp(0.0, 1.0);
        let off = len(p, [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]);
        if off < best.1 {
            best = (start + l * k, off);
        }
        start += l;
    }
    best
}

/// The direction the board is bent round: the one every face is square to or runs along. `None`
/// when there is none, as on a board bent two ways.
fn bend_axis(faces: &[(P3, f64)]) -> Option<P3> {
    let total: f64 = faces.iter().map(|f| f.1).sum();
    let mut seen: Vec<([i64; 3], P3, f64)> = Vec::new();
    let mut at = std::collections::HashMap::new();
    for &(n, area) in faces {
        let mut key = n.map(|c| (c * 1000.0).round() as i64);
        if key.iter().find(|&&k| k != 0).is_some_and(|&k| k < 0) {
            key = key.map(|k| -k);
        }
        let i = *at.entry(key).or_insert_with(|| {
            seen.push((key, n, 0.0));
            seen.len() - 1
        });
        seen[i].2 += area;
    }
    seen.sort_by(|a, b| b.2.total_cmp(&a.2));
    let off = |a: P3| -> f64 {
        seen.iter().map(|(_, n, area)| { let d = geom::dot(*n, a).abs(); area * d.min((1.0 - d * d).max(0.0).sqrt()) }).sum::<f64>() / total
    };
    let best = seen.iter().take(200).map(|s| (off(s.1), s.1)).min_by(|a, b| a.0.total_cmp(&b.0))?;
    (best.0 < 0.02).then_some(best.1)
}

/// Reads a body as a bent board; an error says why it is not one, or not one kerfs can bend.
pub fn shape(mesh: &Value) -> Result<Shape, String> {
    let pts = geom::points(mesh);
    let tris = geom::triangles(mesh);
    let faces: Vec<([usize; 3], P3, f64)> = (tris.iter())
        .filter_map(|&t| {
            let (a, b, c) = geom::corners(&pts, t)?;
            let m = geom::cross(geom::sub(b, a), geom::sub(c, a));
            let l = geom::dot(m, m).sqrt();
            (l > 0.0).then(|| (t, m.map(|x| x / l), l / 2.0))
        })
        .collect();
    let a = bend_axis(&faces.iter().map(|f| (f.1, f.2)).collect::<Vec<_>>())
        .ok_or("it is not bent round one straight axis (a cone, a dome or a twist)")?;
    // the profile: the larger of the two ends of the body along the axis
    let (u, v) = geom::frame(a);
    let flat = |p: P3| [geom::dot(p, u), geom::dot(p, v)];
    let ring = [true, false]
        .into_iter()
        .filter_map(|plus| {
            let end = geom::extreme_face(&pts, &tris, a, plus);
            let found = geom::loops(&pts, &end.tris, u, v).ok()?;
            (0..found.rings.len()).map(|i| found.ring(i)).max_by(|p, q| geom::area2(p).abs().total_cmp(&geom::area2(q).abs()))
        })
        .max_by(|p, q| geom::area2(p).abs().total_cmp(&geom::area2(q).abs()))
        .ok_or("neither of its ends along the bend is flat")?;
    let mut ring = ring;
    if geom::area2(&ring) < 0.0 {
        ring.reverse();
    }
    let n = ring.len();
    let turn_at = |i: usize| turn(ring[(i + n - 1) % n], ring[i % n], ring[(i + 1) % n]);
    let sharp: Vec<usize> = (0..n).filter(|&i| turn_at(i).abs() > 30f64.to_radians()).collect();
    let plain = "its profile is not a plain bent board (two faces and two ends)";
    if sharp.len() != 4 {
        return Err(plain.into());
    }
    let side = |k: usize| -> Vec<P2> {
        let (from, mut to) = (sharp[k], sharp[(k + 1) % 4]);
        if to <= from {
            to += n;
        }
        (from..=to).map(|i| ring[i % n]).collect()
    };
    let sides: Vec<Vec<P2>> = (0..4).map(side).collect();
    let pair = |k: usize| chain_length(&sides[k]) + chain_length(&sides[k + 2]);
    let (faces_at, ends_at) = if pair(0) > pair(1) { (0, 1) } else { (1, 0) };
    let ends = [&sides[ends_at], &sides[ends_at + 2]];
    if ends.iter().any(|e| e.len() != 2) {
        return Err(plain.into());
    }
    // the ring runs round counter-clockwise, so the outside of the bend turns left all along it
    let turns = |c: &[P2]| -> Vec<f64> { c.windows(3).map(|w| turn(w[0], w[1], w[2])).collect() };
    let (one, two) = (&sides[faces_at], &sides[faces_at + 2]);
    let (outer, inner) = if turns(one).iter().sum::<f64>() >= turns(two).iter().sum::<f64>() { (one, two) } else { (two, one) };
    let slack = 0.2f64.to_radians();
    let bent: f64 = turns(outer).iter().sum();
    if turns(outer).iter().any(|t| *t < -slack) || turns(inner).iter().any(|t| *t > slack) {
        return Err("it bends both ways (an S), so its kerfs would be needed in both faces".into());
    }
    if bent < slack {
        return Err("it is flat".into());
    }
    let length = chain_length(outer);
    // how far each corner is from square, the facets of the curve beside it aside
    let skew = |corner: usize| {
        let facet = [n + corner - 1, corner + 1].iter().map(|&i| turn_at(i)).filter(|t| t.abs() < 30f64.to_radians()).fold(0.0, |m: f64, t| m.max(t.abs()));
        ((turn_at(corner).abs() - std::f64::consts::FRAC_PI_2).abs() - facet).max(0.0)
    };
    let mitred = sharp.iter().any(|&i| skew(i) > 1f64.to_radians());
    let thickness = if mitred {
        let mut off: Vec<f64> = inner[1..inner.len() - 1].iter().map(|&p| onto(outer, p).1).collect();
        off.sort_by(f64::total_cmp);
        off.get(off.len() / 2).copied().ok_or(plain)?
    } else {
        len(ends[0][0], ends[0][1])
    };
    if inner[1..inner.len() - 1].iter().any(|&p| (onto(outer, p).1 - thickness).abs() > 0.4) {
        return Err("it is not one thickness all along".into());
    }
    if length < 2.0 * thickness {
        return Err(plain.into());
    }

    // the outside face unrolled
    let heights = pts.iter().map(|&p| geom::dot(p, a));
    let (low, high) = heights.fold((f64::MAX, f64::MIN), |(l, h), x| (l.min(x), h.max(x)));
    // Where every point of the mesh is along the two faces. A curve's mesh has thousands of points
    // over a hundred or so places in the profile, so each place is worked out once.
    let mut places = std::collections::HashMap::new();
    let on: Vec<[(f64, f64); 2]> = (pts.iter())
        .map(|&p| {
            let q = flat(p);
            *places.entry(q.map(|c| (c * 1e5).round() as i64)).or_insert_with(|| [onto(outer, q), onto(inner, q)])
        })
        .collect();
    let near = |side: usize, t: &[usize; 3], by: f64| t.iter().all(|&i| on[i][side].1 < by);
    let unrolled = |t: &[usize; 3]| t.map(|i| [on[i][0].0, geom::dot(pts[i], a) - low]);
    let outside = |f: &([usize; 3], P3, f64)| geom::dot(f.1, a).abs() < 0.02 && near(0, &f.0, 0.15);
    let cover: Vec<[P2; 3]> = faces.iter().filter(|f| outside(f)).map(|f| unrolled(&f.0)).collect();
    let rings = floors::boundary(&cover).filter(|r| !r.is_empty()).ok_or("the outline of its outside face does not close")?;
    let outline = rings.iter().max_by(|p, q| geom::area2(p).abs().total_cmp(&geom::area2(q).abs())).cloned().unwrap_or_default();
    let outline = if geom::area2(&outline) < 0.0 { outline.into_iter().rev().collect() } else { outline };
    // surface that is none of the two faces, the ends or the outline's edges is something cut in
    let (mut other, mut total) = (0.0, 0.0);
    for f in &faces {
        total += f.2;
        let capped = geom::dot(f.1, a).abs() > 0.999
            && f.0.iter().all(|&i| { let h = geom::dot(pts[i], a); h - low < 0.01 || high - h < 0.01 });
        let known = capped || near(0, &f.0, 0.15) || near(1, &f.0, 0.15) || ends.iter().any(|e| f.0.iter().all(|&i| onto(e, flat(pts[i])).1 < 0.05))
            || unrolled(&f.0).iter().all(|&q| floors::to_ring(q, &outline) < 1.5);
        if !known {
            other += f.2;
        }
    }
    if other > 0.25 * total {
        return Err("it is not one even bend all along its height".into());
    }

    // The bent stretches: the steps of the outside face but for its flat legs. The app's facets
    // are not all one length, so the bend is read where two of them meet: on a curve of radius r
    // they turn by half the sum of their lengths over r. A flat leg is longer than the facets
    // beside it and does not turn from them as the curve beyond does.
    let corner = turns(outer);
    let steps: Vec<f64> = outer.windows(2).map(|w| len(w[0], w[1])).collect();
    let last = steps.len() - 1;
    let radius_at = |i: usize| (steps[i] + steps[i + 1]) / 2.0 / corner[i].max(1e-12);
    let is_flat = |i: usize| {
        let goes_on = |at: Option<f64>, beyond: Option<f64>| at.zip(beyond).is_some_and(|(r, b)| (r / b - 1.0).abs() < 0.1);
        let meet = |k: Option<usize>| k.filter(|&k| k < last).map(radius_at);
        last > 1
            && (i == 0 || steps[i] > 1.5 * steps[i - 1])
            && (i == last || steps[i] > 1.5 * steps[i + 1])
            && !goes_on(meet(i.checked_sub(1)), meet(i.checked_sub(2)))
            && !goes_on(meet(Some(i)), meet(Some(i + 1)))
    };
    let flats: Vec<bool> = (0..=last).map(is_flat).collect();
    let (mut bends, mut at): (Vec<Vec<[f64; 3]>>, f64) = (Vec::new(), 0.0);
    for (i, &l) in steps.iter().enumerate() {
        if !flats[i] {
            // its radius from where it meets the curve's other facets; alone between two flat
            // legs, it takes both turns
            let meets: Vec<usize> = [i.checked_sub(1), Some(i)].into_iter().flatten().filter(|&k| k < last).collect();
            let curve: Vec<f64> = meets.iter().filter(|&&k| !flats[k] && !flats[k + 1]).map(|&k| l / radius_at(k)).collect();
            let angle = if curve.is_empty() { meets.iter().map(|&k| corner[k]).sum() } else { curve.iter().sum::<f64>() / curve.len() as f64 };
            if i == 0 || flats[i - 1] {
                bends.push(Vec::new());
            }
            bends.last_mut().unwrap().push([at, at + l, angle]);
        }
        at += l;
    }
    let (from, to) = (outer[0], outer[outer.len() - 1]);
    let gap = len(from, to);
    if bends.is_empty() || gap < 1.0 {
        return Err("its bend could not be read".into());
    }
    let d = [(to[0] - from[0]) / gap, (to[1] - from[1]) / gap];
    let world = |q: P2| [0, 1, 2].map(|i| q[0] * u[i] + q[1] * v[i]);
    Ok(Shape {
        thickness,
        axis: a,
        along: world(d),
        // the board lies on the left of its outside face
        up: world([-d[1], d[0]]),
        length,
        height: high - low,
        machined: other > 1.0 || rings.len() > 1,
        outline,
        bends,
        mitred,
    })
}

impl Shape {
    /// Whether this is a bent board, not a flat one cut to a curve: a flat curved rail read this
    /// way is a band as thick as the rail is wide and only the board's thickness high.
    pub fn upright(&self) -> bool {
        self.height >= 3.0 * self.thickness
    }

    /// Laid flat, inside face up, with its kerfs. An error says why it should not be kerfed.
    pub fn kerfed(&self, s: &Settings) -> Result<Kerfed, String> {
        let mm = |v: f64| format!("{}", (v * 10.0).round() / 10.0);
        let t = self.thickness;
        if s.left > t / 2.0 {
            return Err(format!("{} mm left under the kerfs is more than half its {} mm thickness: too stiff to bend by kerfs", mm(s.left), mm(t)));
        }
        let steps = || self.bends.iter().flatten();
        let radius = steps().filter(|b| b[2] > 1e-9).map(|b| (b[1] - b[0]) / b[2]).fold(f64::MAX, f64::min);
        // a facet of the mesh is not the curve itself
        if radius < 0.99 * s.min_radius {
            return Err(format!("its {} mm radius is tighter than the {} mm set as Tightest radius to kerf", mm(radius), mm(s.min_radius)));
        }
        let apart = |r: f64| (s.width * r / t).min(s.spacing);
        if apart(radius) - s.width < MIN_RIB {
            return Err(format!(
                "to reach its {} mm radius, {} mm kerfs would be {} mm apart, leaving less than {MIN_RIB} mm of wood between them",
                mm(radius), mm(s.width), mm(apart(radius))
            ));
        }
        // each stretch gets a whole number of kerfs, each in the middle of its share of the bend
        let mut centers: Vec<f64> = Vec::new();
        let mut pitch = f64::MAX;
        for bend in &self.bends {
            let share: Vec<f64> = bend.iter().map(|b| (b[1] - b[0]) / apart((b[1] - b[0]) / b[2].max(1e-9))).collect();
            let total: f64 = share.iter().sum();
            let count = (total - 1e-6).ceil().max(1.0);
            let (mut k, mut done) = (0.0, 0.0);
            let first = centers.len();
            for (b, sh) in bend.iter().zip(&share) {
                while k < count && (k + 0.5) / count * total <= done + sh + 1e-9 {
                    centers.push(b[0] + (b[1] - b[0]) * (((k + 0.5) / count * total - done) / sh).clamp(0.0, 1.0));
                    k += 1.0;
                }
                done += sh;
            }
            pitch = centers[first..].windows(2).map(|w| w[1] - w[0]).fold(pitch, f64::min);
        }
        if pitch == f64::MAX {
            pitch = 0.0;
        } else if pitch - s.width < MIN_RIB - 0.5 {
            return Err(format!("its kerfs would be {} mm apart, leaving less than {MIN_RIB} mm of wood between them", mm(pitch)));
        }

        // On the sheet the long side runs along x and the inside face is up. Both ways round are
        // right-handed: along × -axis = axis × along = up.
        let r3 = geom::round3;
        let long = self.length >= self.height;
        let place = |q: P2| if long { [r3(q[0]), r3(self.height - q[1])] } else { [r3(q[1]), r3(q[0])] };
        let depth = r3(t - s.left);
        let mut ops = Vec::new();
        for &c in &centers {
            // where the kerf's middle crosses the outline: in at one, out at the next
            let mut at: Vec<f64> = Vec::new();
            for (i, p) in self.outline.iter().enumerate() {
                let q = self.outline[(i + 1) % self.outline.len()];
                if (p[0] > c) != (q[0] > c) {
                    at.push(p[1] + (q[1] - p[1]) * (c - p[0]) / (q[0] - p[0]));
                }
            }
            at.sort_by(f64::total_cmp);
            for w in at.chunks_exact(2) {
                let h = s.width / 2.0;
                let mouth: Vec<P3> = [[c - h, w[0]], [c + h, w[0]], [c + h, w[1]], [c - h, w[1]]].map(place).iter().map(|q| [q[0], q[1], 0.0]).collect();
                let mid = place([c, (w[0] + w[1]) / 2.0]);
                ops.push(Op {
                    islands: Vec::new(),
                    kind: "pocket", face: "ref", center: [mid[0], mid[1], 0.0], diameter: 0.0, outline: mouth,
                    depth, through: false, axis: [0.0, 0.0, 1.0],
                });
            }
        }
        let mut warnings = Vec::new();
        if self.machined {
            warnings.push("holes, grooves or cut-outs in a kerfed part are NOT CUT: machine them after it is bent".to_string());
        }
        if self.mitred {
            warnings.push("its ends are not square to its faces: cut square at the outside face's length, trim them after bending".to_string());
        }
        let minus = |p: P3| p.map(|c| 0.0 - c);
        let (x_axis, y_axis) = if long { (self.along, minus(self.axis)) } else { (self.axis, self.along) };
        let size = place([self.length, if long { 0.0 } else { self.height }]);
        Ok(Kerfed {
            // mirrored by `place`, so turned round to run counter-clockwise again
            laid: Laid {
                faces: Default::default(),
                flat: Flat { thickness: r3(t), size, outline: self.outline.iter().rev().map(|&q| place(q)).collect(), holes: Vec::new() },
                x_axis, y_axis, up: self.up, ops, warnings,
            },
            count: centers.len(),
            pitch: r3(pitch),
            depth,
            radius,
            angle: steps().map(|b| b[2]).sum::<f64>().to_degrees(),
            runs: if long { "y" } else { "x" },
        })
    }
}

/// Whether a material has no grain to split along, by its name.
pub fn no_grain(material: &str) -> bool {
    let m = material.to_ascii_lowercase();
    ["mdf", "hdf", "fibreboard", "fiberboard", "particle", "chipboard", "melamine"].iter().any(|k| m.contains(k))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    fn set() -> Settings {
        Settings::from_params(&json!({"kerf_bend": true})).unwrap().unwrap()
    }

    /// A band between two lines of points, `outer` on the outside, from z 0 to `top(k)`.
    fn band(outer: &[P2], inner: &[P2], top: impl Fn(usize) -> f64) -> Value {
        let n = outer.len();
        let mut pos = Vec::new();
        for k in 0..n {
            for p in [outer[k], inner[k]] {
                pos.push(json!([p[0], p[1], 0.0]));
                pos.push(json!([p[0], p[1], top(k)]));
            }
        }
        // per place: outer low, outer high, inner low, inner high
        let mut tri = Vec::new();
        for k in 0..n - 1 {
            let (p, q) = (4 * k, 4 * (k + 1));
            for [a, b] in [[0, 1], [3, 2], [2, 0], [1, 3]] {
                tri.push(json!([p + a, q + a, p + b]));
                tri.push(json!([p + b, q + a, q + b]));
            }
        }
        let e = 4 * (n - 1);
        tri.extend([json!([0, 1, 3]), json!([0, 3, 2]), json!([e, e + 3, e + 1]), json!([e, e + 2, e + 3])]);
        json!({"positions": pos, "triangles": tri})
    }

    /// An arc of outside radius `r` through `angle`, `t` thick, with flat legs `leg` long.
    fn arc(r: f64, angle: f64, t: f64, h: f64, leg: f64) -> Value {
        let n = 24;
        let on = |rr: f64| -> Vec<P2> {
            let mut out: Vec<P2> = (0..=n).map(|k| { let a = angle * k as f64 / n as f64; [rr * a.cos(), rr * a.sin()] }).collect();
            if leg > 0.0 {
                out.insert(0, [rr, -leg]);
                let (e, d) = (out[out.len() - 1], [-angle.sin(), angle.cos()]);
                out.push([e[0] + leg * d[0], e[1] + leg * d[1]]);
            }
            out
        };
        band(&on(r), &on(r - t), |_| h)
    }

    pub(crate) fn bowed_door() -> Value {
        arc(1500.0, 0.4, 19.0, 700.0, 0.0)
    }

    #[test]
    fn a_bowed_door_unrolls_to_its_outside_length_with_kerfs_up() {
        let k = shape(&bowed_door()).unwrap().kerfed(&set()).unwrap();
        // 1500 x 0.4 round the outside; the door is taller than that, so its height lies along x
        let f = &k.laid.flat;
        assert!((f.size[0] - 700.0).abs() < 0.01 && (f.size[1] - 600.0).abs() < 0.05, "{:?}", f.size);
        assert_eq!((f.thickness, k.depth, k.runs), (19.0, 16.0, "x"));
        assert!(geom::area2(&f.outline) > 0.0 && f.outline.len() == 4);
        // 25 apart: 24 kerfs, each edge to edge
        assert_eq!((k.count, k.laid.ops.len()), (24, 24));
        assert!((k.pitch - 25.0).abs() < 0.05 && (k.angle - 0.4f64.to_degrees()).abs() < 0.05 && (k.radius - 1500.0).abs() < 2.0);
        for o in &k.laid.ops {
            let xs: Vec<f64> = o.outline.iter().map(|p| p[0]).collect();
            assert!(xs.iter().all(|x| *x == 0.0 || *x == 700.0), "{xs:?}");
        }
        assert!(k.laid.warnings.is_empty());
        // up is out of the inside face, toward the bend's centre, and the axes are right-handed
        let toward = [-(0.2f64.cos()), -(0.2f64.sin()), 0.0];
        assert!(geom::dot(k.laid.up, toward) > 0.999);
        assert!(geom::dot(geom::cross(k.laid.x_axis, k.laid.y_axis), k.laid.up) > 0.999);
    }

    #[test]
    fn kerfs_close_up_to_take_the_bend_and_only_where_it_bends() {
        // a quarter round of 200 with 300 legs: 4 x 200 / 19 = 42 apart would close them, 25 asked
        let mut s = set();
        let sh = shape(&arc(200.0, std::f64::consts::FRAC_PI_2, 19.0, 400.0, 300.0)).unwrap();
        let k = sh.kerfed(&s).unwrap();
        let round = 200.0 * std::f64::consts::FRAC_PI_2;
        assert!((k.laid.flat.size[0] - (600.0 + round)).abs() < 0.1, "{:?}", k.laid.flat.size);
        assert_eq!((k.runs, k.count), ("y", 13));
        assert!(k.laid.ops.iter().all(|o| o.center[0] > 300.0 && o.center[0] < 300.0 + round));
        assert!(geom::dot(geom::cross(k.laid.x_axis, k.laid.y_axis), k.laid.up) > 0.999);
        // with no closer spacing asked, the kerfs together are as wide as the two faces differ
        s.spacing = 1000.0;
        let k = sh.kerfed(&s).unwrap();
        let (need, have) = (19.0 * std::f64::consts::FRAC_PI_2, k.count as f64 * 4.0);
        assert!(have >= need - 0.01 && have < need + 4.0, "{have} for {need}");
    }

    #[test]
    fn what_would_snap_or_not_close_is_refused() {
        let s = set();
        let why = |m: &Value, s: &Settings| shape(m).and_then(|x| x.kerfed(s).map(|_| ())).unwrap_err();
        let quarter = std::f64::consts::FRAC_PI_2;
        let tight = arc(100.0, quarter, 19.0, 400.0, 0.0);
        assert!(why(&tight, &s).contains("tighter"));
        // allowed by the setting, a narrow kerf still leaves no wood between
        assert!(why(&tight, &Settings { min_radius: 50.0, width: 0.5, ..s.clone() }).contains("wood between"));
        assert!(why(&arc(600.0, 0.5, 5.0, 400.0, 0.0), &s).contains("half"));
        // an S
        let (mut out, mut inn) = (Vec::new(), Vec::new());
        for k in 0..=40 {
            let a = -0.5 + k as f64 / 40.0;
            let (c, sg) = if a < 0.0 { ([0.0, 0.0], 1.0) } else { ([1000.0, 0.0], -1.0) };
            let at = |r: f64| [c[0] + sg * r * a.cos(), c[1] + r * a.sin() * sg.abs()];
            out.push(at(500.0 + sg * 9.5));
            inn.push(at(500.0 - sg * 9.5));
        }
        assert!(why(&band(&out, &inn, |_| 400.0), &s).contains("both ways"));
        // a cone: the top ring smaller than the bottom one
        let mut cone = arc(600.0, 0.8, 19.0, 400.0, 0.0);
        for p in cone["positions"].as_array_mut().unwrap() {
            if p[2] == 400.0 {
                let f = |v: &Value| json!(v.as_f64().unwrap() * 0.7);
                *p = json!([f(&p[0]), f(&p[1]), 400.0]);
            }
        }
        assert!(shape(&cone).is_err());
        // flat boards, straight or cut to a curve, are no bent boards
        assert!(shape(&geom::tests::prism(&[[0.0, 0.0, 600.0, 700.0]], 19.0)).is_err());
        assert!(!shape(&arc(1500.0, 0.4, 100.0, 19.0, 0.0)).unwrap().upright());
    }

    #[test]
    fn an_arched_top_keeps_its_shape_and_its_kerfs_stop_at_it() {
        // 600 high at the ends and 700 in the middle
        let on = |r: f64| -> Vec<P2> { (0..=24).map(|k| { let a = 0.4 * k as f64 / 24.0; [r * a.cos(), r * a.sin()] }).collect() };
        let mesh = band(&on(1500.0), &on(1481.0), |k| 600.0 + 100.0 * (std::f64::consts::PI * k as f64 / 24.0).sin());
        let k = shape(&mesh).unwrap().kerfed(&set()).unwrap();
        assert!(k.laid.flat.outline.len() > 10 && k.laid.warnings.is_empty(), "{:?} {:?}", k.laid.warnings, k.laid.flat.outline);
        let ends: Vec<f64> = k.laid.ops.iter().map(|o| (o.outline[0][0] - o.outline[2][0]).abs()).collect();
        assert!(ends[0] < 620.0 && ends[0] > 600.0 && ends[12] > 698.0, "{ends:?}");
    }

    #[test]
    fn a_hole_is_left_for_after_the_bend() {
        // a window through the band between two places round it: its faces there are left out and
        // its four walls put in
        let mut mesh = bowed_door();
        let n = mesh["positions"].as_array().unwrap().len();
        let at = |r: f64, k: usize, z: f64| { let a = 0.4 * k as f64 / 24.0; json!([r * a.cos(), r * a.sin(), z]) };
        for (k, z) in [(10, 200.0), (11, 200.0), (11, 300.0), (10, 300.0)] {
            for r in [1500.0, 1481.0] {
                mesh["positions"].as_array_mut().unwrap().push(at(r, k, z));
            }
        }
        for i in 0..4 {
            let (a, b) = (n + 2 * i, n + 2 * ((i + 1) % 4));
            mesh["triangles"].as_array_mut().unwrap().push(json!([a, b, a + 1]));
            mesh["triangles"].as_array_mut().unwrap().push(json!([b, b + 1, a + 1]));
        }
        let k = shape(&mesh).unwrap().kerfed(&set()).unwrap();
        assert!(k.laid.warnings.iter().any(|w| w.contains("NOT CUT")));
    }

    /// Bent boards meshed by SolidCraft itself: KERF_MESHES=<folder of {positions, triangles} json>.
    #[test]
    #[ignore]
    fn read_a_folder_of_bent_meshes() {
        for f in std::fs::read_dir(std::env::var("KERF_MESHES").unwrap()).unwrap() {
            let path = f.unwrap().path();
            let mesh: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let start = std::time::Instant::now();
            let got = shape(&mesh).and_then(|s| s.kerfed(&set()));
            println!("{:?} bent {} in {:?}", path.file_name().unwrap(), geom::bent(&mesh), start.elapsed());
            match got {
                Ok(k) => println!("  {:?} {} points, {} kerfs {} apart, {} deep, R {:.1}, {:.2} deg, along {}, up {:?} {:?}\n  first {:?}",
                    k.laid.flat.size, k.laid.flat.outline.len(), k.count, k.pitch, k.depth, k.radius, k.angle, k.runs, k.laid.up, k.laid.warnings, k.laid.ops[0].outline),
                Err(e) => println!("  {e}"),
            }
        }
    }

    #[test]
    fn settings_are_off_unless_asked_and_checked() {
        assert_eq!(Settings::from_params(&json!({})).unwrap(), None);
        assert_eq!(set(), Settings { width: 4.0, left: 3.0, spacing: 25.0, min_radius: 150.0 });
        assert!(Settings::from_params(&json!({"kerf_bend": true, "kerf_bend_left": 0})).unwrap_err().contains("Material left"));
    }
}
