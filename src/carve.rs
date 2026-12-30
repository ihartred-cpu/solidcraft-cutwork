//! V-carving: a V-bit runs down the middle of each recess (the medial axis of its mouth), deeper
//! where the recess is wider, so its cone touches both sides. Where that would go past the depth
//! limit the floor is flat: the V-bit runs round it, and the router clears what it fits into.
//! Coordinates are a panel's (mm); a stroke point is (x, y, depth under the top face).

use crate::floors::{self, area2, inside, to_segment, P2};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

pub type P3 = [f64; 3];

/// One recess mouth: its edge, and what stands up inside it (the inside of an O).
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub outer: Vec<P2>,
    pub holes: Vec<Vec<P2>>,
}

impl Region {
    fn rings(&self) -> impl Iterator<Item = &Vec<P2>> {
        std::iter::once(&self.outer).chain(&self.holes)
    }
    pub fn holds(&self, p: P2) -> bool {
        inside(p, &self.outer) && !self.holes.iter().any(|h| inside(p, h))
    }
    /// A point well inside, for asking what lies under the recess.
    pub fn sample(&self) -> Option<P2> {
        for ring in self.rings() {
            let n = ring.len();
            for i in 0..n {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let l = dx.hypot(dy);
                if l < 0.05 {
                    continue;
                }
                for side in [0.02, -0.02] {
                    let p = [(a[0] + b[0]) / 2.0 - dy / l * side, (a[1] + b[1]) / 2.0 + dx / l * side];
                    if self.holds(p) {
                        return Some(p);
                    }
                }
            }
        }
        None
    }
    pub fn to_json(&self) -> Value {
        json!({"outer": self.outer, "holes": self.holes})
    }
    pub fn from_json(v: &Value) -> Option<Region> {
        let outer = crate::cix::pts(&v["outer"]);
        let holes = v["holes"].as_array().into_iter().flatten().map(crate::cix::pts).filter(|h| h.len() >= 3).collect();
        (outer.len() >= 3).then_some(Region { outer, holes })
    }
}

/// The recesses opening in a face, from the face's own triangles: each hole in it is a mouth, and
/// each piece of the face standing inside a mouth is an island of the smallest mouth round it.
pub fn regions(face: &[[P2; 3]]) -> Vec<Region> {
    let rings = floors::boundary(face).unwrap_or_default();
    let mut out: Vec<Region> = rings
        .iter()
        .filter(|r| area2(r) < -0.02)
        .map(|r| Region { outer: r.iter().rev().copied().collect(), holes: Vec::new() })
        .collect();
    for island in rings.iter().filter(|r| area2(r) > 0.02) {
        let around = (0..out.len())
            .filter(|&i| area2(&out[i].outer) > area2(island) && inside(island[0], &out[i].outer))
            .min_by(|&a, &b| area2(&out[a].outer).total_cmp(&area2(&out[b].outer)));
        if let Some(i) = around {
            out[i].holes.push(island.clone());
        }
    }
    out
}

/// The bits and limits a carve is planned with.
#[derive(Debug, Clone, Copy)]
pub struct Cutters {
    /// The V-bit's included angle, degrees, and its diameter.
    pub angle: f64,
    pub dia: f64,
    /// The depth asked for at most; 0 leaves it to the bit and the board.
    pub max_depth: f64,
    /// The router that clears wide floors, and how far apart its runs are, as a share of it.
    pub router: f64,
    pub stepover: f64,
}

impl Cutters {
    fn slope(&self) -> f64 {
        (self.angle.clamp(10.0, 170.0).to_radians() / 2.0).tan()
    }
    /// The deepest the V-bit goes in a board `t` thick.
    pub fn depth_limit(&self, t: f64) -> f64 {
        let mut d = self.dia / 2.0 / self.slope();
        if self.max_depth > 0.0 {
            d = d.min(self.max_depth);
        }
        d.min((t - 1.0).max(0.1))
    }
}

/// What carving one panel takes.
#[derive(Debug, Default, Clone)]
pub struct Plan {
    /// The router's runs over flat floors (open), and once round each (closed), at `floor` deep.
    pub clear: Vec<Vec<P2>>,
    pub walls: Vec<Vec<P2>>,
    pub floor: f64,
    /// The V-bit's runs.
    pub strokes: Vec<Vec<P3>>,
}

impl Plan {
    pub fn deepest(&self) -> f64 {
        self.strokes.iter().flatten().map(|p| p[2]).fold(0.0, f64::max)
    }
}

/// How far apart the mouth is sampled, mm.
const SAMPLE: f64 = 0.2;
/// How far apart the V-bit's rings over a flat floor are, mm: ridges half that over tan(angle/2).
const RING: f64 = 0.3;
/// Branches toward a corner flatter than this (between the two nearest sides, degrees) are
/// noise from the sampling and from curves drawn as short straight lines.
const MIN_OBJECT_ANGLE: f64 = 40.0;
/// How far a simplified stroke may stray, mm.
const TOLERANCE: f64 = 0.03;
/// The cells a side of the blocks a floor's distances are worked out in.
const BLOCK: usize = 4;
/// The shortest piece of a run that `settle` splits further, mm.
const SHORTEST: f64 = 0.15;
/// The longest a side is left in `Sides`, mm.
const PIECE: f64 = 2.0;

