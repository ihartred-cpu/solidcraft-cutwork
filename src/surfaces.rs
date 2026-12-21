//! What layflat knows of the Millwork Surfaces plugin's claddings (plugin id `surfaces`), in one
//! place, as `woodwork.rs` is for Woodwork's cabinets.
//!
//! A cladding is a component (`Cladding 1`, or the name given in Clad surface) whose metadata
//! holds the key `plugin.surfaces`. Its bodies are its own, named `<cladding> <role>`, a
//! pattern's copies `<cladding> <role> (2)`, and they are modelled in the cladding's own frame:
//! x along the face, z up it, y out of it (so `model.mesh`, which is component-local, gives
//! "up the wall" as z whatever way the wall faces).
//!
//! The roles mirror Millwork Surfaces' `build.rs` (solidcraft-surfaces 0.1.0, 2026-12-21). When
//! it makes a new kind of part, add its role here: a role this file does not know is laid flat
//! like any board, if its shape lets it.

use serde_json::Value;

/// The key of a cladding's record in its component's metadata.
pub const KEY: &str = "plugin.surfaces";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A flat sheet part: nested. `up` = its grain runs up the face (the wall's height), so every
    /// panel on a wall shows its grain the same way; else along its longest side.
    Sheet { up: bool },
    /// A strip (slat, batten, stile, rail, trim, furring...): cut from lumber on the saw in
    /// Nick's shop (2026-12-21), left out of the sheets and listed.
    Lumber,
    /// Hanging hardware (bought): left out.
    Hardware,
    /// A moulding swept round a bay, mitred: run on the moulder, left out.
    Moulding,
    /// A profiled board (rebated, bevelled, ribbed or finned section): made on the moulder or
    /// shaper from solid stock, left out.
    Profiled,
}

/// Every role Millwork Surfaces names its parts by, and what each is to the router. A role
/// that is sometimes a flat box and sometimes not (a pyramid or ridge relief tile) is a sheet
/// part here, and `flat` leaves out the odd shapes.
const ROLES: [(&str, Kind); 33] = [
    // panels: the grain runs up the wall
    ("Panel", Kind::Sheet { up: true }),
    ("Bay panel", Kind::Sheet { up: true }),
    ("Facet", Kind::Sheet { up: true }),
    ("Plain zone", Kind::Sheet { up: true }),
    ("Patch", Kind::Sheet { up: true }),
    ("Fluted board", Kind::Sheet { up: true }),
    ("Relief backing", Kind::Sheet { up: true }),
    // the backing sheets, behind everything: along their longest side
    ("Backer", Kind::Sheet { up: false }),
    // relief tiles: small flat blocks cut from sheet when they are square-edged
    ("Relief tile", Kind::Sheet { up: false }),
    ("Relief step", Kind::Sheet { up: false }),
    // strips: from lumber
    ("Slat", Kind::Lumber),
    ("Board", Kind::Lumber),
    ("Batten", Kind::Lumber),
    ("Zone slat", Kind::Lumber),
    ("Wave slat", Kind::Lumber),
    ("Stile", Kind::Lumber),
    ("Rail", Kind::Lumber),
    ("Cap rail", Kind::Lumber),
    ("Plinth", Kind::Lumber),
    ("Beam", Kind::Lumber),
    ("Cross beam", Kind::Lumber),
    ("Coffer step", Kind::Lumber),
    ("Trim", Kind::Lumber),
    ("Casing", Kind::Lumber),
    ("Furring", Kind::Lumber),
    // not from a flat sheet
    ("Star Zero", Kind::Hardware),
    ("Z-bar wall", Kind::Hardware),
    ("Z-bar panel", Kind::Hardware),
    ("Bay moulding", Kind::Moulding),
    ("Shiplap", Kind::Profiled),
    ("Lap board", Kind::Profiled),
    ("Rib", Kind::Profiled),
    ("Fin", Kind::Profiled),
];

/// A cladding's part: the cladding, its role and the part's name in it (`Slat (2)`).
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub cladding: String,
    pub role: &'static str,
    pub kind: Kind,
    pub part: String,
}

/// The role a body's name ends in after its cladding's name, read past a copy's ` (2)`.
fn role_of(rest: &str) -> Option<(&'static str, Kind)> {
    let mut base = rest;
    while let Some((head, n)) = base.strip_suffix(')').and_then(|b| b.rsplit_once(" (")) {
        if n.parse::<u32>().is_err() {
            break;
        }
        base = head;
    }
    ROLES.iter().find(|(r, _)| *r == base).copied()
}

