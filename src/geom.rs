//! The flat shape and machining of a board from `model.mesh`: the outline and holes of its main
//! face, turned so the long side runs along x, and the drill holes and pockets found on its faces
//! and edges, all in mm. Plain Rust, no app calls, so `cargo test` covers it.
//!
//! Panel coordinates: x along the long side, y across, z from the reference face into the
//! material (0 on the reference face, the thickness on the back).

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub type P2 = [f64; 2];
pub type P3 = [f64; 3];

/// A board laid flat, seen from its reference face (the larger of its two faces).
#[derive(Debug)]
pub struct Flat {
    pub thickness: f64,
    /// Along x (the long side), along y.
    pub size: P2,
    /// Counter-clockwise, from (0, 0) at the box's corner.
    pub outline: Vec<P2>,
    /// Clockwise: every cut-out that goes through and has no bore of its own.
    pub holes: Vec<Vec<P2>>,
}

/// One cut into the board: a round hole (`bore`) or anything else closed (`pocket`).
#[derive(Debug)]
pub struct Op {
    pub kind: &'static str,
    /// `ref`, `back` or `edge`: where it opens.
    pub face: &'static str,
    /// A bore's centre at its mouth, a pocket's middle.
    pub center: P3,
    /// A bore's diameter, 0 for a pocket.
    pub diameter: f64,
    /// A pocket's mouth, in panel coordinates.
    pub outline: Vec<P3>,
    pub depth: f64,
    /// It goes right through the board.
    pub through: bool,
    /// Which way it goes into the material.
    pub axis: P3,
}

#[derive(Debug)]
pub struct Laid {
    pub flat: Flat,
    /// The directions of the panel's x and y in the mesh's own axes (unit vectors).
    pub x_axis: P3,
    pub y_axis: P3,
    /// The way the face lying up looks, in the mesh's own axes (unit vector): the reference
    /// face's outward direction, or the back's once turned over.
    pub up: P3,
    pub ops: Vec<Op>,
    pub warnings: Vec<String>,
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: P3) -> P3 {
    let n = dot(a, a).sqrt();
    a.map(|c| c / n)
}
/// To thousandths of a mm; never -0.
fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0 + 0.0
}
fn round3_p3(p: P3) -> P3 {
    p.map(round3)
}
fn mean(points: &[P3]) -> P3 {
    let n = points.len().max(1) as f64;
    let s = points.iter().fold([0.0; 3], |s, p| [s[0] + p[0], s[1] + p[1], s[2] + p[2]]);
    s.map(|c| c / n)
}

fn points(mesh: &Value) -> Vec<P3> {
    (mesh["positions"].as_array().into_iter().flatten())
        .filter_map(|p| Some([p[0].as_f64()?, p[1].as_f64()?, p[2].as_f64()?]))
        .collect()
}

fn triangles(mesh: &Value) -> Vec<[usize; 3]> {
    (mesh["triangles"].as_array().into_iter().flatten())
        .filter_map(|t| {
            Some([
                t[0].as_u64()? as usize,
                t[1].as_u64()? as usize,
                t[2].as_u64()? as usize,
            ])
        })
        .collect()
}

fn corners(pts: &[P3], t: [usize; 3]) -> Option<(P3, P3, P3)> {
    Some((*pts.get(t[0])?, *pts.get(t[1])?, *pts.get(t[2])?))
}

/// The direction most of the surface faces along (n and -n count together): across a board's
/// thickness.
fn main_normal(pts: &[P3], tris: &[[usize; 3]]) -> Option<P3> {
    let mut area: BTreeMap<[i64; 3], P3> = BTreeMap::new();
    for &t in tris {
        let Some((a, b, c)) = corners(pts, t) else { continue };
        let mut n = cross(sub(b, a), sub(c, a));
        let len = dot(n, n).sqrt();
        if len == 0.0 {
            continue;
        }
        let mut key = n.map(|c| (c / len * 1000.0).round() as i64);
        if key.iter().find(|&&k| k != 0).is_some_and(|&k| k < 0) {
            key = key.map(|k| -k);
            n = n.map(|c| -c);
        }
        let sum = area.entry(key).or_default();
        *sum = [sum[0] + n[0], sum[1] + n[1], sum[2] + n[2]];
    }
    let most = area
        .into_values()
        .max_by(|a, b| dot(*a, *a).total_cmp(&dot(*b, *b)))?;
    Some(unit(most))
}

struct Face {
    tris: Vec<[usize; 3]>,
    area: f64,
}

/// The triangles facing along `n` (`plus`) or against it, on the outermost plane.
fn extreme_face(pts: &[P3], tris: &[[usize; 3]], n: P3, plus: bool) -> Face {
    let mut list: Vec<([usize; 3], f64, f64)> = Vec::new();
    for &t in tris {
        let Some((a, b, c)) = corners(pts, t) else { continue };
        let m = cross(sub(b, a), sub(c, a));
        let len = dot(m, m).sqrt();
        if len == 0.0 {
            continue;
        }
        let facing = dot(m, n) / len;
        if (plus && facing > 0.999) || (!plus && facing < -0.999) {
            list.push((t, len / 2.0, dot(a, n)));
        }
    }
    let heights = list.iter().map(|x| x.2);
    let best = if plus {
        heights.fold(f64::MIN, f64::max)
    } else {
        heights.fold(f64::MAX, f64::min)
    };
    let on: Vec<_> = list.into_iter().filter(|x| (x.2 - best).abs() < 0.01).collect();
    Face {
        area: on.iter().map(|x| x.1).sum(),
        tris: on.iter().map(|x| x.0).collect(),
    }
}

/// Two directions across `up`, right-handed seen from `up`.
fn frame(up: P3) -> (P3, P3) {
    let other = if up[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = unit(cross(up, other));
    (u, cross(up, u))
}

/// Without the points that sit on the line between their neighbours.
fn tidy(mut ring: Vec<usize>, flat: &[P2]) -> Vec<usize> {
    loop {
        let n = ring.len();
        if n < 4 {
            return ring;
        }
        let mut drop = None;
        for i in 0..n {
            let (p, a, b) = (flat[ring[(i + n - 1) % n]], flat[ring[i]], flat[ring[(i + 1) % n]]);
            let e = [b[0] - p[0], b[1] - p[1]];
            let len = e[0].hypot(e[1]);
            let off = ((a[0] - p[0]) * e[1] - (a[1] - p[1]) * e[0]).abs();
            if len < 1e-9 || off / len < 0.005 {
                drop = Some(i);
                break;
            }
        }
        match drop {
            Some(i) => {
                ring.remove(i);
            }
            None => return ring,
        }
    }
}

fn area2(ring: &[P2]) -> f64 {
    let n = ring.len();
    (0..n)
        .map(|i| ring[i][0] * ring[(i + 1) % n][1] - ring[(i + 1) % n][0] * ring[i][1])
        .sum::<f64>()
        / 2.0
}

/// Whether a point is inside a polygon.
fn inside(p: P2, poly: &[P2]) -> bool {
    let mut c = false;
    let n = poly.len();
    if n == 0 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            c = !c;
        }
        j = i;
    }
    c
}

