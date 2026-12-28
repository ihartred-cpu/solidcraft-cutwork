//! Clearing a pocket that may have raised shapes standing in it (the letters of a sign, a boss):
//! zigzag rows over the floor, then a pass along the pocket's wall and round every raised shape.
//! The router's centre never comes nearer than its radius to the wall or to a raised shape, so
//! a gap narrower than the router is left standing rather than cut into.

type P2 = [f64; 2];

/// Sample spacing along the wall passes, mm.
const SAMPLE: f64 = 0.4;
const EPS: f64 = 0.01;

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}
fn dist(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn area2(r: &[P2]) -> f64 {
    let n = r.len();
    (0..n).map(|i| r[i][0] * r[(i + 1) % n][1] - r[(i + 1) % n][0] * r[i][1]).sum()
}

fn inside(p: P2, poly: &[P2]) -> bool {
    let n = poly.len();
    let mut c = false;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            c = !c;
        }
    }
    c
}

fn edges(r: &[P2]) -> impl Iterator<Item = (P2, P2)> + '_ {
    (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()]))
}

fn to_segment(p: P2, a: P2, b: P2) -> f64 {
    let d = sub(b, a);
    let l = d[0] * d[0] + d[1] * d[1];
    let t = if l > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l).clamp(0.0, 1.0) } else { 0.0 };
    dist(p, [a[0] + d[0] * t, a[1] + d[1] * t])
}

fn segments_touch(a: P2, b: P2, c: P2, d: P2) -> bool {
    let side = |o: P2, u: P2, v: P2| (u[0] - o[0]) * (v[1] - o[1]) - (u[1] - o[1]) * (v[0] - o[0]);
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}

fn seg_seg(a: P2, b: P2, c: P2, d: P2) -> f64 {
    if segments_touch(a, b, c, d) {
        return 0.0;
    }
    to_segment(a, c, d).min(to_segment(b, c, d)).min(to_segment(c, a, b)).min(to_segment(d, a, b))
}

/// Whether the router's centre may go from `a` to `b`.
fn clear(a: P2, b: P2, mouth: &[P2], islands: &[Vec<P2>], r: f64) -> bool {
    inside(a, mouth)
        && !islands.iter().any(|i| inside(a, i))
        && std::iter::once(mouth)
            .chain(islands.iter().map(Vec::as_slice))
            .all(|ring| edges(ring).all(|(c, d)| {
                // most edges are nowhere near: told by their boxes alone
                (0..2).any(|k| c[k].min(d[k]) - a[k].max(b[k]) >= r || a[k].min(b[k]) - c[k].max(d[k]) >= r) || seg_seg(a, b, c, d) >= r - EPS
            }))
}

/// Takes `lo`..`hi` out of the free ranges.
fn take(free: &mut Vec<(f64, f64)>, lo: f64, hi: f64) {
    let mut next = Vec::with_capacity(free.len() + 1);
    for &(s, e) in free.iter() {
        if hi <= s || lo >= e {
            next.push((s, e));
            continue;
        }
        if lo > s {
            next.push((s, lo));
        }
        if hi < e {
            next.push((hi, e));
        }
    }
    *free = next;
}

fn crossings(ring: &[P2], y: f64) -> Vec<f64> {
    let mut xs: Vec<f64> = edges(ring)
        .filter(|(a, b)| (a[1] > y) != (b[1] > y))
        .map(|(a, b)| a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]))
        .collect();
    xs.sort_by(f64::total_cmp);
    xs
}