/// The components that may be claddings: those holding a body named `<component> <role>`. Each
/// is then asked for its metadata (`is_cladding`), so a cabinet that happens to have a `Rail`
/// is not read as one.
pub fn candidates(list: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for c in list["components"].as_array().into_iter().flatten() {
        let Some(name) = c["name"].as_str().filter(|n| !n.is_empty()) else { continue };
        let ours = (c["bodies"].as_array().into_iter().flatten()).filter_map(Value::as_str).any(|b| {
            b.strip_prefix(name).and_then(|r| r.strip_prefix(' ')).and_then(role_of).is_some()
        });
        if ours && !out.iter().any(|o| o == name) {
            out.push(name.to_string());
        }
    }
    out
}

/// Whether `component.metadata`'s answer is a Millwork Surfaces cladding's.
pub fn is_cladding(meta: &Value) -> bool {
    meta["metadata"][KEY].is_object()
}

/// A body (by its definition's name) as a part of one of the `claddings`, the longest name that
/// fits first (`Cladding 1` and `Cladding 12`).
pub fn part_of(definition: &str, claddings: &[String]) -> Option<Part> {
    let mut by_length: Vec<&String> = claddings.iter().collect();
    by_length.sort_by_key(|c| std::cmp::Reverse(c.len()));
    by_length.into_iter().find_map(|c| {
        let rest = definition.strip_prefix(c.as_str())?.strip_prefix(' ')?;
        let (role, kind) = role_of(rest)?;
        Some(Part { cladding: c.clone(), role, kind, part: rest.to_string() })
    })
}

/// Why a part that is not cut from a flat sheet is left out, for the report.
pub fn left_out_note(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Sheet { .. } => None,
        Kind::Lumber => Some("strip: cut from lumber on the saw, not from a sheet"),
        Kind::Hardware => Some("hanging hardware: bought, not cut"),
        Kind::Moulding => Some("moulding: run on the moulder and mitred, not cut from a flat sheet"),
        Kind::Profiled => Some("profiled board: run on the moulder or shaper from solid stock, not cut from a flat sheet"),
    }
}

/// A Star Zero insert as Millwork Surfaces models it: a 1 in round, 0.51 in long, into the wall
/// from the back of the face parts. Star Hanger's 320 Zero clips press into a 1 in hole (their
/// 910 Forstner bit), one in the panel's back and one in the wall or backer facing it.
pub const STAR_DIAMETER: f64 = 25.4;
pub const STAR_LENGTH: f64 = 0.51 * 25.4;

/// The mouth of each Star Zero hole a laid part gets: `stars` are the inserts' back ends (the
/// plane between the face parts and the backing) in the cladding's frame, `lo`/`hi` the part's
/// mesh box in the same frame. A face part (lying out of the wall, toward -y) is bored on its
/// back at its `hi.y`; a backer on its front at its `lo.y`. A hole whose round would run off the
/// part is not bored.
pub fn star_mouths(stars: &[[f64; 3]], lo: [f64; 3], hi: [f64; 3]) -> Vec<[f64; 3]> {
    let r = STAR_DIAMETER / 2.0;
    let on = |a: f64, b: f64| (a - b).abs() < 0.5;
    stars
        .iter()
        .filter(|s| s[0] - r >= lo[0] - 0.01 && s[0] + r <= hi[0] + 0.01 && s[2] - r >= lo[2] - 0.01 && s[2] + r <= hi[2] + 0.01)
        .filter_map(|s| {
            if on(s[1], hi[1]) {
                Some([s[0], hi[1], s[2]])
            } else if on(s[1], lo[1]) {
                Some([s[0], lo[1], s[2]])
            } else {
                None
            }
        })
        .collect()
}

/// A closed mesh's volume (mm³), from its triangles.
fn volume(mesh: &Value) -> f64 {
    let pts: Vec<[f64; 3]> = (mesh["positions"].as_array().into_iter().flatten())
        .filter_map(|p| Some([p[0].as_f64()?, p[1].as_f64()?, p[2].as_f64()?]))
        .collect();
    let mut v = 0.0;
    for t in mesh["triangles"].as_array().into_iter().flatten() {
        let i: Option<Vec<&[f64; 3]>> = (0..3).map(|k| t[k].as_u64().and_then(|i| pts.get(i as usize))).collect();
        let Some(i) = i else { continue };
        let (a, b, c) = (i[0], i[1], i[2]);
        v += a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0]);
    }
    (v / 6.0).abs()
}

fn area(ring: &[[f64; 2]]) -> f64 {
    let n = ring.len();
    ((0..n).map(|i| {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        a[0] * b[1] - b[0] * a[1]
    }))
    .sum::<f64>()
    .abs()
        / 2.0
}

