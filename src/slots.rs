//! Slots for interlocking parts: narrow notches open to a part's edge, as SlabLabs cuts its
//! half-laps (and anyone cuts an egg-crate). A router cannot cut a slot's square inner corners:
//! it leaves a radius of its own size there, so the mating part stops short of the slot's bottom.
//! `find` names the slots, `check` says what stops a part going home, `dogbone` cuts a round
//! relief into each inner corner so the router can clear it.

use serde_json::{json, Value};

type P2 = [f64; 2];

/// A slot in an outline: `at` is the index of the vertex where its bottom starts (the bottom
/// runs from `at` to the next vertex), `width` the bottom's length, `depth` the shorter side's.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub at: usize,
    pub width: f64,
    pub depth: f64,
}

/// The widest notch taken for a slot: a little more than twice the stock, so a cabinet's toe
/// notch or a drawer's handle cut is never read as one.
pub fn widest(thickness: f64) -> f64 {
    2.5 * thickness + 1.0
}

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn len(a: P2) -> f64 {
    a[0].hypot(a[1])
}

fn cross(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn dot(a: P2, b: P2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

/// Twice the outline's signed area: positive when it runs counter-clockwise.
fn area2(pts: &[P2]) -> f64 {
    (0..pts.len()).map(|i| cross(pts[i], pts[(i + 1) % pts.len()])).sum()
}

/// The outline with points that lie on a straight run between their neighbours dropped, so a
/// slot's side split in two by the mesh is still one side.
fn plain(pts: &[P2]) -> Vec<P2> {
    let mut out: Vec<P2> = Vec::new();
    let n = pts.len();
    for i in 0..n {
        let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        let (u, v) = (sub(b, a), sub(c, b));
        if len(u) < 1e-6 {
            continue;
        }
        if cross(u, v).abs() <= 1e-6 * len(u) * len(v).max(1e-9) && dot(u, v) > 0.0 {
            continue;
        }
        out.push(b);
    }
    out
}

/// Whether the outline turns inward (into the part) at `b`, going a → b → c.
fn concave(a: P2, b: P2, c: P2, ccw: bool) -> bool {
    let turn = cross(sub(b, a), sub(c, b));
    if ccw { turn < 0.0 } else { turn > 0.0 }
}

/// The slots of a part's outline (counter-clockwise or not): a short bottom whose two ends both
/// turn into the part, square to two sides running back out to the edge, at least as deep as the
/// slot is wide, the slot no wider than `widest`.
pub fn find(outline: &[P2], widest: f64) -> (Vec<P2>, Vec<Slot>) {
    let pts = plain(outline);
    let n = pts.len();
    let mut slots = Vec::new();
    if n < 6 {
        return (pts, slots);
    }
    let ccw = area2(&pts) > 0.0;
    for i in 0..n {
        let (a, b, c, d) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n], pts[(i + 2) % n]);
        let bottom = sub(c, b);
        let width = len(bottom);
        if width < 1e-3 || width > widest {
            continue;
        }
        if !concave(a, b, c, ccw) || !concave(b, c, d, ccw) {
            continue;
        }
        let (side1, side2) = (sub(b, a), sub(d, c));
        let (l1, l2) = (len(side1), len(side2));
        // both sides square to the bottom (within about 3°), running opposite ways
        let square = |s: P2, l: f64| dot(s, bottom).abs() <= 0.05 * l * width;
        if !square(side1, l1) || !square(side2, l2) || dot(side1, side2) >= 0.0 {
            continue;
        }
        let depth = l1.min(l2);
        if depth + 1e-6 < width {
            continue;
        }
        slots.push(Slot { at: i, width, depth });
    }
    (pts, slots)
}

/// The radius a dogbone is cut with for a router of `diameter`: a hair larger than the router,
/// so the router's own path round it does not shrink to a point.
pub fn relief_radius(diameter: f64) -> f64 {
    diameter / 2.0 * 1.02 + 0.05
}

