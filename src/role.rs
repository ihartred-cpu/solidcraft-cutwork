//! Which edges of a board are banded and which way its grain runs, from its name, by the same
//! rules as the Woodwork plugin's cut list (`role()` in its `cutlist` module): a part is named
//! `<cabinet> <part>`, and its part name decides. Plain Rust over body names and boxes.

pub type P3 = [f64; 3];

/// A body of the design: its name and the corners of its box, in the design's axes.
pub struct Body<'a> {
    pub name: &'a str,
    pub lo: P3,
    pub hi: P3,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Edges {
    None,
    Front,
    /// An upright board's front (along the length) and top edges.
    FrontTop,
    All,
}

/// Which edges of a part are banded, and the design axis its grain runs along, by its name in
/// its cabinet (`Side L`, `Shelf 2.1`): `width` is the cabinet's width axis. The grain axis is
/// up (2) for an upright board, the cabinet's width for one lying flat, and none (the longest
/// side) for a plinth, a drawer box's side, front or back, or a part we do not know.
pub fn role(part: &str, width: usize) -> (Edges, Option<usize>) {
    let drawer = part.starts_with("Drawer ");
    match part {
        "Side L" | "Side R" => (Edges::Front, Some(2)),
        "Top" | "Bottom" | "Rail front" | "Rail" => (Edges::Front, Some(width)),
        // a split corner board's return piece: its front edge runs front to back
        "Top return" | "Bottom return" => (Edges::Front, Some(1 - width)),
        _ if part.starts_with("Shelf ") && part.ends_with(" return") => {
            (Edges::Front, Some(1 - width))
        }
        "Rail back" => (Edges::None, Some(width)), // hidden under the worktop
        "Rail bottom front" => (Edges::Front, Some(width)),
        "Rail bottom back" | "Rail back top" | "Rail back bottom" => (Edges::None, Some(width)),
        _ if part.starts_with("Shelf ") => (Edges::Front, Some(width)),
        _ if part.starts_with("Divider ") => (Edges::Front, Some(2)),
        _ if part.ends_with(" rail top") || part.ends_with(" rail bottom") => {
            let along = if part.starts_with("Door return ") {
                1 - width
            } else {
                width
            };
            (Edges::All, Some(along))
        }
        _ if part.ends_with(" stile") => (Edges::All, Some(2)),
        _ if part.ends_with(" panel") && (part.starts_with("Door") || drawer) => {
            (Edges::None, Some(2))
        }
        _ if part.starts_with("Door") || drawer && part.ends_with(" Front") => {
            (Edges::All, Some(2))
        }
        _ if drawer && part.ends_with(" Bottom") => (Edges::None, Some(width)),
        "Back" | "Back return" => (Edges::None, Some(2)),
        _ if part.starts_with("End panel ") => (Edges::FrontTop, Some(2)),
        _ if part.starts_with("Filler ") && part.ends_with(" return") => (Edges::None, Some(2)),
        _ if part.starts_with("Filler ") => (Edges::Front, Some(2)),
        _ => (Edges::None, None),
    }
}

/// The names of the design's cabinets, by their `<name> Side L` bodies: the longest first.
pub fn cabinet_names<'a>(bodies: &[Body<'a>]) -> Vec<&'a str> {
    let mut found: Vec<&str> = bodies.iter().filter_map(|b| b.name.strip_suffix(" Side L")).collect();
    found.sort_by_key(|n| std::cmp::Reverse(n.len()));
    found
}

/// The cabinet a body belongs to: the first of `cabinets` (longest first) its name starts with.
pub fn owner<'a>(cabinets: &[&'a str], body: &str) -> Option<&'a str> {
    cabinets
        .iter()
        .copied()
        .find(|c| body.strip_prefix(c).is_some_and(|rest| rest.starts_with(' ')))
}

fn find<'a, 'b>(bodies: &'b [Body<'a>], name: &str) -> Option<&'b Body<'a>> {
    bodies.iter().find(|b| b.name == name)
}

fn size(b: &Body) -> P3 {
    [b.hi[0] - b.lo[0], b.hi[1] - b.lo[1], b.hi[2] - b.lo[2]]
}

/// A cabinet's width axis: along its Back, else across its Side L (the thin way).
pub fn width_axis(cabinet: &str, bodies: &[Body]) -> usize {
    if let Some(back) = find(bodies, &format!("{cabinet} Back")) {
        let s = size(back);
        return usize::from(s[1] > s[0]);
    }
    match find(bodies, &format!("{cabinet} Side L")) {
        Some(side) => {
            let s = size(side);
            usize::from(s[1] < s[0])
        }
        None => 0,
    }
}

