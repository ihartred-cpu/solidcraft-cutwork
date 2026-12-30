//! A body's mesh, read within what SolidCraft lets one plugin read: `model.mesh` gives at most
//! 8192 vertices and 16384 triangles and refuses more ("mesh exceeds the plugin transfer
//! budget"). A refused command ends the whole run, even when the plugin handles the error
//! (SolidCraft issue #25682), so asking again coarser never runs: a body is only ever asked for
//! a mesh that will fit.
//!
//! - A board (flat and round faces, or no `face_types` from an older app) is meshed once at the
//!   tolerance asked. Flat boards with round holes stay far under the limit.
//! - An imported mesh body has its triangle count in `face_types.mesh`, and tolerance does not
//!   change it: over the limit it is not asked for at all, and fails with the reason.
//! - Any other body may be free-form (a sculpted or textured top). It is meshed first at
//!   `COARSEST`, and its count at the tolerance asked guessed from that, as count × `COARSEST` /
//!   tolerance (a ball 800 across: 960 triangles at 5 mm, 95424 at 0.05). The count does not
//!   follow tolerance smoothly (#25864: 15% finer can triple it), so a finer mesh is only asked
//!   for where the guess leaves three times room under the limit; otherwise the coarse mesh,
//!   which has been seen to fit, is used. A body meshed coarser than asked says so.
//! - A free-form body with a face picked to V-carve is lettering: spline sides extruded, whose
//!   count grows far slower than that guess (a 90 mm "SHOP": 546 triangles at 5 mm, 2292 at 0.05,
//!   where the guess says 54600). Stopping at the first guess left the letters faceted, so it is
//!   stepped finer, each step guessed the same way from the mesh before it.
//!
//! Once `model.mesh` takes a `max_triangles` (proposed in #25864), the coarse mesh and the guess
//! can go: ask at the tolerance with that cap.

use crate::Run;
use serde_json::{json, Value};

/// The most one `model.mesh` reply may hold: more is refused, and the run with it.
const MAX_TRIANGLES: u64 = 16384;
const MAX_VERTICES: u64 = 8192;
/// What a finer mesh may be guessed to hold: about a third of the limit, as the guess can be off
/// threefold (#25864).
const AIM_TRIANGLES: f64 = 5000.0;
const AIM_VERTICES: f64 = 2500.0;
/// The coarsest tolerance (mm) a mesh is asked at, and the one a free-form body is first meshed at.
const COARSEST: f64 = 5.0;

/// Whether a body may have free-form faces, from `inspect.measure`'s `face_types`: any kind but
/// flat (`plane`), round (`cylinder`) and an imported mesh's triangles (`mesh`).
pub fn free_form(body: &Value) -> bool {
    body["face_types"].as_object().is_some_and(|t| {
        t.iter().any(|(k, n)| !matches!(k.as_str(), "plane" | "cylinder" | "mesh") && n.as_u64().unwrap_or(0) > 0)
    })
}

/// How a body is meshed.
enum Way {
    /// Once, at the tolerance asked.
    Once,
    /// At `COARSEST` first, then as fine as that says will fit.
    Probe,
    /// Not at all: an imported mesh of this many triangles, more than the limit.
    TooBig(u64),
}

/// How a body (as `inspect.measure` gave it) is meshed at `tolerance`.
fn way(body: &Value, tolerance: f64) -> Way {
    match body["face_types"]["mesh"].as_u64() {
        // a closed mesh has about half as many vertices as triangles (the ball: 482 for 960)
        Some(n) if n > MAX_TRIANGLES || n / 2 + 2 > MAX_VERTICES => Way::TooBig(n),
        Some(_) => Way::Once,
        None if free_form(body) && tolerance < COARSEST => Way::Probe,
        None => Way::Once,
    }
}

/// The most finer meshes asked in steps after the coarse one, for lettering.
const STEPS: usize = 5;