/// The x-range where the points within `r` of the segment `a`-`b` meet the line at height `y`.
fn capsule(a: P2, b: P2, r: f64, y: f64) -> Option<(f64, f64)> {
    // the range is convex: the ends of the discs and of the band beside the segment
    let mut xs: Vec<f64> = Vec::new();
    for c in [a, b] {
        let dy = y - c[1];
        if dy.abs() < r {
            let h = (r * r - dy * dy).sqrt();
            xs.extend([c[0] - h, c[0] + h]);
        }
    }
    let l = dist(a, b);
    if l > 1e-9 {
        let n = [(b[1] - a[1]) / l * r, -(b[0] - a[0]) / l * r];
        for s in [1.0, -1.0] {
            let (p, q) = ([a[0] + n[0] * s, a[1] + n[1] * s], [b[0] + n[0] * s, b[1] + n[1] * s]);
            if (p[1] > y) != (q[1] > y) {
                xs.push(p[0] + (y - p[1]) / (q[1] - p[1]) * (q[0] - p[0]));
            }
        }
    }
    let lo = xs.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (lo < hi).then_some((lo, hi))
}

/// The x-ranges at height `y` where the router's centre may be.
fn row(mouth: &[P2], islands: &[Vec<P2>], y: f64, r: f64) -> Vec<(f64, f64)> {
    let mut free: Vec<(f64, f64)> =
        crossings(mouth, y).chunks(2).filter(|c| c.len() == 2).map(|c| (c[0], c[1])).collect();
    for island in islands {
        for c in crossings(island, y).chunks(2).filter(|c| c.len() == 2) {
            take(&mut free, c[0], c[1]);
        }
    }
    for ring in std::iter::once(mouth).chain(islands.iter().map(Vec::as_slice)) {
        for (a, b) in edges(ring) {
            if a[1].min(b[1]) - r < y && a[1].max(b[1]) + r > y {
                if let Some((lo, hi)) = capsule(a, b, r, y) {
                    take(&mut free, lo, hi);
                }
            }
        }
    }
    free.into_iter().filter(|(s, e)| e - s > 0.01).collect()
}

fn rows(mouth: &[P2], islands: &[Vec<P2>], r: f64, step: f64) -> Vec<Vec<P2>> {
    let ymin = mouth.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    let ymax = mouth.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
    let (y0, y1) = (ymin + r, ymax - r);
    if y1 < y0 - 1e-9 {
        return Vec::new();
    }
    let count = ((y1 - y0) / step).ceil().max(0.0) as usize + 1;
    let mut left: Vec<Vec<(f64, f64, f64)>> = (0..count)
        .map(|k| {
            let y = if count == 1 { (y0 + y1) / 2.0 } else { y0 + (y1 - y0) * k as f64 / (count - 1) as f64 };
            let y = y.clamp(y0 + 1e-6, (y1 - 1e-6).max(y0 + 1e-6));
            row(mouth, islands, y, r).into_iter().map(|(s, e)| (y, s, e)).collect()
        })
        .collect();
    let mut runs = Vec::new();
    while let Some(k0) = left.iter().position(|r| !r.is_empty()) {
        let mut run = Vec::new();
        let (mut k, mut forward) = (k0, true);
        let mut iv = left[k].remove(0);
        loop {
            let (y, s, e) = iv;
            let (a, b) = if forward { ([s, y], [e, y]) } else { ([e, y], [s, y]) };
            run.extend([a, b]);
            k += 1;
            if k >= left.len() {
                break;
            }
            // on to an overlapping range in the next row, if the step across stays clear
            let next = left[k].iter().position(|&(ny, ns, ne)| {
                let to = if forward { [ne, ny] } else { [ns, ny] };
                ns < e && ne > s && clear(b, to, mouth, islands, r)
            });
            let Some(j) = next else { break };
            iv = left[k].remove(j);
            forward = !forward;
        }
        runs.push(run);
    }
    runs
}

