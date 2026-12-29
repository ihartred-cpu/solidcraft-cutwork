//! True-shape nesting: parts packed by their outlines, not their boxes, so an L, a triangle or a
//! curved part can tuck into the room another leaves.
//!
//! Each outline is first thinned (points that stray less than `TOL` from a straighter line are
//! dropped, and the distance they strayed is remembered) and cut into convex pieces. Where a part
//! may go beside a placed one is then the no-fit polygon of the two: for each pair of pieces, the
//! placed piece ⊕ the moving piece turned about ⊕ a disc of the spacing (plus what thinning moved
//! either part). A spot is free when it lies in no such piece and keeps the part inside the
//! sheet's margin. The candidates are the corners of the room inside the margin, the corners of
//! every no-fit piece, and where their edges cross each other and the margin; the free one that
//! keeps the used length of the sheet shortest (then lowest) wins.
//!
//! Placements keep `nest`'s convention: `(x, y)` is the sheet corner of the part's footprint (its
//! box as it lies), `rotation` is counter-clockwise, `origin` is the corner of the part's box in
//! its laid-flat frame. Here rotation may also be 180 or 270: a part keeps its grain turned half
//! way round, and an L or a triangle often nests only that way. Every nesting is checked against
//! the exact outlines before it is returned.

use crate::nest::{Placement, Sheet, Turn};

type P = [f64; 2];

const EPS: f64 = 1e-6;
/// How far thinning may move an outline, in mm. It is added to the spacing where it was used.
const TOL: f64 = 0.25;
/// Sides of the polygon that stands in for the spacing's disc (drawn around it, never inside).
const DISC: usize = 16;

/// Notches no deeper than this (finger joint teeth, small cut-outs) are filled in before nesting:
/// nothing useful tucks into them, and each one multiplies the work of finding a spot.
const SHALLOW: f64 = 25.0;
/// A dented part that still takes more convex pieces than this (a curved hand hole in an edge) is
/// nested as its hull, when the hull is hardly bigger than the part.
const PIECES: usize = 6;

/// A part to nest by its outline, in its laid-flat frame (any position, either winding).
#[derive(Clone, Debug)]
pub struct ShapePart {
    pub id: String,
    pub outline: Vec<P>,
    pub turn: Turn,
}

/// The sheets, each with its placements, and the parts that fit on none, with why.
#[derive(Debug, Default)]
pub struct ShapeNesting {
    pub sheets: Vec<Vec<Placement>>,
    pub unplaced: Vec<(String, String)>,
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}
fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

/// Twice the signed area: positive when counter-clockwise.
pub fn area2(poly: &[P]) -> f64 {
    (0..poly.len()).map(|i| cross(poly[i], poly[(i + 1) % poly.len()])).sum()
}

/// `p` turned `rotation` degrees counter-clockwise about the origin (0, 90, 180 or 270).
pub fn turn(p: P, rotation: u32) -> P {
    match rotation % 360 {
        90 => [-p[1], p[0]],
        180 => [-p[0], -p[1]],
        270 => [p[1], -p[0]],
        _ => p,
    }
}

#[derive(Clone, Copy, Debug)]
struct BBox {
    lo: P,
    hi: P,
}

impl BBox {
    fn of(pts: &[P]) -> BBox {
        let mut b = BBox { lo: [f64::MAX; 2], hi: [f64::MIN; 2] };
        for q in pts {
            b.lo = [b.lo[0].min(q[0]), b.lo[1].min(q[1])];
            b.hi = [b.hi[0].max(q[0]), b.hi[1].max(q[1])];
        }
        b
    }
    fn overlaps(&self, o: &BBox, gap: f64) -> bool {
        (0..2).all(|i| self.lo[i] <= o.hi[i] + gap && o.lo[i] <= self.hi[i] + gap)
    }
    fn has(&self, p: P) -> bool {
        (0..2).all(|i| p[i] >= self.lo[i] - EPS && p[i] <= self.hi[i] + EPS)
    }
}

/// The outline counter-clockwise, without repeated or straight-through points.
fn clean(poly: &[P]) -> Vec<P> {
    let mut v: Vec<P> = Vec::with_capacity(poly.len());
    for &q in poly {
        if v.last().is_none_or(|l| (l[0] - q[0]).abs() > EPS || (l[1] - q[1]).abs() > EPS) {
            v.push(q);
        }
    }
    while v.len() > 1 && (v[0][0] - v[v.len() - 1][0]).abs() <= EPS && (v[0][1] - v[v.len() - 1][1]).abs() <= EPS {
        v.pop();
    }
    if area2(&v) < 0.0 {
        v.reverse();
    }
    // drop points on a straight line through their neighbours
    let mut changed = true;
    while changed && v.len() > 3 {
        changed = false;
        let n = v.len();
        for i in 0..n {
            let (a, b, c) = (v[(i + n - 1) % n], v[i], v[(i + 1) % n]);
            let (e, f) = (sub(b, a), sub(c, b));
            let len = (dot(e, e).sqrt() * dot(f, f).sqrt()).max(EPS);
            if (cross(e, f) / len).abs() < 1e-9 && dot(e, f) > 0.0 {
                v.remove(i);
                changed = true;
                break;
            }
        }
    }
    v
}

