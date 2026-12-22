//! What Cutwork knows of the Woodwork plugin's body names, in one place: which of its bodies
//! are not boards for the router, and a board's banded edges and grain axis by its part name.
//! A Woodwork body is named `<cabinet> <part>`; these rules read the name only.
//!
//! They mirror Woodwork's own, the union of these branches (a body any of them leaves out of
//! the boards is left out here):
//! - TomasDJo/solidcraft-woodwork 0.8.0 (tag `v0.8.0`, 2da9962, which is `main`; `develop` at
//!   609f868 has the same rules): `hardware::is_model` and `strip_length`, `fittings::is_foot`
//!   and `is_glass`, and the cut list's `role`.
//! - ihartred-cpu/solidcraft-woodwork `feat/face-frames` (7483403): `fittings::is_face_frame`.
//! - ihartred-cpu/solidcraft-woodwork `solidcraft-woodwork-custom` (f33ac3e), and its commits
//!   not pushed yet (up to 3ebe035: aluminium frame doors, side-by-side drawers): `alu::is_bar`,
//!   and `role` reading a `Rollout` part as a `Drawer` part.
//!
//! When Woodwork makes a new kind of body or part, or names one differently, change this file
//! and the names in its test, which come from those branches' sources and tests.
//!
//! The geometry in `role.rs` also leans on a few of Woodwork's names: a cabinet is found by its
//! `<cabinet> Side L`, its width and front by its `Back` (and `Back return`), else its front by
//! its first `Door...` or `Drawer <n> Front`; a drawer's `Box front` with no `Front` is its front.
//!
//! What a name cannot tell is not here: a bought drawer box (the custom branch's Drawer box
//! Bought, or its metal box system), which Woodwork finds in the carcass's hole names, and solid
//! timber (a base's timber frame) or a worktop bought as stock (in oak), which it finds by the
//! material.

/// The ends of the names of Woodwork's bodies that are not boards, after a copy's suffix:
const NOT_BOARDS: [&str; 7] = [
    // hardware models: a joint's fastener (0.4.0), a shelf's clip on pilaster strips (0.6.0)
    " fastener", " clip",
    // an aluminium frame door's bars (custom, not pushed): bought with the door
    " alu stile L", " alu stile R", " alu rail bottom", " alu rail top",
    // a glass door's pane (0.6.0), or an aluminium door's insert (`<door> AF016 gunmetal satin glass`)
    " glass",
];

/// Whether a Woodwork body is not a board for the router, by its name: a hardware model (a hinge
/// or slide `HW ...`, a joint's fastener, a shelf's clip, a pilaster strip), an aluminium door's
/// bar, a glass pane, a leg or a caster (metal, bought), or a face frame's part (solid wood,
/// cut on the saw from timber, never on a sheet). A copy's suffix (`... clip (2)`) is read past.
pub fn not_a_board(name: &str) -> bool {
    let name = copy_of(name);
    name.starts_with("HW ")
        || NOT_BOARDS.iter().any(|end| name.ends_with(end))
        || strip_length(name).is_some()
        || numbered(name, " Leg ")
        || numbered(name, " Caster ")
        || name.contains(" Face frame ")
}

/// A body's name without a copy's suffix, as many as it has: ` (2)` on a pattern's copy (four
/// clips under a shelf, a row of fasteners), ` (Base:2)` on a copied component's body as
/// `inspect.measure` names it. A pilaster strip's ` (684 mm)` is its own.
fn copy_of(mut name: &str) -> &str {
    while let Some((head, tail)) = name.strip_suffix(')').and_then(|n| n.rsplit_once(" (")) {
        if tail.parse::<u32>().is_err() && !tail.contains(':') {
            break;
        }
        name = head;
    }
    name
}