/// The mouth's sides in a tree of boxes, so the nearest one is found without trying them all,
/// however far off it is.
struct Sides {
    pieces: Vec<[P2; 2]>,
    /// Boxes round runs of `pieces`: low corner, high corner, then the run (`from`, `to`) or,
    /// for a box of two boxes, where the second is (the first follows it) and `to` = 0.
    boxes: Vec<([f64; 4], usize, usize)>,
}

/// The most sides in a box that is not split again.
const LEAF: usize = 6;

impl Sides {
    fn new(r: &Region) -> Sides {
        let mut pieces = Vec::new();
        for ring in r.rings() {
            let n = ring.len();
            for i in 0..n {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                // long sides are cut up so the boxes stay small
                let k = ((b[0] - a[0]).hypot(b[1] - a[1]) / PIECE).ceil().max(1.0) as usize;
                for j in 0..k {
                    let lerp = |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                    pieces.push([lerp(j as f64 / k as f64), lerp((j + 1) as f64 / k as f64)]);
                }
            }
        }
        let mut sides = Sides { pieces, boxes: Vec::new() };
        sides.split(0, sides.pieces.len());
        sides
    }

    fn split(&mut self, from: usize, to: usize) {
        let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for q in self.pieces[from..to].iter().flatten() {
            b = [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])];
        }
        let at = self.boxes.len();
        self.boxes.push((b, from, to));
        if to - from <= LEAF {
            return;
        }
        let axis = usize::from(b[3] - b[1] > b[2] - b[0]);
        let mid = (from + to) / 2;
        self.pieces[from..to].select_nth_unstable_by(mid - from, |p, q| (p[0][axis] + p[1][axis]).total_cmp(&(q[0][axis] + q[1][axis])));
        self.split(from, mid);
        let second = self.boxes.len();
        self.split(mid, to);
        self.boxes[at] = (b, second, 0);
    }

    /// How far `p` is from the nearest side, up to `reach`.
    fn near(&self, p: P2, reach: f64) -> f64 {
        // a box no nearer than this cannot hold a nearer side (a hair over, for rounding)
        let away = |b: &[f64; 4]| {
            let dx = (b[0] - p[0]).max(p[0] - b[2]).max(0.0);
            let dy = (b[1] - p[1]).max(p[1] - b[3]).max(0.0);
            (dx * dx + dy * dy) * (1.0 - 1e-9)
        };
        let mut best = reach;
        let mut todo = [(0usize, 0.0f64); 64];
        let mut n = 1;
        while n > 0 {
            n -= 1;
            let (at, d) = todo[n];
            if d >= best * best {
                continue;
            }
            let (_, from, to) = self.boxes[at];
            if to > 0 {
                for &[a, b] in &self.pieces[from..to] {
                    // most are too far off to matter, which needs no square root to tell
                    if away_from(p, a, b) < best * best {
                        best = best.min(to_segment(p, a, b));
                    }
                }
                continue;
            }
            let (a, b) = ((at + 1, away(&self.boxes[at + 1].0)), (from, away(&self.boxes[from].0)));
            // the nearer box last, so it is looked in first
            let (far, close) = if a.1 < b.1 { (b, a) } else { (a, b) };
            todo[n] = far;
            todo[n + 1] = close;
            n += 2;
        }
        best
    }
}

/// The square of how far `p` is from the segment `a`-`b`, a hair under for rounding.
fn away_from(p: P2, a: P2, b: P2) -> f64 {
    let (x, y, u, v) = (b[0] - a[0], b[1] - a[1], p[0] - a[0], p[1] - a[1]);
    let l2 = x * x + y * y;
    let k = if l2 == 0.0 { 0.0 } else { ((u * x + v * y) / l2).clamp(0.0, 1.0) };
    let (dx, dy) = (u - k * x, v - k * y);
    (dx * dx + dy * dy) * (1.0 - 1e-9)
}

/// `Region::holds` for many points: the sides filed by the height they span, so a point is only
/// tried against those level with it.
struct Inside {
    low: f64,
    band: f64,
    /// Per band: (ring, side's two ends).
    bands: Vec<Vec<(usize, P2, P2)>>,
    rings: usize,
}

impl Inside {
    fn new(r: &Region) -> Inside {
        let (low, high) = r.rings().flatten().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p[1]), a.1.max(p[1])));
        let count: usize = r.rings().map(Vec::len).sum();
        let n = (count / 4).clamp(1, 4096);
        let band = ((high - low) / n as f64).max(1e-9);
        let mut bands = vec![Vec::new(); n];
        for (g, ring) in r.rings().enumerate() {
            let len = ring.len();
            for i in 0..len {
                let (a, b) = (ring[i], ring[(i + len - 1) % len]);
                let at = |y: f64| (((y - low) / band) as usize).min(n - 1);
                for list in &mut bands[at(a[1].min(b[1]))..=at(a[1].max(b[1]))] {
                    list.push((g, a, b));
                }
            }
        }
        Inside { low, band, bands, rings: r.holes.len() + 1 }
    }

    fn holds(&self, p: P2, odd: &mut Vec<bool>) -> bool {
        let at = (p[1] - self.low) / self.band;
        if at < -1.0 || at > self.bands.len() as f64 + 1.0 {
            return false;
        }
        odd.clear();
        odd.resize(self.rings, false);
        for &(g, a, b) in &self.bands[(at.max(0.0) as usize).min(self.bands.len() - 1)] {
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
                odd[g] = !odd[g];
            }
        }
        odd[0] && !odd[1..].iter().any(|&h| h)
    }
}