fn seg_dist(p: P, a: P, b: P) -> f64 {
    let ab = sub(b, a);
    let l2 = dot(ab, ab);
    let t = if l2 > 0.0 { (dot(sub(p, a), ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let q = [a[0] + ab[0] * t, a[1] + ab[1] * t];
    dot(sub(p, q), sub(p, q)).sqrt()
}

/// Douglas–Peucker on the open chain `pts[i..=j]`: marks the points kept, returns the farthest
/// any dropped point lies from the line that replaced it.
fn dp(pts: &[P], i: usize, j: usize, tol: f64, keep: &mut [bool]) -> f64 {
    if j <= i + 1 {
        return 0.0;
    }
    let (mut far, mut at) = (0.0, i);
    for k in i + 1..j {
        let d = seg_dist(pts[k], pts[i], pts[j]);
        if d > far {
            far = d;
            at = k;
        }
    }
    if far > tol {
        keep[at] = true;
        dp(pts, i, at, tol, keep).max(dp(pts, at, j, tol, keep))
    } else {
        far
    }
}

/// The outline thinned to within `tol`, and how far it moved (0 when nothing was dropped).
fn thin(poly: &[P], tol: f64) -> (Vec<P>, f64) {
    let n = poly.len();
    if n <= 8 {
        return (poly.to_vec(), 0.0);
    }
    // split the ring at point 0 and the point farthest from it
    let far = (1..n).max_by(|&a, &b| dot(sub(poly[a], poly[0]), sub(poly[a], poly[0])).total_cmp(&dot(sub(poly[b], poly[0]), sub(poly[b], poly[0])))).unwrap();
    let mut ring = poly.to_vec();
    ring.push(poly[0]);
    let mut keep = vec![false; n + 1];
    keep[0] = true;
    keep[far] = true;
    keep[n] = true;
    let moved = dp(&ring, 0, far, tol, &mut keep).max(dp(&ring, far, n, tol, &mut keep));
    let out: Vec<P> = (0..n).filter(|&k| keep[k]).map(|k| poly[k]).collect();
    if out.len() < 3 || area2(&out) <= 0.0 {
        return (poly.to_vec(), 0.0);
    }
    (out, moved)
}

/// The convex hull, counter-clockwise (monotone chain).
fn hull(pts: &[P]) -> Vec<P> {
    let mut p = pts.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup_by(|a, b| (a[0] - b[0]).abs() <= EPS && (a[1] - b[1]).abs() <= EPS);
    if p.len() < 3 {
        return p;
    }
    let mut h: Vec<P> = Vec::with_capacity(2 * p.len());
    for pass in 0..2 {
        let start = h.len();
        let it: Box<dyn Iterator<Item = &P>> = if pass == 0 { Box::new(p.iter()) } else { Box::new(p.iter().rev()) };
        for &q in it {
            while h.len() >= start + 2 && cross(sub(h[h.len() - 1], h[h.len() - 2]), sub(q, h[h.len() - 1])) <= 0.0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
    }
    h
}

fn is_convex(poly: &[P]) -> bool {
    let n = poly.len();
    (0..n).all(|i| cross(sub(poly[(i + 1) % n], poly[i]), sub(poly[(i + 2) % n], poly[(i + 1) % n])) >= -1e-9)
}

/// Ear clipping: triangles as indices into `poly` (counter-clockwise, simple). None when the
/// outline cannot be cut (it crosses itself).
fn triangulate(poly: &[P]) -> Option<Vec<[usize; 3]>> {
    let mut idx: Vec<usize> = (0..poly.len()).collect();
    let mut tris = Vec::new();
    let mut guard = 0;
    while idx.len() > 3 {
        let n = idx.len();
        let mut cut = None;
        for k in 0..n {
            let (a, b, c) = (idx[(k + n - 1) % n], idx[k], idx[(k + 1) % n]);
            let (pa, pb, pc) = (poly[a], poly[b], poly[c]);
            if cross(sub(pb, pa), sub(pc, pb)) <= 1e-9 {
                continue;
            }
            let blocked = idx.iter().any(|&o| {
                if o == a || o == b || o == c {
                    return false;
                }
                let q = poly[o];
                cross(sub(pb, pa), sub(q, pa)) >= -1e-9
                    && cross(sub(pc, pb), sub(q, pb)) >= -1e-9
                    && cross(sub(pa, pc), sub(q, pc)) >= -1e-9
            });
            if !blocked {
                cut = Some(k);
                break;
            }
        }
        let k = cut?;
        tris.push([idx[(k + n - 1) % n], idx[k], idx[(k + 1) % n]]);
        idx.remove(k);
        guard += 1;
        if guard > 100_000 {
            return None;
        }
    }
    if idx.len() == 3 {
        tris.push([idx[0], idx[1], idx[2]]);
    }
    Some(tris)
}

/// The outline as convex pieces (Hertel–Mehlhorn: triangles merged while they stay convex).
fn convex_pieces(poly: &[P]) -> Vec<Vec<P>> {
    if is_convex(poly) {
        return vec![poly.to_vec()];
    }
    let Some(tris) = triangulate(poly) else {
        return vec![hull(poly)];
    };
    let mut parts: Vec<Vec<usize>> = tris.iter().map(|t| t.to_vec()).collect();
    let pts = |l: &[usize]| l.iter().map(|&i| poly[i]).collect::<Vec<P>>();
    loop {
        let mut merged = false;
        'search: for i in 0..parts.len() {
            for j in i + 1..parts.len() {
                let (a, b) = (&parts[i], &parts[j]);
                // an edge u→v of a that b runs v→u
                for x in 0..a.len() {
                    let (u, v) = (a[x], a[(x + 1) % a.len()]);
                    let Some(y) = (0..b.len()).find(|&y| b[y] == v && b[(y + 1) % b.len()] == u) else { continue };
                    // a from v round to u, then b's points strictly between u and v
                    let mut loop_: Vec<usize> = (0..a.len()).map(|k| a[(x + 1 + k) % a.len()]).collect();
                    loop_.extend((0..b.len() - 2).map(|k| b[(y + 2 + k) % b.len()]));
                    if is_convex(&pts(&loop_)) {
                        parts[i] = loop_;
                        parts.remove(j);
                        merged = true;
                        break 'search;
                    }
                }
            }
        }
        if !merged {
            break;
        }
    }
    parts.iter().map(|l| clean(&pts(l))).filter(|p| p.len() >= 3).collect()
}

/// The Minkowski sum of two convex counter-clockwise polygons.
fn minkowski(a: &[P], b: &[P]) -> Vec<P> {
    if a.len() == 1 {
        return b.iter().map(|&q| add(q, a[0])).collect();
    }
    if b.len() == 1 {
        return a.iter().map(|&q| add(q, b[0])).collect();
    }
    let low = |p: &[P]| (0..p.len()).min_by(|&i, &j| p[i][1].total_cmp(&p[j][1]).then(p[i][0].total_cmp(&p[j][0]))).unwrap();
    let (ia, ib) = (low(a), low(b));
    let (n, m) = (a.len(), b.len());
    let pa = |k: usize| a[(ia + k) % n];
    let pb = |k: usize| b[(ib + k) % m];
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::with_capacity(n + m);
    while i < n || j < m {
        out.push(add(pa(i), pb(j)));
        let c = cross(sub(pa(i + 1), pa(i)), sub(pb(j + 1), pb(j)));
        let (step_a, step_b) = (c >= 0.0 && i < n, c <= 0.0 && j < m);
        if step_a {
            i += 1;
        }
        if step_b {
            j += 1;
        }
        if !step_a && !step_b {
            // one side is spent: walk the other
            if i < n {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    hull(&out)
}

/// The outline with its shallow dents closed: wherever the outline leaves its convex hull by no
/// more than `SHALLOW`, the hull's edge is taken instead. The result holds the whole outline.
pub fn fill(poly: &[P]) -> Vec<P> {
    let v = clean(poly);
    if v.len() <= 3 {
        return v;
    }
    let h = hull(&v);
    let same = |a: P, b: P| (a[0] - b[0]).abs() <= EPS && (a[1] - b[1]).abs() <= EPS;
    let on: Vec<usize> = (0..v.len()).filter(|&i| h.iter().any(|&q| same(q, v[i]))).collect();
    if on.len() < 3 {
        return v;
    }
    let n = v.len();
    let mut out = Vec::with_capacity(n);
    for (k, &i) in on.iter().enumerate() {
        let j = on[(k + 1) % on.len()];
        out.push(v[i]);
        let between: Vec<P> = (1..(j + n - i) % n).map(|d| v[(i + d) % n]).collect();
        if between.iter().any(|&q| seg_dist(q, v[i], v[j]) > SHALLOW) {
            out.extend(between);
        }
    }
    clean(&out)
}

/// The outline nesting works with, which always holds the whole part.
fn stand_in(exact: &[P]) -> Vec<P> {
    let filled = fill(exact);
    if is_convex(&filled) || convex_pieces(&thin(&filled, TOL).0).len() <= PIECES {
        return filled;
    }
    let h = hull(&filled);
    if area2(&filled) > 0.85 * area2(&h) {
        h
    } else {
        filled
    }
}

/// A polygon drawn around a disc of radius `r` (its edges touch the circle).
fn disc(r: f64) -> Vec<P> {
    if r <= EPS {
        return vec![[0.0, 0.0]];
    }
    let big = r / (std::f64::consts::PI / DISC as f64).cos();
    (0..DISC)
        .map(|k| {
            let a = 2.0 * std::f64::consts::PI * k as f64 / DISC as f64;
            [big * a.cos(), big * a.sin()]
        })
        .collect()
}

/// A part laid one way: its exact outline and convex pieces with the footprint's corner at 0.
struct Pose {
    rotation: u32,
    length: f64,
    width: f64,
    exact: Vec<P>,
    /// the thinned outline's pieces turned about the origin (for the no-fit polygons)
    neg: Vec<Vec<P>>,
    pieces: Vec<Vec<P>>,
}

struct Prepared {
    id: String,
    origin: P,
    moved: f64,
    poses: Vec<Pose>,
    area: f64,
}

fn prepare(part: &ShapePart) -> Option<Prepared> {
    let exact = clean(&part.outline);
    if exact.len() < 3 || area2(&exact) <= EPS {
        return None;
    }
    let bb = BBox::of(&exact);
    let origin = bb.lo;
    let (thinned, moved) = thin(&stand_in(&exact), TOL);
    let pieces = convex_pieces(&thinned);
    let rotations: &[u32] = match part.turn {
        Turn::Free => &[0, 90, 180, 270],
        Turn::Along => &[0, 180],
        Turn::Across => &[90, 270],
    };
    let poses = rotations
        .iter()
        .map(|&rotation| {
            let t = |q: P| turn(sub(q, origin), rotation);
            let ex: Vec<P> = exact.iter().map(|&q| t(q)).collect();
            let b = BBox::of(&ex);
            let shift = |q: P| sub(q, b.lo);
            let pcs: Vec<Vec<P>> = pieces.iter().map(|pc| pc.iter().map(|&q| shift(t(q))).collect()).collect();
            Pose {
                rotation,
                length: b.hi[0] - b.lo[0],
                width: b.hi[1] - b.lo[1],
                exact: ex.iter().map(|&q| shift(q)).collect(),
                neg: pcs.iter().map(|pc| pc.iter().map(|q| [-q[0], -q[1]]).collect()).collect(),
                pieces: pcs,
            }
        })
        .collect();
    Some(Prepared { id: part.id.clone(), origin, moved, poses, area: area2(&exact) / 2.0 })
}

/// A part on a sheet: its pieces and exact outline in sheet coordinates.
struct Laid {
    pieces: Vec<(Vec<P>, BBox)>,
    exact: Vec<P>,
    bbox: BBox,
    moved: f64,
}

/// A convex no-fit piece and its box.
struct Nfp {
    poly: Vec<P>,
    bbox: BBox,
}

impl Nfp {
    /// Strictly inside (further in than EPS from every edge).
    fn holds(&self, t: P) -> bool {
        if !self.bbox.has(t) {
            return false;
        }
        let n = self.poly.len();
        (0..n).all(|i| {
            let (a, b) = (self.poly[i], self.poly[(i + 1) % n]);
            let e = sub(b, a);
            let len = dot(e, e).sqrt();
            len <= EPS || cross(e, sub(t, a)) > EPS * len.max(1.0) * 10.0
        })
    }
}

fn crossing(a: P, b: P, c: P, d: P) -> Option<P> {
    let (r, s) = (sub(b, a), sub(d, c));
    let den = cross(r, s);
    if den.abs() < 1e-12 {
        return None;
    }
    let ca = sub(c, a);
    let t = cross(ca, s) / den;
    let u = cross(ca, r) / den;
    if (-1e-9..=1.0 + 1e-9).contains(&t) && (-1e-9..=1.0 + 1e-9).contains(&u) {
        Some([a[0] + r[0] * t, a[1] + r[1] * t])
    } else {
        None
    }
}

/// The ordering of spots. `along`: shortest used length of the sheet (to half a mm), then lowest,
/// then leftmost. Otherwise the same across the sheet: least used width, then leftmost.
fn key(t: P, pose: &Pose, along: bool) -> (i64, f64, f64) {
    if along {
        (((t[0] + pose.length) / 0.5).floor() as i64, t[1], t[0])
    } else {
        (((t[1] + pose.width) / 0.5).floor() as i64, t[0], t[1])
    }
}

/// The best free spot on a sheet for a part laid one way, if any.
fn best_spot(laid: &[Laid], pose: &Pose, moved: f64, sheet: &Sheet, along: bool) -> Option<P> {
    let m = sheet.margin;
    let room = BBox { lo: [m, m], hi: [sheet.length - m - pose.length, sheet.width - m - pose.width] };
    if room.hi[0] < room.lo[0] - EPS || room.hi[1] < room.lo[1] - EPS {
        return None;
    }
    let room = BBox { lo: room.lo, hi: [room.hi[0].max(room.lo[0]), room.hi[1].max(room.lo[1])] };
    let mut nfps: Vec<Nfp> = Vec::new();
    let reach = BBox { lo: room.lo, hi: [room.hi[0] + pose.length, room.hi[1] + pose.width] };
    for l in laid {
        let gap = sheet.spacing + moved + l.moved;
        if !l.bbox.overlaps(&reach, gap + 1.0) {
            continue;
        }
        let d = disc(gap);
        for (pc, _) in &l.pieces {
            for neg in &pose.neg {
                let poly = minkowski(&minkowski(pc, neg), &d);
                let bbox = BBox::of(&poly);
                if bbox.overlaps(&room, 0.0) {
                    nfps.push(Nfp { poly, bbox });
                }
            }
        }
    }
    let mut cands: Vec<P> = vec![room.lo, [room.hi[0], room.lo[1]], room.hi, [room.lo[0], room.hi[1]]];
    let walls = [
        (room.lo, [room.hi[0], room.lo[1]]),
        ([room.hi[0], room.lo[1]], room.hi),
        (room.hi, [room.lo[0], room.hi[1]]),
        ([room.lo[0], room.hi[1]], room.lo),
    ];
    for (k, f) in nfps.iter().enumerate() {
        let n = f.poly.len();
        for i in 0..n {
            let (a, b) = (f.poly[i], f.poly[(i + 1) % n]);
            if room.has(a) {
                cands.push(a);
            }
            for &(c, d) in &walls {
                cands.extend(crossing(a, b, c, d));
            }
        }
        for g in &nfps[k + 1..] {
            if !f.bbox.overlaps(&g.bbox, 0.0) {
                continue;
            }
            let gn = g.poly.len();
            for i in 0..n {
                let (a, b) = (f.poly[i], f.poly[(i + 1) % n]);
                let eb = BBox::of(&[a, b]);
                if !eb.overlaps(&g.bbox, 0.0) {
                    continue;
                }
                for j in 0..gn {
                    let (c, d) = (g.poly[j], g.poly[(j + 1) % gn]);
                    if let Some(p) = crossing(a, b, c, d) {
                        if room.has(p) {
                            cands.push(p);
                        }
                    }
                }
            }
        }
    }
    let mut keyed: Vec<((i64, f64, f64), P)> = cands
        .into_iter()
        .filter(|&p| room.has(p))
        .map(|p| {
            let p = [p[0].clamp(room.lo[0], room.hi[0]), p[1].clamp(room.lo[1], room.hi[1])];
            (key(p, pose, along), p)
        })
        .collect();
    keyed.sort_by(|a, b| a.0 .0.cmp(&b.0 .0).then(a.0 .1.total_cmp(&b.0 .1)).then(a.0 .2.total_cmp(&b.0 .2)));
    keyed.into_iter().map(|(_, p)| p).find(|&p| !nfps.iter().any(|f| f.holds(p)))
}

fn place(pr: &Prepared, pose: &Pose, t: P) -> (Laid, Placement) {
    let pieces = pose
        .pieces
        .iter()
        .map(|pc| {
            let poly: Vec<P> = pc.iter().map(|&q| add(q, t)).collect();
            let b = BBox::of(&poly);
            (poly, b)
        })
        .collect();
    let exact: Vec<P> = pose.exact.iter().map(|&q| add(q, t)).collect();
    let bbox = BBox::of(&exact);
    (
        Laid { pieces, exact, bbox, moved: pr.moved },
        Placement {
            id: pr.id.clone(),
            x: t[0],
            y: t[1],
            rotation: pose.rotation,
            length: pose.length,
            width: pose.width,
            origin: pr.origin,
        },
    )
}

fn inside(p: P, poly: &[P]) -> bool {
    let mut c = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
            c = !c;
        }
    }
    c
}

/// The least distance between two outlines (0 when they cross or one holds the other).
pub fn gap(a: &[P], b: &[P]) -> f64 {
    if inside(a[0], b) || inside(b[0], a) {
        return 0.0;
    }
    let mut best = f64::MAX;
    for i in 0..a.len() {
        let (p, q) = (a[i], a[(i + 1) % a.len()]);
        for j in 0..b.len() {
            let (r, s) = (b[j], b[(j + 1) % b.len()]);
            if crossing(p, q, r, s).is_some() {
                return 0.0;
            }
            best = best.min(seg_dist(p, r, s)).min(seg_dist(q, r, s)).min(seg_dist(r, p, q)).min(seg_dist(s, p, q));
        }
    }
    best
}

/// How good a nesting is, smaller better: sheets, parts left over, then how far along the last
/// sheet the parts reach (the longer the offcut left, the better).
pub fn cost(sheets: &[Vec<Placement>], unplaced: usize) -> (usize, usize, f64) {
    let reach = sheets.last().map_or(0.0, |l| l.iter().map(|p| p.x + p.length).fold(0.0, f64::max));
    (sheets.len(), unplaced, reach)
}

/// Nests the parts by their outlines, largest box first, each on the first sheet it fits, packed
/// once along the sheet and once across it; the better is kept. An error means a result failed
/// its own check against the exact outlines; nest by boxes then.
pub fn nest(parts: &[ShapePart], sheet: &Sheet) -> Result<ShapeNesting, String> {
    let a = nest_one(parts, sheet, true)?;
    let b = nest_one(parts, sheet, false)?;
    let better = cost(&b.sheets, b.unplaced.len()) < cost(&a.sheets, a.unplaced.len());
    Ok(if better { b } else { a })
}

fn nest_one(parts: &[ShapePart], sheet: &Sheet, along: bool) -> Result<ShapeNesting, String> {
    let mut out = ShapeNesting::default();
    let mut prepared: Vec<Prepared> = Vec::new();
    for p in parts {
        match prepare(p) {
            Some(pr) => prepared.push(pr),
            None => out.unplaced.push((p.id.clone(), "the part has no size".to_string())),
        }
    }
    let boxed = |p: &Prepared| p.poses[0].length * p.poses[0].width;
    prepared.sort_by(|a, b| boxed(b).total_cmp(&boxed(a)).then(b.area.total_cmp(&a.area)).then(a.id.cmp(&b.id)));
    let mut sheets: Vec<Vec<Laid>> = Vec::new();
    for pr in &prepared {
        let fit = |laid: &[Laid]| -> Option<(usize, P)> {
            let mut best: Option<(usize, P, (i64, f64, f64))> = None;
            for (k, pose) in pr.poses.iter().enumerate() {
                if let Some(t) = best_spot(laid, pose, pr.moved, sheet, along) {
                    let kk = key(t, pose, along);
                    if best.as_ref().is_none_or(|b| kk.0 < b.2 .0 || (kk.0 == b.2 .0 && kk.1 < b.2 .1 - EPS)) {
                        best = Some((k, t, kk));
                    }
                }
            }
            best.map(|(k, t, _)| (k, t))
        };
        let found = sheets.iter().enumerate().find_map(|(i, s)| fit(s).map(|f| (i, f)));
        let (i, (k, t)) = match found {
            Some(f) => f,
            None => match fit(&[]) {
                Some(f) => {
                    sheets.push(Vec::new());
                    out.sheets.push(Vec::new());
                    (sheets.len() - 1, f)
                }
                None => {
                    let why = match pr.poses.len() {
                        4 => "larger than the sheet inside its margin",
                        _ => "larger than the sheet inside its margin, the way its grain must run",
                    };
                    out.unplaced.push((pr.id.clone(), why.to_string()));
                    continue;
                }
            },
        };
        let (laid, pl) = place(pr, &pr.poses[k], t);
        sheets[i].push(laid);
        out.sheets[i].push(pl);
    }
    // the check: every exact outline inside the margin and the spacing clear of every other
    for (laid, pls) in sheets.iter().zip(&out.sheets) {
        for (a, pa) in laid.iter().zip(pls) {
            let (lo, hi) = (sheet.margin - 1e-3, [sheet.length - sheet.margin + 1e-3, sheet.width - sheet.margin + 1e-3]);
            if a.bbox.lo[0] < lo || a.bbox.lo[1] < lo || a.bbox.hi[0] > hi[0] || a.bbox.hi[1] > hi[1] {
                return Err(format!("`{}` came out past the sheet's margin", pa.id));
            }
        }
        for i in 0..laid.len() {
            for j in i + 1..laid.len() {
                if !laid[i].bbox.overlaps(&laid[j].bbox, sheet.spacing) {
                    continue;
                }
                let g = gap(&laid[i].exact, &laid[j].exact);
                if g < sheet.spacing - 1e-3 {
                    return Err(format!("`{}` and `{}` came out {g:.3} mm apart", pls[i].id, pls[j].id));
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nest::to_sheet;

    fn sp(id: &str, outline: Vec<P>, turn: Turn) -> ShapePart {
        ShapePart { id: id.to_string(), outline, turn }
    }

    fn circle(r: f64, n: usize) -> Vec<P> {
        (0..n)
            .map(|k| {
                let a = 2.0 * std::f64::consts::PI * k as f64 / n as f64;
                [r + r * a.cos(), r + r * a.sin()]
            })
            .collect()
    }

    /// Every part placed once, inside the margin, the spacing clear of the others (by their
    /// exact outlines, mapped through `to_sheet`), turned as its grain allows.
    fn check(parts: &[ShapePart], sheet: &Sheet, n: &ShapeNesting) {
        let placed: usize = n.sheets.iter().map(Vec::len).sum();
        assert_eq!(placed + n.unplaced.len(), parts.len());
        for pls in &n.sheets {
            let outs: Vec<Vec<P>> = pls
                .iter()
                .map(|pl| {
                    let p = parts.iter().find(|p| p.id == pl.id).unwrap();
                    match p.turn {
                        Turn::Along => assert!(pl.rotation == 0 || pl.rotation == 180),
                        Turn::Across => assert!(pl.rotation == 90 || pl.rotation == 270),
                        Turn::Free => {}
                    }
                    let o: Vec<P> = p.outline.iter().map(|&q| to_sheet(pl, q)).collect();
                    let b = BBox::of(&o);
                    assert!((b.lo[0] - pl.x).abs() < 1e-6 && (b.lo[1] - pl.y).abs() < 1e-6, "{pl:?}");
                    assert!((b.hi[0] - pl.x - pl.length).abs() < 1e-6 && (b.hi[1] - pl.y - pl.width).abs() < 1e-6, "{pl:?}");
                    assert!(b.lo[0] >= sheet.margin - 1e-6 && b.lo[1] >= sheet.margin - 1e-6, "{pl:?}");
                    assert!(b.hi[0] <= sheet.length - sheet.margin + 1e-6, "{pl:?}");
                    assert!(b.hi[1] <= sheet.width - sheet.margin + 1e-6, "{pl:?}");
                    o
                })
                .collect();
            for i in 0..outs.len() {
                for j in i + 1..outs.len() {
                    let g = gap(&outs[i], &outs[j]);
                    assert!(g >= sheet.spacing - 1e-3, "{} and {} are {g} apart", pls[i].id, pls[j].id);
                }
            }
        }
    }

    #[test]
    fn finger_teeth_are_filled_in_and_a_deep_notch_is_kept() {
        // a 200 x 100 board with 18 deep teeth along its right end
        let mut teeth = vec![[0.0, 0.0], [200.0, 0.0]];
        for i in 0..2 {
            let y = 20.0 + 40.0 * i as f64;
            teeth.extend([[200.0, y], [182.0, y], [182.0, y + 20.0], [200.0, y + 20.0]]);
        }
        teeth.extend([[200.0, 100.0], [0.0, 100.0]]);
        assert_eq!(fill(&teeth).len(), 4);
        let l = vec![[0.0, 0.0], [200.0, 0.0], [200.0, 40.0], [60.0, 40.0], [60.0, 100.0], [0.0, 100.0]];
        assert_eq!(fill(&l).len(), l.len());
    }

    #[test]
    fn two_triangles_make_a_rectangle_on_one_sheet() {
        // by their boxes these need two sheets; turned half way round they share one
        let sheet = Sheet { length: 1030.0, width: 620.0, margin: 0.0, spacing: 12.0 };
        let tri = vec![[0.0, 0.0], [1000.0, 0.0], [0.0, 600.0]];
        let parts = [sp("A", tri.clone(), Turn::Along), sp("B", tri, Turn::Along)];
        let n = nest(&parts, &sheet).unwrap();
        assert_eq!(n.sheets.len(), 1, "{n:?}");
        assert_eq!(n.sheets[0].iter().map(|p| p.rotation).collect::<Vec<_>>(), vec![0, 180]);
        check(&parts, &sheet, &n);
        let boxes = crate::nest::nest(
            &[crate::nest::Part { id: "A".into(), length: 1000.0, width: 600.0, turn: Turn::Along },
              crate::nest::Part { id: "B".into(), length: 1000.0, width: 600.0, turn: Turn::Along }],
            &sheet,
        );
        assert_eq!(boxes.sheets.len(), 2);
    }

    #[test]
    fn two_l_shapes_interlock() {
        let sheet = Sheet { length: 1330.0, width: 1030.0, margin: 0.0, spacing: 12.0 };
        let l = vec![[0.0, 0.0], [1000.0, 0.0], [1000.0, 300.0], [300.0, 300.0], [300.0, 700.0], [0.0, 700.0]];
        let parts = [sp("L1", l.clone(), Turn::Free), sp("L2", l, Turn::Free)];
        let n = nest(&parts, &sheet).unwrap();
        assert_eq!(n.sheets.len(), 1, "{n:?}");
        check(&parts, &sheet, &n);
    }

    #[test]
    fn a_small_part_tucks_into_an_l() {
        let sheet = Sheet { length: 1020.0, width: 720.0, margin: 10.0, spacing: 12.0 };
        let l = vec![[0.0, 0.0], [1000.0, 0.0], [1000.0, 300.0], [300.0, 300.0], [300.0, 700.0], [0.0, 700.0]];
        let sq = vec![[0.0, 0.0], [400.0, 0.0], [400.0, 300.0], [0.0, 300.0]];
        let parts = [sp("L", l, Turn::Along), sp("S", sq, Turn::Along)];
        let n = nest(&parts, &sheet).unwrap();
        assert_eq!(n.sheets.len(), 1, "{n:?}");
        check(&parts, &sheet, &n);
    }

    #[test]
    fn round_tops_and_mixed_shapes_never_come_closer_than_the_spacing() {
        let sheet = Sheet { length: 2800.0, width: 2070.0, margin: 10.0, spacing: 12.0 };
        let mut seed: u64 = 777;
        let mut rnd = |lo: f64, hi: f64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            lo + (hi - lo) * ((seed >> 33) as f64 / (1u64 << 31) as f64)
        };
        let mut parts = Vec::new();
        for i in 0..60 {
            let (w, h) = (rnd(150.0, 900.0).round(), rnd(100.0, 600.0).round());
            let outline = match i % 5 {
                0 => circle(h / 2.0, 72),
                1 => vec![[0.0, 0.0], [w, 0.0], [0.0, h]],
                2 => {
                    let a = (w / 3.0).round();
                    vec![[0.0, 0.0], [w, 0.0], [w, a.min(h / 2.0)], [a, a.min(h / 2.0)], [a, h], [0.0, h]]
                }
                3 => {
                    // a board with a round end
                    let r = h / 2.0;
                    let mut o = vec![[0.0, 0.0], [w, 0.0]];
                    o.extend((1..36).map(|k| {
                        let a = -std::f64::consts::FRAC_PI_2 + std::f64::consts::PI * k as f64 / 36.0;
                        [w + r * a.cos(), r + r * a.sin()]
                    }));
                    o.extend([[w, h], [0.0, h]]);
                    o
                }
                _ => vec![[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]],
            };
            parts.push(sp(&format!("P{i}"), outline, [Turn::Free, Turn::Along, Turn::Across][i % 3]));
        }
        let n = nest(&parts, &sheet).unwrap();
        assert!(n.unplaced.is_empty());
        check(&parts, &sheet, &n);
    }

    #[test]
    fn thinning_keeps_within_its_tolerance_and_says_how_far_it_moved() {
        let c = circle(500.0, 400);
        let (t, moved) = thin(&c, TOL);
        assert!(t.len() < c.len() / 2, "{}", t.len());
        assert!(moved > 0.0 && moved <= TOL);
        let (same, none) = thin(&[[0.0, 0.0], [10.0, 0.0], [10.0, 5.0], [0.0, 5.0]], TOL);
        assert_eq!((same.len(), none), (4, 0.0));
    }

    #[test]
    fn an_l_is_cut_into_convex_pieces_that_cover_it() {
        let l = vec![[0.0, 0.0], [1000.0, 0.0], [1000.0, 300.0], [300.0, 300.0], [300.0, 700.0], [0.0, 700.0]];
        let pcs = convex_pieces(&l);
        assert_eq!(pcs.len(), 2);
        assert!(pcs.iter().all(|p| is_convex(p)));
        let total: f64 = pcs.iter().map(|p| area2(p)).sum();
        assert!((total - area2(&l)).abs() < 1e-6);
    }

    #[test]
    fn minkowski_of_two_squares_is_the_bigger_square() {
        let a = vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        let b = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let s = minkowski(&a, &b);
        assert_eq!(s.len(), 4);
        assert!((area2(&s) / 2.0 - 9.0).abs() < 1e-9);
    }
}