/// The convex hull of points, by Andrew's monotone chain.
fn hull(mut points: Vec<P2>) -> Vec<P2> {
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let turn = |o: P2, a: P2, b: P2| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut out: Vec<P2> = Vec::new();
    for pass in [points.clone(), points.into_iter().rev().collect()] {
        let start = out.len();
        for p in pass {
            while out.len() >= start + 2 && turn(out[out.len() - 2], out[out.len() - 1], p) <= 0.0 {
                out.pop();
            }
            out.push(p);
        }
        out.pop();
    }
    out
}

/// The direction of the side of the smallest rectangle around the points.
fn best_axis(points: &[P2]) -> P2 {
    let h = hull(points.to_vec());
    let mut best: Option<(f64, P2)> = None;
    for (i, a) in h.iter().enumerate() {
        let b = h[(i + 1) % h.len()];
        let e = [b[0] - a[0], b[1] - a[1]];
        let len = e[0].hypot(e[1]);
        if len < 1e-9 {
            continue;
        }
        let e = [e[0] / len, e[1] / len];
        let reach = |d: P2| {
            let along = h.iter().map(|p| p[0] * d[0] + p[1] * d[1]);
            along.clone().fold(f64::MIN, f64::max) - along.fold(f64::MAX, f64::min)
        };
        let size = reach(e) * reach([-e[1], e[0]]);
        if best.is_none_or(|(s, _)| size < s - 1e-6) {
            best = Some((size, e));
        }
    }
    best.map_or([1.0, 0.0], |(_, e)| e)
}

/// The circle through the points, least squares: centre and radius.
fn fit_circle(points: &[P2]) -> Option<(P2, f64)> {
    if points.len() < 6 {
        return None;
    }
    let n = points.len() as f64;
    let mx = points.iter().map(|p| p[0]).sum::<f64>() / n;
    let my = points.iter().map(|p| p[1]).sum::<f64>() / n;
    let (mut sxx, mut syy, mut sxy, mut szx, mut szy, mut sz) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for p in points {
        let (x, y) = (p[0] - mx, p[1] - my);
        let z = x * x + y * y;
        sxx += x * x;
        syy += y * y;
        sxy += x * y;
        szx += z * x;
        szy += z * y;
        sz += z;
    }
    let det = sxx * syy - sxy * sxy;
    if det.abs() < 1e-9 {
        return None;
    }
    let d = -(szx * syy - szy * sxy) / det;
    let e = -(szy * sxx - szx * sxy) / det;
    let f = -sz / n;
    let r2 = d * d / 4.0 + e * e / 4.0 - f;
    (r2 > 0.0).then(|| ([-d / 2.0 + mx, -e / 2.0 + my], r2.sqrt()))
}

/// The closed outlines of a set of coplanar triangles, as ids into `flat` (the points in the
/// plane's two directions) and `space` (the same points in 3D). Points are one point when they
/// agree to a thousandth of a mm, whichever triangle names them.
struct Loops {
    flat: Vec<P2>,
    space: Vec<P3>,
    rings: Vec<Vec<usize>>,
}

impl Loops {
    fn ring(&self, i: usize) -> Vec<P2> {
        self.rings[i].iter().map(|&j| self.flat[j]).collect()
    }

    /// The ring around the most area.
    fn outer(&self) -> Option<usize> {
        (0..self.rings.len()).max_by(|&a, &b| area2(&self.ring(a)).abs().total_cmp(&area2(&self.ring(b)).abs()))
    }
}

fn loops(pts: &[P3], face: &[[usize; 3]], u: P3, v: P3) -> Result<Loops, String> {
    let mut ids: BTreeMap<[i64; 3], usize> = BTreeMap::new();
    let mut flat: Vec<P2> = Vec::new();
    let mut space: Vec<P3> = Vec::new();
    let mut id = |p: P3| -> usize {
        let key = p.map(|c| (c * 1000.0).round() as i64);
        *ids.entry(key).or_insert_with(|| {
            flat.push([dot(p, u), dot(p, v)]);
            space.push(p);
            flat.len() - 1
        })
    };
    // the edges only one triangle of the face has
    let mut edges: BTreeMap<(usize, usize), u32> = BTreeMap::new();
    for &t in face {
        let Some((a, b, c)) = corners(pts, t) else { continue };
        let (ia, ib, ic) = (id(a), id(b), id(c));
        for (x, y) in [(ia, ib), (ib, ic), (ic, ia)] {
            if x != y {
                *edges.entry((x.min(y), x.max(y))).or_insert(0) += 1;
            }
        }
    }
    let boundary: Vec<(usize, usize)> = edges.iter().filter(|(_, &c)| c == 1).map(|(&e, _)| e).collect();
    let mut next: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &(a, b) in &boundary {
        next.entry(a).or_default().push(b);
        next.entry(b).or_default().push(a);
    }
    let key = |a: usize, b: usize| (a.min(b), a.max(b));
    let mut used: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut rings: Vec<Vec<usize>> = Vec::new();
    for &(a, b) in &boundary {
        if used.contains(&key(a, b)) {
            continue;
        }
        used.insert(key(a, b));
        let (mut ring, mut prev, mut cur) = (vec![a], a, b);
        while cur != a {
            ring.push(cur);
            let step = next[&cur]
                .iter()
                .copied()
                .find(|&m| m != prev && !used.contains(&key(cur, m)));
            let Some(m) = step else {
                return Err("the face's outline does not close".into());
            };
            used.insert(key(cur, m));
            (prev, cur) = (cur, m);
        }
        let ring = tidy(ring, &flat);
        if ring.len() >= 3 {
            rings.push(ring);
        }
    }
    Ok(Loops { flat, space, rings })
}

/// Everything worked out once about a board: its faces, its frame and where it lies flat.
struct Prep {
    pts: Vec<P3>,
    tris: Vec<[usize; 3]>,
    /// Across the thickness, and which way the reference face looks.
    n: P3,
    up: P3,
    /// Two directions across `up`.
    u: P3,
    v: P3,
    /// The reference face's height along `up`.
    top: f64,
    thickness: f64,
    front: Vec<[usize; 3]>,
    back: Vec<[usize; 3]>,
    /// The reference face's outline and holes in (u, v), before turning it square.
    outline: Vec<P2>,
    holes: Vec<Vec<P2>>,
    pieces: usize,
    e: P2,
    quarter: bool,
    low: P2,
    size: P2,
}