/// A pilaster strip's length, from its name `<board> pilaster <row> (<length> mm)`. Only the
/// name's end counts, so the boards of a cabinet called `Oak pilaster cabinet` are none.
fn strip_length(name: &str) -> Option<&str> {
    let (head, length) = name.strip_suffix(')')?.rsplit_once(" (")?;
    let mm = length.strip_suffix(" mm")?.parse::<f64>().is_ok();
    (mm && head.contains(" pilaster ")).then_some(length)
}

/// Whether a name ends in `<part><n>`: a leg (`Base Leg 1`, a worktop's `Wing Leg 1`) or a caster.
fn numbered(name: &str, part: &str) -> bool {
    name.rsplit_once(part).is_some_and(|(_, n)| n.parse::<u32>().is_ok())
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
/// side) for a plinth, a drawer or rollout box's side, front or back, or a part we do not know.
pub fn role(part: &str, width: usize) -> (Edges, Option<usize>) {
    let drawer = part.starts_with("Drawer ") || part.starts_with("Rollout ");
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

#[cfg(test)]
mod tests {
    use super::*;
    use Edges::{All, Front, FrontTop};

    /// Woodwork's boards, from its sources and tests on the branches above, as (cabinet, part,
    /// banded edges, grain axis) in a cabinet whose width runs along x.
    const BOARDS: [(&str, &str, Edges, Option<usize>); 40] = [
        ("Base", "Side L", Front, Some(2)),
        ("Base", "Side R", Front, Some(2)),
        ("Base", "Top", Front, Some(0)),
        ("Base", "Bottom", Front, Some(0)),
        ("Base", "Top return", Front, Some(1)),
        ("A", "Rail front", Front, Some(0)),
        ("A", "Rail back", Edges::None, Some(0)),
        ("A", "Rail bottom front", Front, Some(0)),
        ("A", "Rail bottom back", Edges::None, Some(0)),
        ("A", "Rail back top", Edges::None, Some(0)),
        ("A", "Rail back bottom", Edges::None, Some(0)),
        ("Wall", "Shelf 1", Front, Some(0)),
        ("Cabinet", "Shelf 1.1", Front, Some(0)),
        ("C", "Shelf 1 return", Front, Some(1)),
        ("Cabinet", "Divider 1", Front, Some(2)),
        ("Cabinet", "Door", All, Some(2)),
        ("Base", "Door L", All, Some(2)),
        ("Cabinet", "Door stile", All, Some(2)),
        ("Cabinet", "Door rail top", All, Some(0)),
        ("Cabinet", "Door rail bottom", All, Some(0)),
        ("B", "Door return rail top", All, Some(1)),
        ("Cabinet", "Door panel", Edges::None, Some(2)),
        ("Cabinet", "Drawer 1 Front", All, Some(2)),
        ("Cabinet", "Drawer 1.2 Front", All, Some(2)), // side by side
        ("Cabinet", "Drawer 1 Front rail bottom", All, Some(0)),
        ("Cabinet", "Drawer 1 Front panel", Edges::None, Some(2)),
        ("Cabinet", "Drawer 1 Bottom", Edges::None, Some(0)),
        ("Cabinet", "Drawer 1 Left", Edges::None, None),
        ("Cabinet", "Drawer 1 Box back", Edges::None, None),
        ("Cabinet", "Drawer 1 False back", Edges::None, None),
        ("Cabinet", "Rollout 1 Bottom", Edges::None, Some(0)),
        ("Cabinet", "Rollout 1 Left", Edges::None, None),
        ("Cabinet", "Rollout 1 Blocking L", Edges::None, None),
        ("Base", "Back", Edges::None, Some(2)),
        ("C", "Back return", Edges::None, Some(2)),
        ("A", "End panel L", FrontTop, Some(2)),
        ("A", "Filler L", Front, Some(2)),
        ("A", "Filler L return", Edges::None, Some(2)),
        ("A", "Plinth", Edges::None, None),
        ("Oak pilaster cabinet", "Side L", Front, Some(2)),
    ];

    /// Woodwork's bodies that are not boards, from the same sources, by kind.
    const LEFT_OUT: [&[&str]; 7] = [
        // hinges and slides, their definitions and copies
        &["HW hinge", "HW hinge crank 18", "HW hinge plate", "HW slide drawer 450 mm",
          "HW slide under 450 mm", "HW hinge plate (Base:1/HW hinge plate:3)",
          "HW slide drawer 450 mm (Base:1/Base Drawer 1:1/HW slide drawer 450 mm:2)"],
        // joints' fasteners and a pattern's copies
        &["K joint Side L Bottom dowels fastener", "K joint Side L Bottom dowels fastener (3)",
          "K joint Side L Bottom cam housing fastener", "K joint Side L Bottom confirmat fastener"],
        // shelf clips and pilaster strips: a wall cabinet as Woodwork 0.8.0 made it, a corner's
        &["Wall Shelf 1 clip", "Wall Shelf 1 clip (2)", "Wall Shelf 1 clip (3)", "Wall Shelf 1 clip (4)",
          "Cabinet Shelf 1.1 clip (3)", "Corner Shelf 1 Back return clip (2)",
          "Wall Side L pilaster front (684 mm)", "Wall Side L pilaster back (684 mm)",
          "Wall Side R pilaster front (684 mm)", "Wall Side R pilaster back (684 mm)",
          "Cabinet Divider 1 pilaster front left (652 mm)", "Oak pilaster cabinet Side L pilaster back (652 mm)"],
        // aluminium frame doors' bars and inserts (custom)
        &["Base Door L alu stile L", "Base Door L alu stile R", "Base Door L alu rail bottom",
          "Base Door L alu rail top", "A Door AF016 gunmetal satin glass", "B Door AF017 X mirror glass"],
        // glass panes
        &["A Door L glass", "B Door return glass", "Cabinet Drawer 1 Front glass"],
        // legs and casters
        &["A Leg 1", "A 2 Leg 1", "Base Caster 1", "A 3 Caster 2", "Worktop Wing Leg 1"],
        // face frames (feat/face-frames)
        &["Cabinet Face frame stile L", "Cabinet Face frame top rail", "Cabinet Face frame bottom rail",
          "Cabinet Face frame rail 1", "Cabinet Face frame mullion 1"],
    ];

    #[test]
    fn woodwork_boards_are_kept_with_their_banding_and_grain() {
        for (cabinet, part, edges, grain) in BOARDS {
            let name = format!("{cabinet} {part}");
            assert!(!not_a_board(&name), "{name} is a board");
            assert_eq!(role(part, 0), (edges, grain), "{name}");
        }
        // a board's copy, and boards of no cabinet (a worktop, a base's frame and caster block)
        for name in ["Base Side L (2)", "Base Side L (Base:2)", "Worktop 1", "Base Frame front", "Base Block 1"] {
            assert!(!not_a_board(name), "{name} is a board");
        }
    }

    #[test]
    fn woodwork_hardware_glass_feet_and_face_frames_are_not_boards() {
        for name in LEFT_OUT.iter().flat_map(|kind| kind.iter()) {
            assert!(not_a_board(name), "{name} is not a board");
            // nor a copy of one, in a pattern or a copied component
            assert!(not_a_board(&format!("{name} (2)")), "{name} (2)");
            assert!(not_a_board(&format!("{name} (Wall:2)")), "{name} (Wall:2)");
        }
    }

    #[test]
    fn a_copys_suffix_is_read_past_but_a_strips_length_is_kept() {
        assert_eq!(copy_of("Wall Shelf 1 clip (2) (Wall:2)"), "Wall Shelf 1 clip");
        assert_eq!(copy_of("Wall Side L pilaster front (684 mm)"), "Wall Side L pilaster front (684 mm)");
        assert_eq!(strip_length("Oak pilaster cabinet Side L pilaster dado front"), None);
        assert_eq!(copy_of("Oak (rift) Side L"), "Oak (rift) Side L");
    }
}
