//! Cuts that run out of a board's edge: grooves and dadoes end to end, rabbets, the shoulders of
//! tongues and tenons. None of them is a closed ring in a face, so they are read from their
//! floors: the flat faces between the board's two faces that nothing lies over. A floor's own
//! outline is the cut's place and size, and its height the cut's depth. Plain 2D geometry on
//! triangles seen square to the board; `geom` finds the triangles and makes the cuts.

use std::collections::{BTreeMap, BTreeSet};

pub type P2 = [f64; 2];

/// A triangle of the body seen from the reference face: `z` its corners' depths under that face,
/// `up` whether it looks toward it, `flat` whether it lies parallel to the board, `id` its place
/// in the mesh.
#[derive(Clone, Copy, Debug)]
pub struct Tri {
    pub p: [P2; 3],
    pub z: [f64; 3],
    pub up: bool,
    pub flat: bool,
    pub id: usize,
}

impl Tri {
    pub fn depth(&self) -> f64 {
        (self.z[0] + self.z[1] + self.z[2]) / 3.0
    }
    /// Its depth at `q`, when it lies over or under it.
    fn at(&self, q: P2) -> Option<f64> {
        let [a, b, c] = self.p;
        let cross = |o: P2, u: P2, v: P2| (u[0] - o[0]) * (v[1] - o[1]) - (u[1] - o[1]) * (v[0] - o[0]);
        let all = cross(a, b, c);
        let w = [cross(q, b, c) / all, cross(q, c, a) / all, cross(q, a, b) / all];
        w.iter().all(|&x| x > 1e-6).then(|| w[0] * self.z[0] + w[1] * self.z[1] + w[2] * self.z[2])
    }
}

/// One flat floor: triangles that share edges at one depth.
#[derive(Clone, Debug)]
pub struct Floor {
    pub z: f64,
    pub tris: Vec<[P2; 3]>,
    /// The same triangles' places in the mesh.
    pub ids: Vec<usize>,
}

/// How near two points or a point and a side are the same, mm.
const SAME: f64 = 0.005;

pub fn area2(r: &[P2]) -> f64 {
    let n = r.len();
    (0..n).map(|i| r[i][0] * r[(i + 1) % n][1] - r[(i + 1) % n][0] * r[i][1]).sum::<f64>() / 2.0
}

pub fn inside(p: P2, poly: &[P2]) -> bool {
    let n = poly.len();
    let mut c = false;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            c = !c;
        }
    }
    c
}

/// How far `p` is from the segment `a`–`b`.
pub fn to_segment(p: P2, a: P2, b: P2) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    let k = if l2 == 0.0 { 0.0 } else { (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / l2).clamp(0.0, 1.0) };
    (p[0] - a[0] - k * ab[0]).hypot(p[1] - a[1] - k * ab[1])
}

/// How far `p` is from the ring's nearest side.
pub fn to_ring(p: P2, ring: &[P2]) -> f64 {
    let n = ring.len();
    (0..n).map(|i| to_segment(p, ring[i], ring[(i + 1) % n])).fold(f64::MAX, f64::min)
}

pub fn middle(t: &[P2; 3]) -> P2 {
    [(t[0][0] + t[1][0] + t[2][0]) / 3.0, (t[0][1] + t[1][1] + t[2][1]) / 3.0]
}

/// One id per point, points within `SAME` of each other being one point.
#[derive(Default)]
struct Ids {
    at: BTreeMap<(i64, i64), Vec<usize>>,
    pts: Vec<P2>,
}

impl Ids {
    fn id(&mut self, p: P2) -> usize {
        let c = |v: f64| (v / 0.05).floor() as i64;
        let (x, y) = (c(p[0]), c(p[1]));
        for dx in -1..=1 {
            for dy in -1..=1 {
                for &i in self.at.get(&(x + dx, y + dy)).into_iter().flatten() {
                    let (x, y) = (self.pts[i][0] - p[0], self.pts[i][1] - p[1]);
                    if x * x + y * y < SAME * SAME {
                        return i;
                    }
                }
            }
        }
        self.pts.push(p);
        self.at.entry((x, y)).or_default().push(self.pts.len() - 1);
        self.pts.len() - 1
    }
}

