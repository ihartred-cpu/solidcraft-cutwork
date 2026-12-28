//! Miterfolds: boards that meet at a mitre in the design (a waterfall end, a boxed post) laid out
//! as one flat blank with fold lines, so they nest and are cut as one piece and the shop folds
//! them up. Off unless the form's **Fold mitered boards** is on.
//!
//! Two laid boards are joined when both edges of their mitred faces, the outside line and the
//! inside line, lie on each other in the design, and they are one material and one thickness. The
//! blank lies inside face up, as each mitred board already does (`geom::auto_flip`), and is as big
//! as the outside faces. A box has one joint more than can be folded: the shortest is left open,
//! its two edges still mitred. A joint that would make the blank too big for the sheet, run into
//! itself or turn the grain is left open too, so those boards stay separate mitred parts.

use crate::cix::{dist_to_segment, segments_cross};
use crate::geom::{self, area2, dot, round3, sub, P2, P3};
use crate::nest::Sheet;
use crate::role;
use serde_json::{json, Value};

/// How far apart, mm, two mitred edges may be in the design and still be one joint.
const MEET: f64 = 0.2;
/// The least length of a joint, mm.
const SHORTEST: f64 = 5.0;
/// Points and lines of a blank this near each other are the same, mm.
const SAME: f64 = 0.05;

/// The form's miterfold settings.
#[derive(Debug, Clone)]
pub struct Settings {
    /// What is left uncut under a fold line, mm.
    pub left: f64,
    /// What cuts the folds: `v-bit`, `folding-head`, `saw-and-folding-head`, `saw`, or `mark`, only drawn for the shop to program.
    pub cut: &'static str,
    /// The sheet a blank must fit; `None` when nothing is nested.
    pub sheet: Option<Sheet>,
    /// The router that cuts the outline: boards of a blank nearer than this could not be parted.
    pub router: f64,
}

impl Settings {
    /// From the form; `None` when miterfolds are off.
    pub fn from_params(p: &Value, sheet: Option<Sheet>, router: f64) -> Result<Option<Settings>, String> {
        if p["miterfold"].as_bool() != Some(true) {
            return Ok(None);
        }
        let left = p["miterfold_left"].as_f64().unwrap_or(0.1);
        if !(0.0..=3.0).contains(&left) {
            return Err("Material left under folds must be 0 to 3 mm".into());
        }
        let cut = match p["miterfold_cut"].as_str().unwrap_or("mark") {
            "mark" | "" => "mark",
            "v-bit" => "v-bit",
            "folding-head" => "folding-head",
            "saw-and-folding-head" => "saw-and-folding-head",
            "saw" => "saw",
            other => return Err(format!("unknown fold cut `{other}`: mark, v-bit, folding-head, saw-and-folding-head or saw")),
        };
        // each way of cutting has its own figure: what the shop's own programs leave on 19 mm board
        let own = |key: &str, or: f64, title: &str| {
            p[key].as_f64().filter(|l| (0.0..=3.0).contains(l)).or(p[key].is_null().then_some(or))
                .ok_or_else(|| format!("{title} stops above bottom must be 0 to 3 mm"))
        };
        let left = match cut {
            "folding-head" => own("miterfold_head_left", 0.1, "Folding head")?,
            "saw-and-folding-head" => own("miterfold_saw_left", 0.1, "Folding head")?,
            "saw" => own("miterfold_saw_only_left", 0.2, "Tilting saw")?,
            _ => left,
        };
        Ok(Some(Settings { left, cut, sheet, router }))
    }
}

/// Where a laid board stands in the design: a panel point (x, y, z) is at `o + x·ex + y·ey - z·up`.
#[derive(Debug, Clone, Copy)]
pub struct Stand {
    o: P3,
    ex: P3,
    ey: P3,
    up: P3,
}

fn add(a: P3, b: P3, k: f64) -> P3 {
    [0, 1, 2].map(|i| a[i] + b[i] * k)
}

/// The one of a body's placings that lays its mesh on its own box, `None` when there is none, or
/// two that turn the board differently (a pasted board half round looks the same from its box).
fn own_place(places: Option<&Vec<(role::Turn, P3)>>, pts: &[P3], own: Option<(P3, P3)>) -> Option<(role::Turn, P3)> {
    const ONE: role::Turn = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let (lo, hi) = own?;
    let still = vec![(ONE, [0.0; 3])];
    let all = places.filter(|p| !p.is_empty()).unwrap_or(&still);
    let lands = |(r, t): &(role::Turn, P3)| {
        let (mut a, mut b) = ([f64::MAX; 3], [f64::MIN; 3]);
        for &p in pts {
            let q = role::turned(r, p);
            for i in 0..3 {
                a[i] = a[i].min(q[i] + t[i]);
                b[i] = b[i].max(q[i] + t[i]);
            }
        }
        (0..3).all(|i| (a[i] - lo[i]).abs() < 1.0 && (b[i] - hi[i]).abs() < 1.0)
    };
    let fits: Vec<&(role::Turn, P3)> = all.iter().filter(|p| lands(p)).collect();
    let first = *fits.first()?;
    let same = |p: &(role::Turn, P3)| (0..3).all(|i| (0..3).all(|j| (p.0[i][j] - first.0[i][j]).abs() < 1e-6) && (p.1[i] - first.1[i]).abs() < 0.01);
    fits.iter().all(|p| same(p)).then_some(*first)
}

/// Where `laid` stands in the design, from its body's placings and its own box. `None` when that
/// cannot be told, or the board reaches past its outline (both ends slanted the same way), whose
/// panel coordinates do not start at its box.
pub fn stand(mesh: &Value, laid: &geom::Laid, places: Option<&Vec<(role::Turn, P3)>>, own: Option<(P3, P3)>) -> Option<Stand> {
    let pts = geom::points(mesh);
    let (turn, shift) = own_place(places, &pts, own)?;
    let span = |a: P3| pts.iter().map(|&p| dot(a, p)).fold((f64::MAX, f64::MIN), |(l, h), x| (l.min(x), h.max(x)));
    let ((x0, x1), (y0, y1)) = (span(laid.x_axis), span(laid.y_axis));
    if (x1 - x0 - laid.flat.size[0]).abs() > SAME || (y1 - y0 - laid.flat.size[1]).abs() > SAME {
        return None;
    }
    let top = span(laid.up).1;
    let mesh_o = add(add(laid.x_axis.map(|c| c * x0), laid.y_axis, y0), laid.up, top);
    Some(Stand {
        o: add(role::turned(&turn, mesh_o), shift, 1.0),
        ex: role::turned(&turn, laid.x_axis),
        ey: role::turned(&turn, laid.y_axis),
        up: role::turned(&turn, laid.up),
    })
}

/// A turn about z then a shift, in the flat: from a board's panel coordinates to its blank's.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lay {
    c: f64,
    s: f64,
    at: P2,
}

const STILL: Lay = Lay { c: 1.0, s: 0.0, at: [0.0, 0.0] };

impl Lay {
    fn dir(&self, p: P2) -> P2 {
        [p[0] * self.c - p[1] * self.s, p[0] * self.s + p[1] * self.c]
    }
    fn map(&self, p: P2) -> P2 {
        let q = self.dir(p);
        [q[0] + self.at[0], q[1] + self.at[1]]
    }
    /// This, then `next`.
    fn then(&self, next: &Lay) -> Lay {
        Lay { c: next.c * self.c - next.s * self.s, s: next.s * self.c + next.c * self.s, at: next.map(self.at) }
    }
    fn undo(&self) -> Lay {
        let back = Lay { c: self.c, s: -self.s, at: [0.0; 2] };
        let at = back.dir(self.at);
        Lay { at: [-at[0], -at[1]], ..back }
    }
}

fn p2(v: &Value) -> Option<P2> {
    Some([v[0].as_f64()?, v[1].as_f64()?])
}

fn p3(v: &Value) -> Option<P3> {
    Some([v[0].as_f64()?, v[1].as_f64()?, v[2].as_f64()?])
}

fn ring(v: &Value) -> Vec<P2> {
    v.as_array().into_iter().flatten().filter_map(p2).collect()
}

/// One mitred edge of a board: its outside line and inside line, in the panel and in the design.
struct Edge {
    board: usize,
    /// Which of the panel's `ops` it is.
    op: usize,
    /// Its outside (long) line faces down, so its V can be cut from above.
    down: bool,
    long: [P2; 2],
    world_long: [P3; 2],
    world_short: [P3; 2],
    /// Between the bevel and the board's square edge, degrees.
    slant: f64,
}