/// The medial axis of `r` as polylines of (x, y, distance to the mouth).
fn axis(r: &Region, sides: &Sides) -> Vec<Vec<P3>> {
    let perimeter: f64 = r.rings().map(|g| (0..g.len()).map(|i| (g[(i + 1) % g.len()][0] - g[i][0]).hypot(g[(i + 1) % g.len()][1] - g[i][1])).sum::<f64>()).sum();
    let step = SAMPLE.max(perimeter / 200_000.0);
    // samples round the mouth, each knowing its ring and place on it
    let mut pts: Vec<delaunator::Point> = Vec::new();
    let mut on: Vec<(usize, usize, usize)> = Vec::new();
    for (g, ring) in r.rings().enumerate() {
        let start = pts.len();
        let n = ring.len();
        for i in 0..n {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            let k = ((b[0] - a[0]).hypot(b[1] - a[1]) / step).ceil().max(1.0) as usize;
            for j in 0..k {
                let t = j as f64 / k as f64;
                pts.push(delaunator::Point { x: a[0] + (b[0] - a[0]) * t, y: a[1] + (b[1] - a[1]) * t });
            }
        }
        let count = pts.len() - start;
        on.extend((0..count).map(|j| (g, j, count)));
    }
    if !spend(pts.len() as f64 * PER_SAMPLE) {
        return Vec::new();
    }
    let tri = delaunator::triangulate(&pts);
    let (within, mut odd) = (Inside::new(r), Vec::new());
    let centres: Vec<Option<(P2, f64)>> = tri
        .triangles
        .chunks(3)
        .map(|t| {
            let (a, b, c) = (&pts[t[0]], &pts[t[1]], &pts[t[2]]);
            let (bx, by, cx, cy) = (b.x - a.x, b.y - a.y, c.x - a.x, c.y - a.y);
            let d = 2.0 * (bx * cy - by * cx);
            if d.abs() < 1e-12 {
                return None;
            }
            let ux = (cy * (bx * bx + by * by) - by * (cx * cx + cy * cy)) / d;
            let uy = (bx * (cx * cx + cy * cy) - cx * (bx * bx + by * by)) / d;
            let p = [a.x + ux, a.y + uy];
            within.holds(p, &mut odd).then(|| (p, ux.hypot(uy)))
        })
        .collect();
    // centres closer than a hundredth are one node
    let mut ids: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    let mut nodes: Vec<P3> = Vec::new();
    let node: Vec<Option<usize>> = centres
        .iter()
        .map(|c| {
            c.map(|(p, radius)| {
                *ids.entry(((p[0] * 100.0).round() as i64, (p[1] * 100.0).round() as i64)).or_insert_with(|| {
                    nodes.push([p[0], p[1], sides.near(p, radius + 1.0)]);
                    nodes.len() - 1
                })
            })
        })
        .collect();
    let floor = (MIN_OBJECT_ANGLE.to_radians() / 2.0).sin();
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    let mut lone: HashSet<usize> = HashSet::new();
    for (e, &f) in tri.halfedges.iter().enumerate() {
        if f == delaunator::EMPTY || f < e {
            continue;
        }
        let (p, q) = (tri.triangles[e], tri.triangles[if e % 3 == 2 { e - 2 } else { e + 1 }]);
        let ((g, i, n), (h, j, _)) = (on[p], on[q]);
        if g == h && ((i + 1) % n == j || (j + 1) % n == i) {
            continue;
        }
        let (Some(a), Some(b)) = (node[e / 3], node[f / 3]) else { continue };
        let radius = centres[e / 3].unwrap().1.max(centres[f / 3].unwrap().1);
        let chord = (pts[p].x - pts[q].x).hypot(pts[p].y - pts[q].y);
        if chord / (2.0 * radius) < floor {
            continue;
        }
        if a == b {
            lone.insert(a);
        } else if seen.insert((a.min(b), a.max(b))) {
            next[a].push(b);
            next[b].push(a);
        }
    }
    // walk the graph into runs: from ends and forks first, then what is left are loops
    let mut used: HashSet<(usize, usize)> = HashSet::new();
    let mut runs = Vec::new();
    let mut starts: Vec<usize> = (0..nodes.len()).filter(|&i| !next[i].is_empty() && next[i].len() != 2).collect();
    starts.extend((0..nodes.len()).filter(|&i| next[i].len() == 2));
    for s in starts {
        for first in next[s].clone() {
            if !used.insert((s.min(first), s.max(first))) {
                continue;
            }
            let mut run = vec![nodes[s], nodes[first]];
            let mut cur = first;
            while next[cur].len() == 2 {
                let Some(&n) = next[cur].iter().find(|&&n| !used.contains(&(cur.min(n), cur.max(n)))) else { break };
                used.insert((cur.min(n), cur.max(n)));
                run.push(nodes[n]);
                cur = n;
            }
            runs.push(run);
        }
    }
    // a round dot's centres all fall on one spot: a plunge there
    runs.extend(lone.into_iter().filter(|&i| next[i].is_empty()).map(|i| vec![nodes[i]]));
    runs
}