impl Prep {
    fn place(&self, p: P2) -> P2 {
        let q = [
            p[0] * self.e[0] + p[1] * self.e[1],
            -p[0] * self.e[1] + p[1] * self.e[0],
        ];
        if self.quarter {
            [q[1], -q[0]]
        } else {
            q
        }
    }
    /// (u, v) to panel x, y.
    fn xy(&self, p: P2) -> P2 {
        let q = self.place(p);
        [q[0] - self.low[0], q[1] - self.low[1]]
    }
    /// A point of the body to panel coordinates.
    fn panel(&self, p: P3) -> P3 {
        let q = self.xy([dot(p, self.u), dot(p, self.v)]);
        [q[0], q[1], self.top - dot(p, self.up)]
    }
    /// A direction of the body to panel coordinates.
    fn dir(&self, w: P3) -> P3 {
        let q = self.place([dot(w, self.u), dot(w, self.v)]);
        [q[0], q[1], -dot(w, self.up)]
    }
}

fn prep(mesh: &Value) -> Result<Prep, String> {
    let pts = points(mesh);
    let tris = triangles(mesh);
    let n = main_normal(&pts, &tris).ok_or("the body has no mesh")?;
    let (plus, minus) = (
        extreme_face(&pts, &tris, n, true),
        extreme_face(&pts, &tris, n, false),
    );
    let (front, back, up) = if minus.area > plus.area {
        (minus.tris, plus.tris, n.map(|c| -c))
    } else {
        (plus.tris, minus.tris, n)
    };
    if front.is_empty() {
        return Err("the body has no flat face".into());
    }
    let (u, v) = frame(up);
    let across = pts.iter().map(|&p| dot(p, n));
    let thickness = across.clone().fold(f64::MIN, f64::max) - across.fold(f64::MAX, f64::min);
    let top = pts.iter().map(|&p| dot(p, up)).fold(f64::MIN, f64::max);

    let found = loops(&pts, &front, u, v)?;
    let outer = found.outer().ok_or("the face has no outline")?;
    let mut outline = found.ring(outer);
    if area2(&outline) < 0.0 {
        outline.reverse();
    }
    // A ring outside the outline is another piece of the face: a groove runs edge to edge.
    let (mut holes, mut pieces) = (Vec::new(), 0);
    for i in (0..found.rings.len()).filter(|&i| i != outer) {
        let mut ring = found.ring(i);
        let c = [
            ring.iter().map(|p| p[0]).sum::<f64>() / ring.len() as f64,
            ring.iter().map(|p| p[1]).sum::<f64>() / ring.len() as f64,
        ];
        if inside(c, &outline) {
            if area2(&ring) > 0.0 {
                ring.reverse();
            }
            holes.push(ring);
        } else {
            pieces += 1;
        }
    }

    // Turn the smallest rectangle around the outline square to x, long side along x.
    let e = best_axis(&outline);
    let turn = |q: P2| [q[0] * e[0] + q[1] * e[1], -q[0] * e[1] + q[1] * e[0]];
    let reach = |i: usize| {
        let a = outline.iter().map(|q| turn(*q)[i]);
        (a.clone().fold(f64::MAX, f64::min), a.fold(f64::MIN, f64::max))
    };
    let (rx, ry) = (reach(0), reach(1));
    let quarter = (ry.1 - ry.0) > (rx.1 - rx.0) + 1e-6;
    let (low, size) = if quarter {
        ([ry.0, -rx.1], [ry.1 - ry.0, rx.1 - rx.0])
    } else {
        ([rx.0, ry.0], [rx.1 - rx.0, ry.1 - ry.0])
    };
    Ok(Prep {
        pts,
        tris,
        n,
        up,
        u,
        v,
        top,
        thickness,
        front,
        back,
        outline,
        holes,
        pieces,
        e,
        quarter,
        low,
        size,
    })
}

fn flat_of(p: &Prep) -> Flat {
    let fin = |q: &P2| {
        let r = p.xy(*q);
        [round3(r[0]), round3(r[1])]
    };
    Flat {
        thickness: round3(p.thickness),
        size: [round3(p.size[0]), round3(p.size[1])],
        outline: p.outline.iter().map(|q| fin(q)).collect(),
        holes: p.holes.iter().map(|h| h.iter().map(|q| fin(q)).collect()).collect(),
    }
}

/// What opens in one planar face: `face` its triangles, `m` its normal, (`u2`, `v2`) two
/// directions across it and `d` its height along `m`. A ring inside the face's outline is a
/// cut; its depth is how far the points above it (the wall) reach from the face.
#[allow(clippy::too_many_arguments)]
fn face_ops(
    p: &Prep,
    face: &[[usize; 3]],
    m: P3,
    (u2, v2): (P3, P3),
    d: f64,
    name: &'static str,
    centroid: P3,
    out: &mut Vec<Op>,
) {
    let Ok(found) = loops(&p.pts, face, u2, v2) else { return };
    let Some(outer) = found.outer() else { return };
    if found.rings.len() < 2 {
        return;
    }
    let outline = found.ring(outer);
    let cuts: Vec<usize> = (0..found.rings.len())
        .filter(|&i| i != outer)
        .filter(|&i| {
            let r = found.ring(i);
            let c = [
                r.iter().map(|q| q[0]).sum::<f64>() / r.len() as f64,
                r.iter().map(|q| q[1]).sum::<f64>() / r.len() as f64,
            ];
            inside(c, &outline)
        })
        .collect();
    if cuts.is_empty() {
        return;
    }
    // the ring points on a grid of 0.02 mm, to find the body's points that sit above them
    let cell = |q: P2| ((q[0] * 50.0).round() as i64, (q[1] * 50.0).round() as i64);
    let mut grid: BTreeMap<(i64, i64), Vec<(usize, P2)>> = BTreeMap::new();
    for &ri in &cuts {
        for &i in &found.rings[ri] {
            let q = found.flat[i];
            grid.entry(cell(q)).or_default().push((ri, q));
        }
    }
    let mut depth: BTreeMap<usize, f64> = BTreeMap::new();
    let mut span = 0.0f64;
    for &q3 in &p.pts {
        let off = (dot(q3, m) - d).abs();
        span = span.max(off);
        if off < 0.01 {
            continue;
        }
        let q = [dot(q3, u2), dot(q3, v2)];
        let (cx, cy) = cell(q);
        for dx in -1..=1 {
            for dy in -1..=1 {
                let Some(list) = grid.get(&(cx + dx, cy + dy)) else { continue };
                for &(ri, r) in list {
                    if (r[0] - q[0]).hypot(r[1] - q[1]) < 0.01 {
                        let far = depth.entry(ri).or_insert(0.0);
                        if off > *far {
                            *far = off;
                        }
                    }
                }
            }
        }
    }
    // into the material is toward the middle of the body
    let w = if dot(m, centroid) - d > 0.0 { m } else { m.map(|c| -c) };
    let axis = round3_p3(p.dir(w));
    for ri in cuts {
        let deep = depth.get(&ri).copied().unwrap_or(0.0);
        let ring = found.ring(ri);
        let round = fit_circle(&ring).filter(|(c, r)| {
            *r > 0.1 && ring.iter().all(|q| ((q[0] - c[0]).hypot(q[1] - c[1]) - r).abs() < 0.02)
        });
        // No straight wall under the ring: a round one is the mouth of a countersink (its wall is a
        // cone), whose depth `ops_of` takes from the hole under it. Anything else is left out.
        let countersink = deep < 0.05;
        if countersink && round.is_none() {
            continue;
        }
        let through = !countersink && deep >= span - 0.05;
        match round {
            Some((c, r)) => {
                let c3 = [
                    m[0] * d + u2[0] * c[0] + v2[0] * c[1],
                    m[1] * d + u2[1] * c[0] + v2[1] * c[1],
                    m[2] * d + u2[2] * c[0] + v2[2] * c[1],
                ];
                out.push(Op {
                    kind: if countersink { "countersink" } else { "bore" },
                    face: name,
                    center: round3_p3(p.panel(c3)),
                    diameter: round3(2.0 * r),
                    outline: Vec::new(),
                    depth: round3(deep),
                    through,
                    axis,
                });
            }
            None => {
                let mouth: Vec<P3> = found.rings[ri].iter().map(|&i| p.panel(found.space[i])).collect();
                out.push(Op {
                    kind: "pocket",
                    face: name,
                    center: round3_p3(mean(&mouth)),
                    diameter: 0.0,
                    outline: mouth.into_iter().map(round3_p3).collect(),
                    depth: round3(deep),
                    through,
                    axis,
                });
            }
        }
    }
}