/// The line `r` from `ring` on its free side (inside the mouth, outside a raised shape), as the
/// pieces of it the router's centre may follow. `ring` is counter-clockwise.
fn along(ring: &[P2], is_mouth: bool, mouth: &[P2], islands: &[Vec<P2>], r: f64) -> Vec<Vec<P2>> {
    let n = ring.len();
    let side = if is_mouth { -1.0 } else { 1.0 };
    let normal = |i: usize| {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        let l = dist(a, b).max(1e-12);
        [(b[1] - a[1]) / l * side, -(b[0] - a[0]) / l * side]
    };
    let mut line: Vec<P2> = Vec::new();
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        let m = normal(i);
        let steps = (dist(a, b) / SAMPLE).ceil().max(1.0) as usize;
        for k in 0..=steps {
            let t = k as f64 / steps as f64;
            line.push([a[0] + (b[0] - a[0]) * t + m[0] * r, a[1] + (b[1] - a[1]) * t + m[1] * r]);
        }
        // round the corner where the two offset sides part
        let next = normal((i + 1) % n);
        let turn = (m[0] * next[1] - m[1] * next[0]).atan2(m[0] * next[0] + m[1] * next[1]);
        if turn * side > 0.0 {
            let steps = (turn.abs() * r / SAMPLE).ceil().max((turn.abs() / 0.26).ceil()) as usize;
            let from = m[1].atan2(m[0]);
            for k in 1..steps {
                let at = from + turn * k as f64 / steps as f64;
                line.push([b[0] + at.cos() * r, b[1] + at.sin() * r]);
            }
        }
    }
    if let Some(&first) = line.first() {
        line.push(first);
    }
    let mut pieces: Vec<Vec<P2>> = Vec::new();
    let mut piece: Vec<P2> = Vec::new();
    for &q in &line {
        let ok = match piece.last() {
            Some(&p) if dist(p, q) < 1e-6 => continue,
            Some(&p) => clear(p, q, mouth, islands, r),
            None => clear(q, q, mouth, islands, r),
        };
        if ok {
            piece.push(q);
        } else {
            if piece.len() > 1 {
                pieces.push(std::mem::take(&mut piece));
            }
            piece.clear();
            if clear(q, q, mouth, islands, r) {
                piece.push(q);
            }
        }
    }
    if piece.len() > 1 {
        pieces.push(piece);
    }
    pieces.iter().map(|p| straightened(p)).collect()
}

/// Drops the points that lie on the line between their neighbours.
fn straightened(p: &[P2]) -> Vec<P2> {
    let mut out: Vec<P2> = vec![p[0]];
    for i in 1..p.len() - 1 {
        let a = *out.last().unwrap();
        let (q, b) = (p[i], p[i + 1]);
        let along = (q[0] - a[0]) * (b[0] - q[0]) + (q[1] - a[1]) * (b[1] - q[1]);
        if to_segment(q, a, b) > 0.002 || along < 0.0 {
            out.push(q);
        }
    }
    out.push(p[p.len() - 1]);
    out
}

/// A mouth that covers the whole of a rectangular board, opened `r` past its edges: the wall
/// pass then runs on the edge itself, the router hanging over, with nothing left along it. Any
/// other mouth is given back as it is.
pub fn over_edges(mouth: &[P2], size: Option<P2>, r: f64) -> Vec<P2> {
    let Some([w, h]) = size else { return mouth.to_vec() };
    let on = |v: f64, max: f64| v.abs() < 0.02 || (v - max).abs() < 0.02;
    let whole = (area2(mouth).abs() / 2.0 - w * h).abs() < 0.001 * w * h
        && mouth.iter().all(|p| on(p[0], w) || on(p[1], h));
    if !whole {
        return mouth.to_vec();
    }
    let out = |v: f64, max: f64| if v.abs() < 0.02 { -r } else if (v - max).abs() < 0.02 { max + r } else { v };
    mouth.iter().map(|p| [out(p[0], w), out(p[1], h)]).collect()
}

/// The runs that clear `mouth` round `islands` with a router of radius `r`, rows `step` apart:
/// open lines the router's centre follows. With `climb` the wall passes go counter-clockwise
/// inside the pocket and clockwise round each raised shape.
pub fn runs(mouth: &[P2], islands: &[Vec<P2>], r: f64, step: f64, climb: bool) -> Vec<Vec<P2>> {
    let (m, i) = tidy(mouth, islands);
    if m.len() < 3 {
        return Vec::new();
    }
    let mut out = rows(&m, &i, r, step);
    out.extend(walls(mouth, islands, r, climb));
    out
}