/// Two edges that meet.
struct Joint {
    a: usize,
    b: usize,
    /// How long they lie on each other, mm.
    length: f64,
    /// Lays board b's panel beside board a's, in a's coordinates.
    beside: Lay,
    /// How far the boards turn at the fold, degrees.
    angle: f64,
}

fn line_distance(p: P3, l: [P3; 2]) -> f64 {
    let d = sub(l[1], l[0]);
    let w = sub(p, l[0]);
    let off = add(w, d, -dot(w, d) / dot(d, d));
    dot(off, off).sqrt()
}

fn edges_of(board: usize, panel: &Value, st: &Stand) -> Vec<Edge> {
    let world = |p: P3| add(add(add(st.o, st.ex, p[0]), st.ey, p[1]), st.up, -p[2]);
    let mut out = Vec::new();
    for (k, op) in panel["ops"].as_array().into_iter().flatten().enumerate().filter(|(_, o)| o["kind"] == "bevel") {
        let l: Vec<P3> = op["outline"].as_array().into_iter().flatten().filter_map(p3).collect();
        let Ok([a, b, c, d]) = <[P3; 4]>::try_from(l) else { continue };
        let long = [[a[0], a[1]], [b[0], b[1]]];
        // the inside line's distance from the outside one, seen from above
        let e = [long[1][0] - long[0][0], long[1][1] - long[0][1]];
        let n = (e[0] * e[0] + e[1] * e[1]).sqrt();
        let t = panel["thickness"].as_f64().unwrap_or(0.0);
        if n < SHORTEST || t <= 0.0 {
            continue;
        }
        let in_by = ((d[0] - a[0]) * e[1] - (d[1] - a[1]) * e[0]).abs() / n;
        out.push(Edge {
            board, op: k, down: op["face"] == "back", long,
            world_long: [world(a), world(b)], world_short: [world(d), world(c)],
            slant: in_by.atan2(t).to_degrees(),
        });
    }
    out
}

/// The joint two edges make, or `None` when they do not meet.
fn joint(ia: usize, ib: usize, edges: &[Edge]) -> Option<Joint> {
    let (a, b) = (&edges[ia], &edges[ib]);
    let on = |p: [P3; 2], l: [P3; 2]| p.iter().all(|&q| line_distance(q, l) < MEET);
    if !on(b.world_long, a.world_long) || !on(b.world_short, a.world_short) {
        return None;
    }
    // how far along a's line each end of b's is
    let d = sub(a.world_long[1], a.world_long[0]);
    let n = dot(d, d).sqrt();
    let d = d.map(|c| c / n);
    let at = b.world_long.map(|p| dot(sub(p, a.world_long[0]), d));
    let length = at[0].max(at[1]).min(n) - at[0].min(at[1]).max(0.0);
    if length < SHORTEST {
        return None;
    }
    let unit = |l: [P2; 2]| {
        let e = [l[1][0] - l[0][0], l[1][1] - l[0][1]];
        let n = (e[0] * e[0] + e[1] * e[1]).sqrt();
        [e[0] / n, e[1] / n]
    };
    let ua = unit(a.long);
    let ub = unit(b.long).map(|c| if at[1] > at[0] { c } else { -c });
    // turns b's edge onto a's, then slides its first end to where it is along a's line
    let (c, s) = (ub[0] * ua[0] + ub[1] * ua[1], ub[0] * ua[1] - ub[1] * ua[0]);
    let turn = Lay { c, s, at: [0.0; 2] };
    let from = turn.map(b.long[0]);
    let to = [a.long[0][0] + ua[0] * at[0], a.long[0][1] + ua[1] * at[0]];
    Some(Joint { a: ia, b: ib, length, beside: Lay { at: [to[0] - from[0], to[1] - from[1]], ..turn }, angle: a.slant + b.slant })
}

fn turned_ring(r: &[P2], l: &Lay) -> Vec<P2> {
    r.iter().map(|&p| l.map(p)).collect()
}

/// Whether `p` is inside `poly` and clear of its edge.
fn well_inside(p: P2, poly: &[P2]) -> bool {
    let n = poly.len();
    let mut c = false;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if dist_to_segment(p, [a, b]) < SAME {
            return false;
        }
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            c = !c;
        }
    }
    c
}

/// Whether two outlines cover the same place (touching along their edges is no overlap).
fn overlap(p: &[P2], q: &[P2]) -> bool {
    let sides = |r: &[P2]| -> Vec<[P2; 2]> { (0..r.len()).map(|i| [r[i], r[(i + 1) % r.len()]]).collect() };
    let (sp, sq) = (sides(p), sides(q));
    let off = |s: &[P2; 2], t: &[P2; 2]| s.iter().all(|&a| dist_to_segment(a, *t) > SAME) && t.iter().all(|&a| dist_to_segment(a, *s) > SAME);
    if sp.iter().any(|s| sq.iter().any(|t| segments_cross(*s, *t) && off(s, t))) {
        return true;
    }
    let mids = |r: &[P2], s: &[[P2; 2]]| -> Vec<P2> {
        r.iter().copied().chain(s.iter().map(|e| [(e[0][0] + e[1][0]) / 2.0, (e[0][1] + e[1][1]) / 2.0])).collect()
    };
    // and a step in from the middle of each side, for outlines that match corner for corner
    let steps = |s: &[[P2; 2]]| -> Vec<P2> {
        s.iter()
            .filter_map(|e| {
                let d = [e[1][0] - e[0][0], e[1][1] - e[0][1]];
                let n = (d[0] * d[0] + d[1] * d[1]).sqrt();
                (n > 1.0).then(|| [(e[0][0] + e[1][0]) / 2.0 - d[1] / n * 0.3, (e[0][1] + e[1][1]) / 2.0 + d[0] / n * 0.3])
            })
            .collect()
    };
    mids(p, &sp).iter().any(|&a| well_inside(a, q))
        || mids(q, &sq).iter().any(|&a| well_inside(a, p))
        || steps(&sp).iter().any(|&a| well_inside(a, q) && well_inside(a, p))
}

/// Whether two boards that are not folded to each other lie too near to be cut apart: nearer than
/// the router is wide, but for corners that only touch.
fn too_near(p: &[P2], q: &[P2], router: f64) -> bool {
    let sides = |r: &[P2]| -> Vec<[P2; 2]> { (0..r.len()).map(|i| [r[i], r[(i + 1) % r.len()]]).collect() };
    let (sp, sq) = (sides(p), sides(q));
    let near = |a: P2, s: &[[P2; 2]]| s.iter().map(|e| dist_to_segment(a, *e)).fold(f64::MAX, f64::min);
    let least = p.iter().map(|&a| near(a, &sq)).chain(q.iter().map(|&a| near(a, &sp))).fold(f64::MAX, f64::min);
    if least > SAME {
        return least < router - 0.01;
    }
    // they touch: along a line is too near, at a corner is not
    let along = |s: &[P2; 2], t: &[P2; 2]| {
        let d = [s[1][0] - s[0][0], s[1][1] - s[0][1]];
        let n = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if n < 1.0 {
            return false;
        }
        let on = |a: P2| ((a[0] - s[0][0]) * d[1] - (a[1] - s[0][1]) * d[0]).abs() / n < SAME;
        let at = t.map(|a| ((a[0] - s[0][0]) * d[0] + (a[1] - s[0][1]) * d[1]) / n);
        t.iter().all(|&a| on(a)) && at[0].max(at[1]).min(n) - at[0].min(at[1]).max(0.0) > 1.0
    };
    sp.iter().any(|s| sq.iter().any(|t| along(s, t)))
}