/// The outline with a dogbone in each of the slots' inner corners: the corner swapped for a half
/// circle of radius `r` through it, centred `r` from the corner into the slot, which cuts `r·√2`
/// along each side. `pts` and `slots` come from `find`. Arcs are followed to within `tolerance`.
pub fn dogbone(pts: &[P2], slots: &[Slot], r: f64, tolerance: f64) -> Vec<P2> {
    let n = pts.len();
    let corners: std::collections::HashSet<usize> = slots.iter().flat_map(|s| [s.at, (s.at + 1) % n]).collect();
    let steps = {
        // chord error r(1 - cos(θ/2)) ≤ tolerance over a half circle
        let t = (1.0 - (tolerance / r).min(1.0)).clamp(-1.0, 1.0);
        let per = 2.0 * t.acos();
        (((std::f64::consts::PI / per.max(1e-3)).ceil() as usize).clamp(4, 64) + 1) / 2 * 2
    };
    let mut out = Vec::with_capacity(n + corners.len() * (steps + 1));
    for i in 0..n {
        let c = pts[i];
        if !corners.contains(&i) {
            out.push(c);
            continue;
        }
        let (prev, next) = (pts[(i + n - 1) % n], pts[(i + 1) % n]);
        let e1 = {
            let v = sub(prev, c);
            let l = len(v);
            [v[0] / l, v[1] / l]
        };
        let e2 = {
            let v = sub(next, c);
            let l = len(v);
            [v[0] / l, v[1] / l]
        };
        // into the slot, between the two sides
        let w = {
            let v = [e1[0] + e2[0], e1[1] + e2[1]];
            let l = len(v);
            [v[0] / l, v[1] / l]
        };
        let o = [c[0] + r * w[0], c[1] + r * w[1]];
        let reach = 2.0 * r * dot(e1, w);
        let p1 = [c[0] + reach * e1[0], c[1] + reach * e1[1]];
        let p2 = [c[0] + reach * e2[0], c[1] + reach * e2[1]];
        // the arc from p1 round through the corner to p2, the long way from the slot
        let a1 = (p1[1] - o[1]).atan2(p1[0] - o[0]);
        let ac = (c[1] - o[1]).atan2(c[0] - o[0]);
        let a2 = (p2[1] - o[1]).atan2(p2[0] - o[0]);
        let wrap = |a: f64| {
            let tau = std::f64::consts::TAU;
            ((a % tau) + tau) % tau
        };
        // go from a1 to a2 the way that passes ac
        let fwd = wrap(a2 - a1);
        let to_c = wrap(ac - a1);
        let sweep = if to_c <= fwd { fwd } else { fwd - std::f64::consts::TAU };
        out.push(p1);
        for k in 1..steps {
            let a = a1 + sweep * k as f64 / steps as f64;
            out.push([o[0] + r * a.cos(), o[1] + r * a.sin()]);
        }
        out.push(p2);
    }
    out
}

