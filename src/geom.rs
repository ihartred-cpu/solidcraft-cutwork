//! The flat shape and machining of a board from `model.mesh`: the outline and holes of its main
//! face, turned so the long side runs along x, and the drill holes and pockets found on its faces
//! and edges, all in mm. Plain Rust, no app calls, so `cargo test` covers it.
//!
//! Panel coordinates: x along the long side, y across, z from the reference face into the
//! material (0 on the reference face, the thickness on the back).

use crate::floors::{self, Floor};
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

/// One cut into the board: a round hole (`bore`) or anything else (`pocket`): a closed ring in a
/// face, or a groove, dado, rabbet or shoulder that runs out of an edge, as rectangles.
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
    /// What stands up inside a pocket and must be left (panel coordinates, at the mouth).
    pub islands: Vec<Vec<P3>>,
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
    /// The reference face's and the back's own triangles in panel x, y, counter-clockwise.
    pub faces: [Vec<[P2; 3]>; 2],
}

pub(crate) fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub(crate) fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(crate) fn cross(a: P3, b: P3) -> P3 {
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
pub(crate) fn round3(x: f64) -> f64 {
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

pub(crate) fn points(mesh: &Value) -> Vec<P3> {
    (mesh["positions"].as_array().into_iter().flatten())
        .filter_map(|p| Some([p[0].as_f64()?, p[1].as_f64()?, p[2].as_f64()?]))
        .collect()
}

pub(crate) fn triangles(mesh: &Value) -> Vec<[usize; 3]> {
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

pub(crate) fn corners(pts: &[P3], t: [usize; 3]) -> Option<(P3, P3, P3)> {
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

pub(crate) struct Face {
    pub(crate) tris: Vec<[usize; 3]>,
    area: f64,
}

/// The triangles facing along `n` (`plus`) or against it, on the outermost plane.
pub(crate) fn extreme_face(pts: &[P3], tris: &[[usize; 3]], n: P3, plus: bool) -> Face {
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
pub(crate) fn frame(up: P3) -> (P3, P3) {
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

pub(crate) fn area2(ring: &[P2]) -> f64 {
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
pub(crate) struct Loops {
    flat: Vec<P2>,
    space: Vec<P3>,
    pub(crate) rings: Vec<Vec<usize>>,
}

impl Loops {
    pub(crate) fn ring(&self, i: usize) -> Vec<P2> {
        self.rings[i].iter().map(|&j| self.flat[j]).collect()
    }
}

pub(crate) fn loops(pts: &[P3], face: &[[usize; 3]], u: P3, v: P3) -> Result<Loops, String> {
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

/// How nearly a triangle must lie parallel to the board to be the floor of a cut (0.26°): a facet of
/// a round hole in an edge is not one.
const FLAT: f64 = 0.99999;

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
    /// The floors of the cuts in the reference face and in the back, and the flat faces inside the
    /// board that something lies over.
    floors: [Vec<Floor>; 2],
    shut: Vec<Floor>,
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

    // the body's triangles seen from the reference face, but for the walls square to it
    let flats: Vec<floors::Tri> = (tris.iter().enumerate())
        .filter_map(|(id, &t)| {
            let (a, b, c) = corners(&pts, t)?;
            let m = cross(sub(b, a), sub(c, a));
            let len = dot(m, m).sqrt();
            let facing = if len > 0.0 { dot(m, up) / len } else { 0.0 };
            (facing.abs() > 0.02).then(|| floors::Tri {
                p: [a, b, c].map(|q| [dot(q, u), dot(q, v)]),
                z: [a, b, c].map(|q| top - dot(q, up)),
                up: facing > 0.0,
                flat: facing.abs() > FLAT,
                id,
            })
        })
        .collect();
    let (in_ref, mut shut) = floors::floors(&flats, true, thickness);
    let (in_back, shut_back) = floors::floors(&flats, false, thickness);
    shut.extend(shut_back);

    // The reference face with the floors cut into it is the whole board seen from above: a groove
    // edge to edge does not split it, and a tongue or tenon counts.
    let whole = if in_ref.is_empty() {
        None
    } else {
        let mut cover: Vec<[P2; 3]> = flats.iter().filter(|x| x.flat && x.up && x.depth().abs() < 0.02).map(|x| x.p).collect();
        cover.extend(in_ref.iter().flat_map(|f| f.tris.iter().copied()));
        floors::boundary(&cover)
    };
    let rings: Vec<Vec<P2>> = match whole {
        Some(r) if !r.is_empty() => r,
        _ => {
            let found = loops(&pts, &front, u, v)?;
            (0..found.rings.len()).map(|i| found.ring(i)).collect()
        }
    };
    let outer = (0..rings.len())
        .max_by(|&a, &b| area2(&rings[a]).abs().total_cmp(&area2(&rings[b]).abs()))
        .ok_or("the face has no outline")?;
    let mut outline = rings[outer].clone();
    if area2(&outline) < 0.0 {
        outline.reverse();
    }
    // A ring outside the outline is another piece of the face.
    let (mut holes, mut pieces) = (Vec::new(), 0);
    for mut ring in rings.into_iter().enumerate().filter(|(i, _)| *i != outer).map(|(_, r)| r) {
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
        floors: [in_ref, in_back],
        shut,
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
/// directions across it, `d` its height along `m` and `into` the way into the board. A ring inside
/// the face's outline is a cut; its depth is how far the points under it (the wall) reach from the
/// face. A ring with a wall going the other way is something that stands up on the face.
#[allow(clippy::too_many_arguments)]
fn face_ops(
    p: &Prep,
    face: &[[usize; 3]],
    m: P3,
    (u2, v2): (P3, P3),
    d: f64,
    into: P3,
    name: &'static str,
    centroid: P3,
    out: &mut Vec<Op>,
) {
    let Ok(found) = loops(&p.pts, face, u2, v2) else { return };
    if found.rings.len() < 2 {
        return;
    }
    // a ring inside another is a cut; the face may be in several pieces (a groove splits it)
    let rings: Vec<Vec<P2>> = (0..found.rings.len()).map(|i| found.ring(i)).collect();
    let cuts: Vec<usize> = (0..rings.len())
        .filter(|&i| {
            let around = (0..rings.len())
                .filter(|&j| j != i && area2(&rings[j]).abs() > area2(&rings[i]).abs() && inside(rings[i][0], &rings[j]))
                .count();
            around % 2 == 1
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
    let mut raised: BTreeSet<usize> = BTreeSet::new();
    let side = dot(into, m);
    let mut span = 0.0f64;
    for &q3 in &p.pts {
        let off = (dot(q3, m) - d) * side;
        span = span.max(off);
        if off.abs() < 0.01 {
            continue;
        }
        let q = [dot(q3, u2), dot(q3, v2)];
        let (cx, cy) = cell(q);
        for dx in -1..=1 {
            for dy in -1..=1 {
                let Some(list) = grid.get(&(cx + dx, cy + dy)) else { continue };
                for &(ri, r) in list {
                    if (r[0] - q[0]).hypot(r[1] - q[1]) < 0.01 {
                        if off < 0.0 {
                            raised.insert(ri);
                            continue;
                        }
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
        if deep < 0.05 && raised.contains(&ri) {
            continue;
        }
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
                    islands: Vec::new(),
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
                    islands: Vec::new(),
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
    face_ops(p, &p.front, p.up, flat_frame, p.top, p.up.map(|c| -c), "ref", centroid, &mut out);
    face_ops(p, &p.back, p.up, flat_frame, p.top - p.thickness, p.up, "back", centroid, &mut out);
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
        face_ops(p, &tris, m, frame(m), dot(a, m), m.map(|c| -c), "edge", centroid, &mut out);
    }
    floor_ops(p, centroid, &mut out, warnings);
    bevels(p, &mut out, warnings);
    countersinks(p, &mut out, warnings);
    joined(p, &mut out);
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

/// The cuts with a flat floor that `face_ops` does not find: those that run out of the board's
/// edge (grooves and dadoes end to end, rabbets, the shoulders of tongues and tenons), those with
/// more than one depth, and the holes that open on a floor instead of on the board's face.
fn floor_ops(p: &Prep, centroid: P3, out: &mut Vec<Op>, warnings: &mut Vec<String>) {
    let t = p.thickness;
    for (name, list) in [("ref", &p.floors[0]), ("back", &p.floors[1])] {
        let (mouth_z, axis) = if name == "ref" { (0.0, [0.0, 0.0, 1.0]) } else { (round3(t), [0.0, 0.0, -1.0]) };
        let deep = |f: &Floor| if name == "ref" { f.z } else { t - f.z };
        // holes in each floor, their depth counted from the board's face
        for f in list {
            let height = p.top - f.z;
            let on: Vec<[usize; 3]> = f.ids.iter().map(|&i| p.tris[i]).collect();
            let mut found = Vec::new();
            face_ops(p, &on, p.up, (p.u, p.v), height, if name == "ref" { p.up.map(|c| -c) } else { p.up }, name, centroid, &mut found);
            for mut op in found {
                if op.kind == "pocket" {
                    // a deeper pocket is its own floor below, and an opening right through is one of
                    // the board's holes
                    continue;
                }
                op.through = op.kind == "bore" && deep(f) + op.depth >= t - 0.05;
                op.depth = if op.through { round3(t) } else { round3(deep(f) + op.depth) };
                op.center[2] = mouth_z;
                op.axis = axis;
                out.push(op);
            }
        }
        // each floor's outline and what is inside it, in panel coordinates
        let mut shaped: Vec<(f64, Vec<P2>, Vec<Vec<P2>>)> = Vec::new();
        for f in list {
            let tris: Vec<[P2; 3]> = f.tris.iter().map(|x| ccw3(x.map(|q| p.xy(q)))).collect();
            let rings = floors::boundary(&tris).unwrap_or_default();
            let Some(k) = (0..rings.len()).max_by(|&a, &b| area2(&rings[a]).total_cmp(&area2(&rings[b]))) else { continue };
            let inner = rings.iter().enumerate().filter(|(i, _)| *i != k).map(|(_, r)| r.clone()).collect();
            shaped.push((deep(f), rings[k].clone(), inner));
        }
        let within = |ring: &[P2], op: &Op| {
            if op.kind == "bore" {
                ring.iter().all(|q| (q[0] - op.center[0]).hypot(q[1] - op.center[1]) < op.diameter / 2.0 + 0.05)
            } else {
                let mouth: Vec<P2> = op.outline.iter().map(|q| [q[0], q[1]]).collect();
                ring.iter().all(|q| inside(*q, &mouth) || floors::to_ring(*q, &mouth) < 0.05)
            }
        };
        // a hole whose floor reaches its wall ends there, whatever lies in line with it on the other
        // side (shelf pins from both faces of a partition are two holes, not one through)
        for o in out.iter_mut().filter(|o| o.face == name && o.kind == "bore") {
            let r = o.diameter / 2.0;
            let floor = shaped.iter().find(|(d, ring, _)| {
                *d < o.depth - 0.05
                    && within(ring, o)
                    && ring.iter().all(|q| (q[0] - o.center[0]).hypot(q[1] - o.center[1]) > r - 0.1)
            });
            if let Some((d, _, _)) = floor {
                (o.depth, o.through) = (round3(*d), false);
            }
        }
        // a closed pocket of more than one depth was read as its deepest: its floors say better
        out.retain(|o| {
            o.face != name || o.kind != "pocket"
                || shaped.iter().all(|(d, ring, _)| !within(ring, o) || (d - o.depth).abs() < 0.05)
        });
        let pocket = |mouth: Vec<P2>, d: f64| {
            let mouth: Vec<P3> = mouth.into_iter().map(|q| round3_p3([q[0], q[1], mouth_z])).collect();
            Op {
                kind: "pocket",
                face: name,
                center: round3_p3(mean(&mouth)),
                diameter: 0.0,
                outline: mouth,
                islands: Vec::new(),
                depth: round3(d),
                through: false,
                axis,
            }
        };
        // what stands up inside a floor, as against holes and deeper cuts in it
        let raised = |d: f64, inner: &[Vec<P2>]| -> Vec<Vec<P2>> {
            inner
                .iter()
                .filter(|r| {
                    let faces = p.tris.iter().filter_map(|&tr| {
                        let (a, b, c) = corners(&p.pts, tr)?;
                        let h = [a, b, c].map(|q| p.panel(q));
                        let shallow = h.iter().all(|q| (q[2] - mouth_z).abs() < d - 0.02);
                        shallow.then(|| floors::middle(&h.map(|q| [q[0], q[1]])))
                    });
                    faces.into_iter().any(|m| inside(m, r))
                })
                .cloned()
                .collect()
        };
        let lifted = |ring: &[P2]| -> Vec<P3> { ring.iter().map(|q| round3_p3([q[0], q[1], mouth_z])).collect() };
        // A pocket read from the face knows only its mouth: without these it would be cleared
        // straight through the letters of a sign. It goes to the smallest mouth round the floor.
        for (d, ring, inner) in &shaped {
            let islands = raised(*d, inner);
            if islands.is_empty() {
                continue;
            }
            let size = |o: &Op| area2(&o.outline.iter().map(|q| [q[0], q[1]]).collect::<Vec<P2>>()).abs();
            let holder = (0..out.len())
                .filter(|&i| {
                    let o = &out[i];
                    o.face == name && o.kind == "pocket" && !o.through && (o.depth - d).abs() < 0.05 && {
                        let mouth: Vec<P2> = o.outline.iter().map(|q| [q[0], q[1]]).collect();
                        ring.iter().all(|q| inside(*q, &mouth) || floors::to_ring(*q, &mouth) < 0.05)
                    }
                })
                .min_by(|&a, &b| size(&out[a]).total_cmp(&size(&out[b])));
            if let Some(i) = holder {
                out[i].islands.extend(islands.iter().map(|r| lifted(r)));
            }
        }
        let known: Vec<usize> = (0..shaped.len())
            .filter(|&i| {
                let (d, ring, _) = &shaped[i];
                out.iter().any(|o| o.face == name && matches!(o.kind, "bore" | "pocket") && (o.depth - d).abs() < 0.05 && within(ring, o))
            })
            .collect();
        // the floors of one depth that are square-sided are cleared together, so a dado that a
        // deeper groove breaks in two is still one cut
        let mut together: Vec<(f64, Vec<Vec<P2>>, Vec<Vec<P2>>)> = Vec::new();
        for (i, (d, ring, inner)) in shaped.iter().enumerate() {
            if known.contains(&i) {
                continue;
            }
            let islands = raised(*d, inner);
            let at = |r: &[P2]| {
                let n = r.len() as f64;
                [round3(r.iter().map(|q| q[0]).sum::<f64>() / n), round3(r.iter().map(|q| q[1]).sum::<f64>() / n)]
            };
            let edge: Vec<P2> = p.outline.iter().map(|&q| p.xy(q)).collect();
            let frames = !islands.is_empty()
                && (area2(ring).abs() - area2(&edge).abs()).abs() < 0.001 * area2(&edge).abs()
                && ring.iter().all(|q| floors::to_ring(*q, &edge) < 0.02);
            if !frames && floors::square_sided(ring) && islands.iter().all(|r| floors::square_sided(r)) {
                match together.iter_mut().find(|g| (g.0 - d).abs() < 0.02) {
                    Some(g) => {
                        g.1.push(ring.clone());
                        g.2.extend(islands);
                    }
                    None => together.push((*d, vec![ring.clone()], islands)),
                }
                continue;
            }
            if islands.is_empty() {
                    let edge: Vec<P2> = p.outline.iter().map(|&q| p.xy(q)).collect();
                    let n = ring.len();
                    let open = (0..n).any(|i| {
                        let (a, b) = (ring[i], ring[(i + 1) % n]);
                        (a[0] - b[0]).hypot(a[1] - b[1]) > 1.0
                            && floors::to_ring([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], &edge) < 0.05
                    });
                    if open {
                        let c = at(ring);
                        warnings.push(format!(
                            "the cut {} deep near ({}, {}) runs out of the edge but is no rectangle: its corners at the edge are left round",
                            round3(*d), c[0], c[1]
                        ));
                    }
            }
            let mut cut = pocket(ring.clone(), *d);
            cut.islands = islands.iter().map(|r| lifted(r)).collect();
            out.push(cut);
        }
        for (d, rings, islands) in together {
            let deeper: Vec<Vec<P2>> = (shaped.iter())
                .filter(|(e, r, _)| *e > d + 0.02 && floors::square_sided(r))
                .map(|(_, r, _)| r.clone())
                .collect();
            match floors::rectangles(&rings, &islands, &deeper) {
                Some(list) => out.extend(list.into_iter().map(|[x0, y0, x1, y1]| pocket(vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]], d))),
                None => warnings.push(format!("the cuts {} deep have too many corners for Cutwork to clear: NOT CUT", round3(d))),
            }
        }
    }
}

fn ccw3(t: [P2; 3]) -> [P2; 3] {
    if area2(&t) < 0.0 { [t[0], t[2], t[1]] } else { t }
}

/// One hole read from both sides, because it opens on the floor of a cut, is one bore through
/// the board from the reference face.
fn joined(p: &Prep, out: &mut Vec<Op>) {
    let t = round3(p.thickness);
    let mut drop = BTreeSet::new();
    for i in 0..out.len() {
        for j in 0..out.len() {
            let (a, b) = (&out[i], &out[j]);
            let same = a.kind == "bore" && b.kind == "bore" && a.face == "ref" && b.face == "back"
                && (a.diameter - b.diameter).abs() < 0.02
                && (a.center[0] - b.center[0]).hypot(a.center[1] - b.center[1]) < 0.05;
            if same && (a.through || b.through) {
                (out[i].through, out[i].depth) = (true, t);
                drop.insert(j);
            }
        }
    }
    let mut i = 0;
    out.retain(|_| {
        i += 1;
        !drop.contains(&(i - 1))
    });
}

/// Every part of the board's surface is its outline, a through hole or a cut that was read. What
/// is left over is a cut that was not (a groove or slot in an edge, a biscuit slot, a moulded
/// edge): each is named by where it is and how big, so it is never left out unsaid.
fn unread(p: &Prep, flat: &Flat, ops: &[Op], warnings: &mut Vec<String>) {
    // a facet of a rounded wall lies this near the line its corners follow
    const NEAR: f64 = 0.3;
    let t = p.thickness;
    let shut: BTreeSet<usize> = p.shut.iter().flat_map(|f| f.ids.iter().copied()).collect();
    let xy = |o: &Op| -> Vec<P2> { o.outline.iter().map(|q| [q[0], q[1]]).collect() };
    let mut sides: Vec<Vec<P2>> = vec![flat.outline.clone()];
    sides.extend(flat.holes.iter().cloned());
    sides.extend(ops.iter().filter(|o| o.kind == "pocket" && o.face != "edge").map(xy));
    // floors that are cut (their walls stand on their outlines)
    for f in p.floors.iter().flatten() {
        let tris: Vec<[P2; 3]> = f.tris.iter().map(|x| ccw3(x.map(|q| p.xy(q)))).collect();
        sides.extend(floors::boundary(&tris).unwrap_or_default());
    }
    let bevels: Vec<Vec<P2>> = ops.iter().filter(|o| o.kind == "bevel").map(xy).collect();
    let read = |c: P3, slant: f64| -> bool {
        let q = [c[0], c[1]];
        for o in ops {
            let along = dot(sub(c, o.center), o.axis);
            let hit = match (o.kind, o.face) {
                ("bore" | "countersink", _) => in_bore(o, c),
                // a mortise in an edge: inside its mouth, looked at along the cut
                ("pocket", "edge") if along > -NEAR && along < o.depth + NEAR => {
                    let (a, b) = frame(o.axis);
                    let flat: Vec<P2> = o.outline.iter().map(|&m| [dot(m, a), dot(m, b)]).collect();
                    let q = [dot(c, a), dot(c, b)];
                    inside(q, &flat) || floors::to_ring(q, &flat) < NEAR
                }
                ("pocket", _) if along > -NEAR && along < o.depth + NEAR => {
                    let mouth = xy(o);
                    inside(q, &mouth) || floors::to_ring(q, &mouth) < NEAR
                }
                _ => false,
            };
            if hit {
                return true;
            }
        }
        if slant > 0.02 && bevels.iter().any(|b| inside(q, b) || floors::to_ring(q, b) < NEAR) {
            return true;
        }
        slant < 0.15 && sides.iter().any(|r| floors::to_ring(q, r) < NEAR)
    };
    // the triangles nothing explains, joined where they share a corner
    let mut root: BTreeMap<usize, usize> = BTreeMap::new();
    fn find(root: &mut BTreeMap<usize, usize>, i: usize) -> usize {
        let r = *root.entry(i).or_insert(i);
        if r == i {
            return i;
        }
        let r = find(root, r);
        root.insert(i, r);
        r
    }
    let mut left: Vec<([usize; 3], f64)> = Vec::new();
    for (id, &tr) in p.tris.iter().enumerate() {
        let Some((a, b, c)) = corners(&p.pts, tr) else { continue };
        let m = cross(sub(b, a), sub(c, a));
        let len = dot(m, m).sqrt();
        if len < 1e-9 {
            continue;
        }
        let q = mean(&[p.panel(a), p.panel(b), p.panel(c)]);
        let slant = dot(m, p.n).abs() / len;
        let known = (slant > FLAT && !shut.contains(&id)) || read(q, slant);
        if !known {
            for k in 1..3 {
                let (x, y) = (find(&mut root, tr[0]), find(&mut root, tr[k]));
                root.insert(x, y);
            }
            left.push((tr, len / 2.0));
        }
    }
    let mut groups: BTreeMap<usize, (f64, P3, P3)> = BTreeMap::new();
    for (tr, area) in left {
        let g = groups.entry(find(&mut root, tr[0])).or_insert((0.0, [f64::MAX; 3], [f64::MIN; 3]));
        g.0 += area;
        for q in tr.map(|i| p.panel(p.pts[i])) {
            for k in 0..3 {
                g.1[k] = g.1[k].min(q[k]);
                g.2[k] = g.2[k].max(q[k]);
            }
        }
    }
    let slanted = warnings.iter().any(|w| w.starts_with("a slanted face"));
    let mut found: Vec<(f64, P3, P3)> = groups.into_values().filter(|g| g.0 >= 20.0).collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    if slanted && found.len() == 1 {
        // already said, by where the slanted face is
        found.clear();
    }
    const SHOWN: usize = 4;
    for (_, lo, hi) in found.iter().take(SHOWN) {
        let r1 = |x: f64| (x * 10.0).round() / 10.0 + 0.0;
        let where_ = if lo[2] > 0.05 && hi[2] < t - 0.05 {
            "in the edge"
        } else if lo[2] <= 0.05 && hi[2] >= t - 0.05 {
            "through the board"
        } else {
            "in a face"
        };
        warnings.push(format!(
            "a cut or shaped edge {where_} near ({}, {}), {} x {} mm and {} mm of the thickness, could not be read: NOT CUT",
            r1((lo[0] + hi[0]) / 2.0), r1((lo[1] + hi[1]) / 2.0), r1(hi[0] - lo[0]), r1(hi[1] - lo[1]), r1(hi[2] - lo[2])
        ));
    }
    if found.len() > SHOWN {
        warnings.push(format!("and {} more cuts like it could not be read: NOT CUT", found.len() - SHOWN));
    }
    // nothing may stick out past the size the part is cut to
    if bevels.is_empty() {
        let mut out = 0.0f64;
        for q in p.pts.iter().map(|&q| p.panel(q)) {
            for k in 0..2 {
                out = out.max(-q[k]).max(q[k] - flat.size[k]);
            }
        }
        if out > 0.1 {
            warnings.push(format!("the part reaches {} mm past the size it is cut to: it will come out short", round3(out)));
        }
    }
    let mortises = ops.iter().filter(|o| o.kind == "pocket" && o.face == "edge").count();
    if mortises > 0 {
        warnings.push(format!("{mortises} slot(s) or mortise(s) in an edge: NOT CUT, a flat router cannot reach them"));
    }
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

/// Whether a point (in panel coordinates) is on the wall or at the end of a bore.
fn in_bore(o: &Op, c: P3) -> bool {
    const NEAR: f64 = 0.12;
    let v = sub(c, o.center);
    let along = dot(v, o.axis);
    let w = sub(v, o.axis.map(|a| a * along));
    let r = o.diameter / 2.0 + NEAR;
    dot(w, w).sqrt() < r && (o.face != "edge" || (along > -NEAR && along < o.depth + r))
}

/// Planar faces at a slant to the board that run from face to face: mitred or bevelled ends.
/// Each is a `bevel` op on the face where it reaches furthest out (the long face, which a V-bit
/// needs underneath): its `outline` is that face's edge line (two points) then the other face's
/// edge line, in the same order. A slanted face that does not reach both faces is flagged.
fn bevels(p: &Prep, out: &mut Vec<Op>, warnings: &mut Vec<String>) {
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
    for tris in groups.into_values() {
        let idx: BTreeSet<usize> = tris.iter().flatten().copied().collect();
        let q: Vec<P3> = idx.iter().map(|&i| p.panel(p.pts[i])).collect();
        // a facet of a round hole in an edge is no bevel
        if out.iter().any(|o| o.kind == "bore" && o.face == "edge" && q.iter().all(|&c| in_bore(o, c))) {
            continue;
        }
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
        // The slanted face looks away from the board and from its long face: toward the back when the
        // reference face is the long one. (Not which line is further from the middle of the board: at
        // the inner edge of an L that is the short one.)
        let Some((a, b, c)) = corners(&p.pts, tris[0]) else { continue };
        let m = unit(cross(sub(b, a), sub(c, a)));
        let (face, long, short) = if p.dir(m)[2] > 0.0 { ("ref", lt, lb) } else { ("back", lb, lt) };
        // the short line in the same order as the long one
        let d = |a: P3, b: P3| (a[0] - b[0]).hypot(a[1] - b[1]);
        let short = if d(long[0], short[0]) <= d(long[0], short[1]) { short } else { [short[1], short[0]] };
        let w = m.map(|x| -x);
        let outline: Vec<P3> = [long[0], long[1], short[1], short[0]].into_iter().map(round3_p3).collect();
        out.push(Op {
            kind: "bevel",
            face,
            center: round3_p3(mean(&outline)),
            diameter: 0.0,
            outline,
            islands: Vec::new(),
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
            "the reference face is in {} pieces: the outline is the largest piece",
            p.pieces + 1
        ));
    }
    let ops = ops_of(&p, &mut warnings);
    let mut flat = flat_of(&p);
    // An opening in the reference face that a bore or a blind pocket already describes is not a
    // cut-out to route, nor is one with wood under it (a biscuit slot, whose floor is round):
    // `holes` keeps only what goes through and has no bore of its own.
    let under: Vec<[P2; 3]> = (p.back.iter())
        .filter_map(|&t| corners(&p.pts, t))
        .map(|(a, b, c)| [a, b, c].map(|q| { let q = p.panel(q); [q[0], q[1]] }))
        .collect();
    flat.holes.retain(|h| {
        let n = h.len().max(1) as f64;
        let c = [h.iter().map(|q| q[0]).sum::<f64>() / n, h.iter().map(|q| q[1]).sum::<f64>() / n];
        let described = ops.iter().filter(|o| o.face == "ref").any(|o| {
            if o.kind == "bore" || o.kind == "countersink" {
                (o.center[0] - c[0]).hypot(o.center[1] - c[1]) < o.diameter / 2.0 + 0.05
            } else {
                // the pocket's own mouth; a cut-out in the floor of a wider cut stays
                !o.through && {
                    let mouth: Vec<P2> = o.outline.iter().map(|q| [q[0], q[1]]).collect();
                    (area2(&mouth).abs() - area2(h).abs()).abs() < 0.01 * area2(h).abs()
                        && h.iter().all(|q| floors::to_ring(*q, &mouth) < 0.05)
                }
            }
        });
        // a point that is inside the ring, whatever its shape
        let within = std::iter::once(c)
            .chain((0..h.len()).flat_map(|i| {
                let (a, b) = (h[i], h[(i + 1) % h.len()]);
                let l = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-9);
                let m = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
                let n = [-(b[1] - a[1]) / l * 0.03, (b[0] - a[0]) / l * 0.03];
                [[m[0] + n[0], m[1] + n[1]], [m[0] - n[0], m[1] - n[1]]]
            }))
            .find(|q| inside(*q, h));
        !described && !within.is_some_and(|q| under.iter().any(|t| inside(q, t)))
    });
    unread(&p, &flat, &ops, &mut warnings);
    let mut ops = ops;
    guard(&p, &mut ops, &mut warnings);
    let (du, dv) = (p.dir(p.u), p.dir(p.v));
    let mix = |k: usize| {
        let c = [du[k], dv[k]];
        [0, 1, 2].map(|i| c[0] * p.u[i] + c[1] * p.v[i])
    };
    let (x_axis, y_axis) = (mix(0), mix(1));
    let face = |tris: &[[usize; 3]]| -> Vec<[P2; 3]> {
        (tris.iter())
            .filter_map(|&t| corners(&p.pts, t))
            .map(|(a, b, c)| ccw3([a, b, c].map(|q| { let q = p.panel(q); [q[0], q[1]] })))
            .collect()
    };
    let faces = [face(&p.front), face(&p.back)];
    Ok(Laid { flat, x_axis, y_axis, up: p.up, ops, warnings, faces })
}

/// Never clear a pocket over something that still stands at the board's face: a blind pocket
/// with face inside its mouth that none of its raised shapes accounts for is left out and said.
fn guard(p: &Prep, ops: &mut Vec<Op>, warnings: &mut Vec<String>) {
    let flat = |r: &[P3]| -> Vec<P2> { r.iter().map(|q| [q[0], q[1]]).collect() };
    let faces: [Vec<P2>; 2] = [&p.front, &p.back].map(|list| {
        list.iter()
            .filter_map(|&t| corners(&p.pts, t))
            .map(|(a, b, c)| floors::middle(&[a, b, c].map(|q| { let q = p.panel(q); [q[0], q[1]] })))
            .collect()
    });
    ops.retain(|o| {
        if o.kind != "pocket" || o.through || (o.face != "ref" && o.face != "back") {
            return true;
        }
        let mouth = flat(&o.outline);
        let islands: Vec<Vec<P2>> = o.islands.iter().map(|r| flat(r)).collect();
        let lost = faces[usize::from(o.face == "back")]
            .iter()
            .any(|&m| inside(m, &mouth) && floors::to_ring(m, &mouth) > 0.05 && !islands.iter().any(|r| inside(m, r)));
        if lost {
            warnings.push(format!(
                "the cut {} deep near ({}, {}) has a raised part Cutwork could not work out: not cut",
                o.depth, o.center[0], o.center[1]
            ));
        }
        !lost
    });
}

/// How many cuts open on the reference face and how many on the back face (edge cuts are
/// horizontal and never need the board turned over).
pub fn faces_used(laid: &Laid) -> (usize, usize) {
    // countersinks and bevels do not count: they come with a hole, or decide the face themselves
    let pocketed = laid.ops.iter().any(|o| o.kind == "pocket");
    let either = |o: &Op| pocketed && o.kind == "bore" && o.through;
    let on = |f: &str| laid.ops.iter().filter(|o| o.face == f && o.kind != "countersink" && o.kind != "bevel" && !either(o)).count();
    (on("ref"), on("back"))
}

/// What `auto_flip` says of every mitred board.
pub const MITRE_DOWN: &str = "mitred end(s): the long (show) face is laid down for the V-bit";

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
        let mut note = String::from(MITRE_DOWN);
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
    // mirrored triangles wind the other way
    laid.faces.swap(0, 1);
    for t in laid.faces.iter_mut().flatten() {
        *t = [t[0], t[2], t[1]].map(|q| [q[0], w - q[1]]);
    }
    for op in &mut laid.ops {
        op.center = [op.center[0], my(op.center[1]), mz(op.center[2])];
        for q in &mut op.outline {
            *q = [q[0], my(q[1]), mz(q[2])];
        }
        for q in op.islands.iter_mut().flatten() {
            *q = [q[0], my(q[1]), mz(q[2])];
        }
        op.axis = [op.axis[0] + 0.0, round3(-op.axis[1]) + 0.0, round3(-op.axis[2]) + 0.0];
        op.face = match op.face {
            "ref" => "back",
            "back" => "ref",
            other => other,
        };
        if op.kind == "bore" && op.through && op.face == "back" {
            (op.face, op.center[2], op.axis) = ("ref", 0.0, op.axis.map(|c| -c + 0.0));
        }
    }
}

/// Whether a body is a bent part, not a board: its two outermost faces across its main normal
/// (a board's face and back) are a small part of its surface, the rest curved round (a front bent
/// to an arc, as Woodwork's Bow fronts by makes it). A bent part is pressed on a form or bought:
/// it is not laid flat or nested unless the form asks for kerfs to bend it by (`kerf`). A board's face and back are most of its surface (at least a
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
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// A flat prism of rectangles [x0, y0, x1, y1], `t` thick: top and bottom faces only, each
    /// rectangle with its own points, as a mesh from the app has.
    pub(crate) fn prism(rects: &[[f64; 4]], t: f64) -> Value {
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
            kind, face, center: [0.0; 3], diameter: 0.0, outline: vec![], islands: vec![], depth: 6.0,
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
    fn a_mitre_at_the_inner_edge_of_an_l_has_the_same_long_face() {
        // an L whose inner edge (y 40, from x 100) is mitred like its outer one (y 0): nearer the
        // middle of the board, its long line is still the one on the show face (z 0)
        let t = 19.0;
        let long = [[0.0, 0.0], [600.0, 0.0], [600.0, 60.0], [100.0, 60.0], [100.0, 200.0], [0.0, 200.0]];
        let short = [[0.0, t], [600.0, t], [600.0, 60.0 - t], [100.0, 60.0 - t], [100.0, 200.0], [0.0, 200.0]];
        let pos: Vec<P3> = long.iter().map(|q| [q[0], q[1], 0.0]).chain(short.iter().map(|q| [q[0], q[1], t])).collect();
        let mut tri: Vec<[usize; 3]> = Vec::new();
        for [a, b, c] in [[0, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 5]] {
            tri.extend([[a, c, b], [a + 6, b + 6, c + 6]]);
        }
        for i in 0..6 {
            let j = (i + 1) % 6;
            tri.extend([[i, j, j + 6], [i, j + 6, i + 6]]);
        }
        let laid = lay(&json!({"positions": pos, "triangles": tri})).unwrap();
        let bevels: Vec<&Op> = laid.ops.iter().filter(|o| o.kind == "bevel").collect();
        assert_eq!(bevels.len(), 2);
        assert!(bevels.iter().all(|b| b.face == "ref"), "{bevels:?}");
        assert_eq!(auto_flip(&laid), (true, Some(MITRE_DOWN.to_string())));
    }

    #[test]
    fn a_square_board_has_no_bevel() {
        let plain = lay(&prism(&[[0.0, 0.0, 600.0, 300.0]], 18.0)).unwrap();
        assert!(plain.ops.iter().all(|o| o.kind != "bevel"));
        // the countersink's cone is slanted too, but it is no bevel
        let sunk = lay(&countersunk(50.0, 49.0, 19.05)).unwrap();
        assert!(sunk.ops.iter().all(|o| o.kind != "bevel"));
    }

    /// A solid of blocks: the cells of the grid (`xs`, `ys`, `zs`) that `solid` keeps, seen from
    /// outside only, with corners shared as the app's meshes share them.
    pub(crate) fn blocks(xs: &[f64], ys: &[f64], zs: &[f64], solid: impl Fn(f64, f64, f64) -> bool) -> Value {
        let grid = [xs, ys, zs];
        let has = |i: [i64; 3]| {
            let mid = |k: usize| {
                let j = usize::try_from(i[k]).ok()?;
                Some((grid[k].get(j)? + grid[k].get(j + 1)?) / 2.0)
            };
            matches!((mid(0), mid(1), mid(2)), (Some(x), Some(y), Some(z)) if solid(x, y, z))
        };
        let mut ids: BTreeMap<[usize; 3], usize> = BTreeMap::new();
        let (mut pos, mut tri) = (Vec::new(), Vec::new());
        for i in 0..xs.len() - 1 {
            for j in 0..ys.len() - 1 {
                for k in 0..zs.len() - 1 {
                    let c = [i, j, k];
                    if !has(c.map(|v| v as i64)) {
                        continue;
                    }
                    for axis in 0..3 {
                        for high in [false, true] {
                            let mut next = c.map(|v| v as i64);
                            next[axis] += if high { 1 } else { -1 };
                            if has(next) {
                                continue;
                            }
                            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                            let q: Vec<usize> = [(0, 0), (1, 0), (1, 1), (0, 1)].iter().map(|&(a, b)| {
                                let mut g = c;
                                g[axis] += high as usize;
                                g[u] += a;
                                g[v] += b;
                                *ids.entry(g).or_insert_with(|| {
                                    pos.push(json!([xs[g[0]], ys[g[1]], zs[g[2]]]));
                                    pos.len() - 1
                                })
                            }).collect();
                            let q = if high { q } else { vec![q[0], q[3], q[2], q[1]] };
                            tri.push(json!([q[0], q[1], q[2]]));
                            tri.push(json!([q[0], q[2], q[3]]));
                        }
                    }
                }
            }
        }
        json!({"positions": pos, "triangles": tri})
    }

    /// A pocket's box [x0, y0, x1, y1] and depth.
    fn cut_box(o: &Op) -> ([f64; 4], f64) {
        let r = |k: usize| {
            let v = o.outline.iter().map(|q| q[k]);
            (v.clone().fold(f64::MAX, f64::min), v.fold(f64::MIN, f64::max))
        };
        ([r(0).0, r(1).0, r(0).1, r(1).1], o.depth)
    }

    #[test]
    fn a_back_groove_edge_to_edge_is_read_where_it_is() {
        // Woodwork's cabinet side: 876.3 x 600.075 x 19.05, the back groove 12 in from the back
        let m = blocks(&[0.0, 876.3], &[0.0, 12.0, 18.35, 600.075], &[0.0, 9.525, 19.05],
                       |_, y, z| !(y > 12.0 && y < 18.35 && z > 9.525));
        for mesh in [turned(&m, 0.0), turned(&m, 37.0), turned(&m, 90.0)] {
            let mut laid = lay(&mesh).unwrap();
            assert!(near(laid.flat.size[0], 876.3) && near(laid.flat.size[1], 600.075), "{:?}", laid.flat.size);
            assert_eq!((laid.ops.len(), laid.flat.outline.len(), laid.flat.holes.len()), (1, 4, 0), "{:?}", laid.ops);
            assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
            assert!(auto_flip(&laid).0, "the groove goes up");
            flip(&mut laid);
            let o = &laid.ops[0];
            let (b, d) = cut_box(o);
            assert_eq!((o.kind, o.face, o.axis), ("pocket", "ref", [0.0, 0.0, 1.0]));
            assert!(near(b[0], 0.0) && near(b[2], 876.3) && near(d, 9.525));
            // 12 in from one long edge, whichever way the board was turned
            let from = b[1].min(600.075 - b[3]);
            assert!(near(from, 12.0) && near(b[3] - b[1], 6.35), "{b:?}");
        }
    }

    #[test]
    fn a_raised_letter_in_a_recess_is_kept() {
        // a sign: a raised border and a square "0" with its counter inside it
        let xs = [0.0, 5.0, 10.0, 15.0, 20.0, 30.0, 35.0, 45.0, 50.0, 90.0, 95.0, 100.0];
        let ys = [0.0, 5.0, 10.0, 20.0, 25.0, 35.0, 40.0, 50.0, 55.0, 60.0];
        let within = |x: f64, y: f64, b: [f64; 4]| x > b[0] && y > b[1] && x < b[2] && y < b[3];
        let raised = |x: f64, y: f64| {
            (within(x, y, [5.0, 5.0, 95.0, 55.0]) && !within(x, y, [10.0, 10.0, 90.0, 50.0]))
                || (within(x, y, [30.0, 20.0, 50.0, 40.0]) && !within(x, y, [35.0, 25.0, 45.0, 35.0]))
        };
        let mut m = blocks(&xs, &ys, &[0.0, 15.0, 19.0], |x, y, z| z < 15.0 || raised(x, y));
        // one face underneath, as a CAD body has: the grid's points there would read as depth
        let under = |t: &Value| (0..3).all(|k| m["positions"][t[k].as_u64().unwrap() as usize][2] == 0.0);
        let mut tris: Vec<Value> = m["triangles"].as_array().unwrap().iter().filter(|t| !under(t)).cloned().collect();
        let n = m["positions"].as_array().unwrap().len();
        m["positions"].as_array_mut().unwrap().extend([json!([0, 0, 0]), json!([100, 0, 0]), json!([100, 60, 0]), json!([0, 60, 0])]);
        tris.extend([json!([n, n + 2, n + 1]), json!([n, n + 3, n + 2])]);
        // and no point is left that no triangle uses
        let pos = m["positions"].as_array().unwrap();
        let (mut used, mut at) = (Vec::new(), BTreeMap::new());
        for t in &mut tris {
            for k in 0..3 {
                let i = t[k].as_u64().unwrap() as usize;
                t[k] = json!(*at.entry(i).or_insert_with(|| {
                    used.push(pos[i].clone());
                    used.len() - 1
                }));
            }
        }
        let m = json!({"positions": used, "triangles": tris});
        let mut laid = lay(&m).unwrap();
        let (flipped, note) = auto_flip(&laid);
        assert!(note.is_none(), "{note:?}");
        assert!(flipped == (faces_used(&laid).0 == 0));
        if flipped {
            flip(&mut laid);
        }
        assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
        let kept: Vec<_> = laid.ops.iter().filter(|o| !o.islands.is_empty()).collect();
        // the recess inside the border, and the margin round it as one pocket, not four strips
        assert_eq!(kept.len(), 2, "{:?}", laid.ops);
        assert!(laid.ops.iter().filter(|o| o.kind == "pocket").count() == 3, "{:?}", laid.ops);
        let across = |o: &Op| o.outline.iter().map(|q| q[0]).fold(f64::MIN, f64::max) - o.outline.iter().map(|q| q[0]).fold(f64::MAX, f64::min);
        let kept: Vec<_> = kept.iter().copied().filter(|o| across(o) < 99.0).collect();
        assert_eq!((kept[0].face, kept[0].islands.len()), ("ref", 1), "{:?}", kept[0]);
        let flat = |r: &[P3]| -> Vec<P2> { r.iter().map(|q| [q[0], q[1]]).collect() };
        let (mouth, island) = (flat(&kept[0].outline), flat(&kept[0].islands[0]));
        assert!(near(area2(&mouth).abs(), 80.0 * 40.0) && near(area2(&island).abs(), 400.0));
        // the counter is its own pocket, and nothing blind is left on the underside
        assert!(laid.ops.iter().all(|o| o.face == "ref"), "{:?}", laid.ops);
    }

    #[test]
    fn engraved_letters_keep_their_counters_and_never_go_through() {
        // engraved 1 mm: a square "0" with its counter, and an L whose own middle is outside it
        let xs = [0.0, 10.0, 15.0, 25.0, 30.0, 50.0, 53.0, 70.0, 100.0];
        let ys = [0.0, 10.0, 13.0, 15.0, 25.0, 30.0, 60.0];
        let within = |x: f64, y: f64, b: [f64; 4]| x > b[0] && y > b[1] && x < b[2] && y < b[3];
        let cut = |x: f64, y: f64| {
            (within(x, y, [10.0, 10.0, 30.0, 30.0]) && !within(x, y, [15.0, 15.0, 25.0, 25.0]))
                || within(x, y, [50.0, 10.0, 53.0, 30.0])
                || within(x, y, [50.0, 10.0, 70.0, 13.0])
        };
        let m = blocks(&xs, &ys, &[0.0, 18.0, 19.0], |x, y, z| z < 18.0 || !cut(x, y));
        // one face underneath, as a CAD body has, and no point that no triangle uses
        let pos = m["positions"].as_array().unwrap();
        let under = |t: &Value| (0..3).all(|k| pos[t[k].as_u64().unwrap() as usize][2] == 0.0);
        let mut tris: Vec<Value> = m["triangles"].as_array().unwrap().iter().filter(|t| !under(t)).cloned().collect();
        let (mut used, mut at) = (Vec::new(), BTreeMap::new());
        for t in &mut tris {
            for k in 0..3 {
                let i = t[k].as_u64().unwrap() as usize;
                t[k] = json!(*at.entry(i).or_insert_with(|| {
                    used.push(pos[i].clone());
                    used.len() - 1
                }));
            }
        }
        let n = used.len();
        used.extend([json!([0, 0, 0]), json!([100, 0, 0]), json!([100, 60, 0]), json!([0, 60, 0])]);
        tris.extend([json!([n, n + 2, n + 1]), json!([n, n + 3, n + 2])]);
        let mut laid = lay(&json!({"positions": used, "triangles": tris})).unwrap();
        assert!(laid.flat.holes.is_empty(), "cut right through: {:?}", laid.flat.holes);
        if auto_flip(&laid).0 {
            flip(&mut laid);
        }
        assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
        assert!(laid.ops.iter().all(|o| o.kind == "pocket" && !o.through && near(o.depth, 1.0)), "{:?}", laid.ops);
        let ringed: Vec<usize> = laid.ops.iter().map(|o| o.islands.len()).filter(|&n| n > 0).collect();
        assert_eq!((laid.ops.len(), ringed), (2, vec![1]), "{:?}", laid.ops);
    }

    #[test]
    fn dadoes_on_both_faces_leave_the_whole_board() {
        // a partition: the reference face is in pieces whichever it is
        let m = blocks(&[0.0, 300.0, 319.0, 800.0], &[0.0, 500.0], &[0.0, 6.0, 13.0, 19.0],
                       |x, _, z| !(x > 300.0 && x < 319.0 && !(6.0..13.0).contains(&z)));
        let laid = lay(&m).unwrap();
        assert!(near(laid.flat.size[0], 800.0) && near(laid.flat.size[1], 500.0));
        assert_eq!(laid.flat.outline.len(), 4);
        assert_eq!(faces_used(&laid), (1, 1), "{:?}", laid.ops);
        assert!(laid.ops.iter().all(|o| near(o.depth, 6.0) && near(cut_box(o).0[2] - cut_box(o).0[0], 19.0)));
        assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
    }

    #[test]
    fn a_dado_crossing_a_deeper_groove_is_one_cut() {
        let m = blocks(&[0.0, 300.0, 319.0, 800.0], &[0.0, 12.0, 18.0, 500.0], &[0.0, 9.0, 13.0, 19.0], |x, y, z| {
            let groove = y > 12.0 && y < 18.0 && z > 9.0;
            let dado = x > 300.0 && x < 319.0 && z > 13.0;
            !groove && !dado
        });
        let laid = lay(&m).unwrap();
        let mut cuts: Vec<_> = laid.ops.iter().map(cut_box).collect();
        cuts.sort_by(|a, b| a.1.total_cmp(&b.1));
        cuts.dedup();
        assert!(cuts.iter().any(|(b, d)| near(*d, 10.0) && near(b[2] - b[0], 800.0)), "{cuts:?}");
        assert!(cuts.iter().any(|(b, d)| near(*d, 6.0) && near(b[3] - b[1], 500.0)), "{cuts:?}");
        assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
    }

    #[test]
    fn a_tongue_is_part_of_the_size_with_a_shoulder_on_each_face() {
        let m = blocks(&[0.0, 600.0], &[0.0, 9.0, 109.0], &[0.0, 6.0, 12.0, 18.0], |_, y, z| y > 9.0 || (z > 6.0 && z < 12.0));
        let laid = lay(&m).unwrap();
        assert!(near(laid.flat.size[1], 109.0), "the tongue was left off: {:?}", laid.flat.size);
        assert_eq!(faces_used(&laid), (1, 1));
        assert!(laid.ops.iter().all(|o| near(o.depth, 6.0) && near(cut_box(o).0[3] - cut_box(o).0[1], 9.0)));
    }

    #[test]
    fn holes_in_a_dado_are_as_deep_as_from_the_face() {
        // a square hole right through the dado's floor, and a blind one beside it
        let m = blocks(&[0.0, 300.0, 319.0, 800.0], &[0.0, 50.0, 60.0, 80.0, 90.0, 500.0], &[0.0, 5.0, 13.0, 19.0], |x, y, z| {
            let dado = x > 300.0 && x < 319.0;
            !(dado && z > 13.0) && !(dado && y > 50.0 && y < 60.0) && !(dado && y > 80.0 && y < 90.0 && z > 5.0)
        });
        let mut laid = lay(&m).unwrap();
        assert_eq!(laid.flat.holes.len(), 1, "{:?}", laid.flat.holes);
        if faces_used(&laid).1 > 0 {
            flip(&mut laid);
        }
        assert!(laid.ops.iter().any(|o| near(o.depth, 14.0) && near(cut_box(o).0[3] - cut_box(o).0[1], 10.0)), "{:?}", laid.ops);
        assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
    }

    #[test]
    fn a_stepped_pocket_is_not_all_cut_to_its_deepest() {
        let m = blocks(&[0.0, 100.0, 150.0, 200.0, 800.0], &[0.0, 100.0, 200.0, 500.0], &[0.0, 5.0, 13.0, 19.0], |x, y, z| {
            let y_in = y > 100.0 && y < 200.0;
            !(y_in && x > 100.0 && x < 200.0 && z > 13.0) && !(y_in && x > 150.0 && x < 200.0 && z > 5.0)
        });
        let laid = lay(&m).unwrap();
        let mut deep: Vec<f64> = laid.ops.iter().map(|o| o.depth).collect();
        deep.sort_by(f64::total_cmp);
        assert_eq!(deep, vec![6.0, 14.0], "{:?}", laid.ops);
    }

    #[test]
    fn pins_from_both_faces_of_a_partition_are_two_blind_holes() {
        let n = 24;
        let ring = |r: f64, z: f64| -> Vec<P3> {
            (0..n).map(|i| {
                let a = (i as f64 * 360.0 / n as f64).to_radians();
                [60.0 + r * a.cos(), 60.0 + r * a.sin(), z]
            }).collect()
        };
        let mut pos: Vec<P3> = Vec::new();
        for (r, z) in [(50.0, 19.0), (2.5, 19.0), (2.5, 11.0), (2.5, 8.0), (2.5, 0.0), (50.0, 0.0), (0.0, 11.0), (0.0, 8.0)] {
            pos.extend(ring(r, z));
        }
        let mut quads = Vec::new();
        for i in 0..n {
            let j = (i + 1) % n;
            let q = |a: usize, b: usize| [a * n + i, a * n + j, b * n + j, b * n + i];
            let v = pos[i];
            let out = [v[0] - 60.0, v[1] - 60.0, 0.0];
            let (up, down, wall) = ([0.0, 0.0, 1.0], [0.0, 0.0, -1.0], out.map(|c| -c));
            quads.extend([(q(0, 1), up), (q(1, 2), wall), (q(2, 6), up), (q(3, 7), down), (q(3, 4), wall), (q(4, 5), down), (q(0, 5), out)]);
        }
        let laid = lay(&faces(&pos, &quads)).unwrap();
        let got: Vec<_> = laid.ops.iter().map(|o| (o.kind, o.face, o.depth, o.through)).collect();
        assert_eq!(got, vec![("bore", "ref", 8.0, false), ("bore", "back", 8.0, false)]);
        assert!(laid.flat.holes.is_empty() && laid.warnings.is_empty(), "{:?}", laid.warnings);
    }

    #[test]
    fn a_groove_in_an_edge_is_never_left_out_unsaid() {
        let m = blocks(&[0.0, 600.0], &[0.0, 10.0, 100.0], &[0.0, 6.0, 12.0, 18.0], |_, y, z| y > 10.0 || !(6.0..12.0).contains(&z));
        let laid = lay(&m).unwrap();
        assert!(laid.ops.is_empty(), "{:?}", laid.ops);
        assert_eq!(laid.warnings.len(), 1, "{:?}", laid.warnings);
        assert!(laid.warnings[0].contains("in the edge") && laid.warnings[0].contains("600 x 10 mm"), "{:?}", laid.warnings);
    }

    /// Every mesh (`*.json`) in the folder FLATTEN_MESHES names, read and printed.
    #[test]
    #[ignore]
    fn read_a_folder_of_meshes() {
        let dir = std::env::var("FLATTEN_MESHES").expect("FLATTEN_MESHES");
        let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).collect();
        files.sort();
        for f in files.iter().filter(|f| f.extension().is_some_and(|e| e == "json")) {
            let mesh: Value = serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap();
            let name = f.file_stem().unwrap().to_string_lossy().into_owned();
            match lay(&mesh) {
                Ok(l) => {
                    println!("{name}: {:?} t{} corners {} holes {}", l.flat.size, l.flat.thickness, l.flat.outline.len(), l.flat.holes.len());
                    let mut lines: BTreeMap<String, usize> = BTreeMap::new();
                    for o in &l.ops {
                        let what = if o.kind == "bore" || o.kind == "countersink" {
                            format!("d{}", o.diameter)
                        } else {
                            let r = |k: usize| (o.outline.iter().map(|q| q[k]).fold(f64::MAX, f64::min), o.outline.iter().map(|q| q[k]).fold(f64::MIN, f64::max));
                            format!("{} corners x{:?} y{:?}", o.outline.len(), r(0), r(1))
                        };
                        *lines.entry(format!("  {} {} {what} deep {}{}", o.kind, o.face, o.depth, if o.through { " through" } else { "" })).or_default() += 1;
                    }
                    lines.iter().for_each(|(l, n)| println!("{l}  x{n}"));
                    l.warnings.iter().for_each(|w| println!("  ! {w}"));
                }
                Err(e) => println!("{name}: ERROR {e}"),
            }
        }
    }
}