/// Which way is the cabinet's front, as a unit direction in the design's axes: away from its
/// Back, else toward its first door or drawer front. None when the cabinet shows neither.
pub fn front(cabinet: &str, bodies: &[Body], width: usize) -> Option<P3> {
    let depth = 1 - width;
    let mid = |b: &Body| (b.lo[depth] + b.hi[depth]) / 2.0;
    let side = find(bodies, &format!("{cabinet} Side L"))?;
    let prefix = format!("{cabinet} ");
    let sign = if let Some(back) = find(bodies, &format!("{cabinet} Back")) {
        if mid(back) > mid(side) { -1.0 } else { 1.0 }
    } else {
        let front = bodies.iter().find(|b| {
            b.name
                .strip_prefix(&prefix)
                .is_some_and(|p| p.starts_with("Door") || (p.starts_with("Drawer ") && p.ends_with(" Front")))
        })?;
        if mid(front) > mid(side) { 1.0 } else { -1.0 }
    };
    let mut f = [0.0; 3];
    f[depth] = sign;
    Some(f)
}

/// What the naming rules say of one body.
pub struct Plan {
    pub cabinet: String,
    pub part: String,
    pub edges: Edges,
    pub grain: Option<usize>,
    pub front: Option<P3>,
}

pub fn plan(name: &str, bodies: &[Body], cabinets: &[&str]) -> Option<Plan> {
    let cabinet = owner(cabinets, name)?;
    // A drawer box's front with no `Drawer <n> Front` is the front (integrated).
    let front_name = format!("{} Front", name.strip_suffix(" Box front").unwrap_or(name));
    let full = if name.ends_with(" Box front") && find(bodies, &front_name).is_none() {
        front_name.as_str()
    } else {
        name
    };
    let part = full[cabinet.len() + 1..].to_string();
    let width = width_axis(cabinet, bodies);
    let (edges, grain) = role(&part, width);
    Some(Plan {
        cabinet: cabinet.to_string(),
        part,
        edges,
        grain,
        front: front(cabinet, bodies, width),
    })
}

/// The directions of the panel's x and y as unit vectors in the design's axes, from the mesh's
/// own: `perm[i]` is the design axis of mesh axis `i`. `signed` says the mesh axes run the same
/// way as the design's (a board that is not turned), so a direction's sign can be trusted.
pub struct Frame {
    pub x: P3,
    pub y: P3,
    pub signed: bool,
}

/// How the mesh's axes lie in the design's, from the sides of the mesh and of the body's box:
/// the same when they agree, else the one way the sides fit (none when they fit several ways).
pub fn mesh_axes(local: P3, world: P3) -> Option<([usize; 3], bool)> {
    let fit = |a: f64, b: f64| (a - b).abs() < 0.5;
    if (0..3).all(|i| fit(local[i], world[i])) {
        return Some(([0, 1, 2], true));
    }
    let perms = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
    let ok: Vec<[usize; 3]> = perms
        .into_iter()
        .filter(|p| (0..3).all(|i| fit(local[i], world[p[i]])))
        .collect();
    (ok.len() == 1).then(|| (ok[0], false))
}

pub fn frame(x: P3, y: P3, perm: [usize; 3], signed: bool) -> Frame {
    let map = |v: P3| {
        let mut d = [0.0; 3];
        for i in 0..3 {
            d[perm[i]] = v[i];
        }
        d
    };
    Frame { x: map(x), y: map(y), signed }
}

/// Which panel side faces `dir` (a unit vector of the design's axes): `x0` and `x1` are the
/// ends of the length, `y0` and `y1` the sides of the width. None when it faces none squarely.
pub fn side_facing(f: &Frame, dir: P3) -> Option<&'static str> {
    let d = |a: P3| a[0] * dir[0] + a[1] * dir[1] + a[2] * dir[2];
    let (dx, dy) = (d(f.x), d(f.y));
    if dx.abs().max(dy.abs()) < 0.7 {
        return None;
    }
    Some(match (dx.abs() >= dy.abs(), if dx.abs() >= dy.abs() { dx } else { dy } > 0.0) {
        (true, true) => "x1",
        (true, false) => "x0",
        (false, true) => "y1",
        (false, false) => "y0",
    })
}