/// What stops a part's slots taking their mates, for a router of `router` mm (0: not known):
/// `critical` a slot narrower than the router, which it cannot cut at all; `warnings` a slot
/// narrower than the stock it takes (`thickness`), and square inner corners left without relief.
pub struct Check {
    pub critical: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn check(name: &str, slots: &[Slot], thickness: f64, router: f64, relieved: bool) -> Check {
    let mut c = Check { critical: Vec::new(), warnings: Vec::new() };
    if slots.is_empty() {
        return c;
    }
    let short = |v: f64| format!("{}", (v * 100.0).round() / 100.0);
    let narrow: Vec<&Slot> = slots.iter().filter(|s| router > 0.0 && s.width + 0.01 < router).collect();
    if !narrow.is_empty() {
        c.critical.push(format!(
            "{name}: {} slot{} {} mm wide, narrower than the {} mm router: it cannot cut {}; cut with a smaller router (and set Part spacing to it)",
            narrow.len(),
            if narrow.len() == 1 { "" } else { "s" },
            short(narrow[0].width),
            short(router),
            if narrow.len() == 1 { "it" } else { "them" }
        ));
    }
    let tight: Vec<&Slot> = slots.iter().filter(|s| s.width + 0.05 < thickness).collect();
    if !tight.is_empty() {
        c.warnings.push(format!(
            "{name}: {} slot{} {} mm wide for {} mm stock: the mating part will not go in without force",
            tight.len(),
            if tight.len() == 1 { "" } else { "s" },
            short(tight[0].width),
            short(thickness)
        ));
    }
    if !relieved && router > 0.0 && narrow.is_empty() {
        c.warnings.push(format!(
            "{name}: {} slot{} with square inner corners: the {} mm router leaves a {} mm radius there, so the mating part stops that far short. Turn on Dogbones in slots",
            slots.len(),
            if slots.len() == 1 { "" } else { "s" },
            short(router),
            short(router / 2.0)
        ));
    }
    c
}

/// The slots of a laid panel as JSON, for the report.
pub fn to_json(slots: &[Slot]) -> Value {
    json!(slots.iter().map(|s| json!({"width": (s.width * 1000.0).round() / 1000.0, "depth": (s.depth * 1000.0).round() / 1000.0})).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 300 × 200 plate with three 6.2 wide slots 100 deep up from its bottom edge, CCW.
    fn plate() -> Vec<P2> {
        vec![
            [0.0, 0.0], [71.9, 0.0], [71.9, 100.0], [78.1, 100.0], [78.1, 0.0],
            [146.9, 0.0], [146.9, 100.0], [153.1, 100.0], [153.1, 0.0],
            [221.9, 0.0], [221.9, 100.0], [228.1, 100.0], [228.1, 0.0],
            [300.0, 0.0], [300.0, 200.0], [0.0, 200.0],
        ]
    }

    #[test]
    fn finds_each_slot_either_way_round() {
        let (_, slots) = find(&plate(), widest(6.0));
        assert_eq!(slots.len(), 3);
        assert!((slots[0].width - 6.2).abs() < 1e-9 && (slots[0].depth - 100.0).abs() < 1e-9);
        let mut cw = plate();
        cw.reverse();
        assert_eq!(find(&cw, widest(6.0)).1.len(), 3);
    }

    #[test]
    fn a_wide_notch_or_a_plain_board_has_no_slots() {
        // a toe notch 100 × 75 in a cabinet side
        let side = vec![[0.0, 0.0], [500.0, 0.0], [500.0, 720.0], [100.0, 720.0], [100.0, 645.0], [0.0, 645.0]];
        assert!(find(&side, widest(18.0)).1.is_empty());
        let board = vec![[0.0, 0.0], [600.0, 0.0], [600.0, 300.0], [0.0, 300.0]];
        assert!(find(&board, widest(18.0)).1.is_empty());
        // a tongue sticking out is not a slot (its corners turn outward)
        let tongue = vec![[0.0, 0.0], [100.0, 0.0], [100.0, 50.0], [106.0, 50.0], [106.0, 0.0], [200.0, 0.0], [200.0, -100.0], [0.0, -100.0]];
        assert!(find(&tongue, widest(6.0)).1.is_empty());
    }

    #[test]
    fn a_slice_as_layflat_laid_it_live() {
        // B-1 of the SlabLabs-style test design, as layflat 0.4.2 returned it (slots from the
        // top edge at x 200, the outline starting mid-slot)
        let b1 = vec![
            [100.0, 96.9], [100.0, 103.1], [200.0, 103.1], [200.0, 146.9], [100.0, 146.9], [100.0, 153.1],
            [200.0, 153.1], [200.0, 200.0], [0.0, 200.0], [0.0, 0.0], [200.0, 0.0], [200.0, 46.9],
            [100.0, 46.9], [100.0, 53.1], [200.0, 53.1], [200.0, 96.9],
        ];
        let (pts, slots) = find(&b1, widest(6.0));
        assert_eq!(slots.len(), 3);
        assert!(slots.iter().all(|s| (s.width - 6.2).abs() < 1e-9 && (s.depth - 100.0).abs() < 1e-9));
        let out = dogbone(&pts, &slots, relief_radius(3.175), 0.05);
        assert!(area2(&out) > 0.0 && out.len() > b1.len());
    }

    #[test]
    fn a_split_side_is_still_one_side() {
        let mut p = plate();
        p.insert(2, [71.9, 50.0]);
        assert_eq!(find(&p, widest(6.0)).1.len(), 3);
    }

    #[test]
    fn dogbones_reach_each_corner_and_stay_in_the_part() {
        let (pts, slots) = find(&plate(), widest(6.0));
        let r = relief_radius(3.175);
        let out = dogbone(&pts, &slots, r, 0.05);
        assert!(out.len() > pts.len());
        // the slot corners themselves stay on the outline (the arcs pass through them)
        for corner in [[71.9, 100.0], [78.1, 100.0]] {
            assert!(out.iter().any(|p| (p[0] - corner[0]).abs() < 1e-9 && (p[1] - corner[1]).abs() < 1e-9));
        }
        // the relief bites (√2 - 1)·r/√2 ≈ 0.29 r past the slot's bottom and into each wall
        let bite = r * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
        let top = out.iter().filter(|p| p[0] > 70.0 && p[0] < 80.0).map(|p| p[1]).fold(f64::MIN, f64::max);
        assert!(top > 100.0 + 0.9 * bite && top <= 100.0 + bite + 1e-9, "{top}");
        let lo = out.iter().filter(|p| p[1] > 90.0 && p[0] > 60.0 && p[0] < 75.0).map(|p| p[0]).fold(f64::MAX, f64::min);
        assert!(lo < 71.9 - 0.9 * bite && lo >= 71.9 - bite - 1e-9, "{lo}");
        // still one simple loop the same way round
        assert!(area2(&out) > 0.0);
        assert!(area2(&out) / 2.0 < area2(&pts) / 2.0);
        // after relief, the corners are found no more as square slots? the dogboned outline is
        // not read as slots again (each corner is now an arc)
        assert!(find(&out, widest(6.0)).1.is_empty());
    }

    #[test]
    fn check_names_what_stops_a_part() {
        let (_, slots) = find(&plate(), widest(6.0));
        let c = check("A-1", &slots, 6.0, 12.7, false);
        assert_eq!(c.critical.len(), 1);
        assert!(c.critical[0].contains("narrower than the 12.7 mm router"), "{}", c.critical[0]);
        let c = check("A-1", &slots, 6.0, 3.175, false);
        assert!(c.critical.is_empty());
        assert!(c.warnings[0].contains("square inner corners"));
        assert!(check("A-1", &slots, 6.0, 3.175, true).warnings.is_empty());
        let c = check("A-1", &slots, 6.5, 3.175, true);
        assert!(c.warnings[0].contains("will not go in"));
    }
}