/// The outlines of boards laid side by side as one: where a side of one runs back along a side of
/// another, both go. Rings come back counter-clockwise round the boards, clockwise round what they
/// leave open; `None` when they do not close.
fn merged(rings: &[(usize, Vec<P2>)]) -> Option<Vec<Vec<P2>>> {
    // one name for points that are the same
    let mut points: Vec<P2> = Vec::new();
    let mut id = |p: P2| -> usize {
        let same = |q: &P2| (p[0] - q[0]).abs() < SAME && (p[1] - q[1]).abs() < SAME;
        points.iter().position(same).unwrap_or_else(|| {
            points.push(p);
            points.len() - 1
        })
    };
    let mut sides: Vec<(usize, usize, usize)> = Vec::new();
    for (who, r) in rings {
        let ids: Vec<usize> = r.iter().map(|&p| id(p)).collect();
        sides.extend((0..ids.len()).map(|i| (*who, ids[i], ids[(i + 1) % ids.len()])).filter(|s| s.1 != s.2));
    }
    // split each side at every point that lies on it, so shared stretches match end for end
    let mut split: Vec<(usize, usize, usize)> = Vec::new();
    for &(who, a, b) in &sides {
        let (p, q) = (points[a], points[b]);
        let d = [q[0] - p[0], q[1] - p[1]];
        let along = |r: P2| (r[0] - p[0]) * d[0] + (r[1] - p[1]) * d[1];
        let mut on: Vec<usize> = (0..points.len()).filter(|&i| i != a && i != b && dist_to_segment(points[i], [p, q]) < SAME).collect();
        on.sort_by(|&i, &j| along(points[i]).total_cmp(&along(points[j])));
        let chain: Vec<usize> = std::iter::once(a).chain(on).chain(std::iter::once(b)).collect();
        split.extend(chain.windows(2).map(|w| (who, w[0], w[1])));
    }
    let mut left: Vec<(usize, usize)> = Vec::new();
    let mut gone = vec![false; split.len()];
    for i in 0..split.len() {
        if gone[i] {
            continue;
        }
        let (who, a, b) = split[i];
        if let Some(j) = (i + 1..split.len()).find(|&j| !gone[j] && split[j].0 != who && (split[j].1, split[j].2) == (b, a)) {
            gone[j] = true;
        } else {
            left.push((a, b));
        }
    }
    let mut out = Vec::new();
    while let Some((start, mut at)) = left.pop() {
        let (mut ids, mut from) = (vec![start], start);
        while at != start {
            ids.push(at);
            let back = [points[from][0] - points[at][0], points[from][1] - points[at][1]];
            // where rings touch, the side that turns back most to the left keeps them apart
            let turn = |k: usize| {
                let d = [points[k][0] - points[at][0], points[k][1] - points[at][1]];
                let a = (back[0] * d[1] - back[1] * d[0]).atan2(back[0] * d[0] + back[1] * d[1]);
                if a <= 0.0 { a + 2.0 * std::f64::consts::PI } else { a }
            };
            let next = (0..left.len()).filter(|&i| left[i].0 == at).max_by(|&i, &j| turn(left[i].1).total_cmp(&turn(left[j].1)))?;
            from = at;
            at = left.swap_remove(next).1;
        }
        // the corners only
        let mut r: Vec<P2> = ids.into_iter().map(|i| points[i]).collect();
        let mut i = 0;
        while r.len() > 3 && i < r.len() {
            let n = r.len();
            if dist_to_segment(r[i], [r[(i + n - 1) % n], r[(i + 1) % n]]) < 0.005 {
                r.remove(i);
                i = i.saturating_sub(1);
            } else {
                i += 1;
            }
        }
        if area2(&r).abs() > 0.01 {
            out.push(r);
        }
    }
    Some(out)
}

/// Whether the board's grain is only a guess (it is in no cabinet the naming rules know): it then
/// follows the boards it folds to.
fn grain_is_a_guess(panel: &Value) -> bool {
    panel["no_turn"] != true || panel["banding"]["part"].is_null() || panel["grain"].is_null()
}

/// The board's grain direction in its panel.
fn grain_dir(panel: &Value) -> P2 {
    if panel["grain"] == "y" { [0.0, 1.0] } else { [1.0, 0.0] }
}

/// The boards folded into one piece so far: each with where it lies in the first one's coordinates.
type Blank = Vec<(usize, Lay)>;

/// The blank's grain, as a direction in its own coordinates: a known one, else its biggest board's.
fn blank_grain(blank: &Blank, panels: &[Value]) -> P2 {
    let area = |i: usize| area2(&ring(&panels[i]["outline"])).abs();
    let known = blank.iter().find(|(i, _)| !grain_is_a_guess(&panels[*i]));
    let by = known.or_else(|| blank.iter().max_by(|a, b| area(a.0).total_cmp(&area(b.0))));
    by.map_or([1.0, 0.0], |(i, l)| l.dir(grain_dir(&panels[*i])))
}