/// The pocket's edge and its raised shapes, each counter-clockwise and without repeated points.
fn tidy(mouth: &[P2], islands: &[Vec<P2>]) -> (Vec<P2>, Vec<Vec<P2>>) {
    let ccw = |p: &[P2]| {
        let mut p = p.to_vec();
        p.dedup_by(|a, b| dist(*a, *b) < 1e-6);
        if area2(&p) < 0.0 {
            p.reverse();
        }
        p
    };
    (ccw(mouth), islands.iter().map(|i| ccw(i)).filter(|i| i.len() > 2).collect())
}

/// The passes of `runs` along the pocket's wall and round every raised shape.
fn walls(mouth: &[P2], islands: &[Vec<P2>], r: f64, climb: bool) -> Vec<Vec<P2>> {
    let (mouth, islands) = tidy(mouth, islands);
    if mouth.len() < 3 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (k, ring) in std::iter::once(&mouth).chain(&islands).enumerate() {
        for mut piece in along(ring, k == 0, &mouth, &islands, r) {
            if (k == 0) != climb {
                piece.reverse();
            }
            out.push(piece);
        }
    }
    out
}

/// How far a bigger router stays off the walls, mm: the smallest one takes this last bit.
const LEAVE: f64 = 0.2;

/// The floor some runs have cut: a router of radius `r` along points close together.
struct Cut {
    r: f64,
    at: std::collections::HashMap<(i64, i64), Vec<P2>>,
}

impl Cut {
    fn key(&self, p: P2) -> (i64, i64) {
        ((p[0] / self.r).floor() as i64, (p[1] / self.r).floor() as i64)
    }
    fn new(r: f64, runs: &[Vec<P2>]) -> Cut {
        let mut cut = Cut { r, at: Default::default() };
        for p in runs.iter().flat_map(|run| sampled(run, SAMPLE)) {
            let k = cut.key(p);
            cut.at.entry(k).or_default().push(p);
        }
        cut
    }
    fn holds(&self, p: P2) -> bool {
        let (x, y) = self.key(p);
        (x - 1..=x + 1).any(|i| (y - 1..=y + 1).any(|j| self.at.get(&(i, j)).is_some_and(|v| v.iter().any(|&q| dist(p, q) < self.r))))
    }
}

/// The line `run` as points no more than `step` apart, its own corners among them.
fn sampled(run: &[P2], step: f64) -> Vec<P2> {
    let mut out: Vec<P2> = run.first().copied().into_iter().collect();
    for w in run.windows(2) {
        let n = (dist(w[0], w[1]) / step).ceil().max(1.0) as usize;
        out.extend((1..=n).map(|k| {
            let t = k as f64 / n as f64;
            [w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t]
        }));
    }
    out
}

/// The stretches of `run` where a router of radius `r` still finds wood that `done` has not cut.
fn still_needed(run: &[P2], r: f64, done: &[Cut]) -> Vec<Vec<P2>> {
    let points = sampled(run, 2.0 * SAMPLE);
    // the middle, and round it just inside the rim
    let cut = |p: P2| {
        let gone = |q: P2| done.iter().any(|c| c.holds(q));
        gone(p) && (0..12).all(|k| {
            let a = k as f64 * std::f64::consts::TAU / 12.0;
            gone([p[0] + a.cos() * (r - 0.05), p[1] + a.sin() * (r - 0.05)])
        })
    };
    let wanted: Vec<bool> = points.iter().map(|&p| !cut(p)).collect();
    let n = points.len();
    let keep: Vec<bool> = (0..n).map(|i| wanted[i.saturating_sub(1)..(i + 2).min(n)].iter().any(|&w| w)).collect();
    let mut out: Vec<Vec<P2>> = Vec::new();
    let mut piece: Vec<P2> = Vec::new();
    for i in 0..n {
        if keep[i] {
            piece.push(points[i]);
        }
        if (!keep[i] || i + 1 == n) && !piece.is_empty() {
            if piece.len() > 1 {
                out.push(straightened(&piece));
            }
            piece.clear();
        }
    }
    out
}