fn ops_of(p: &Prep, warnings: &mut Vec<String>) -> Vec<Op> {
    let centroid = mean(&p.pts);
    let mut out = Vec::new();
    let flat_frame = (p.u, p.v);
    face_ops(p, &p.front, p.up, flat_frame, p.top, "ref", centroid, &mut out);
    face_ops(p, &p.back, p.up, flat_frame, p.top - p.thickness, "back", centroid, &mut out);
    // the planar faces square to the board: its edges
    let mut groups: BTreeMap<([i64; 3], i64), Vec<[usize; 3]>> = BTreeMap::new();
    for &t in &p.tris {
        let Some((a, b, c)) = corners(&p.pts, t) else { continue };
        let m = cross(sub(b, a), sub(c, a));
        let len = dot(m, m).sqrt();
        if len == 0.0 {
            continue;
        }
        let m = m.map(|x| x / len);
        if dot(m, p.n).abs() > 0.02 {
            continue;
        }
        let key = (m.map(|x| (x * 1000.0).round() as i64), (dot(a, m) * 100.0).round() as i64);
        groups.entry(key).or_default().push(t);
    }
    for tris in groups.into_values().filter(|g| g.len() >= 5) {
        let Some((a, b, c)) = corners(&p.pts, tris[0]) else { continue };
        let m = unit(cross(sub(b, a), sub(c, a)));
        face_ops(p, &tris, m, frame(m), dot(a, m), "edge", centroid, &mut out);
    }
    bevels(p, centroid, &mut out, warnings);
    countersinks(p, &mut out, warnings);
    // a hole through the board shows on both faces: it counts once
    let mut keep: Vec<Op> = Vec::new();
    for op in out {
        let twin = op.through
            && op.face == "back"
            && keep.iter().any(|k| {
                k.face == "ref"
                    && k.through
                    && k.kind == op.kind
                    && (k.diameter - op.diameter).abs() < 0.02
                    && (k.center[0] - op.center[0]).abs() < 0.05
                    && (k.center[1] - op.center[1]).abs() < 0.05
                    && k.outline.len() == op.outline.len()
            });
        if !twin {
            keep.push(op);
        }
    }
    keep
}

/// Gives each countersink the depth of its cone and makes the hole under it go through: the
/// hole opens on the other face, `thickness - cone` deep, and meets the cone. Without this the
/// countersink's mouth was taken for a cut-out and routed right through the board, and the hole
/// was a blind bore. A countersink with no hole under it is kept, 0 deep, and flagged.
fn countersinks(p: &Prep, out: &mut [Op], warnings: &mut Vec<String>) {
    let t = round3(p.thickness);
    for i in 0..out.len() {
        if out[i].kind != "countersink" {
            continue;
        }
        let (face, c, dia) = (out[i].face, out[i].center, out[i].diameter);
        let other = if face == "ref" { "back" } else { "ref" };
        let hole = (0..out.len()).find(|&j| {
            let o = &out[j];
            o.kind == "bore"
                && o.face == other
                && o.diameter < dia
                && (o.center[0] - c[0]).hypot(o.center[1] - c[1]) < 0.05
        });
        match hole {
            Some(j) => {
                out[i].depth = round3((t - out[j].depth).max(0.0));
                out[j].depth = t;
                out[j].through = true;
            }
            None => warnings.push(format!(
                "a Ø{} countersink-like opening at ({}, {}) has no hole under it: not cut",
                round3(dia), c[0], c[1]
            )),
        }
    }
}