/// Why two blanks cannot be one, or `None` when they can.
fn refuses(one: &Blank, two: &Blank, folded: (usize, usize), panels: &[Value], set: &Settings) -> Option<String> {
    let known = |b: &Blank| -> Vec<P2> {
        b.iter().filter(|(i, _)| !grain_is_a_guess(&panels[*i])).map(|(i, l)| l.dir(grain_dir(&panels[*i]))).collect()
    };
    let dirs: Vec<P2> = known(one).into_iter().chain(known(two)).collect();
    if dirs.iter().any(|d| (d[0] * dirs[0][1] - d[1] * dirs[0][0]).abs() > 0.02) {
        return Some("their grain does not run the same way across the fold".into());
    }
    let shape = |(i, l): &(usize, Lay)| (*i, turned_ring(&ring(&panels[*i]["outline"]), l));
    let (p, q): (Vec<_>, Vec<_>) = (one.iter().map(shape).collect(), two.iter().map(shape).collect());
    for (i, a) in &p {
        for (j, b) in &q {
            if overlap(a, b) {
                return Some("laid flat as one piece they would overlap".into());
            }
            if (*i, *j) != folded && (*j, *i) != folded && too_near(a, b, set.router) {
                return Some("laid flat as one piece, two of the boards would be too close for the router to cut apart".into());
            }
        }
    }
    let sheet = set.sheet.as_ref()?;
    let both: Blank = one.iter().chain(two).copied().collect();
    let g = blank_grain(&both, panels);
    let reach = |d: P2| {
        let at = p.iter().chain(&q).flat_map(|(_, r)| r).map(|c| c[0] * d[0] + c[1] * d[1]);
        at.fold((f64::MAX, f64::MIN), |(l, h), x| (l.min(x), h.max(x)))
    };
    let (along, across) = (reach(g), reach([-g[1], g[0]]));
    let (along, across) = (along.1 - along.0, across.1 - across.0);
    let (l, w) = (sheet.length - 2.0 * sheet.margin + 1e-6, sheet.width - 2.0 * sheet.margin + 1e-6);
    let locked = both.iter().any(|(i, _)| panels[*i]["no_turn"] == true);
    if (along <= l && across <= w) || (!locked && across <= l && along <= w) {
        return None;
    }
    Some(format!(
        "as one piece they are {} x {} mm, more than the sheet's {} x {} mm inside its edge trim",
        round1(along), round1(across), round1(l), round1(w)
    ))
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// What `join` made: the panels, the blanks in place of the boards folded into them, and what to say.
pub struct Joined {
    pub panels: Vec<Value>,
    pub notes: Vec<String>,
    pub blanks: usize,
}

/// Folds what meets at a mitre into blanks. `stands` says where each of `panels` stands in the
/// design; a board with none, a kerfed one or a SlabLabs slice is left as it is.
pub fn join(panels: Vec<Value>, stands: &[Option<Stand>], set: &Settings) -> Joined {
    let name = |i: usize| panels[i]["name"].as_str().unwrap_or("?").to_string();
    let mut notes: Vec<String> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    for (i, p) in panels.iter().enumerate() {
        let mitred = p["ops"].as_array().into_iter().flatten().any(|o| o["kind"] == "bevel");
        if !mitred || p["kerf"].is_object() || p["slablabs"] == true {
            continue;
        }
        match &stands[i] {
            Some(st) => edges.extend(edges_of(i, p, st)),
            None => notes.push(format!("{}: mitred, but where it stands in the design could not be told, so it is not folded to its neighbours", name(i))),
        }
    }
    let mut joints: Vec<Joint> = Vec::new();
    for a in 0..edges.len() {
        for b in a + 1..edges.len() {
            if edges[a].board != edges[b].board {
                joints.extend(joint(a, b, &edges));
            }
        }
    }
    // the longest first, so a box opens at its shortest corner
    joints.sort_by(|p, q| q.length.total_cmp(&p.length));
    let mut blanks: Vec<Blank> = (0..panels.len()).map(|i| vec![(i, STILL)]).collect();
    let mut folds: Vec<&Joint> = Vec::new();
    for j in &joints {
        let (ea, eb) = (&edges[j.a], &edges[j.b]);
        let (pa, pb) = (&panels[ea.board], &panels[eb.board]);
        let home = |b: usize| blanks.iter().position(|k| k.iter().any(|m| m.0 == b)).unwrap();
        let (ha, hb) = (home(ea.board), home(eb.board));
        let lay_of = |h: usize, b: usize| blanks[h].iter().find(|m| m.0 == b).unwrap().1;
        let (n1, n2) = (name(ea.board), name(eb.board));
        let thick = |p: &Value| p["thickness"].as_f64().unwrap_or(0.0);
        let why = if pa["material"] != pb["material"] {
            Some("they are not the same material".to_string())
        } else if (thick(pa) - thick(pb)).abs() > 0.05 {
            Some("they are not the same thickness".to_string())
        } else if !ea.down || !eb.down {
            Some("the fold opens to the side that lies down, so its V cannot be cut from above".to_string())
        } else if ha == hb {
            notes.push(format!("{n1} and {n2}: the corner where the miterfold closes, left open: both edges stay mitred"));
            continue;
        } else {
            None
        };
        // b's blank in a's coordinates: undo b's place in it, lay b beside a, then a's place
        let onto = lay_of(hb, eb.board).undo().then(&j.beside).then(&lay_of(ha, ea.board));
        let moved: Blank = if ha == hb { Vec::new() } else { blanks[hb].iter().map(|(i, l)| (*i, l.then(&onto))).collect() };
        match why.or_else(|| refuses(&blanks[ha], &moved, (ea.board, eb.board), &panels, set)) {
            Some(why) => notes.push(format!("{n1} and {n2} meet at a mitre but are cut as separate mitred parts: {why}")),
            None => {
                blanks[ha].extend(moved);
                blanks.remove(hb);
                folds.push(j);
            }
        }
    }
    let (mut out, mut made) = (Vec::new(), 0);
    let mut taken: Vec<bool> = vec![false; panels.len()];
    let mut whole: Vec<(usize, Value)> = Vec::new();
    for blank in blanks.iter().filter(|b| b.len() > 1) {
        match piece(blank, &folds, &edges, &panels, set) {
            Some(v) => {
                made += 1;
                blank.iter().for_each(|m| taken[m.0] = true);
                whole.push((blank.iter().map(|m| m.0).min().unwrap(), v));
            }
            None => {
                let names: Vec<String> = blank.iter().map(|m| name(m.0)).collect();
                notes.push(format!("{} meet at mitres, but their outline as one piece does not close: cut as separate mitred parts", names.join(", ")));
            }
        }
    }
    for (i, p) in panels.iter().enumerate() {
        if let Some(k) = whole.iter().position(|w| w.0 == i) {
            out.push(whole.swap_remove(k).1);
        }
        if !taken[i] {
            out.push(p.clone());
        }
    }
    if made > 0 {
        notes.push(format!(
            "{made} miterfold{} laid flat as one piece, inside face up, as big as the outside faces: fold a scrap of the same board before a real one",
            if made == 1 { "" } else { "s" }
        ));
    }
    Joined { panels: out, notes, blanks: made }
}

/// One blank as a laid panel: its boards' outlines as one, their cuts where they land, and a `fold`
/// op along each fold line. `None` when the outline does not close.
fn piece(blank: &Blank, folds: &[&Joint], edges: &[Edge], panels: &[Value], set: &Settings) -> Option<Value> {
    let within = |b: usize| blank.iter().any(|m| m.0 == b);
    let folds: Vec<&&Joint> = folds.iter().filter(|j| within(edges[j.a].board)).collect();
    let area = |i: usize| area2(&ring(&panels[i]["outline"])).abs();
    // named and turned as its biggest board
    let base = blank.iter().max_by(|a, b| area(a.0).total_cmp(&area(b.0)))?;
    let first = base.1.undo();
    let rings_at = |by: &Lay| -> Vec<(usize, Vec<P2>)> {
        let mut r = Vec::new();
        for (i, l) in blank {
            let l = l.then(by);
            r.push((*i, turned_ring(&ring(&panels[*i]["outline"]), &l)));
            r.extend(panels[*i]["holes"].as_array().into_iter().flatten().map(|h| (*i, turned_ring(&ring(h), &l))));
        }
        r
    };
    let reach = |r: &[(usize, Vec<P2>)], k: usize| {
        r.iter().flat_map(|(_, p)| p).fold((f64::MAX, f64::MIN), |(l, h), q| (l.min(q[k]), h.max(q[k])))
    };
    // its long side along x, its corner at (0, 0)
    let r = rings_at(&first);
    let (x, y) = (reach(&r, 0), reach(&r, 1));
    let turn = if y.1 - y.0 > x.1 - x.0 + 1e-6 { first.then(&Lay { c: 0.0, s: -1.0, at: [0.0; 2] }) } else { first };
    let r = rings_at(&turn);
    let (x, y) = (reach(&r, 0), reach(&r, 1));
    let by = turn.then(&Lay { at: [-x.0, -y.0], ..STILL });
    let r3 = |p: P2| p.map(round3);
    let mut found = merged(&rings_at(&by))?;
    let k = (0..found.len()).max_by(|&a, &b| area2(&found[a]).total_cmp(&area2(&found[b])))?;
    let outline = found.swap_remove(k);
    // a second piece beside the first is no blank
    if area2(&outline) <= 0.0 || found.iter().any(|h| area2(h) > 0.0) {
        return None;
    }
    let base_panel = &panels[base.0];
    let t = base_panel["thickness"].as_f64()?;
    let grain = by.dir(blank_grain(blank, panels));
    if grain[0].abs().max(grain[1].abs()) < 0.9998 {
        return None;
    }

    let mut ops: Vec<Value> = Vec::new();
    let mut lines: Vec<([P2; 2], f64)> = Vec::new();
    let used = |board: usize, op: usize| folds.iter().any(|j| [j.a, j.b].iter().any(|&e| (edges[e].board, edges[e].op) == (board, op)));
    let mut members: Vec<Value> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for (i, l) in blank {
        let p = &panels[*i];
        let l = l.then(&by);
        for (k, op) in p["ops"].as_array().into_iter().flatten().enumerate() {
            if used(*i, k) {
                continue;
            }
            let mut op = op.clone();
            let place = |v: &Value| p3(v).map(|q| { let m = l.map([q[0], q[1]]); json!([round3(m[0]), round3(m[1]), q[2]]) });
            op["center"] = place(&op["center"])?;
            if let Some(o) = op["outline"].as_array() {
                op["outline"] = json!(o.iter().map(place).collect::<Option<Vec<Value>>>()?);
            }
            if let Some(rings) = op["islands"].as_array() {
                let moved: Option<Vec<Vec<Value>>> =
                    rings.iter().map(|r| r.as_array().into_iter().flatten().map(place).collect()).collect();
                op["islands"] = json!(moved?);
            }
            let a = p3(&op["axis"])?;
            let d = l.dir([a[0], a[1]]);
            op["axis"] = json!([round3(d[0]), round3(d[1]), a[2]]);
            ops.push(op);
        }
        let who = p["name"].as_str().unwrap_or("?");
        for w in p["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            // said of every mitred board; the blank says it once
            if w != geom::MITRE_DOWN {
                warnings.push(format!("{who}: {w}"));
            }
        }
        members.push(json!({
            "name": who, "definition": p["definition"], "frame": p["frame"], "place": p["place"], "size": p["size"],
            "banding": p["banding"], "turn": [l.c, l.s], "at": l.at,
        }));
    }
    // a line runs as far as either board's edge does: past the other's end it only cuts waste.
    // Pieces of one line (two boards folded to one edge) are one line.
    for j in &folds {
        for e in [j.a, j.b] {
            let e = &edges[e];
            let l = blank.iter().find(|m| m.0 == e.board)?.1.then(&by);
            let seg = e.long.map(|p| l.map(p));
            match lines.iter_mut().find(|(s, a)| (a - j.angle).abs() < 0.5 && joins(*s, seg)) {
                Some((s, _)) => *s = farthest(*s, seg),
                None => lines.push((seg, j.angle)),
            }
        }
    }
    // each the same way round, in order across the blank
    for (s, _) in &mut lines {
        if (s[0][0] + s[0][1]) > (s[1][0] + s[1][1]) {
            s.swap(0, 1);
        }
    }
    lines.sort_by(|a, b| {
        let flat = |s: &[P2; 2]| (s[1][1] - s[0][1]).abs() > (s[1][0] - s[0][0]).abs();
        let at = |s: &[P2; 2]| if flat(s) { s[0][0] } else { s[0][1] };
        (flat(&a.0), at(&a.0)).partial_cmp(&(flat(&b.0), at(&b.0))).unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut fold_json: Vec<Value> = Vec::new();
    for (k, (s, angle)) in lines.iter().enumerate() {
        let s = s.map(r3);
        let label = format!("F{}", k + 1);
        let depth = round3(t - set.left);
        ops.push(json!({
            "kind": "fold", "face": "ref", "label": label, "center": [round3((s[0][0] + s[1][0]) / 2.0), round3((s[0][1] + s[1][1]) / 2.0), 0.0],
            "outline": [[s[0][0], s[0][1], 0.0], [s[1][0], s[1][1], 0.0]], "angle": round1(*angle),
            "depth": depth, "through": false, "axis": [0.0, 0.0, 1.0], "cut": set.cut,
        }));
        fold_json.push(json!({"label": label, "from": s[0], "to": s[1], "angle": round1(*angle), "depth": depth}));
    }
    let names: Vec<&str> = members.iter().filter_map(|m| m["name"].as_str()).collect();
    let base_name = base_panel["name"].as_str().unwrap_or("?");
    Some(json!({
        "name": format!("{base_name} (miterfold of {})", blank.len()), "definition": Value::Null,
        "material": base_panel["material"], "thickness": t,
        "size": [round3(x.1 - x.0), round3(y.1 - y.0)],
        "outline": outline.iter().map(|&p| r3(p)).collect::<Vec<_>>(),
        "holes": found.iter().map(|h| h.iter().map(|&p| r3(p)).collect::<Vec<_>>()).collect::<Vec<_>>(),
        "flipped": false, "up_picked": false,
        "other_side_cuts": blank.iter().filter_map(|m| panels[m.0]["other_side_cuts"].as_u64()).sum::<u64>(),
        "grain": if grain[0].abs() > 0.5 { "x" } else { "y" },
        "no_turn": blank.iter().any(|m| panels[m.0]["no_turn"] == true),
        "banding": {"note": "a miterfold: each board's banding is with its boards"},
        "ops": ops, "warnings": warnings, "slots": Value::Null, "slablabs": false, "kerf": Value::Null,
        "fold": {"boards": names, "folds": fold_json, "left": set.left},
        "members": members, "frame": Value::Null, "place": Value::Null,
    }))
}

/// Whether two segments lie on one line and reach each other.
fn joins(s: [P2; 2], t: [P2; 2]) -> bool {
    let d = [s[1][0] - s[0][0], s[1][1] - s[0][1]];
    let n = (d[0] * d[0] + d[1] * d[1]).sqrt();
    let off = |p: P2| ((p[0] - s[0][0]) * d[1] - (p[1] - s[0][1]) * d[0]).abs() / n;
    let at = t.map(|p| ((p[0] - s[0][0]) * d[0] + (p[1] - s[0][1]) * d[1]) / n);
    t.iter().all(|&p| off(p) < 2.0 * MEET) && at[0].min(at[1]) <= n + SAME && at[0].max(at[1]) >= -SAME
}

/// The two ends farthest apart of two segments on one line.
fn farthest(s: [P2; 2], t: [P2; 2]) -> [P2; 2] {
    let all = [s[0], s[1], t[0], t[1]];
    let mut best = (0.0, s);
    for (i, &a) in all.iter().enumerate() {
        for &b in &all[i + 1..] {
            let d = (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);
            if d > best.0 {
                best = (d, [a, b]);
            }
        }
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A board in the design: its outside face's outline (counter-clockwise seen from outside,
    /// which looks along `n`), its mitred sides slanting in by `slant` degrees.
    struct Board {
        name: &'static str,
        o: P3,
        ex: P3,
        ey: P3,
        outline: Vec<P2>,
        mitred: Vec<usize>,
        slant: f64,
        material: &'static str,
        t: f64,
    }

    impl Board {
        fn new(name: &'static str, o: P3, ex: P3, ey: P3, outline: &[P2], mitred: &[usize]) -> Board {
            Board { name, o, ex, ey, outline: outline.to_vec(), mitred: mitred.to_vec(), slant: 45.0, material: "MDF", t: 19.0 }
        }

        fn mesh(&self) -> Value {
            let n = self.outline.len();
            let by = |i: usize| if self.mitred.contains(&i) { self.t * self.slant.to_radians().tan() } else { 0.0 };
            // the inside face's corners: where its two sides meet once moved in
            let inner: Vec<P2> = (0..n)
                .map(|i| {
                    let (a, b, c) = (self.outline[(i + n - 1) % n], self.outline[i], self.outline[(i + 1) % n]);
                    let unit = |p: P2, q: P2| { let l = (q[0] - p[0]).hypot(q[1] - p[1]); [(q[0] - p[0]) / l, (q[1] - p[1]) / l] };
                    let (u, v) = (unit(a, b), unit(b, c));
                    let cr = u[0] * v[1] - u[1] * v[0];
                    let (du, dv) = (by((i + n - 1) % n), by(i));
                    // b + s·u + r·v is du inside the first side and dv inside the second
                    [b[0] - u[0] * dv / cr + v[0] * du / cr, b[1] - u[1] * dv / cr + v[1] * du / cr]
                })
                .collect();
            let up = geom::cross(self.ex, self.ey);
            let at = |p: P2, z: f64| add(add(add(self.o, self.ex, p[0]), self.ey, p[1]), up, -z);
            let pos: Vec<P3> = self.outline.iter().map(|&p| at(p, 0.0)).chain(inner.iter().map(|&p| at(p, self.t))).collect();
            // the outline's own ears
            let (mut left, mut tris): (Vec<usize>, Vec<[usize; 3]>) = ((0..n).collect(), Vec::new());
            while left.len() > 2 {
                let m = left.len();
                let ear = (0..m)
                    .find(|&k| {
                        let (a, b, c) = (left[(k + m - 1) % m], left[k], left[(k + 1) % m]);
                        let t = [self.outline[a], self.outline[b], self.outline[c]];
                        area2(&t) > 0.0 && left.iter().all(|&q| [a, b, c].contains(&q) || !crate::floors::inside(self.outline[q], &t))
                    })
                    .unwrap();
                tris.push([left[(ear + m - 1) % m], left[ear], left[(ear + 1) % m]]);
                left.remove(ear);
            }
            let mut all = tris.clone();
            all.extend(tris.iter().map(|t| [t[0] + n, t[2] + n, t[1] + n]));
            for i in 0..n {
                let j = (i + 1) % n;
                all.push([i, i + n, j + n]);
                all.push([i, j + n, j]);
            }
            json!({"positions": pos, "triangles": all})
        }
    }

    const X: P3 = [1.0, 0.0, 0.0];
    const Y: P3 = [0.0, 1.0, 0.0];
    const Z: P3 = [0.0, 0.0, 1.0];

    fn neg(a: P3) -> P3 {
        a.map(|c| -c)
    }

    fn design(boards: Vec<Board>) -> impl FnMut(&str, Value) -> Result<Value, String> {
        move |cmd, args| match cmd {
            "inspect.measure" => Ok(json!({"bodies": boards.iter().map(|b| {
                let pts = geom::points(&b.mesh());
                let end = |f: fn(f64, f64) -> f64, s: f64| [0, 1, 2].map(|i| pts.iter().map(|p| p[i]).fold(s, f));
                json!({"name": b.name, "material": b.material, "bbox": {"min": end(f64::min, f64::MAX), "max": end(f64::max, f64::MIN)}})
            }).collect::<Vec<_>>()})),
            "model.mesh" => Ok(boards.iter().find(|b| args["body"] == b.name).unwrap().mesh()),
            "component.list" => Ok(Value::Null),
            other => Err(format!("unexpected {other}")),
        }
    }

    /// An end post standing up: 88.9 x 101.6 outside, 2254.25 tall, a full box for the bottom
    /// 330.2 and above that a front with a 38.1 return each side. Every edge the DXF folds or
    /// bevels is mitred.
    fn post() -> Vec<Board> {
        let (w, d, r, low, high) = (88.9, 101.6, 38.1, 330.2, 2254.25);
        vec![
            // seen from outside; y runs up the post
            Board::new("Post Front", [0.0; 3], X, Z, &[[0.0, 0.0], [w, 0.0], [w, high], [0.0, high]], &[1, 3]),
            Board::new("Post Side R", [w, 0.0, 0.0], Y, Z, &[[0.0, 0.0], [d, 0.0], [d, low], [r, low], [r, high], [0.0, high]], &[1, 3, 5]),
            Board::new("Post Side L", [0.0, d, 0.0], neg(Y), Z, &[[0.0, 0.0], [d, 0.0], [d, high], [d - r, high], [d - r, low], [0.0, low]], &[1, 3, 5]),
            Board::new("Post Back", [w, d, 0.0], neg(X), Z, &[[0.0, 0.0], [w, 0.0], [w, low], [0.0, low]], &[1, 3]),
        ]
    }

    fn form(more: Value) -> Value {
        let mut p = json!({"miterfold": true, "sheet_length": 2438.4, "sheet_width": 1219.2, "post": "biesse-cix", "worklist": "none",
                           "router_tool": "R1", "review": "critical_only"});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    }

    fn nest(boards: Vec<Board>, more: Value) -> Value {
        crate::execute("nest", &form(more), &mut design(boards)).unwrap()
    }

    fn files(boards: Vec<Board>, more: Value) -> Result<Vec<(String, String)>, String> {
        let mut out = Vec::new();
        crate::write_cix(&form(more), &mut design(boards), &mut |_| Ok(None), &mut |n, b| {
            out.push((n.to_string(), String::from_utf8_lossy(b).into_owned()));
            Ok(())
        })?;
        Ok(out)
    }

    fn file<'a>(f: &'a [(String, String)], end: &str) -> &'a str {
        &f.iter().find(|x| x.0.ends_with(end)).unwrap().1
    }

    fn notes(out: &Value) -> String {
        out["notes"].to_string()
    }

    #[test]
    fn the_end_post_unfolds_to_the_shops_own_blank() {
        let out = nest(post(), json!({}));
        assert_eq!(out["count"], 1);
        assert_eq!(out["panels"].as_array().unwrap().len(), 1, "{}", notes(&out));
        let p = &out["panels"][0];
        // Miter Fold End Post.dxf: 2254.25 x 381, folds at 101.6, 190.5 and 292.1, the last 330.2 long
        assert_eq!(p["size"], json!([2254.25, 381.0]));
        let folds: Vec<(f64, f64)> = (p["fold"]["folds"].as_array().unwrap().iter())
            .map(|f| {
                assert_eq!(f["from"][1], f["to"][1]);
                assert_eq!((f["angle"].as_f64(), f["depth"].as_f64()), (Some(90.0), Some(18.9)));
                (f["from"][1].as_f64().unwrap(), (f["to"][0].as_f64().unwrap() - f["from"][0].as_f64().unwrap()).abs())
            })
            .collect();
        // the blank may lie mirrored end for end or turned half round, and open at either back corner
        let mut y: Vec<f64> = folds.iter().map(|f| f.0).collect();
        if (y[0] - 88.9).abs() < 0.01 {
            y = y.iter().rev().map(|v| 381.0 - v).collect();
        }
        for (a, b) in y.iter().zip([101.6, 190.5, 292.1]) {
            assert!((a - b).abs() < 0.002, "{folds:?}");
        }
        let mut long: Vec<f64> = folds.iter().map(|f| f.1).collect();
        long.sort_by(f64::total_cmp);
        assert_eq!(long, vec![330.2, 2254.25, 2254.25]);
        // the T outline, its eight corners and area
        let o = ring(&p["outline"]);
        assert_eq!(o.len(), 8, "{o:?}");
        assert!((area2(&o) - (330.2 * 381.0 + (2254.25 - 330.2) * 165.1)).abs() < 1.0);
        // the two back edges and the two free returns stay mitred
        assert_eq!(p["ops"].as_array().unwrap().iter().filter(|o| o["kind"] == "bevel").count(), 4);
        assert!(notes(&out).contains("left open"), "{}", notes(&out));
        assert!(p["warnings"].as_array().unwrap().is_empty(), "{}", p["warnings"]);
    }

    #[test]
    fn off_or_too_big_for_the_sheet_they_stay_separate() {
        let out = nest(post(), json!({"miterfold": false}));
        assert_eq!(out["panels"].as_array().unwrap().len(), 4);
        // room for three of the four faces: the back stays a board of its own
        let out = nest(post(), json!({"sheet_width": 330.0}));
        assert_eq!(out["panels"].as_array().unwrap().len(), 2, "{}", notes(&out));
        assert!(notes(&out).contains("more than the sheet's"), "{}", notes(&out));
        assert!(out["unplaced"].as_array().unwrap().is_empty());
        // and a sheet too narrow for any two
        let out = nest(post(), json!({"sheet_width": 125.0}));
        assert_eq!(out["panels"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn a_waterfall_end_folds_and_other_stock_or_a_butt_joint_does_not() {
        let (l, w, h) = (1500.0, 600.0, 850.0);
        let boards = || vec![
            Board::new("Top", [0.0, 0.0, h], X, Y, &[[0.0, 0.0], [l, 0.0], [l, w], [0.0, w]], &[1]),
            Board::new("Leg", [l, 0.0, 0.0], Y, Z, &[[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], &[2]),
        ];
        let out = nest(boards(), json!({}));
        assert_eq!(out["panels"].as_array().unwrap().len(), 1, "{}", notes(&out));
        let p = &out["panels"][0];
        assert_eq!((p["name"].as_str(), &p["size"], p["grain"].as_str()), (Some("Top (miterfold of 2)"), &json!([2350.0, 600.0]), Some("x")));
        let mut b = boards();
        b[1].material = "Oak";
        let out = nest(b, json!({}));
        assert_eq!(out["panels"].as_array().unwrap().len(), 2);
        assert!(notes(&out).contains("not the same material"));
        // the leg an inch away from the top meets nothing
        let mut b = boards();
        b[1].o[0] += 25.4;
        assert_eq!(nest(b, json!({}))["panels"].as_array().unwrap().len(), 2);
        // square edges are no mitre
        let mut b = boards();
        b[1].mitred.clear();
        assert_eq!(nest(b, json!({}))["panels"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn the_fold_is_marked_or_v_cut_and_dimensioned() {
        let f = files(post(), json!({})).unwrap();
        let (cix, report, sheet) = (file(&f, ".cix"), file(&f, "report.txt"), file(&f, "nest_sheets.html"));
        assert_eq!(cix.matches("NAME=GEO\r\n").count() + cix.matches("NAME=GEO\n").count(), 3);
        assert_eq!(cix.matches("NAME=ROUT\r\n").count() + cix.matches("NAME=ROUT\n").count(), 1, "the outline alone");
        assert!(report.contains("MITERFOLD  Post Front") && report.contains("program the fold, 18.9 deep"), "{report}");
        assert_eq!(sheet.matches("class=\"fold\"").count(), 6, "on the sheet and in its own drawing");
        assert!(sheet.contains("4&quot; (101.6)") && sheet.contains("3 1/2&quot; (88.9)"));
        // cut with a 90 degree V-bit: the three folds, 18.9 deep, then the four mitred edges, all
        // before the outline
        let f = files(post(), json!({"miterfold_cut": "v-bit", "v_tool": "VBIT", "v_angle": 90})).unwrap();
        let (cix, report) = (file(&f, ".cix"), file(&f, "report.txt"));
        assert_eq!(cix.matches("\"VBIT\"").count(), 7, "{report}");
        assert!(cix.rfind("\"VBIT\"").unwrap() < cix.find("CRC,VALUE=2").unwrap());
        assert!(!cix.contains("NAME=GEO") && !report.contains("NOT CUT"), "{report}");
        // the longest folds run an inch past both ends of the piece
        assert!(cix.contains("XE,VALUE=2289.6500") || cix.contains("X,VALUE=2289.6500"), "{cix}");
        // the wrong bit stops for review
        let err = files(post(), json!({"miterfold_cut": "v-bit", "v_tool": "V60", "v_angle": 60, "review": "acknowledge"})).unwrap_err();
        assert!(err.contains("NOT CUT") && err.contains("folds 90 degrees"), "{err}");
        // neither does plain G-code say it cut them
        let f = files(post(), json!({"post": "gcode"})).unwrap();
        assert_eq!(file(&f, "report.txt").matches("is not cut by this post").count(), 3);
    }

    #[test]
    fn the_folding_head_cuts_as_the_shops_program_does() {
        let head = json!({"miterfold_cut": "folding-head", "fold_tool": "FOLDING", "layout": "sheets"});
        let f = files(post(), head.clone()).unwrap();
        let (cix, report) = (file(&f, ".cix").replace('\r', ""), file(&f, "report.txt"));
        // V FOLD Y OR5: four passes one way, 0.1 short of the bottom, at the tool table's speeds
        let want = |more: [&str; 5]| format!(
            "LAY=\"Layer 0\" SIL=\"\" Z=0 DP=LPZ-{} TH=0 THR=0 TTK=0 CRC=0 RV=0 CKA=2 AZ=0 OPT=1 RSP={} IOS=0 WSP={} DSP=0 OVM=0 DIN=0 DOU=0 \
             TOS=1 VTR={} GIP=1 TNM=\"FOLDING\" SPI=\"\" BFC=0 SHT=0 SHP=16 SHD=0 BRC=0 BDR={} PRV=1 NRV=0 DVR=0 KDT=0 COPRES=0 RMD=0 BTT=0.1",
            more[0], more[1], more[2], more[3], more[4]
        );
        assert_eq!(macros(&cix, "CUT_GEO"), vec![want(["0.1", "0", "0", "4", "0"]); 3]);
        // before the outline, the head's centre 50 past each end of a fold
        assert!(cix.rfind("NAME=CUT_GEO").unwrap() < cix.find("NAME=ROUT").unwrap());
        assert!(cix.contains("NAME=X,VALUE=-40.0000") && cix.contains("NAME=XE,VALUE=2314.2500"), "{cix}");
        assert!(report.contains("UNPROVEN") && !report.contains("NOT CUT"), "{report}");
        // V FOLD X OR9: six passes, there and back; the skin, speed and feed are the form's
        let mut more = head.clone();
        for (k, v) in [("fold_passes", json!(6)), ("fold_two_way", json!(true)), ("miterfold_head_left", json!(0.35)), ("fold_rpm", json!(3800)), ("fold_feed", json!(6500))] {
            more[k] = v;
        }
        assert_eq!(macros(file(&files(post(), more).unwrap(), ".cix"), "CUT_GEO"), vec![want(["0.35", "3800", "6500", "6", "1"]); 3]);
        // without a head named, or too deep for it, it stops for review
        let err = files(post(), json!({"miterfold_cut": "folding-head", "review": "acknowledge"})).unwrap_err();
        assert!(err.contains("no folding head is named"), "{err}");
        let mut more = head;
        more["fold_width"] = json!(30);
        assert!(file(&files(post(), more).unwrap(), "report.txt").contains("more than the folding head cuts"));
    }

    #[test]
    fn the_folding_head_keeps_off_the_part_past_the_end_of_a_fold() {
        let (l, w, h) = (700.0, 300.0, 300.0);
        // a second board nested beside the fold's end
        let boards = || vec![
            Board::new("Top", [0.0, 0.0, h], X, Y, &[[0.0, 0.0], [l, 0.0], [l, w], [0.0, w]], &[1]),
            Board::new("Leg", [l, 0.0, 0.0], Y, Z, &[[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], &[2]),
            Board::new("Shelf", [3000.0, 0.0, 0.0], X, Y, &[[0.0, 0.0], [1000.0, 0.0], [1000.0, w], [0.0, w]], &[]),
        ];
        let with = |spacing: f64| {
            let f = files(boards(), json!({"miterfold_cut": "folding-head", "fold_tool": "F", "spacing": spacing, "sheet_length": 1100, "sheet_width": 900})).unwrap();
            (file(&f, ".cix").matches("NAME=CUT_GEO").count(), file(&f, "report.txt").to_string())
        };
        let (cut, report) = with(12.7);
        assert!(cut == 0 && report.contains("NOT CUT") && report.contains("Part spacing of 56 mm"), "{report}");
        let (cut, report) = with(56.0);
        assert!(cut == 1 && !report.contains("NOT CUT") && report.contains("to keep off a part"), "{report}");
        let (cut, report) = with(110.0);
        assert!(cut == 1 && !report.contains("to keep off a part"), "{report}");
    }

    /// Each `name` macro of a CIX file as `KEY=VALUE` words, but its own names.
    fn macros(cix: &str, name: &str) -> Vec<String> {
        let cix = cix.replace('\r', "");
        (cix.split(&format!("NAME={name}\n")).skip(1))
            .map(|m| {
                let own = m.split("END MACRO").next().unwrap();
                let all = own.split("PARAM,NAME=").skip(1).map(|p| p.trim().replace(",VALUE=", "="));
                all.filter(|p| !p.starts_with("ID=") && !p.starts_with("GID=")).collect::<Vec<_>>().join(" ")
            })
            .collect()
    }

    #[test]
    fn the_saw_and_the_folding_head_cut_as_the_shops_program_does() {
        let both = json!({"miterfold_cut": "saw-and-folding-head", "fold_tool": "FOLDING", "fold_saw_tool": "SAW300"});
        // a waterfall end, its fold along the sheet at a known place
        let (l, w, h) = (700.0, 1000.0, 300.0);
        let boards = || vec![
            Board::new("Top", [0.0, 0.0, h], X, Y, &[[0.0, 0.0], [l, 0.0], [l, w], [0.0, w]], &[1]),
            Board::new("Leg", [l, 0.0, 0.0], Y, Z, &[[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], &[2]),
        ];
        let f = files(boards(), both.clone()).unwrap();
        let (cix, report) = (file(&f, ".cix"), file(&f, "report.txt"));
        // COMBO V FOLD X OR9.cix: every parameter of its three cuts but the names, in its order
        let cut = |dp: &str, crc: u32, az: u32, tool: &str, shp: u32| format!(
            "LAY=\"Layer 0\" SIL=\"\" Z=0 DP={dp} TH=0 THR=0 TTK=0 CRC={crc} RV=0 CKA=2 AZ={az} OPT=1 RSP=0 IOS=0 WSP=0 DSP=0 OVM=0 DIN=0 DOU=0 \
             TOS=1 VTR=1 GIP=1 TNM=\"{tool}\" SPI=\"\" BFC=0 SHT=0 SHP={shp} SHD=0 BRC=0 BDR=0 PRV=1 NRV=0 DVR=0 KDT=0 COPRES=0 RMD=0 BTT=0.1"
        );
        let saw = cut("-1.5", 1, 45, "SAW300", 12);
        assert_eq!(macros(cix, "CUT_GEO"), vec![saw.clone(), saw, cut("LPZ-0.1", 0, 0, "FOLDING", 16)]);
        assert!(report.contains("UNPROVEN: the tilted saw") && [report, file(&f, "nest_sheets.html")].iter().all(|t| t.contains("a strip 27.9 mm wide and 14 mm thick")) && !report.contains("NOT CUT"), "{report}");
        // its three lines: 0.5 to the right of the fold and run back, 0.5 to the left, on the fold; the saw's at the bottom face
        let num = |m: &str, k: &str| -> f64 { m.split(' ').find_map(|p| p.strip_prefix(&format!("{k}="))).unwrap().parse().unwrap() };
        let geos: Vec<(bool, P2, P2, f64)> = (cix.split("NAME=GEO").skip(1))
            .map(|m| {
                let m = format!("NAME=GEO{m}");
                let (g, s, e) = (&macros(&m, "GEO")[0], &macros(&m, "START_POINT")[0], &macros(&m, "LINE_EP")[0]);
                (g.contains("RV=YES"), [num(s, "X"), num(s, "Y")], [num(e, "XE"), num(e, "YE")], num(e, "ZS"))
            })
            .collect();
        let (a, b) = (geos[2].1, geos[2].2);
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        assert!((len - (w + 100.0)).abs() < 1e-6);
        let side = |p: P2| ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])) / len;
        for (k, back, off, z) in [(0, true, -0.5, 19.0), (1, false, 0.5, 19.0), (2, false, 0.0, 0.0)] {
            let g = geos[k];
            assert!(g.0 == back && g.3 == z && (side(g.1) - off).abs() < 1e-3 && (side(g.2) - off).abs() < 1e-3, "{k}: {g:?}");
        }
        assert!(!file(&files(boards(), json!({"miterfold_cut": "folding-head", "fold_tool": "F"})).unwrap(), "nest_sheets.html").contains("LOOSE"));
        // more skin lifts the saw and moves it in as much
        let mut more = both.clone();
        more["miterfold_saw_left"] = json!(0.3);
        let cuts = macros(file(&files(boards(), more).unwrap(), ".cix"), "CUT_GEO");
        assert!(cuts[0].contains("DP=-1.7 ") && cuts[2].contains("DP=LPZ-0.3 "), "{cuts:?}");
        // every saw cut comes before the head's first, and all of them before the outline
        let f = files(post(), both.clone()).unwrap();
        let cix = file(&f, ".cix");
        let cuts = macros(cix, "CUT_GEO");
        assert_eq!(cuts.iter().map(|c| c.contains("SAW300")).collect::<Vec<_>>(), [true, true, true, true, true, true, false, false, false, true, true, true, true][..cuts.len()]);
        // the saw has the piece's mitred edges too, no V-bit being named
        assert!(cuts.len() > 9 && cuts[9..].iter().all(|c| c.contains("SAW300") && c.contains(" DP=0 ")), "{cuts:?}");
        assert!(cix.rfind("NAME=CUT_GEO").unwrap() < cix.find("NAME=ROUT").unwrap());
        // no saw named, or one too small to reach, stops for review
        for (key, v, says) in [("fold_saw_tool", json!(""), "no tilting saw is named"), ("fold_saw_dia", json!(60), "more than the tilting saw cuts")] {
            let mut more = both.clone();
            more[key] = v;
            let f = files(post(), more).unwrap();
            assert!(file(&f, "report.txt").contains(says) && !file(&f, ".cix").contains("CUT_GEO"), "{}", file(&f, "report.txt"));
        }
    }

    #[test]
    fn the_saw_alone_cuts_as_the_shops_program_does() {
        let alone = json!({"miterfold_cut": "saw", "fold_saw_tool": "SAW300"});
        let (l, w, h) = (700.0, 1000.0, 300.0);
        let boards = || vec![
            Board::new("Top", [0.0, 0.0, h], X, Y, &[[0.0, 0.0], [l, 0.0], [l, w], [0.0, w]], &[1]),
            Board::new("Leg", [l, 0.0, 0.0], Y, Z, &[[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], &[2]),
        ];
        let f = files(boards(), alone.clone()).unwrap();
        let (cix, report) = (file(&f, ".cix"), file(&f, "report.txt"));
        // SAW V FOLD X OR9: two cuts 0.2 short of the bottom, 45 degrees, no folding head
        let cuts = macros(cix, "CUT_GEO");
        assert_eq!(cuts.len(), 2, "{report}");
        for c in &cuts {
            for p in [" DP=-0.2 ", " CRC=1 ", " AZ=45 ", " VTR=1 ", " SHP=12 ", "TNM=\"SAW300\""] {
                assert!(c.contains(p), "{p}: {c}");
            }
        }
        // both along one line, the fold itself at the bottom face, the first run back
        let (s, e) = (macros(cix, "START_POINT"), macros(cix, "LINE_EP"));
        assert!(s[0] == s[1] && e[0] == e[1] && e[0].contains("ZS=19.0000"), "{s:?} {e:?}");
        assert_eq!(macros(cix, "GEO").iter().map(|g| g.contains("RV=YES")).collect::<Vec<_>>(), [true, false]);
        assert!(report.contains("a strip 28.9 mm wide and 14.5 mm thick") && report.contains("UNPROVEN: the tilted saw") && !report.contains("NOT CUT"), "{report}");
        let mut more = alone.clone();
        more["miterfold_saw_only_left"] = json!(0.5);
        assert!(macros(file(&files(boards(), more).unwrap(), ".cix"), "CUT_GEO")[0].contains(" DP=-0.5 "));
        let mut more = alone;
        more["fold_saw_tool"] = json!("");
        assert!(file(&files(boards(), more).unwrap(), "report.txt").contains("no tilting saw is named"));
    }

    #[test]
    fn the_folding_saw_keeps_off_the_part_past_the_end_of_a_fold() {
        let (l, w, h) = (700.0, 300.0, 300.0);
        let boards = || vec![
            Board::new("Top", [0.0, 0.0, h], X, Y, &[[0.0, 0.0], [l, 0.0], [l, w], [0.0, w]], &[1]),
            Board::new("Leg", [l, 0.0, 0.0], Y, Z, &[[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], &[2]),
            Board::new("Shelf", [3000.0, 0.0, 0.0], X, Y, &[[0.0, 0.0], [1000.0, 0.0], [1000.0, w], [0.0, w]], &[]),
        ];
        let with = |spacing: f64| {
            let f = files(boards(), json!({"miterfold_cut": "saw-and-folding-head", "fold_tool": "F", "fold_saw_tool": "S", "spacing": spacing,
                "sheet_length": 1100, "sheet_width": 900})).unwrap();
            (file(&f, ".cix").matches("NAME=CUT_GEO").count(), file(&f, "report.txt").to_string())
        };
        // clear of the head alone, not of the saw
        let (cut, report) = with(56.0);
        assert!(cut == 0 && report.contains("the tilting saw would cut into the part") && report.contains("Part spacing of 83 mm"), "{report}");
        let (cut, report) = with(83.0);
        assert!(cut == 3 && !report.contains("NOT CUT") && report.contains("to keep off a part"), "{report}");
        let (cut, report) = with(140.0);
        assert!(cut == 3 && !report.contains("to keep off a part"), "{report}");
    }

    #[test]
    fn a_tray_unfolds_to_a_cross_whose_folds_leave_its_neighbours_alone() {
        let (l, w, h) = (600.0, 400.0, 150.0);
        let sq = |a: f64, b: f64| vec![[0.0, 0.0], [a, 0.0], [a, b], [0.0, b]];
        // open at the top; the bottom's outside looks down
        let boards = || vec![
            Board::new("Bottom", [0.0, w, 0.0], X, neg(Y), &sq(l, w), &[0, 1, 2, 3]),
            Board::new("Front", [0.0; 3], X, Z, &sq(l, h), &[0, 1, 3]),
            Board::new("Back", [l, w, 0.0], neg(X), Z, &sq(l, h), &[0, 1, 3]),
            Board::new("Left", [0.0, w, 0.0], neg(Y), Z, &sq(w, h), &[0, 1, 3]),
            Board::new("Right", [l, 0.0, 0.0], Y, Z, &sq(w, h), &[0, 1, 3]),
        ];
        let out = nest(boards(), json!({}));
        assert_eq!(out["panels"].as_array().unwrap().len(), 1, "{}", notes(&out));
        let p = &out["panels"][0];
        assert_eq!(p["size"], json!([900.0, 700.0]));
        assert_eq!(ring(&p["outline"]).len(), 12);
        assert_eq!(p["fold"]["folds"].as_array().unwrap().len(), 4);
        let f = files(boards(), json!({"miterfold_cut": "v-bit", "v_tool": "VBIT"})).unwrap();
        assert!(!file(&f, "report.txt").contains("NOT CUT"), "{}", file(&f, "report.txt"));
    }

    #[test]
    fn what_is_cut_in_a_board_lands_where_it_was() {
        // an opening through the fold: half in each board, one hole in the blank
        let (l, w, h) = (1000.0, 400.0, 500.0);
        let boards = vec![
            Board::new("Top", [0.0, 0.0, h], X, Y, &[[0.0, 0.0], [l, 0.0], [l, 150.0], [l - 60.0, 150.0], [l - 60.0, 250.0], [l, 250.0], [l, w], [0.0, w]], &[1, 5]),
            Board::new("Leg", [l, 0.0, 0.0], Y, Z, &[[0.0, 0.0], [w, 0.0], [w, h], [250.0, h], [250.0, h - 60.0], [150.0, h - 60.0], [150.0, h], [0.0, h]], &[2, 6]),
        ];
        let out = nest(boards, json!({}));
        assert_eq!(out["panels"].as_array().unwrap().len(), 1, "{}", notes(&out));
        let p = &out["panels"][0];
        assert_eq!(p["size"], json!([1500.0, 400.0]));
        assert_eq!(p["holes"].as_array().unwrap().len(), 1, "{}", p["holes"]);
        assert!((area2(&ring(&p["holes"][0])).abs() - 120.0 * 100.0).abs() < 0.1);
        assert_eq!(p["fold"]["folds"].as_array().unwrap().len(), 1, "one line across the opening: {}", p["fold"]);
    }

    #[test]
    fn copies_in_the_model_lie_side_by_side_as_the_blank() {
        let mut moved: Vec<(String, Value)> = Vec::new();
        let mut app = design(post());
        let mut run = |c: &str, a: Value| match c {
            "inspect.measure" | "model.mesh" | "component.list" => app(c, a),
            "solid.move" => {
                moved.push((a["bodies"][0].as_str().unwrap().into(), a["matrix"].clone()));
                Ok(json!({}))
            }
            _ => Ok(json!({})),
        };
        crate::execute("nest-model", &form(json!({})), &mut run).unwrap();
        assert_eq!(moved.len(), 4);
        // every board lies on the sheet, outside face down, and they span the blank together
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for (name, m) in &moved {
            let boards = post();
            let b = boards.iter().find(|b| b.name == name).unwrap();
            for q in geom::points(&b.mesh()) {
                for i in 0..3 {
                    let v = (0..3).map(|k| m[i][k].as_f64().unwrap() * q[k]).sum::<f64>() + m[i][3].as_f64().unwrap();
                    lo[i] = lo[i].min(v);
                    hi[i] = hi[i].max(v);
                }
            }
        }
        let span = [0, 1, 2].map(|i| ((hi[i] - lo[i]) * 100.0).round() / 100.0);
        assert_eq!(span, [2254.25, 381.0, 19.0]);
    }

    /// Writes the end post's files to look at: `FOLD_OUT=<folder> cargo test write_the_post -- --ignored`.
    #[test]
    #[ignore]
    fn write_the_post() {
        let dir = std::env::var("FOLD_OUT").unwrap();
        for (sub, more) in [("mark", json!({})), ("vbit", json!({"miterfold_cut": "v-bit", "v_tool": "VBIT"})),
                            ("head", json!({"miterfold_cut": "folding-head", "fold_tool": "FOLDING", "v_tool": "VBIT"})),
                            ("saw", json!({"miterfold_cut": "saw-and-folding-head", "fold_tool": "FOLDING", "fold_saw_tool": "SAW300", "v_tool": "VBIT"})),
                            ("sawonly", json!({"miterfold_cut": "saw", "fold_saw_tool": "SAW300"}))] {
            std::fs::create_dir_all(format!("{dir}/{sub}")).unwrap();
            for (n, text) in files(post(), more).unwrap() {
                std::fs::write(format!("{dir}/{sub}/{n}"), text).unwrap();
            }
        }
    }
}