/// The outlines around counter-clockwise triangles that cover a region without overlapping, even
/// when they do not meet corner to corner: outer rings counter-clockwise, holes clockwise. `None`
/// when a ring does not close.
pub fn boundary(tris: &[[P2; 3]]) -> Option<Vec<Vec<P2>>> {
    let mut ids = Ids::default();
    let mut edges: BTreeMap<(usize, usize), i32> = BTreeMap::new();
    let add = |edges: &mut BTreeMap<(usize, usize), i32>, a: usize, b: usize, n: i32| {
        // an edge and the same edge the other way cancel
        if a != b {
            *edges.entry((a.min(b), a.max(b))).or_insert(0) += if a < b { n } else { -n };
        }
    };
    for t in tris {
        let i = t.map(|p| ids.id(p));
        for k in 0..3 {
            add(&mut edges, i[k], i[(k + 1) % 3], 1);
        }
    }
    edges.retain(|_, n| *n != 0);
    // cut the sides left at every corner that lies on them, so sides that only partly run
    // together cancel too
    let used: BTreeSet<usize> = edges.keys().flat_map(|e| [e.0, e.1]).collect();
    let mut cut: BTreeMap<(usize, usize), i32> = BTreeMap::new();
    for (&(a, b), &n) in &edges {
        let (pa, pb) = (ids.pts[a], ids.pts[b]);
        let lo = [pa[0].min(pb[0]) - SAME, pa[1].min(pb[1]) - SAME];
        let hi = [pa[0].max(pb[0]) + SAME, pa[1].max(pb[1]) + SAME];
        let mut on: Vec<(f64, usize)> = used
            .iter()
            .filter(|&&i| i != a && i != b)
            .filter(|&&i| {
                let q = ids.pts[i];
                q[0] >= lo[0] && q[0] <= hi[0] && q[1] >= lo[1] && q[1] <= hi[1] && to_segment(q, pa, pb) < SAME
            })
            .map(|&i| ((ids.pts[i][0] - pa[0]).hypot(ids.pts[i][1] - pa[1]), i))
            .collect();
        on.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut from = a;
        for i in on.into_iter().map(|x| x.1).chain([b]) {
            add(&mut cut, from, i, n);
            from = i;
        }
    }
    let mut next: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (&(a, b), &n) in &cut {
        for _ in 0..n.abs() {
            let (from, to) = if n > 0 { (a, b) } else { (b, a) };
            next.entry(from).or_default().push(to);
        }
    }
    let mut rings = Vec::new();
    while let Some(start) = next.iter().find(|(_, v)| !v.is_empty()).map(|(&k, _)| k) {
        let first = next.get_mut(&start)?.pop()?;
        let (mut ring, mut prev, mut cur) = (vec![start], start, first);
        while cur != start {
            ring.push(cur);
            let ways = next.get_mut(&cur).filter(|w| !w.is_empty())?;
            // where rings touch, the sharpest left turn stays on the same piece
            let (p, c) = (ids.pts[prev], ids.pts[cur]);
            let din = [c[0] - p[0], c[1] - p[1]];
            let turn = |i: usize| {
                let q = ids.pts[i];
                let d = [q[0] - c[0], q[1] - c[1]];
                (din[0] * d[1] - din[1] * d[0]).atan2(din[0] * d[0] + din[1] * d[1])
            };
            let k = (0..ways.len()).max_by(|&x, &y| turn(ways[x]).total_cmp(&turn(ways[y])))?;
            (prev, cur) = (cur, ways.remove(k));
        }
        let ring = straight(ring.into_iter().map(|i| ids.pts[i]).collect());
        // slivers where two meshes of one curve do not quite meet
        if ring.len() >= 3 && area2(&ring).abs() > 0.05 {
            rings.push(ring);
        }
    }
    Some(rings)
}

/// Without the points on the line between their neighbours.
fn straight(mut r: Vec<P2>) -> Vec<P2> {
    let mut i = 0;
    let mut kept = 0;
    while r.len() > 3 && kept <= r.len() {
        let n = r.len();
        i %= n;
        let (a, b, c) = (r[(i + n - 1) % n], r[i], r[(i + 1) % n]);
        let e = [c[0] - a[0], c[1] - a[1]];
        let len = e[0].hypot(e[1]);
        if len < 1e-9 || ((b[0] - a[0]) * e[1] - (b[1] - a[1]) * e[0]).abs() / len < SAME {
            r.remove(i);
            kept = 0;
        } else {
            i += 1;
            kept += 1;
        }
    }
    r
}