/// The most `model.mesh` commands `read` sends for a body at `tolerance`.
pub fn calls(body: &Value, tolerance: f64, lettered: bool) -> usize {
    match way(body, tolerance) {
        Way::Once => 1,
        Way::Probe if lettered => 1 + STEPS,
        Way::Probe => 2,
        Way::TooBig(_) => 0,
    }
}

/// The tolerance (mm) to mesh a free-form body at, from its mesh at `from` (`triangles`,
/// `vertices`): the one asked if the counts guessed there leave three times room under the
/// limit, else the finest that does (to the next 0.01 mm up), but never coarser than `from`.
fn finest_tolerance(triangles: usize, vertices: usize, from: f64, tolerance: f64) -> f64 {
    let fits = (triangles as f64 / AIM_TRIANGLES).max(vertices as f64 / AIM_VERTICES) * from;
    if fits <= tolerance {
        return tolerance.min(from);
    }
    ((fits * 100.0).ceil() / 100.0).min(from)
}

fn mesh_at(name: &str, tolerance: f64, run: Run) -> Result<Value, String> {
    run("model.mesh", json!({"body": name, "tolerance": tolerance}))
}

/// A body's mesh at `tolerance` (held to `COARSEST`), or as near as the limit allows, with a
/// warning when it is coarser than asked. `body` is the body as `inspect.measure` gave it,
/// `lettered` whether a face of it was picked to V-carve.
pub fn read(name: &str, body: &Value, tolerance: f64, lettered: bool, run: Run) -> Result<(Value, Option<String>), String> {
    let asked = tolerance.min(COARSEST);
    match way(body, tolerance) {
        Way::Once => Ok((mesh_at(name, asked, run)?, None)),
        Way::TooBig(n) => Err(format!(
            "too many triangles for SolidCraft's plugin limit ({n}; a plugin may read {MAX_TRIANGLES} \
             triangles and {MAX_VERTICES} vertices): use Reduce Mesh on it first"
        )),
        Way::Probe => {
            let (mut mesh, mut at) = (mesh_at(name, COARSEST, run)?, COARSEST);
            for _ in 0..if lettered { STEPS } else { 1 } {
                let count = |key: &str| mesh[key].as_array().map_or(0, Vec::len);
                let t = finest_tolerance(count("triangles"), count("positions"), at, asked);
                // a step that would barely change the mesh is not worth a command
                if t >= at || (at < COARSEST && t > asked && t > 0.8 * at) {
                    break;
                }
                (mesh, at) = (mesh_at(name, t, run)?, t);
            }
            let note = (at > asked).then(|| {
                format!("meshed at {at} mm, coarser than the {asked} mm asked, to keep within SolidCraft's limit on a plugin's mesh: its curved edges may be off by up to {at} mm")
            });
            Ok((mesh, note))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execute;

    #[test]
    fn a_free_form_body_is_meshed_as_fine_as_three_times_room_allows() {
        // small enough at 0.05: as asked
        assert_eq!(finest_tolerance(40, 22, 5.0, 0.05), 0.05);
        assert_eq!(finest_tolerance(0, 0, 5.0, 0.05), 0.05);
        // the ball 800 across (960 triangles, 482 vertices at 5 mm): its vertices decide
        let t = finest_tolerance(960, 482, 5.0, 0.05);
        assert_eq!(t, 0.97);
        assert!(960.0 * 5.0 / t <= AIM_TRIANGLES && 482.0 * 5.0 / t <= AIM_VERTICES);
        // asked coarser than it needs: as asked
        assert_eq!(finest_tolerance(960, 482, 5.0, 2.0), 2.0);
        // the coarse mesh already past the aim: the coarse mesh, never coarser
        assert_eq!(finest_tolerance(6000, 3002, 5.0, 0.05), COARSEST);
        assert_eq!(finest_tolerance(40, 22, 5.0, 8.0), COARSEST);
    }

    #[test]
    fn the_faces_say_how_a_body_is_meshed() {
        let board = json!({"face_types": {"plane": 6, "cylinder": 4}});
        let sculpted = json!({"face_types": {"plane": 5, "bspline_surface": 1}});
        assert_eq!(calls(&board, 0.05, false), 1);
        assert_eq!(calls(&json!({"name": "from an older app"}), 0.05, false), 1);
        assert_eq!(calls(&sculpted, 0.05, false), 2);
        assert_eq!(calls(&sculpted, 5.0, false), 1);
        assert_eq!(calls(&json!({"face_types": {"mesh": 12000}}), 0.05, false), 1);
        assert_eq!(calls(&json!({"face_types": {"mesh": 20000}}), 0.05, false), 0);
        assert!(!free_form(&json!({"face_types": {"plane": 6, "sphere": 0}})));
    }

    /// A 600 x 300 x 18 board whose two faces are an `n` × `n` grid each: 4n² triangles.
    fn grid_board(n: usize) -> Value {
        let mut pos = Vec::new();
        for z in [0.0, 18.0] {
            for j in 0..=n {
                for i in 0..=n {
                    pos.push(json!([600.0 * i as f64 / n as f64, 300.0 * j as f64 / n as f64, z]));
                }
            }
        }
        let at = |face: usize, i: usize, j: usize| face * (n + 1) * (n + 1) + j * (n + 1) + i;
        let mut tris = Vec::new();
        for j in 0..n {
            for i in 0..n {
                let (a, b, c, d) = (at(1, i, j), at(1, i + 1, j), at(1, i + 1, j + 1), at(1, i, j + 1));
                tris.push(json!([a, b, c]));
                tris.push(json!([a, c, d]));
                let (a, b, c, d) = (at(0, i, j), at(0, i + 1, j), at(0, i + 1, j + 1), at(0, i, j + 1));
                tris.push(json!([a, c, b]));
                tris.push(json!([a, d, c]));
            }
        }
        json!({"positions": pos, "triangles": tris})
    }

    /// A design of a board and two free-form bodies of `k / tolerance` triangles: "Large"
    /// (k 4800, about the ball's) and "Modest" (k 50). Its `model.mesh` refuses what is over the
    /// limit, as SolidCraft does (and would end the run); every mesh asked is kept in `asked`.
    fn design(asked: &mut Vec<(String, f64, bool)>) -> impl FnMut(&str, Value) -> Result<Value, String> + '_ {
        move |command: &str, args: Value| match command {
            "inspect.measure" if args["names_only"] == true => {
                Ok(json!({"bodies": [{"name": "Board"}, {"name": "Large"}, {"name": "Modest"}]}))
            }
            "inspect.measure" => Ok(json!({"bodies": [
                {"name": "Board", "material": "MDF", "face_types": {"plane": 6, "cylinder": 2}},
                {"name": "Large", "material": "Oak", "face_types": {"plane": 5, "bspline_surface": 1}},
                {"name": "Modest", "material": "Oak", "face_types": {"bspline_surface": 3}}]})),
            "component.list" => Ok(json!({"components": []})),
            "model.mesh" => {
                let (name, t) = (args["body"].as_str().unwrap().to_string(), args["tolerance"].as_f64().unwrap());
                let k = match name.as_str() {
                    "Large" => 4800.0,
                    "Modest" => 50.0,
                    _ => {
                        asked.push((name, t, true));
                        return Ok(grid_board(1));
                    }
                };
                let n = ((k / t / 4.0).sqrt().ceil() as usize).max(1);
                let fits = 4 * n * n <= 16384 && 2 * (n + 1) * (n + 1) <= 8192;
                asked.push((name, t, fits));
                if fits {
                    Ok(grid_board(n))
                } else {
                    Err(format!("invalid parameters for model.mesh: mesh exceeds the plugin transfer budget: {} triangles, at most 16384", 4 * n * n))
                }
            }
            other => panic!("unexpected {other}"),
        }
    }

    #[test]
    fn no_mesh_is_asked_that_the_app_would_refuse() {
        let mut asked = Vec::new();
        let out = execute("flatten", &json!({"tolerance": 0.05}), &mut design(&mut asked)).unwrap();
        assert!(asked.iter().all(|a| a.2), "a mesh past the limit was asked: {asked:?}");
        assert_eq!(out["count"], 3, "{out}");
        let of = |name: &str| asked.iter().filter(|a| a.0 == name).map(|a| a.1).collect::<Vec<_>>();
        // a board: once, as asked
        assert_eq!(of("Board"), [0.05]);
        // modest: the coarse mesh, then as asked
        assert_eq!(of("Modest"), [5.0, 0.05]);
        // large: the coarse mesh, then coarser than asked, with a warning
        let large = of("Large");
        assert_eq!(large[0], 5.0);
        assert!(large.len() == 2 && large[1] > 0.05 && large[1] < 5.0, "{large:?}");
        let panel = |name: &str| out["panels"].as_array().unwrap().iter().find(|p| p["name"] == name).unwrap().clone();
        let warned = |name: &str| panel(name)["warnings"].to_string().contains("coarser than the 0.05 mm asked");
        assert!(warned("Large") && !warned("Modest") && !warned("Board"));
        assert_eq!(panel("Large")["size"], json!([600.0, 300.0]));
        // asked at 5 mm, a free-form body is meshed once
        let mut again = Vec::new();
        execute("flatten", &json!({"tolerance": 5.0, "match": "Large"}), &mut design(&mut again)).unwrap();
        assert_eq!(again, [("Large".to_string(), 5.0, true)]);
    }

    #[test]
    fn a_mesh_body_past_the_limit_is_not_asked_for() {
        let mut meshed = Vec::new();
        let mut run = |command: &str, args: Value| match command {
            "inspect.measure" if args["names_only"] == true => Ok(json!({"bodies": [{"name": "Scan"}, {"name": "Lid"}]})),
            "inspect.measure" => Ok(json!({"bodies": [
                {"name": "Scan", "face_types": {"mesh": 95424}}, {"name": "Lid", "face_types": {"mesh": 8}}]})),
            "model.mesh" => {
                meshed.push(args["body"].as_str().unwrap().to_string());
                Ok(grid_board(1))
            }
            _ => Ok(json!({"components": []})),
        };
        let out = execute("flatten", &json!({}), &mut run).unwrap();
        assert_eq!(meshed, ["Lid"]);
        assert_eq!(out["failed"][0]["name"], "Scan");
        assert!(out["failed"][0]["reason"].as_str().unwrap().contains("Reduce Mesh"), "{out}");
    }

    #[test]
    fn a_free_form_bodys_coarse_mesh_counts_toward_the_run() {
        // 130 free-form bodies need 260 meshes, more than one run may send; 130 boards do not
        let names: Vec<Value> = (0..130).map(|i| json!({"name": format!("Top {i}")})).collect();
        let fake = |kind: &'static str| {
            let names = names.clone();
            move |command: &str, args: Value| match command {
                "inspect.measure" if args["names_only"] == true => Ok(json!({"bodies": names})),
                "inspect.measure" => Ok(json!({"bodies": names.iter().map(|n| json!({
                    "name": n["name"], "face_types": {kind: 1}})).collect::<Vec<_>>()})),
                "model.mesh" => Ok(grid_board(1)),
                _ => Ok(json!({"components": []})),
            }
        };
        let e = execute("flatten", &json!({}), &mut fake("bspline_surface")).unwrap_err();
        assert!(e.contains("narrow it with Name contains"), "{e}");
        assert_eq!(execute("flatten", &json!({}), &mut fake("plane")).unwrap()["count"], 130);
    }
}