/// Planar faces at a slant to the board that run from face to face: mitred or bevelled ends.
/// Each is a `bevel` op on the face where it reaches furthest out (the long face, which a V-bit
/// needs underneath): its `outline` is that face's edge line (two points) then the other face's
/// edge line, in the same order. A slanted face that does not reach both faces is flagged.
fn bevels(p: &Prep, centroid: P3, out: &mut Vec<Op>, warnings: &mut Vec<String>) {
    let t = p.thickness;
    let mut groups: BTreeMap<([i64; 3], i64), Vec<[usize; 3]>> = BTreeMap::new();
    for &tr in &p.tris {
        let Some((a, b, c)) = corners(&p.pts, tr) else { continue };
        let m = cross(sub(b, a), sub(c, a));
        let len = dot(m, m).sqrt();
        if len == 0.0 {
            continue;
        }
        let m = m.map(|x| x / len);
        let k = dot(m, p.n).abs();
        if k <= 0.02 || k >= 0.98 {
            continue;
        }
        let key = (m.map(|x| (x * 1000.0).round() as i64), (dot(a, m) * 100.0).round() as i64);
        groups.entry(key).or_default().push(tr);
    }
    let mid = [p.size[0] / 2.0, p.size[1] / 2.0];
    for tris in groups.into_values() {
        let idx: BTreeSet<usize> = tris.iter().flatten().copied().collect();
        let q: Vec<P3> = idx.iter().map(|&i| p.panel(p.pts[i])).collect();
        let span = |pts: &[P3]| {
            let mut best = (0.0, 0, 0);
            for i in 0..pts.len() {
                for j in i + 1..pts.len() {
                    let d = (pts[i][0] - pts[j][0]).hypot(pts[i][1] - pts[j][1]);
                    if d > best.0 {
                        best = (d, i, j);
                    }
                }
            }
            best
        };
        let top: Vec<P3> = q.iter().copied().filter(|z| z[2].abs() < 0.05).collect();
        let bottom: Vec<P3> = q.iter().copied().filter(|z| (z[2] - t).abs() < 0.05).collect();
        let (st, sb) = (span(&top), span(&bottom));
        if st.0 < 1.0 || sb.0 < 1.0 {
            if span(&q).0 >= 25.0 {
                let c = mean(&q);
                warnings.push(format!(
                    "a slanted face near ({}, {}) does not run from face to face: not cut",
                    round3(c[0]), round3(c[1])
                ));
            }
            continue;
        }
        let line = |pts: &[P3], s: (f64, usize, usize)| [pts[s.1], pts[s.2]];
        let (lt, lb) = (line(&top, st), line(&bottom, sb));
        let far = |l: [P3; 2]| {
            let c = [(l[0][0] + l[1][0]) / 2.0 - mid[0], (l[0][1] + l[1][1]) / 2.0 - mid[1]];
            c[0].hypot(c[1])
        };
        // the long face's line is the one further from the middle of the board
        let (face, long, short) = if far(lt) >= far(lb) { ("ref", lt, lb) } else { ("back", lb, lt) };
        // the short line in the same order as the long one
        let d = |a: P3, b: P3| (a[0] - b[0]).hypot(a[1] - b[1]);
        let short = if d(long[0], short[0]) <= d(long[0], short[1]) { short } else { [short[1], short[0]] };
        let Some((a, b, c)) = corners(&p.pts, tris[0]) else { continue };
        let m = unit(cross(sub(b, a), sub(c, a)));
        let w = if dot(m, centroid) - dot(a, m) > 0.0 { m } else { m.map(|x| -x) };
        let outline: Vec<P3> = [long[0], long[1], short[1], short[0]].into_iter().map(round3_p3).collect();
        out.push(Op {
            kind: "bevel",
            face,
            center: round3_p3(mean(&outline)),
            diameter: 0.0,
            outline,
            depth: round3(t),
            through: true,
            axis: round3_p3(p.dir(w)),
        });
    }
}

/// A board laid flat with what is cut into it. An error says what the mesh lacked.
pub fn lay(mesh: &Value) -> Result<Laid, String> {
    let p = prep(mesh)?;
    let mut warnings = Vec::new();
    if p.pieces > 0 {
        warnings.push(format!(
            "the reference face is in {} pieces (a groove runs edge to edge): the outline is the largest piece",
            p.pieces + 1
        ));
    }
    let ops = ops_of(&p, &mut warnings);
    let mut flat = flat_of(&p);
    // An opening in the reference face that a bore or a blind pocket already describes is not a
    // cut-out to route: `holes` keeps only what goes through and has no bore of its own.
    flat.holes.retain(|h| {
        let n = h.len().max(1) as f64;
        let c = [h.iter().map(|q| q[0]).sum::<f64>() / n, h.iter().map(|q| q[1]).sum::<f64>() / n];
        !ops.iter().filter(|o| o.face == "ref").any(|o| {
            if o.kind == "bore" || o.kind == "countersink" {
                (o.center[0] - c[0]).hypot(o.center[1] - c[1]) < o.diameter / 2.0 + 0.05
            } else {
                !o.through && {
                    let mouth: Vec<P2> = o.outline.iter().map(|q| [q[0], q[1]]).collect();
                    inside(c, &mouth)
                }
            }
        })
    });
    let (du, dv) = (p.dir(p.u), p.dir(p.v));
    let mix = |k: usize| {
        let c = [du[k], dv[k]];
        [0, 1, 2].map(|i| c[0] * p.u[i] + c[1] * p.v[i])
    };
    let (x_axis, y_axis) = (mix(0), mix(1));
    Ok(Laid { flat, x_axis, y_axis, up: p.up, ops, warnings })
}

/// How many cuts open on the reference face and how many on the back face (edge cuts are
/// horizontal and never need the board turned over).
pub fn faces_used(laid: &Laid) -> (usize, usize) {
    // countersinks and bevels do not count: they come with a hole, or decide the face themselves
    let on = |f: &str| laid.ops.iter().filter(|o| o.face == f && o.kind != "countersink" && o.kind != "bevel").count();
    (on("ref"), on("back"))
}

/// Whether `auto` turns the board over: the face most cuts open on goes up. When both faces
/// are cut and only one has a pocket (a groove), that face goes up instead, since a groove is
/// the larger cut and the one that has to sit true; the warning says what is left underneath.
/// (A guess for drawer sides: two slide-screw holes on one face, the bottom groove on the other.)
pub fn auto_flip(laid: &Laid) -> (bool, Option<String>) {
    // A mitred or bevelled end is cut with a V-bit from above, so its long face (the show face of
    // a mitre) must lie down: that decides before the drilling does.
    let bevel_on = |f: &str| laid.ops.iter().filter(|o| o.kind == "bevel" && o.face == f).count();
    let (long_ref, long_back) = (bevel_on("ref"), bevel_on("back"));
    if long_ref + long_back > 0 {
        let flipped = long_ref >= long_back;
        let mut note = String::from("mitred end(s): the long (show) face is laid down for the V-bit");
        if long_ref > 0 && long_back > 0 {
            note.push_str(&format!(
                "; {} mitre(s) slope the other way and cannot be V-cut from this side",
                long_ref.min(long_back)
            ));
        }
        return (flipped, Some(note));
    }
    let (top, back) = faces_used(laid);
    let pockets = |f: &str| laid.ops.iter().filter(|o| o.face == f && o.kind == "pocket").count();
    let (pt, pb) = (pockets("ref"), pockets("back"));
    if top == 0 || back == 0 || (pt > 0) == (pb > 0) {
        return (back > top, None);
    }
    let flipped = pb > 0;
    let under = if flipped { top } else { back };
    let note = format!(
        "face up is a guess: the groove side is up and {under} cut(s) are left underneath; \
         pick its up face or set face_up to change it"
    );
    (flipped, Some(note))
}