/// Whether a laid part is a flat slab: its solid is its outline (less its through holes) the
/// whole thickness, within 2 %. A wave slat's sloped face, a pyramid tile or any other shaped
/// section is not, and is left out as profiled.
pub fn flat(mesh: &Value, outline: &[[f64; 2]], holes: &[Vec<[f64; 2]>], thickness: f64) -> bool {
    let slab = (area(outline) - holes.iter().map(|h| area(h)).sum::<f64>()) * thickness;
    slab > 0.0 && (volume(mesh) - slab).abs() <= 0.02 * slab
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn box_mesh(s: [f64; 3]) -> Value {
        let at = |i: usize, far: bool| if far { s[i] } else { 0.0 };
        let corners: Vec<Value> = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0), (0, 0, 1), (1, 0, 1), (1, 1, 1), (0, 1, 1)]
            .iter()
            .map(|&(x, y, z)| json!([at(0, x == 1), at(1, y == 1), at(2, z == 1)]))
            .collect();
        json!({"positions": corners, "triangles": [[0,1,5],[0,5,4],[1,2,6],[1,6,5],[2,3,7],[2,7,6],[3,0,4],[3,4,7],
                                                   [0,3,2],[0,2,1],[4,5,6],[4,6,7]]})
    }

    #[test]
    fn a_claddings_parts_are_read_by_role_past_their_copy_number() {
        let c = vec!["Cladding 1".to_string(), "Cladding 12".to_string()];
        let p = part_of("Cladding 1 Slat (4)", &c).unwrap();
        assert_eq!((p.cladding.as_str(), p.role, p.part.as_str()), ("Cladding 1", "Slat", "Slat (4)"));
        assert_eq!(part_of("Cladding 12 Panel", &c).unwrap().cladding, "Cladding 12");
        assert_eq!(part_of("Cladding 1 Bay panel", &c).unwrap().kind, Kind::Sheet { up: true });
        assert_eq!(part_of("Cladding 1 Furring (3)", &c).unwrap().kind, Kind::Lumber);
        assert_eq!(part_of("Cladding 1 Star Zero (31)", &c).unwrap().kind, Kind::Hardware);
        assert_eq!(part_of("Cladding 1 Rib (7)", &c).unwrap().kind, Kind::Profiled);
        assert!(part_of("Cladding 1 Widget", &c).is_none());
        assert!(part_of("Base Rail front", &c).is_none());
    }

    #[test]
    fn candidates_are_components_holding_a_role_named_body() {
        let list = json!({"components": [
            {"name": "Base", "bodies": ["Base Side L", "Base Rail front"]},
            {"name": "Lobby wall", "bodies": ["Lobby wall Backer", "Lobby wall Panel (2)"]},
            {"name": "Odd", "bodies": ["Odd Rail"]}]});
        // "Odd" has a body named like a cladding's: its metadata decides
        assert_eq!(candidates(&list), ["Lobby wall", "Odd"]);
        assert!(is_cladding(&json!({"metadata": {"plugin.surfaces": {"spec": 1}}})));
        assert!(!is_cladding(&json!({"metadata": {}})));
    }

    #[test]
    fn a_star_lands_on_the_panel_back_or_the_backer_front_it_meets() {
        let stars = [[100.0, -19.05, 100.0], [5.0, -19.05, 100.0], [100.0, -40.0, 100.0]];
        // a panel out from -19.05 to -38.1: the first only (the second runs off its edge)
        assert_eq!(star_mouths(&stars, [0.0, -38.1, 0.0], [600.0, -19.05, 1200.0]), [[100.0, -19.05, 100.0]]);
        // the backer behind it, from -19.05 to 0
        assert_eq!(star_mouths(&stars, [0.0, -19.05, 0.0], [1200.0, 0.0, 2400.0]), [[100.0, -19.05, 100.0]]);
    }

    #[test]
    fn a_box_is_flat_and_a_sloped_slat_is_not() {
        let sq = [[0.0, 0.0], [600.0, 0.0], [600.0, 300.0], [0.0, 300.0]];
        assert!(flat(&box_mesh([600.0, 300.0, 19.05]), &sq, &[], 19.05));
        // a wedge (half the box) laid on its back is not
        let wedge = json!({"positions": [[0,0,0],[600,0,0],[600,300,0],[0,300,0],[0,0,19.05],[0,300,19.05]],
            "triangles": [[0,2,1],[0,3,2],[0,1,4],[3,5,2],[1,2,5],[1,5,4],[0,4,5],[0,5,3]]});
        assert!(!flat(&wedge, &sq, &[], 19.05));
    }
}