/// The floors of the cuts in one face (`up`: the reference face): flat faces between the board's
/// faces (`t` apart) that look out of it with nothing over them, and apart from those the ones
/// something does lie over (the wall of a groove in an edge), which no cut from above can make.
/// `all` is every triangle that does not stand square to the board.
pub fn floors(all: &[Tri], up: bool, t: f64) -> (Vec<Floor>, Vec<Floor>) {
    let from = |z: f64| if up { z } else { t - z };
    let deep = |x: &Tri| from(x.depth());
    let mine: Vec<&Tri> = all.iter().filter(|x| x.flat && x.up == up && deep(x) > 0.02 && deep(x) < t - 0.02).collect();
    // joined where they share an edge at one depth
    let key = |p: P2, z: f64| [(p[0] * 500.0).round() as i64, (p[1] * 500.0).round() as i64, (z * 50.0).round() as i64];
    let mut of_edge: BTreeMap<([i64; 3], [i64; 3]), usize> = BTreeMap::new();
    let mut root: Vec<usize> = (0..mine.len()).collect();
    fn find(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    for (i, x) in mine.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (key(x.p[k], x.depth()), key(x.p[(k + 1) % 3], x.depth()));
            if let Some(j) = of_edge.insert((a.min(b), a.max(b)), i) {
                let (ri, rj) = (find(&mut root, i), find(&mut root, j));
                root[ri] = rj;
            }
        }
    }
    let mut groups: BTreeMap<usize, Floor> = BTreeMap::new();
    for (i, x) in mine.iter().enumerate() {
        let r = find(&mut root, i);
        let f = groups.entry(r).or_insert_with(|| Floor { z: x.depth(), tris: Vec::new(), ids: Vec::new() });
        f.tris.push(x.p);
        f.ids.push(x.id);
    }
    let span = |ts: &[[P2; 3]]| {
        let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for q in ts.iter().flatten() {
            b = [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])];
        }
        b
    };
    let (mut open, mut shut) = (Vec::new(), Vec::new());
    for f in groups.into_values() {
        let d = from(f.z);
        let b = span(&f.tris);
        // whether some of the body lies between this floor and the board's face
        // A curved wall meshed coarsely leans a little: its slivers, no wider than the mesh's
        // tolerance, are not something lying over the floor.
        let sliver = |o: &Tri| {
            let [a, b, c] = o.p;
            let twice = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs();
            let long = [(a, b), (b, c), (c, a)].iter().map(|(p, q)| (p[0] - q[0]).hypot(p[1] - q[1])).fold(0.0, f64::max);
            !o.flat && twice < 0.8 * long
        };
        let hidden = all.iter().filter(|o| !sliver(o) && o.z.iter().any(|&z| from(z) < d - 0.01)).any(|o| {
            let c = span(&[o.p]);
            if c[0] > b[2] || c[1] > b[3] || c[2] < b[0] || c[3] < b[1] {
                return false;
            }
            let m = middle(&o.p);
            f.tris.iter().any(|x| o.at(middle(x)).is_some_and(|z| from(z) < d - 0.01))
                || (deep(o) < d - 0.01 && f.tris.iter().any(|x| Tri { p: *x, z: [f.z; 3], up, flat: true, id: 0 }.at(m).is_some()))
        });
        if hidden { shut.push(f) } else { open.push(f) }
    }
    (open, shut)
}

/// Whether every side of the ring runs along x or y.
pub fn square_sided(r: &[P2]) -> bool {
    (0..r.len()).all(|i| {
        let (a, b) = (r[i], r[(i + 1) % r.len()]);
        (a[0] - b[0]).abs() < 0.02 || (a[1] - b[1]).abs() < 0.02
    })
}

