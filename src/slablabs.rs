//! Parts sliced by SlabLabs (stacked and interlocked slicing, another SolidCraft plugin). Its Run
//! puts the slices in a component `SlabLabs Output` (later runs `SlabLabs Output (2)`, ...), each
//! slice a flat body named by its set and number (`A-3`, `B-2`, `A-4.1` for an island), with a
//! `SlabLabs working copy` of the source there too when it scaled or hollowed it. It hides the
//! source body, and "Generate as new" hides the earlier output, but the app tells a plugin
//! nothing of what is hidden: so the newest output is the one cut, and the source (the body whose
//! box holds the middle of the slices) and every working copy are left out by name and place.

use serde_json::Value;
use std::collections::HashSet;

/// The output component's name, as SlabLabs gives it.
const OUTPUT: &str = "SlabLabs Output";

/// The scaled or hollowed copy SlabLabs slices instead of the source (`SL2 SlabLabs working copy`
/// in a later series).
pub fn is_working_copy(name: &str) -> bool {
    name.ends_with("SlabLabs working copy")
}

/// Which run an output component is: `SlabLabs Output` 1, `SlabLabs Output (3)` 3.
fn run_number(component: &str) -> Option<u32> {
    let rest = component.strip_prefix(OUTPUT)?;
    if rest.is_empty() {
        return Some(1);
    }
    rest.strip_prefix(" (")?.strip_suffix(')')?.parse().ok()
}

/// The SlabLabs output in a design, from `component.list` (compact, with bodies).
#[derive(Debug, Default)]
pub struct Job {
    /// The newest output component's name.
    pub output: String,
    /// The bodies (by definition) of the newest output: the parts to cut.
    pub parts: HashSet<String>,
    /// The bodies of earlier outputs, which "Generate as new" hid.
    pub older: HashSet<String>,
}

impl Job {
    /// Whether a body (by its definition) is one of the newest output's slices.
    pub fn is_part(&self, definition: &str) -> bool {
        self.parts.contains(definition) && !is_working_copy(definition)
    }
}

pub fn read(list: &Value) -> Option<Job> {
    let mut outputs: Vec<(u32, &str, Vec<&str>)> = Vec::new();
    for c in list["components"].as_array().into_iter().flatten() {
        let Some(name) = c["name"].as_str() else { continue };
        let Some(n) = run_number(name) else { continue };
        let bodies: Vec<&str> = c["bodies"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if !bodies.is_empty() {
            outputs.push((n, name, bodies));
        }
    }
    outputs.sort_by_key(|o| o.0);
    let (_, newest, parts) = outputs.pop()?;
    Some(Job {
        output: newest.to_string(),
        parts: parts.into_iter().map(String::from).collect(),
        older: outputs.into_iter().flat_map(|o| o.2).map(String::from).collect(),
    })
}

/// The body SlabLabs sliced (and hid): one outside every output whose box holds the middle of the
/// slices' boxes. `boxes` are (definition, low corner, high corner) of every body measured.
pub fn sources<'a>(job: &Job, boxes: &[(&'a str, [f64; 3], [f64; 3])]) -> Vec<&'a str> {
    let slices: Vec<&(&str, [f64; 3], [f64; 3])> = boxes.iter().filter(|b| job.is_part(b.0)).collect();
    if slices.is_empty() {
        return Vec::new();
    }
    let lo = [0, 1, 2].map(|i| slices.iter().map(|b| b.1[i]).fold(f64::MAX, f64::min));
    let hi = [0, 1, 2].map(|i| slices.iter().map(|b| b.2[i]).fold(f64::MIN, f64::max));
    let mid = [0, 1, 2].map(|i| (lo[i] + hi[i]) / 2.0);
    let thin = slices.iter().map(|b| [0, 1, 2].map(|i| b.2[i] - b.1[i]).into_iter().fold(f64::MAX, f64::min)).fold(f64::MAX, f64::min);
    (boxes.iter())
        .filter(|b| !job.parts.contains(b.0) && !job.older.contains(b.0) && !is_working_copy(b.0))
        // a board elsewhere that happens to cross the middle is no thicker than the slices
        .filter(|b| [0, 1, 2].map(|i| b.2[i] - b.1[i]).into_iter().fold(f64::MAX, f64::min) > 1.5 * thin)
        .filter(|b| (0..3).all(|i| b.1[i] - 1e-6 <= mid[i] && mid[i] <= b.2[i] + 1e-6))
        .map(|b| b.0)
        .collect()
}

/// The report's note on cutting SlabLabs parts with a router.
pub const KERF_NOTE: &str = "SlabLabs parts: set SlabLabs Manufacturing > Kerf handling to External. \
The router post already runs outside each outline, so SlabLabs' own kerf offset would cut every part and slot that much loose.";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn list() -> Value {
        json!({"components": [
            {"id": 0, "name": "Design", "bodies": ["Cat", "Shelf"]},
            {"id": 3, "name": "SlabLabs Output", "bodies": ["A-1", "A-2"]},
            {"id": 5, "name": "SlabLabs Output (2)", "bodies": ["A-1 ", "B-1", "SL2 SlabLabs working copy"]},
            {"id": 7, "name": "Nested Sheet DXF", "bodies": []},
            {"id": 9, "name": "SlabLabs Output notes", "bodies": ["X"]}]})
    }

    #[test]
    fn the_newest_output_is_cut_and_earlier_ones_are_not() {
        let job = read(&list()).unwrap();
        assert_eq!(job.output, "SlabLabs Output (2)");
        assert!(job.is_part("B-1"));
        assert!(!job.is_part("SL2 SlabLabs working copy"));
        assert!(job.older.contains("A-2"));
        assert!(read(&json!({"components": [{"name": "Base", "bodies": ["Base Side L"]}]})).is_none());
        assert_eq!(run_number("SlabLabs Output (12)"), Some(12));
        assert_eq!(run_number("SlabLabs Outputs"), None);
    }

    #[test]
    fn the_source_is_the_thick_body_round_the_slices() {
        let job = read(&list()).unwrap();
        let boxes = [
            ("B-1", [0.0, 47.0, 0.0], [300.0, 53.0, 200.0]),
            ("A-1 ", [72.0, 0.0, 0.0], [78.0, 200.0, 200.0]),
            ("Cat", [0.0, 0.0, 0.0], [300.0, 200.0, 200.0]),
            // a shelf through the middle, as thin as a slice
            ("Shelf", [-100.0, 0.0, 97.0], [400.0, 200.0, 103.0]),
            ("Far", [1000.0, 0.0, 0.0], [1300.0, 200.0, 200.0]),
        ];
        assert_eq!(sources(&job, &boxes), vec!["Cat"]);
    }
}