/// `runs` for several routers, `dias` largest first: each clears what the ones before it could not
/// get into, and the smallest also goes along every wall. `mouth` gives the pocket's edge for a
/// router, and rows are `share` of a router apart. Each entry is a router's place in `dias` and
/// its runs; empty when not even the smallest gets in.
pub fn staged(mouth: &dyn Fn(f64) -> Vec<P2>, islands: &[Vec<P2>], dias: &[f64], share: f64) -> Vec<(usize, Vec<Vec<P2>>)> {
    let Some(&fine) = dias.last() else { return Vec::new() };
    let last = runs(&mouth(fine), islands, fine / 2.0, fine * share, true);
    if last.is_empty() {
        return Vec::new();
    }
    let mut done: Vec<Cut> = Vec::new();
    let mut out = Vec::new();
    for (k, &d) in dias.iter().enumerate().take(dias.len() - 1) {
        let mut own = runs(&mouth(d), islands, d / 2.0 + LEAVE, d * share, true);
        if !done.is_empty() {
            own = own.iter().flat_map(|run| still_needed(run, d / 2.0, &done)).collect();
        }
        // not worth loading for a scrap of floor
        let long: f64 = own.iter().flat_map(|run| run.windows(2)).map(|w| dist(w[0], w[1])).sum();
        if long < 20.0 * d {
            continue;
        }
        done.push(Cut::new(d / 2.0, &own));
        out.push((k, own));
    }
    if done.is_empty() {
        return vec![(dias.len() - 1, last)];
    }
    // the wall passes all stay, and the rows only where neither they nor a bigger router cut
    let walls = walls(&mouth(fine), islands, fine / 2.0, true);
    let rows = &last[..last.len() - walls.len()];
    done.push(Cut::new(fine / 2.0, &walls));
    let mut own: Vec<Vec<P2>> = rows.iter().flat_map(|run| still_needed(run, fine / 2.0, &done)).collect();
    own.extend(walls);
    out.push((dias.len() - 1, own));
    out
}