/// Turns the board over about its long side, so the back face is up: y and z are mirrored, the
/// outline stays counter-clockwise and the cuts that opened on the back now open on top
/// (centre z 0, axis +z).
pub fn flip(laid: &mut Laid) {
    let (w, t) = (laid.flat.size[1], laid.flat.thickness);
    let my = |y: f64| round3(w - y);
    let mz = |z: f64| round3(t - z);
    let mp = |q: &P2| [q[0], my(q[1])];
    laid.y_axis = laid.y_axis.map(|c| -c + 0.0);
    laid.up = laid.up.map(|c| -c + 0.0);
    laid.flat.outline = laid.flat.outline.iter().rev().map(mp).collect();
    laid.flat.holes = laid
        .flat
        .holes
        .iter()
        .map(|h| h.iter().rev().map(mp).collect())
        .collect();
    for op in &mut laid.ops {
        op.center = [op.center[0], my(op.center[1]), mz(op.center[2])];
        for q in &mut op.outline {
            *q = [q[0], my(q[1]), mz(q[2])];
        }
        op.axis = [op.axis[0] + 0.0, round3(-op.axis[1]) + 0.0, round3(-op.axis[2]) + 0.0];
        op.face = match op.face {
            "ref" => "back",
            "back" => "ref",
            other => other,
        };
    }
}

/// Whether a body is a bent part, not a board: its two outermost faces across its main normal
/// (a board's face and back) are a small part of its surface, the rest curved round (a front bent
/// to an arc, as Woodwork's Bow fronts by makes it). A bent part is pressed on a form or bought:
/// it is never laid flat or nested. A board's face and back are most of its surface (at least a
/// third of it for a cube); a bent front's are its top and bottom edges.
pub fn bent(mesh: &Value) -> bool {
    let pts = points(mesh);
    let tris = triangles(mesh);
    let Some(n) = main_normal(&pts, &tris) else { return false };
    let across: Vec<f64> = pts.iter().map(|&p| dot(p, n)).collect();
    let hi = across.iter().cloned().fold(f64::MIN, f64::max);
    let lo = across.iter().cloned().fold(f64::MAX, f64::min);
    let on = |t: [usize; 3], v: f64| t.iter().all(|&i| across.get(i).is_some_and(|a| (a - v).abs() < 0.01));
    let (mut total, mut faces) = (0.0, 0.0);
    for &t in &tris {
        let Some((a, b, c)) = corners(&pts, t) else { continue };
        let m = cross(sub(b, a), sub(c, a));
        let area = dot(m, m).sqrt() / 2.0;
        total += area;
        if on(t, hi) || on(t, lo) {
            faces += area;
        }
    }
    total > 0.0 && faces / total < 0.25
}