/// Depth is read off the straight line between two points of a run, and where they are far apart
/// the mouth can come nearer in between than that line says, so the bit would cut the wall. Puts
/// points in, each with the room really there, until the line is nowhere over by more than
/// `TOLERANCE`.
fn settle(run: &[P3], sides: &Sides) -> Vec<P3> {
    let mut out: Vec<P3> = run.first().copied().into_iter().collect();
    for &end in run.iter().skip(1) {
        let mut ahead = vec![end];
        while let Some(&b) = ahead.last() {
            let a = *out.last().expect("a run has a start");
            let part = |k: f64| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k);
            // looked at every `SHORTEST` along, so nothing comes near in between unseen
            let length = (b[0] - a[0]).hypot(b[1] - a[1]);
            let n = (length / SHORTEST).ceil() as usize;
            let over = length > SHORTEST
                && (1..n).any(|k| {
                    let q = part(k as f64 / n as f64);
                    sides.near([q[0], q[1]], q[2] + 1.0) < q[2] - TOLERANCE
                });
            if over {
                let m = part(0.5);
                ahead.push([m[0], m[1], sides.near([m[0], m[1]], m[2] + 1.0)]);
            } else {
                out.push(b);
                ahead.pop();
            }
        }
    }
    out
}

/// Douglas-Peucker in (x, y, depth).
fn simplify(p: &[P3]) -> Vec<P3> {
    if p.len() < 3 {
        return p.to_vec();
    }
    let mut keep = vec![false; p.len()];
    keep[0] = true;
    keep[p.len() - 1] = true;
    let mut todo = vec![(0, p.len() - 1)];
    while let Some((i, j)) = todo.pop() {
        let (a, b) = (p[i], p[j]);
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let l2: f64 = ab.iter().map(|v| v * v).sum();
        let off = |q: P3| {
            let aq = [q[0] - a[0], q[1] - a[1], q[2] - a[2]];
            let k = if l2 == 0.0 { 0.0 } else { (aq.iter().zip(ab).map(|(x, y)| x * y).sum::<f64>() / l2).clamp(0.0, 1.0) };
            (0..3).map(|n| (aq[n] - k * ab[n]).powi(2)).sum::<f64>().sqrt()
        };
        let worst = (i + 1..j).map(|k| (off(p[k]), k)).max_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((_, k)) = worst.filter(|w| w.0 > TOLERANCE) {
            keep[k] = true;
            todo.push((i, k));
            todo.push((k, j));
        }
    }
    p.iter().zip(keep).filter(|(_, k)| *k).map(|(q, _)| *q).collect()
}

/// Lines where `v` (a grid `w` wide) crosses each of `levels` (rising), as joined polylines in
/// grid units, handed to `take` level by level. The grid is gone over once, to note which cells
/// each level crosses.
fn contours(v: &[f64], w: usize, levels: &[f64], mut take: impl FnMut(usize, Vec<Vec<P2>>)) {
    let h = v.len() / w;
    let mut cells: Vec<Vec<u32>> = vec![Vec::new(); levels.len()];
    for y in 0..h - 1 {
        for x in 0..w - 1 {
            let i = y * w + x;
            let c = [v[i], v[i + 1], v[i + w + 1], v[i + w]];
            let (low, high) = c.iter().fold((c[0], c[0]), |a, &q| (a.0.min(q), a.1.max(q)));
            let from = levels.partition_point(|&l| l <= low);
            for (n, _) in levels.iter().enumerate().skip(from).take_while(|(_, &l)| l <= high) {
                cells[n].push(i as u32);
            }
        }
    }
    for (n, list) in cells.iter_mut().enumerate() {
        take(n, contour(v, w, levels[n], &std::mem::take(list)));
    }
}

/// The lines where `v` crosses `level`, through `cells` (each a cell's low corner).
fn contour(v: &[f64], w: usize, level: f64, cells: &[u32]) -> Vec<Vec<P2>> {
    // each crossing is named by the grid edge it is on, so neighbouring cells join exactly
    let mut at: HashMap<usize, P2> = HashMap::new();
    let mut link: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &i in cells {
        let (x, y) = (i as usize % w, i as usize / w);
        let c = [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)];
        let val = c.map(|(i, j)| v[j * w + i] - level);
        let mut cross = [0usize; 4];
        let mut found = 0;
        for k in 0..4 {
            let (a, b) = (val[k], val[(k + 1) % 4]);
            if (a >= 0.0) != (b >= 0.0) {
                let ((ax, ay), (bx, by)) = (c[k], c[(k + 1) % 4]);
                let key = (ay.min(by) * w + ax.min(bx)) * 2 + usize::from(ax == bx);
                let t = a / (a - b);
                at.insert(key, [ax as f64 + (bx as f64 - ax as f64) * t, ay as f64 + (by as f64 - ay as f64) * t]);
                cross[found] = key;
                found += 1;
            }
        }
        for pair in cross[..found].chunks(2) {
            if let [a, b] = pair {
                link.entry(*a).or_default().push(*b);
                link.entry(*b).or_default().push(*a);
            }
        }
    }
    let mut runs = Vec::new();
    let mut done: HashSet<usize> = HashSet::new();
    let ends: Vec<usize> = link.iter().filter(|(_, n)| n.len() == 1).map(|(k, _)| *k).chain(link.keys().copied()).collect();
    for s in ends {
        if !done.insert(s) {
            continue;
        }
        let mut run = vec![at[&s]];
        let mut cur = s;
        while let Some(&n) = link[&cur].iter().find(|n| !done.contains(n)) {
            done.insert(n);
            run.push(at[&n]);
            cur = n;
        }
        if run.len() > 2 && link[&cur].contains(&s) {
            run.push(at[&s]);
        }
        if run.len() > 1 {
            runs.push(run);
        }
    }
    runs
}