/// Whether two walls stand closer than the router is wide, so floor is left between them.
pub fn pinched(mouth: &[P2], islands: &[Vec<P2>], d: f64) -> bool {
    let rings: Vec<&[P2]> = std::iter::once(mouth).chain(islands.iter().map(Vec::as_slice)).collect();
    let boxes: Vec<[f64; 4]> = rings
        .iter()
        .map(|r| {
            r.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| {
                [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]
            })
        })
        .collect();
    (0..rings.len()).any(|i| {
        (i + 1..rings.len()).any(|j| {
            let (a, b) = (boxes[i], boxes[j]);
            let near = i == 0 || (a[0] < b[2] + d && b[0] < a[2] + d && a[1] < b[3] + d && b[1] < a[3] + d);
            near && edges(rings[i]).any(|(p, q)| edges(rings[j]).any(|(s, t)| seg_seg(p, q, s, t) < d - EPS))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<P2> {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    /// Distance the router's centre keeps from a ring, sampled along every run.
    fn nearest(runs: &[Vec<P2>], ring: &[P2]) -> f64 {
        let mut best = f64::MAX;
        for run in runs {
            for w in run.windows(2) {
                for (a, b) in edges(ring) {
                    best = best.min(seg_seg(w[0], w[1], a, b));
                }
            }
        }
        best
    }

    /// Whether some run passes within `r` of `p`: the router removes it.
    fn cut(runs: &[Vec<P2>], p: P2, r: f64) -> bool {
        runs.iter().any(|run| run.windows(2).any(|w| to_segment(p, w[0], w[1]) <= r + 0.02))
    }

    #[test]
    fn a_raised_shape_is_cleared_round_and_never_cut_into() {
        let mouth = boxed(0.0, 0.0, 100.0, 60.0);
        // a notched shape, its notch wide enough for the router, and a diamond
        let l = vec![[10.0, 10.0], [50.0, 10.0], [50.0, 20.0], [25.0, 20.0], [25.0, 50.0], [10.0, 50.0]];
        let diamond = vec![[75.0, 10.0], [90.0, 30.0], [75.0, 50.0], [60.0, 30.0]];
        let islands = vec![l, diamond];
        let r = 2.0;
        let out = runs(&mouth, &islands, r, 1.6, true);
        for ring in islands.iter().chain([&mouth]) {
            assert!(nearest(&out, ring) >= r - 0.02, "{}", nearest(&out, ring));
        }
        // every point of the floor a router can reach is cut
        let mut y = 0.25;
        while y < 60.0 {
            let mut x = 0.25;
            while x < 100.0 {
                let p = [x, y];
                let open = !islands.iter().any(|i| inside(p, i));
                let room = islands.iter().chain([&mouth]).all(|ring| edges(ring).all(|(a, b)| to_segment(p, a, b) > 1.0));
                // corners of the pocket and inside corners stay round
                let corner = islands.iter().chain([&mouth]).any(|ring| ring.iter().any(|&c| dist(c, p) < 2.0 * r));
                if open && room && !corner {
                    assert!(cut(&out, p, r), "floor left at {p:?}");
                }
                x += 0.7;
            }
            y += 0.7;
        }
        assert!(!pinched(&mouth, &islands, 4.0));
    }

    #[test]
    fn a_big_router_clears_and_the_small_one_finishes() {
        let mouth = boxed(0.0, 0.0, 300.0, 200.0);
        // two letters 8 apart, too near for the big router, wide enough for the small one
        let islands = vec![boxed(100.0, 70.0, 140.0, 130.0), boxed(148.0, 70.0, 190.0, 130.0)];
        let (big, small) = (12.7, 6.35);
        let open = |_: f64| mouth.clone();
        let out = staged(&open, &islands, &[big, small], 0.4);
        assert_eq!(out.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1]);
        for ring in islands.iter().chain([&mouth]) {
            assert!(nearest(&out[0].1, ring) >= big / 2.0 + LEAVE - 0.02 && nearest(&out[1].1, ring) >= small / 2.0 - 0.02);
        }
        // together they clear what the small one alone does, and in far less of its own travel
        let alone = runs(&mouth, &islands, small / 2.0, small * 0.4, true);
        let mut y = 0.35;
        while y < 200.0 {
            let mut x = 0.35;
            while x < 300.0 {
                let p = [x, y];
                if cut(&alone, p, small / 2.0 - 0.1) {
                    assert!(cut(&out[0].1, p, big / 2.0) || cut(&out[1].1, p, small / 2.0), "floor left at {p:?}");
                }
                x += 1.3;
            }
            y += 1.3;
        }
        let long = |runs: &[Vec<P2>]| -> f64 { runs.iter().flat_map(|r| r.windows(2)).map(|w| dist(w[0], w[1])).sum() };
        assert!(long(&out[1].1) < long(&alone) / 4.0, "{} of {}", long(&out[1].1), long(&alone));
        // one router: as before; none that fits: nothing
        assert_eq!(staged(&open, &islands, &[small], 0.4)[0].1, alone);
        assert!(staged(&open, &islands, &[400.0], 0.4).is_empty());
    }

    #[test]
    fn a_gap_narrower_than_the_router_is_left_standing() {
        let mouth = boxed(0.0, 0.0, 60.0, 30.0);
        let islands = vec![boxed(10.0, 10.0, 28.0, 20.0), boxed(31.0, 10.0, 50.0, 20.0)];
        let out = runs(&mouth, &islands, 3.0, 2.4, true);
        assert!(!cut(&out, [29.5, 15.0], 3.0));
        assert!(pinched(&mouth, &islands, 6.0));
        for ring in &islands {
            assert!(nearest(&out, ring) >= 2.98);
        }
    }
}