/// The panel's banded sides, with a note when the front or top could not be found.
pub fn banded(edges: Edges, front: Option<P3>, f: &Frame) -> (Vec<&'static str>, Option<String>) {
    let mut out: Vec<&'static str> = Vec::new();
    let mut note = None;
    let mut want: Vec<(Option<&'static str>, &str)> = Vec::new();
    match edges {
        Edges::None => {}
        Edges::All => out.extend(["x0", "x1", "y0", "y1"]),
        Edges::Front | Edges::FrontTop => {
            match front.filter(|_| f.signed) {
                Some(fr) => want.push((side_facing(f, fr), "front")),
                None => note = Some("the cabinet's front could not be told (a turned board)".to_string()),
            }
            if edges == Edges::FrontTop && f.signed {
                want.push((side_facing(f, [0.0, 0.0, 1.0]), "top"));
            }
        }
    }
    for (side, what) in want {
        match side {
            Some(s) if !out.contains(&s) => out.push(s),
            Some(_) => {}
            None => note = Some(format!("the {what} edge is not square to the board")),
        }
    }
    (out, note)
}

/// The panel side the grain runs along, `x` or `y`, for the design axis `axis`.
pub fn grain_along(f: &Frame, axis: usize) -> Option<&'static str> {
    let (gx, gy) = (f.x[axis].abs(), f.y[axis].abs());
    if gx.max(gy) < 0.7 {
        return None;
    }
    Some(if gx >= gy { "x" } else { "y" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(name: &str, lo: P3, hi: P3) -> Body<'_> {
        Body { name, lo, hi }
    }

    /// A cabinet 600 wide (x), 500 deep (y, the back at y 0, the front at y 500), 700 high.
    fn cabinet() -> Vec<Body<'static>> {
        vec![
            body("Base Side L", [0.0, 0.0, 0.0], [18.0, 500.0, 700.0]),
            body("Base Side R", [582.0, 0.0, 0.0], [600.0, 500.0, 700.0]),
            body("Base Back", [18.0, 0.0, 0.0], [582.0, 6.0, 700.0]),
            body("Base Shelf 1", [18.0, 6.0, 300.0], [582.0, 480.0, 318.0]),
            body("Base Door", [0.0, 500.0, 0.0], [600.0, 518.0, 700.0]),
            body("Base 2 Side L", [700.0, 0.0, 0.0], [718.0, 500.0, 700.0]),
        ]
    }

    #[test]
    fn a_part_is_found_in_the_longest_cabinet() {
        let bodies = cabinet();
        let cabs = cabinet_names(&bodies);
        assert_eq!(cabs, vec!["Base 2", "Base"]);
        assert_eq!(owner(&cabs, "Base 2 Door"), Some("Base 2"));
        assert_eq!(owner(&cabs, "Base Door"), Some("Base"));
        assert_eq!(owner(&cabs, "Stray"), None);
    }

    #[test]
    fn width_and_front_come_from_the_back() {
        let bodies = cabinet();
        assert_eq!(width_axis("Base", &bodies), 0);
        assert_eq!(front("Base", &bodies, 0), Some([0.0, 1.0, 0.0]));
    }

    #[test]
    fn a_side_is_banded_on_its_front_with_the_grain_up() {
        let bodies = cabinet();
        let cabs = cabinet_names(&bodies);
        let p = plan("Base Side L", &bodies, &cabs).unwrap();
        assert_eq!((p.part.as_str(), p.edges, p.grain), ("Side L", Edges::Front, Some(2)));
        let shelf = plan("Base Shelf 1", &bodies, &cabs).unwrap();
        assert_eq!((shelf.edges, shelf.grain), (Edges::Front, Some(0)));
        let door = plan("Base Door", &bodies, &cabs).unwrap();
        assert_eq!((door.edges, door.grain), (Edges::All, Some(2)));
    }

    #[test]
    fn a_plinth_has_no_banding_and_no_grain_axis() {
        assert_eq!(role("Plinth", 0), (Edges::None, None));
        assert_eq!(role("Back", 0), (Edges::None, Some(2)));
    }

    #[test]
    fn a_drawer_box_front_without_a_front_is_the_front() {
        let bodies = vec![
            body("Base Side L", [0.0, 0.0, 0.0], [18.0, 500.0, 700.0]),
            body("Base Drawer 1 Box front", [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
        ];
        let cabs = cabinet_names(&bodies);
        let p = plan("Base Drawer 1 Box front", &bodies, &cabs).unwrap();
        assert_eq!((p.part.as_str(), p.edges), ("Drawer 1 Front", Edges::All));
    }

    #[test]
    fn a_sides_front_edge_is_found_in_the_panel() {
        // a side: x runs up the board, y runs front to back
        let f = frame([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [0, 1, 2], true);
        let (sides, note) = banded(Edges::Front, Some([0.0, 1.0, 0.0]), &f);
        assert_eq!((sides, note), (vec!["y1"], None));
        assert_eq!(grain_along(&f, 2), Some("x"));
        // turned over, y runs the other way: the front is now y0
        let flipped = frame([0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [0, 1, 2], true);
        assert_eq!(banded(Edges::Front, Some([0.0, 1.0, 0.0]), &flipped).0, vec!["y0"]);
    }

    #[test]
    fn an_end_panel_is_banded_on_front_and_top() {
        let f = frame([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [0, 1, 2], true);
        let (sides, _) = banded(Edges::FrontTop, Some([0.0, 1.0, 0.0]), &f);
        assert_eq!(sides, vec!["y1", "x1"]);
    }

    #[test]
    fn a_turned_board_has_grain_but_no_front() {
        // mesh axes: x thin, y 500, z 700 in the design's x, z, y
        assert_eq!(mesh_axes([18.0, 500.0, 700.0], [18.0, 700.0, 500.0]), Some(([0, 2, 1], false)));
        assert_eq!(mesh_axes([18.0, 500.0, 700.0], [18.0, 500.0, 700.0]), Some(([0, 1, 2], true)));
        assert_eq!(mesh_axes([18.0, 500.0, 500.0], [500.0, 18.0, 500.0]), None);
        let f = frame([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [0, 2, 1], false);
        let (sides, note) = banded(Edges::Front, Some([0.0, 1.0, 0.0]), &f);
        assert!(sides.is_empty() && note.is_some());
        assert_eq!(banded(Edges::All, None, &f).0.len(), 4);
    }
}