fn thin(p: &[P2]) -> Vec<P2> {
    simplify(&p.iter().map(|q| [q[0], q[1], 0.0]).collect::<Vec<_>>()).iter().map(|q| [q[0], q[1]]).collect()
}

/// The flat floor of a recess wider than the V-bit reaches at `limit` deep (`reach` from the
/// mouth): the router clears what it fits into, the V-bit rings the edge and the rest.
fn floor(r: &Region, sides: &Sides, reach: f64, limit: f64, c: &Cutters, plan: &mut Plan) {
    let lo = r.outer.iter().fold([f64::MAX, f64::MAX], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
    let hi = r.outer.iter().fold([f64::MIN, f64::MIN], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
    let cell = 0.25f64.max(((hi[0] - lo[0]) * (hi[1] - lo[1]) / 3_000_000.0).sqrt());
    let w = ((hi[0] - lo[0]) / cell).ceil() as usize + 2;
    let h = ((hi[1] - lo[1]) / cell).ceil() as usize + 2;
    let place = |p: P2| [lo[0] + p[0] * cell, lo[1] + p[1] * cell];
    // signed distance from the mouth: positive inside. Only the floor matters (what is `reach` or
    // more inside), so a block of cells whose middle shows none of it can come near is not gone
    // over cell by cell
    let (within, mut odd) = (Inside::new(r), Vec::new());
    let mut d = vec![0.0f64; w * h];
    let half = (BLOCK - 1) as f64 / 2.0;
    let off = half * cell * std::f64::consts::SQRT_2;
    // every block is looked at once, so it is paid for before any is
    if !spend((w * h) as f64 * PER_CELL_SEEN) {
        return;
    }
    let mut near_floor = Vec::new();
    for by in (0..h).step_by(BLOCK) {
        for bx in (0..w).step_by(BLOCK) {
            let mid = place([bx as f64 + half, by as f64 + half]);
            let near = sides.near(mid, 1e6);
            let inside = within.holds(mid, &mut odd);
            // short of the floor's edge by two cells and more, or wholly outside the mouth
            if near + off + 2.0 * cell < reach || (!inside && near > off && reach > 2.0 * cell) {
                if !inside {
                    for y in by..(by + BLOCK).min(h) {
                        d[y * w + bx..y * w + (bx + BLOCK).min(w)].fill(-1.0);
                    }
                }
                continue;
            }
            near_floor.push((bx, by, near + off + cell * 0.01));
        }
    }
    if !spend((near_floor.len() * BLOCK * BLOCK) as f64 * PER_CELL) {
        return;
    }
    for (bx, by, bound) in near_floor {
        for y in by..(by + BLOCK).min(h) {
            for x in bx..(bx + BLOCK).min(w) {
                let p = place([x as f64, y as f64]);
                let near = sides.near(p, bound);
                d[y * w + x] = if within.holds(p, &mut odd) { near } else { -near };
            }
        }
    }
    let radius = c.router / 2.0;
    // where the router's centre may go
    let fits: Vec<bool> = d.iter().map(|v| *v >= reach + radius).collect();
    let mut covered = vec![false; w * h];
    if fits.iter().any(|f| *f) {
        let k = (radius / cell).floor() as i64;
        // the router's disc, as how far it reaches each side of its centre, row by row
        let disc: Vec<(i64, i64)> = (-k..=k)
            .filter_map(|y| (0..=k).rev().find(|x| ((x * x + y * y) as f64).sqrt() * cell <= radius - 0.5 * cell).map(|x| (x, y)))
            .collect();
        // cells the router's centre really runs over: only these clear the floor round them
        let mut run_on: Vec<usize> = Vec::new();
        let mut around = Vec::new();
        contours(&d, w, &[reach + radius], |_, runs| around = runs);
        for run in around {
            run_on.extend(run.iter().map(|p| (p[1].round() as usize).min(h - 1) * w + (p[0].round() as usize).min(w - 1)));
            plan.walls.push(thin(&run.iter().map(|&p| place(p)).collect::<Vec<_>>()));
        }
        let rows = ((c.router * c.stepover / cell).floor() as usize).max(1);
        for y in (0..h).step_by(rows) {
            let mut x = 0;
            while x < w {
                if !fits[y * w + x] {
                    x += 1;
                    continue;
                }
                let from = x;
                while x + 1 < w && fits[y * w + x + 1] {
                    x += 1;
                }
                if x > from {
                    plan.clear.push(vec![place([from as f64, y as f64]), place([x as f64, y as f64])]);
                    run_on.extend((from..=x).map(|i| y * w + i));
                }
                x += 1;
            }
        }
        // each row's stretches are marked at their ends, then filled in one pass
        let mut marks = vec![0i32; (w + 1) * h];
        for i in run_on {
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            for &(half, dy) in &disc {
                let b = y + dy;
                if b >= 0 && (b as usize) < h {
                    let (from, to) = ((x - half).max(0) as usize, (x + half).min(w as i64 - 1) as usize);
                    marks[b as usize * (w + 1) + from] += 1;
                    marks[b as usize * (w + 1) + to + 1] -= 1;
                }
            }
        }
        for y in 0..h {
            let mut on = 0;
            for x in 0..w {
                on += marks[y * (w + 1) + x];
                covered[y * w + x] = on > 0;
            }
        }
    }
    let deepest = d.iter().copied().fold(0.0, f64::max);
    let mut levels = Vec::new();
    let mut level = reach;
    while level <= deepest {
        levels.push(level);
        level += RING;
    }
    contours(&d, w, &levels, |n, runs| {
        let first = n == 0;
        for run in runs {
            // what the router has not cleared, widened a little so a ring is not chopped into
            // specks and the bit laps into the router's floor
            let open: Vec<bool> = run
                .iter()
                .map(|p| {
                    let (x, y) = ((p[0] as usize).min(w - 2), (p[1] as usize).min(h - 2));
                    first || ![(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].iter().any(|&(x, y)| covered[y * w + x])
                })
                .collect();
            let lap = (1.5 / cell).ceil() as usize;
            let mut piece: Vec<P3> = Vec::new();
            for (i, &p) in run.iter().enumerate() {
                if open[i.saturating_sub(lap)..(i + lap + 1).min(run.len())].contains(&true) {
                    let q = place(p);
                    piece.push([q[0], q[1], limit]);
                } else if !piece.is_empty() {
                    plan.strokes.push(simplify(&std::mem::take(&mut piece)));
                }
            }
            if !piece.is_empty() {
                plan.strokes.push(simplify(&piece));
            }
        }
    });
}

/// Runs in an order that keeps the bit's travel short; runs that meet are joined.
fn order(mut runs: Vec<Vec<P3>>) -> Vec<Vec<P3>> {
    let mut out: Vec<Vec<P3>> = Vec::new();
    let mut at = [0.0, 0.0];
    let gap = |a: P2, b: P3| (a[0] - b[0]).hypot(a[1] - b[1]);
    while !runs.is_empty() {
        let mut best = (f64::MAX, 0, false);
        for (i, r) in runs.iter().enumerate() {
            for (d, back) in [(gap(at, r[0]), false), (gap(at, r[r.len() - 1]), true)] {
                if d < best.0 {
                    best = (d, i, back);
                }
            }
        }
        let mut run = runs.swap_remove(best.1);
        if best.2 {
            run.reverse();
        }
        at = [run[run.len() - 1][0], run[run.len() - 1][1]];
        match out.last_mut() {
            Some(last) if best.0 < 0.015 && (last[last.len() - 1][2] - run[0][2]).abs() < 0.02 => last.extend_from_slice(&run[1..]),
            _ => out.push(run),
        }
    }
    out
}

/// What planning costs, in millions of instructions: per sample round a mouth, per cell of a wide
/// floor's grid, and per cell near enough the floor to be measured. Fitted to runs in SolidCraft
/// 0.77.
const PER_SAMPLE: f64 = 0.03;
const PER_CELL_SEEN: f64 = 0.0015;
const PER_CELL: f64 = 0.02;
/// The most one run plans. SolidCraft ends a run at 20,000 of these (`fuel` in `plugin.json`);
/// the rest is for laying the board flat and writing the programs.
const BUDGET: f64 = 16_000.0;

/// What a run that gave up says.
pub const TOO_BIG: &str = "Nothing written: this is more V-carving than one run can plan (SolidCraft gives a plugin a \
    fixed amount of processing). Carve fewer boards at a time (Name contains picks them), make the lettering \
    smaller, or split the words over two boards.";

/// The plans made so far, and what has been spent on them. A run asks for the same part's plan several
/// times (its own program, its sheet's, each copy), so each is worked out once.
#[derive(Default)]
struct Memo {
    done: HashMap<Vec<u64>, std::rc::Rc<Plan>>,
    spent: f64,
}

thread_local! {
    static MEMO: std::cell::RefCell<Memo> = std::cell::RefCell::default();
}

/// Starts a run afresh.
pub fn reset() {
    MEMO.with(|m| *m.borrow_mut() = Memo::default());
}

/// Whether the run asked for more V-carving than one run can plan: what was planned is then
/// short, and nothing may be written.
pub fn gave_up() -> bool {
    MEMO.with(|m| m.borrow().spent > BUDGET)
}

/// Takes `cost` from the run's budget; false when it does not fit.
fn spend(cost: f64) -> bool {
    MEMO.with(|m| {
        let mut m = m.borrow_mut();
        m.spent += cost;
        m.spent <= BUDGET
    })
}

/// Everything it takes to carve `regions` in a board `t` thick.
pub fn plan(regions: &[Region], t: f64, c: &Cutters) -> Plan {
    let mut key: Vec<u64> = [t, c.angle, c.dia, c.max_depth, c.router, c.stepover].map(f64::to_bits).to_vec();
    for r in regions {
        key.push(r.holes.len() as u64);
        for ring in r.rings() {
            key.push(ring.len() as u64);
            key.extend(ring.iter().flatten().map(|v| v.to_bits()));
        }
    }
    if let Some(done) = MEMO.with(|m| m.borrow().done.get(&key).cloned()) {
        return (*done).clone();
    }
    let done = work_out(regions, t, c);
    MEMO.with(|m| m.borrow_mut().done.insert(key, done.clone().into()));
    done
}

fn work_out(regions: &[Region], t: f64, c: &Cutters) -> Plan {
    let limit = c.depth_limit(t);
    let slope = c.slope();
    let reach = limit * slope;
    let mut plan = Plan { floor: limit, ..Plan::default() };
    for r in regions {
        let sides = Sides::new(r);
        let mut wide = false;
        let mut runs: Vec<Vec<P3>> = Vec::new();
        for run in axis(r, &sides) {
            let run = settle(&run, &sides);
            // past the reach the floor is flat and cleared on its own
            let mut piece: Vec<P3> = Vec::new();
            for p in run {
                if p[2] <= reach + 0.01 {
                    piece.push([p[0], p[1], p[2].min(reach) / slope]);
                } else {
                    wide = true;
                    if let Some(&last) = piece.last() {
                        // carry the run up to the floor's edge
                        let k = ((reach - last[2] * slope) / (p[2] - last[2] * slope)).clamp(0.0, 1.0);
                        let at = [last[0] + (p[0] - last[0]) * k, last[1] + (p[1] - last[1]) * k];
                        // the room there, not the room read off the line: between two
                        // middles far apart the mouth can come nearer, and the bit would
                        // cut the wall
                        piece.push([at[0], at[1], sides.near(at, reach) / slope]);
                        runs.push(std::mem::take(&mut piece));
                    }
                }
            }
            if !piece.is_empty() {
                runs.push(piece);
            }
        }
        if gave_up() {
            break;
        }
        plan.strokes.extend(order(runs.iter().map(|r| simplify(r)).collect()));
        if wide {
            floor(r, &sides, reach, limit, c, &mut plan);
        }
    }
    // a plunge is a hair of a run, so every post can write it as one
    for s in &mut plan.strokes {
        if s.len() == 1 {
            s.push([s[0][0] + 0.05, s[0][1], s[0][2]]);
        }
    }
    plan.strokes.retain(|s| s.iter().any(|p| p[2] > 0.03));
    plan
}

/// The deepest cut taken to be an engraving: a number or a line, not a slot.
pub const ENGRAVE_MAX: f64 = 1.5;

/// A fine shallow cut in the top face that no flat tool gets into (`smallest` is the smallest one's
/// diameter): its mouth and depth, to be engraved with the V-bit. The V-bit keeps the cut's width,
/// so a line narrower than twice its depth comes out shallower.
pub fn engraving(op: &Value, smallest: f64) -> Option<(Region, f64)> {
    let depth = op["depth"].as_f64().unwrap_or(0.0);
    if op["kind"] != "pocket" || op["face"] != "ref" || op["through"] == true || depth <= 0.0 || depth > ENGRAVE_MAX {
        return None;
    }
    let region = Region::from_json(&json!({"outer": op["outline"], "holes": op["islands"]}))?;
    let fits = !crate::pocket::runs(&region.outer, &region.holes, smallest / 2.0, smallest * 0.4, true).is_empty();
    (!fits).then_some((region, depth))
}

/// The recesses a flattened panel says to carve.
pub fn of_panel(panel: &Value) -> Vec<Region> {
    panel["carve"].as_array().into_iter().flatten().filter_map(Region::from_json).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<P2> {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    const BIT: Cutters = Cutters { angle: 90.0, dia: 12.7, max_depth: 0.0, router: 6.0, stepover: 0.4 };

    #[test]
    fn a_stroke_is_half_as_deep_as_it_is_wide_and_rises_into_its_corners() {
        let r = Region { outer: rect(10.0, 10.0, 50.0, 14.0), holes: vec![] };
        let p = plan(&[r], 18.0, &BIT);
        assert!((p.deepest() - 2.0).abs() < 0.02, "{}", p.deepest());
        assert!(p.clear.is_empty() && p.walls.is_empty());
        let all: Vec<P3> = p.strokes.concat();
        for c in [[10.0, 10.0], [50.0, 14.0]] {
            assert!(all.iter().any(|q| (q[0] - c[0]).hypot(q[1] - c[1]) < 0.5 && q[2] < 0.4), "corner {c:?}");
        }
    }

    #[test]
    fn no_point_cuts_past_the_mouth_and_an_island_is_left_standing() {
        let r = Region { outer: rect(0.0, 0.0, 30.0, 30.0), holes: vec![rect(8.0, 8.0, 22.0, 22.0)] };
        let p = plan(std::slice::from_ref(&r), 18.0, &Cutters { angle: 60.0, ..BIT });
        assert!(!p.strokes.is_empty());
        for q in p.strokes.concat() {
            let near = r.rings().map(|g| floors::to_ring([q[0], q[1]], g)).fold(f64::MAX, f64::min);
            assert!(r.holds([q[0], q[1]]) || near < 0.05, "{q:?} leaves the recess");
            assert!(q[2] * (30f64).to_radians().tan() <= near + 0.06, "{q:?} gouges: {near}");
        }
    }

    #[test]
    fn a_wide_floor_is_flat_at_the_limit_and_cleared_by_the_router() {
        let r = Region { outer: rect(0.0, 0.0, 60.0, 40.0), holes: vec![] };
        let p = plan(&[r], 18.0, &Cutters { max_depth: 3.0, ..BIT });
        assert!((p.deepest() - 3.0).abs() < 1e-6);
        assert!(!p.clear.is_empty() && !p.walls.is_empty());
        // the router's edge stays off the V-cut walls
        for q in p.clear.concat() {
            assert!(q[0] > 5.6 && q[0] < 54.4 && q[1] > 5.6 && q[1] < 34.4, "{q:?}");
        }
        // too narrow for the router: the V-bit rings the whole floor
        let thin = plan(&[Region { outer: rect(0.0, 0.0, 30.0, 9.0), holes: vec![] }], 18.0, &Cutters { max_depth: 3.0, ..BIT });
        assert!(thin.clear.is_empty() && thin.strokes.len() > 1);
    }

    #[test]
    fn a_long_run_between_two_points_does_not_cut_a_wall_that_comes_nearer() {
        // a notch reaches up toward the middle of a wide slot
        let r = Region { outer: vec![[0.0, 0.0], [9.0, 0.0], [10.0, 3.0], [11.0, 0.0], [20.0, 0.0], [20.0, 8.0], [0.0, 8.0]], holes: vec![] };
        let sides = Sides::new(&r);
        let run = settle(&[[4.0, 4.0, 4.0], [16.0, 4.0, 4.0]], &sides);
        assert!(run.len() > 2, "{run:?}");
        for w in run.windows(2) {
            for k in 0..=10 {
                let q = [0, 1, 2].map(|i| w[0][i] + (w[1][i] - w[0][i]) * f64::from(k) / 10.0);
                assert!(q[2] <= sides.near([q[0], q[1]], 9.0) + TOLERANCE + SHORTEST, "{q:?} in {run:?}");
            }
        }
    }

    #[test]
    fn a_round_dot_is_a_plunge() {
        let dot: Vec<P2> = (0..32).map(|i| {
            let a = i as f64 / 32.0 * std::f64::consts::TAU;
            [5.0 + 2.0 * a.cos(), 5.0 + 2.0 * a.sin()]
        }).collect();
        let p = plan(&[Region { outer: dot, holes: vec![] }], 18.0, &BIT);
        assert!((p.deepest() - 2.0).abs() < 0.05, "{:?}", p.strokes);
    }

    #[test]
    fn a_faces_holes_are_mouths_and_the_pieces_inside_them_islands() {
        // a 30 square face with a 20 square recess and a 6 square island in it, as triangles
        let mut tris = Vec::new();
        let mut quad = |x0: f64, y0: f64, x1: f64, y1: f64| {
            tris.push([[x0, y0], [x1, y0], [x1, y1]]);
            tris.push([[x0, y0], [x1, y1], [x0, y1]]);
        };
        quad(0.0, 0.0, 30.0, 5.0);
        quad(0.0, 25.0, 30.0, 30.0);
        quad(0.0, 5.0, 5.0, 25.0);
        quad(25.0, 5.0, 30.0, 25.0);
        quad(12.0, 12.0, 18.0, 18.0);
        let r = regions(&tris);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].holes.len(), 1);
        assert!(r[0].holds([8.0, 8.0]) && !r[0].holds([15.0, 15.0]) && !r[0].holds([2.0, 2.0]));
        assert!(r[0].sample().is_some_and(|p| r[0].holds(p)));
    }

    #[test]
    fn a_slanted_line_and_a_small_zero_are_engraved_and_a_slot_is_not() {
        let op = |outline: &[P2], islands: Vec<Vec<P2>>, depth: f64| json!({"kind": "pocket", "face": "ref", "through": false, "depth": depth, "outline": outline, "islands": islands});
        let line = [[61.6, 109.812], [61.3, 110.331], [83.816, 123.331], [84.116, 122.812]];
        let oval = |rx: f64, ry: f64| -> Vec<P2> {
            (0..24).map(|i| { let a = i as f64 / 24.0 * std::f64::consts::TAU; [125.0 + rx * a.cos(), 125.0 + ry * a.sin()] }).collect()
        };
        for (cut, deepest) in [(op(&line, vec![], 0.5), 0.3), (op(&oval(4.0, 7.0), vec![oval(2.0, 5.0)], 0.5), 0.5)] {
            let (region, depth) = engraving(&cut, 12.7).expect("too fine for the router");
            let p = plan(&[region], 6.0, &Cutters { max_depth: depth, router: 12.7, ..BIT });
            assert!((p.deepest() - deepest).abs() < 0.03, "{}", p.deepest());
            assert!(p.clear.is_empty() && p.walls.is_empty());
        }
        assert!(engraving(&op(&line, vec![], 6.0), 12.7).is_none(), "a deep slot keeps its square sides");
        assert!(engraving(&op(&rect(0.0, 0.0, 40.0, 40.0), vec![], 0.5), 12.7).is_none(), "the router gets in");
        assert!(engraving(&op(&line, vec![], 0.5), 0.5).is_none(), "a bit that fits cuts it");
    }
}