/// Rectangles [x0, y0, x1, y1] that together clear square-sided floors of one depth, each as long
/// as it can be: `outer` their outlines, `islands` what stands up inside them, `deeper` the outlines of deeper
/// floors, which a rectangle may run across (a dado crossing a back groove is one cut, not two).
/// `None` when they have too many corners to work out.
pub fn rectangles(outer: &[Vec<P2>], islands: &[Vec<P2>], deeper: &[Vec<P2>]) -> Option<Vec<[f64; 4]>> {
    let rings = || outer.iter().chain(islands).chain(deeper);
    let lines = |k: usize| {
        let mut v: Vec<f64> = rings().flatten().map(|p| p[k]).collect();
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 0.02);
        v
    };
    let (xs, ys) = (lines(0), lines(1));
    let (nx, ny) = (xs.len() - 1, ys.len() - 1);
    if nx * ny > 900 {
        return None;
    }
    let mut need = vec![vec![false; ny]; nx];
    let mut may = vec![vec![false; ny]; nx];
    for i in 0..nx {
        for j in 0..ny {
            let c = [(xs[i] + xs[i + 1]) / 2.0, (ys[j] + ys[j + 1]) / 2.0];
            need[i][j] = outer.iter().any(|r| inside(c, r)) && !islands.iter().any(|r| inside(c, r));
            may[i][j] = need[i][j] || deeper.iter().any(|r| inside(c, r));
        }
    }
    let area = |i: usize, j: usize| (xs[i + 1] - xs[i]) * (ys[j + 1] - ys[j]);
    let mut out = Vec::new();
    loop {
        // the rectangle that clears most of what is left; of equals, the largest
        let mut best: Option<(f64, f64, [usize; 4])> = None;
        for i0 in 0..nx {
            for j0 in 0..ny {
                let mut top = ny;
                let mut gain = vec![0.0; ny + 1];
                let mut size = vec![0.0; ny + 1];
                for i1 in i0..nx {
                    let (mut g, mut s) = (0.0, 0.0);
                    for j1 in j0..top {
                        if !may[i1][j1] {
                            top = j1;
                            break;
                        }
                        s += area(i1, j1);
                        g += if need[i1][j1] { area(i1, j1) } else { 0.0 };
                        gain[j1 + 1] += g;
                        size[j1 + 1] += s;
                    }
                    if top == j0 {
                        break;
                    }
                    for j1 in j0 + 1..=top {
                        let (g, s) = (gain[j1], size[j1]);
                        let better = best.is_none_or(|b| g > b.0 + 1e-6 || (g > b.0 - 1e-6 && s > b.1 + 1e-6));
                        if g > 1e-9 && better {
                            best = Some((g, s, [i0, j0, i1 + 1, j1]));
                        }
                    }
                }
            }
        }
        let Some((_, _, [i0, j0, i1, j1])) = best else { return Some(out) };
        for col in &mut need[i0..i1] {
            col[j0..j1].fill(false);
        }
        out.push([xs[i0], ys[j0], xs[i1], ys[j1]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<P2> {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }
    fn tris(r: [f64; 4]) -> [[P2; 3]; 2] {
        let q = rect(r[0], r[1], r[2], r[3]);
        [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]
    }

    #[test]
    fn pieces_that_only_partly_share_a_side_are_one_outline() {
        // a face in two pieces with a groove floor between, its sides split otherwise
        let t: Vec<[P2; 3]> = [[0., 0., 100., 40.], [0., 46., 100., 60.], [0., 40., 30., 46.], [30., 40., 100., 46.]]
            .into_iter().flat_map(tris).collect();
        let r = boundary(&t).unwrap();
        assert_eq!((r.len(), r[0].len()), (1, 4), "{r:?}");
        assert!((area2(&r[0]) - 6000.0).abs() < 1e-6);
    }

    #[test]
    fn a_dado_runs_on_across_a_deeper_groove() {
        // dado y 20..26, x 0..80, broken by a groove x 60..66: this is the piece before it
        let got = rectangles(&[rect(0., 20., 60., 26.)], &[], &[rect(60., 0., 66., 100.)]).unwrap();
        assert_eq!(got, vec![[0., 20., 66., 26.]]);
        // with the piece after it, one cut right across
        let both = [rect(0., 20., 60., 26.), rect(66., 20., 90., 26.)];
        assert_eq!(rectangles(&both, &[], &[rect(60., 0., 66., 100.)]).unwrap(), vec![[0., 20., 90., 26.]]);
    }

    #[test]
    fn a_rabbet_all_round_is_four_strips() {
        let got = rectangles(&[rect(0., 0., 100., 60.)], &[rect(10., 10., 90., 50.)], &[]).unwrap();
        assert_eq!(got.len(), 4);
        assert!(got.iter().all(|r| r[2] - r[0] == 100. || r[3] - r[1] == 60.), "{got:?}");
    }
}