/// Just the flat shape.
#[cfg(test)]
pub fn flatten(mesh: &Value) -> Result<Flat, String> {
    Ok(lay(mesh)?.flat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A flat prism of rectangles [x0, y0, x1, y1], `t` thick: top and bottom faces only, each
    /// rectangle with its own points, as a mesh from the app has.
    fn prism(rects: &[[f64; 4]], t: f64) -> Value {
        let (mut pos, mut tri) = (Vec::new(), Vec::new());
        for r in rects {
            let base = pos.len();
            for z in [0.0, t] {
                for (x, y) in [(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])] {
                    pos.push(json!([x, y, z]));
                }
            }
            for q in [[0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7]] {
                tri.push(json!([base + q[0], base + q[1], base + q[2]]));
            }
        }
        json!({"positions": pos, "triangles": tri})
    }

    /// A hexagonal board (radius 50) with a hexagonal hole (radius `hole`) at its middle, `t`
    /// thick: the hole is a through hole when `through`, else 6 mm deep from the top.
    fn hexagon(hole: f64, t: f64, through: bool) -> Value {
        let ring = |r: f64, z: f64| -> Vec<Value> {
            (0..6)
                .map(|i| {
                    let a = (i as f64 * 60.0).to_radians();
                    json!([50.0 + r * a.cos(), 50.0 + r * a.sin(), z])
                })
                .collect()
        };
        // points 0 outer top, 6 inner top, 12 outer bottom, 18 the hole's floor (the bottom
        // of a through hole)
        let floor_z = if through { 0.0 } else { t - 6.0 };
        let mut pos: Vec<Value> = Vec::new();
        for (r, z) in [(50.0, t), (hole, t), (50.0, 0.0), (hole, floor_z)] {
            pos.extend(ring(r, z));
        }
        let mut tri: Vec<Value> = Vec::new();
        for i in 0..6usize {
            let j = (i + 1) % 6;
            // top annulus facing up, and the hole's wall
            tri.push(json!([6 + i, i, j]));
            tri.push(json!([6 + i, j, 6 + j]));
            tri.push(json!([6 + i, 6 + j, 18 + j]));
            tri.push(json!([6 + i, 18 + j, 18 + i]));
            if through {
                // bottom annulus facing down
                tri.push(json!([18 + i, 12 + j, 12 + i]));
                tri.push(json!([18 + i, 18 + j, 12 + j]));
            } else if i > 0 && i < 5 {
                // the whole bottom face facing down, and the floor facing up, each a fan
                tri.push(json!([12, 12 + j, 12 + i]));
                tri.push(json!([18, 18 + i, 18 + j]));
            }
        }
        json!({"positions": pos, "triangles": tri})
    }

    fn turned(mesh: &Value, degrees: f64) -> Value {
        let (s, c) = degrees.to_radians().sin_cos();
        let pos: Vec<Value> = points(mesh)
            .iter()
            .map(|p| json!([p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]]))
            .collect();
        json!({"positions": pos, "triangles": mesh["triangles"]})
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.002
    }

    #[test]
    fn a_plain_board_is_four_corners() {
        let f = flatten(&prism(&[[0.0, 0.0, 600.0, 300.0]], 18.0)).unwrap();
        assert_eq!(f.outline.len(), 4);
        assert!(f.holes.is_empty());
        assert!(near(f.size[0], 600.0) && near(f.size[1], 300.0) && near(f.thickness, 18.0));
    }

    #[test]
    fn a_turned_board_is_laid_square_with_its_long_side_along_x() {
        for degrees in [30.0, 90.0, 123.0] {
            let f = flatten(&turned(&prism(&[[0.0, 0.0, 300.0, 600.0]], 18.0), degrees)).unwrap();
            assert!(near(f.size[0], 600.0) && near(f.size[1], 300.0), "{degrees}: {:?}", f.size);
            assert_eq!(f.outline.len(), 4);
        }
    }

    #[test]
    fn an_l_board_keeps_its_six_corners() {
        let f = flatten(&prism(
            &[[0.0, 0.0, 50.0, 50.0], [50.0, 0.0, 100.0, 50.0], [0.0, 50.0, 50.0, 100.0]],
            18.0,
        ))
        .unwrap();
        assert_eq!(f.outline.len(), 6);
        assert!(near(f.size[0], 100.0) && near(f.size[1], 100.0));
        assert!(near(area2(&f.outline), 7500.0));
    }

    #[test]
    fn a_hole_is_its_own_clockwise_loop() {
        // a 3 x 3 grid of rectangles meeting corner to corner, the middle one missing
        let (xs, ys) = ([0.0, 30.0, 70.0, 100.0], [0.0, 40.0, 60.0, 100.0]);
        let mut rects = Vec::new();
        for i in 0..3 {
            for j in 0..3 {
                if (i, j) != (1, 1) {
                    rects.push([xs[i], ys[j], xs[i + 1], ys[j + 1]]);
                }
            }
        }
        let f = flatten(&prism(&rects, 18.0)).unwrap();
        assert_eq!(f.outline.len(), 4);
        assert_eq!(f.holes.len(), 1);
        assert!(near(area2(&f.holes[0]), -800.0));
    }

    #[test]
    fn a_bent_front_is_not_a_board_but_a_flat_one_is() {
        // a front 600 wide, 700 high and 19 thick, bent to an arc of radius 2000 (in 40 facets)
        let (r, t, h, n) = (2000.0_f64, 19.0, 700.0, 40);
        let span = 600.0 / r;
        let mut pos = Vec::new();
        for i in 0..=n {
            let a = -span / 2.0 + span * i as f64 / n as f64;
            for (rr, z) in [(r, 0.0), (r - t, 0.0), (r, h), (r - t, h)] {
                pos.push(json!([rr * a.sin(), rr * a.cos(), z]));
            }
        }
        let mut tri = Vec::new();
        for i in 0..n {
            let (p, q) = (4 * i, 4 * (i + 1));
            // outside and inside faces, bottom and top edges
            for [a, b, c, d] in [[0, 2, 0, 2], [1, 3, 1, 3], [0, 1, 0, 1], [2, 3, 2, 3]] {
                tri.push(json!([p + a, q + c, p + b]));
                tri.push(json!([p + b, q + c, q + d]));
            }
        }
        // the two ends
        for e in [0, 4 * n] {
            tri.push(json!([e, e + 1, e + 3]));
            tri.push(json!([e, e + 3, e + 2]));
        }
        let mesh = json!({"positions": pos, "triangles": tri});
        assert!(bent(&mesh));
        // a flat board, and a cube, are boards
        assert!(!bent(&prism(&[[0.0, 0.0, 600.0, 700.0]], 19.0)));
        assert!(!bent(&hexagon(10.0, 19.0, true)));
    }

    #[test]
    fn an_empty_mesh_is_an_error() {
        assert!(flatten(&json!({"positions": [], "triangles": []})).is_err());
    }

    #[test]
    fn a_circle_is_fitted_from_its_points() {
        let ring: Vec<P2> = (0..12)
            .map(|i| {
                let a = (i as f64 * 30.0).to_radians();
                [10.0 + 5.0 * a.cos(), 20.0 + 5.0 * a.sin()]
            })
            .collect();
        let (c, r) = fit_circle(&ring).unwrap();
        assert!(near(c[0], 10.0) && near(c[1], 20.0) && near(r, 5.0));
        assert!(fit_circle(&ring[..4]).is_none());
    }

    #[test]
    fn a_through_hole_is_one_bore_through_the_board() {
        let laid = lay(&hexagon(10.0, 18.0, true)).unwrap();
        assert_eq!(laid.ops.len(), 1, "{:?}", laid.ops);
        let bore = &laid.ops[0];
        assert_eq!((bore.kind, bore.face), ("bore", "ref"));
        assert!(near(bore.diameter, 20.0) && near(bore.depth, 18.0) && bore.through);
        assert!(near(bore.center[0], laid.flat.size[0] / 2.0) && near(bore.center[1], laid.flat.size[1] / 2.0));
        assert!(near(bore.center[2], 0.0) && bore.axis == [0.0, 0.0, 1.0]);
        assert!(laid.flat.holes.is_empty(), "a bored hole is not also a cut-out");
    }

    #[test]
    fn a_blind_hole_has_its_own_depth() {
        let laid = lay(&hexagon(10.0, 18.0, false)).unwrap();
        assert_eq!(laid.ops.len(), 1, "{:?}", laid.ops);
        assert!(near(laid.ops[0].depth, 6.0) && !laid.ops[0].through);
        assert!(laid.flat.holes.is_empty());
    }

    #[test]
    fn turning_a_board_over_puts_its_back_cuts_on_top() {
        let mut laid = lay(&hexagon(10.0, 18.0, false)).unwrap();
        assert_eq!(faces_used(&laid), (0, 1));
        let (w, c) = (laid.flat.size[1], laid.ops[0].center);
        flip(&mut laid);
        assert_eq!(faces_used(&laid), (1, 0));
        let op = &laid.ops[0];
        assert!(near(op.center[2], 0.0) && op.axis == [0.0, 0.0, 1.0]);
        assert!(near(op.center[0], c[0]) && near(op.center[1], w - c[1]));
        assert!(area2(&laid.flat.outline) > 0.0);
    }

    #[test]
    fn a_plain_board_has_nothing_cut_into_it() {
        let laid = lay(&prism(&[[0.0, 0.0, 600.0, 300.0]], 18.0)).unwrap();
        assert!(laid.ops.is_empty() && laid.warnings.is_empty());
    }

    #[test]
    fn the_groove_side_goes_up_and_is_flagged() {
        let mut laid = lay(&prism(&[[0.0, 0.0, 600.0, 120.0]], 12.0)).unwrap();
        let op = |kind, face| Op {
            kind, face, center: [0.0; 3], diameter: 0.0, outline: vec![], depth: 6.0,
            through: false, axis: [0.0, 0.0, 1.0],
        };
        assert_eq!(auto_flip(&laid), (false, None));
        // a drawer side: two screw holes on top, the groove underneath
        laid.ops = vec![op("bore", "ref"), op("bore", "ref"), op("pocket", "back")];
        let (flipped, note) = auto_flip(&laid);
        assert!(flipped && note.unwrap().contains("2 cut(s)"));
        laid.ops = vec![op("bore", "back"), op("bore", "back"), op("pocket", "ref")];
        let (flipped, note) = auto_flip(&laid);
        assert!(!flipped && note.unwrap().contains("2 cut(s)"));
        // bores only: the face with more goes up, no guess
        laid.ops = vec![op("bore", "ref"), op("bore", "back"), op("bore", "back")];
        assert_eq!(auto_flip(&laid), (true, None));
    }

    /// Triangles from quads (a, b, c, d in turn round the quad), each turned so its normal points
    /// along `out(centre of the quad)`.
    fn faces(pos: &[P3], quads: &[([usize; 4], P3)]) -> Value {
        let mut tri = Vec::new();
        for (q, out) in quads {
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                let (a, b, c) = (pos[t[0]], pos[t[1]], pos[t[2]]);
                if t[1] == t[2] || t[0] == t[2] {
                    continue;
                }
                let n = cross(sub(b, a), sub(c, a));
                if dot(n, n) < 1e-12 {
                    continue;
                }
                tri.push(if dot(n, *out) >= 0.0 { json!(t) } else { json!([t[0], t[2], t[1]]) });
            }
        }
        json!({"positions": pos.iter().map(|p| json!(p)).collect::<Vec<_>>(), "triangles": tri})
    }

    /// A round board `t` thick (radius `top_r` on top, `bottom_r` underneath) with a Confirmat
    /// hole at its middle: a Ø7 hole from underneath meeting a Ø10, 90° countersink on top.
    fn countersunk(top_r: f64, bottom_r: f64, t: f64) -> Value {
        let n = 24;
        let (mouth, hole) = (5.0, 3.5);
        let cone = mouth - hole;
        let ring = |r: f64, z: f64| -> Vec<P3> {
            (0..n).map(|i| {
                let a = (i as f64 * 360.0 / n as f64).to_radians();
                [60.0 + r * a.cos(), 60.0 + r * a.sin(), z]
            }).collect()
        };
        let mut pos: Vec<P3> = Vec::new();
        for (r, z) in [(top_r, t), (mouth, t), (hole, t - cone), (hole, 0.0), (bottom_r, 0.0)] {
            pos.extend(ring(r, z));
        }
        let mut quads = Vec::new();
        for i in 0..n {
            let j = (i + 1) % n;
            let inward = |k: usize| {
                let p = pos[k];
                [60.0 - p[0], 60.0 - p[1], 0.0]
            };
            quads.push(([i, j, n + j, n + i], [0.0, 0.0, 1.0]));
            let w = inward(n + i);
            quads.push(([n + i, n + j, 2 * n + j, 2 * n + i], [w[0], w[1], 1.0]));
            quads.push(([2 * n + i, 2 * n + j, 3 * n + j, 3 * n + i], inward(2 * n + i)));
            quads.push(([3 * n + i, 3 * n + j, 4 * n + j, 4 * n + i], [0.0, 0.0, -1.0]));
        }
        faces(&pos, &quads)
    }

    #[test]
    fn a_countersink_on_the_larger_face_is_not_a_cut_out() {
        // the handoff's CNC BC2 Left Side: the countersunk face is the reference face
        let laid = lay(&countersunk(50.0, 49.0, 19.05)).unwrap();
        assert!(laid.flat.holes.is_empty(), "the countersink's mouth was a cut-out: {:?}", laid.flat.holes);
        let sink = laid.ops.iter().find(|o| o.kind == "countersink").expect("a countersink");
        assert_eq!(sink.face, "ref");
        assert!(near(sink.diameter, 10.0) && near(sink.depth, 1.5), "{sink:?}");
        let bore = laid.ops.iter().find(|o| o.kind == "bore").expect("the hole under it");
        assert_eq!(bore.face, "back");
        assert!(near(bore.diameter, 7.0) && near(bore.depth, 19.05) && bore.through, "{bore:?}");
        assert_eq!(laid.ops.len(), 2, "{:?}", laid.ops);
        // the countersink does not pull its face up
        assert_eq!(faces_used(&laid), (0, 1));
        assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
    }

    #[test]
    fn a_countersink_on_the_smaller_face_makes_the_hole_go_through() {
        let laid = lay(&countersunk(48.0, 50.0, 19.05)).unwrap();
        assert!(laid.flat.holes.is_empty());
        let bore = laid.ops.iter().find(|o| o.kind == "bore").unwrap();
        assert_eq!(bore.face, "ref");
        assert!(near(bore.diameter, 7.0) && bore.through && near(bore.depth, 19.05), "was blind: {bore:?}");
        let sink = laid.ops.iter().find(|o| o.kind == "countersink").unwrap();
        assert_eq!(sink.face, "back");
        assert!(near(sink.depth, 1.5));
    }

    /// A toe kick skin `l` long, `w` wide, `t` thick, its end at x = `l` mitred 45°: the face
    /// at z 0 is the long (show) face, the face at z `t` is `t` shorter.
    fn mitred(l: f64, w: f64, t: f64) -> Value {
        let pos: Vec<P3> = vec![
            [0.0, 0.0, 0.0], [l, 0.0, 0.0], [l, w, 0.0], [0.0, w, 0.0],
            [0.0, 0.0, t], [l - t, 0.0, t], [l - t, w, t], [0.0, w, t],
        ];
        let c = [l / 2.0, w / 2.0, t / 2.0];
        let quads: Vec<([usize; 4], P3)> = [[0, 1, 2, 3], [4, 5, 6, 7], [0, 1, 5, 4], [3, 2, 6, 7], [0, 3, 7, 4], [1, 2, 6, 5]]
            .into_iter()
            .map(|q| {
                let m = mean(&q.map(|i| pos[i]));
                (q, sub(m, c))
            })
            .collect();
        faces(&pos, &quads)
    }

    #[test]
    fn a_mitred_end_is_a_bevel_and_its_show_face_goes_down() {
        let (l, w, t) = (1200.0, 101.6, 19.05);
        let mut laid = lay(&mitred(l, w, t)).unwrap();
        assert!(near(laid.flat.size[0], l) && near(laid.flat.size[1], w));
        let bevels: Vec<&Op> = laid.ops.iter().filter(|o| o.kind == "bevel").collect();
        assert_eq!(bevels.len(), 1, "the mitre was dropped: {:?}", laid.ops);
        let b = bevels[0];
        // on the long face, which is the reference face (the larger)
        assert_eq!(b.face, "ref");
        assert!(near(b.depth, t) && b.through);
        // the long line runs across the board at one end, the short line t further in
        let (lo, sh) = (&b.outline[..2], &b.outline[2..]);
        assert!(lo.iter().all(|q| near(q[2], 0.0)) && sh.iter().all(|q| near(q[2], t)));
        assert!(near((lo[0][1] - lo[1][1]).abs(), w));
        assert!(near((lo[0][0] - sh[1][0]).abs(), t), "{:?}", b.outline);
        let (flip_it, note) = auto_flip(&laid);
        assert!(flip_it, "the show face must lie down for the V-bit");
        assert!(note.unwrap().contains("V-bit"));
        flip(&mut laid);
        assert_eq!(laid.ops[0].face, "back");
        assert!(laid.ops[0].outline[..2].iter().all(|q| near(q[2], t)));
    }

    #[test]
    fn a_square_board_has_no_bevel() {
        let plain = lay(&prism(&[[0.0, 0.0, 600.0, 300.0]], 18.0)).unwrap();
        assert!(plain.ops.iter().all(|o| o.kind != "bevel"));
        // the countersink's cone is slanted too, but it is no bevel
        let sunk = lay(&countersunk(50.0, 49.0, 19.05)).unwrap();
        assert!(sunk.ops.iter().all(|o| o.kind != "bevel"));
    }

}
