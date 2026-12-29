//! The run's tools as a CamCraft tool library (`.camtools`, version 1, millimetres), so bits set
//! up here are set up in CamCraft too: import it there with File > import tool library.
//!
//! Format: CamCraft's `crates/app/src/tool_library.rs` (github.com/NeoTech/Camcraft).
//!
//! CamCraft wants numbers Cutwork has no field for. Speeds and feeds come from the G-code fields.
//! Flute, shank and holder sizes are stand-ins that err short and wide, so CamCraft complains
//! about a deep cut until the real ones are typed in, never the other way round. Every tool's
//! name says so.

use serde_json::{json, Value};

use crate::cix::num_short;
use crate::gcode::Opts;
use crate::tooling::Tooling;

/// The library's name in the output folder.
pub const FILE: &str = "cutwork.camtools";

/// The spindle speed written when the G-code form says 0 (a router switched by hand): CamCraft
/// refuses a cutter with no speed.
const RPM: f64 = 18000.0;

/// Ends every name: CamCraft lists tools by name, so this is seen wherever the tool is picked.
const MARK: &str = " - SET LENGTHS";

/// The holder stand-in: wider than a router's collet nut, sitting right on top of the flutes.
const HOLDER_D: f64 = 63.0;

struct Lib {
    tools: Vec<Value>,
    names: Vec<String>,
}

impl Lib {
    /// Adds a tool under `name` (or `fallback` when the shop left it unnamed). CamCraft refuses
    /// a name twice: the same tool again is left out, a different one gets a number after it.
    fn add(&mut self, name: &str, fallback: String, kind: &str, dia: f64, angle: f64, rpm: f64, feed: f64, number: Option<u32>) {
        let base: String = name.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string();
        let base = if base.is_empty() { fallback } else { base };
        // as little cutting length as the tool can be said to have: one diameter, or for a V-bit
        // the height of its cone
        let flute = if kind == "taper" { dia / 2.0 / (angle / 2.0).to_radians().tan() } else { dia };
        let def = json!({
            "kind": kind, "diameter": dia, "corner_r": 0.0, "tip_angle": angle,
            "flute_len": flute, "shank_d": dia, "shank_len": 0.0, "holder_d": HOLDER_D.max(dia), "holder_len": 40.0,
            "material_group": "wood", "rpm": rpm, "feed": feed,
            "notes": "From Cutwork. Flute, shank and holder sizes are stand-ins, not this tool's: set them before trusting a collision check.",
        });
        let mut name = format!("{base}{MARK}");
        let mut n = 2;
        while let Some(i) = self.names.iter().position(|x| *x == name) {
            if self.tools[i]["definition"] == def {
                return;
            }
            name = format!("{base} ({n}){MARK}");
            n += 1;
        }
        let mut row = json!({"name": name, "definition": def});
        if let Some(number) = number {
            row["number"] = json!(number);
        }
        self.names.push(name);
        self.tools.push(row);
    }
}

/// The library for `tools`, and the lines report.txt gets about it. `router_number` is the
/// router's tool number in the programs (the G-code post always calls it T1).
pub fn library(tools: &Tooling, opts: &Opts, router_number: Option<u32>) -> (String, String) {
    let rpm = if opts.rpm > 0.0 { opts.rpm } else { RPM };
    let mut lib = Lib { tools: Vec::new(), names: Vec::new() };
    let d = tools.router_dia;
    lib.add(&tools.router_tool, format!("Router {} mm", num_short(d)), "end_mill", d, 0.0, rpm, opts.feed, router_number);
    for (k, (name, d)) in tools.groove_tools.iter().enumerate() {
        // the G-code post's number for it, when the programs are G-code
        let number = router_number.map(|_| (crate::gcode::GROOVE_T + k) as u32);
        lib.add(name, format!("Router {} mm", num_short(*d)), "end_mill", *d, 0.0, rpm, opts.feed, number);
    }
    // the form always has a V-bit angle and size; a name is how the shop says it has one
    let mut left_out: Vec<String> = Vec::new();
    if !tools.v_tool.is_empty() {
        if tools.v_angle > 0.0 && tools.v_angle < 180.0 {
            let fallback = format!("V-bit {}°", num_short(tools.v_angle));
            lib.add(&tools.v_tool, fallback, "taper", tools.v_dia, tools.v_angle, rpm, tools.carve_feed, None);
        } else {
            left_out.push(format!("{} (V angle {}°)", tools.v_tool, num_short(tools.v_angle)));
        }
    }
    // the drills the shop has named by size in the bore map
    for &(_, d) in &tools.bore_map {
        lib.add("", format!("Drill {} mm", num_short(d)), "drill", d, 118.0, rpm, opts.plunge_feed, None);
    }
    for saw in [&tools.saw_tool, &tools.fold.tool, &tools.fold_saw.tool] {
        if !saw.is_empty() {
            left_out.push(saw.clone());
        }
    }
    let mut note = format!(
        "CamCraft tool library {FILE}: {}.\n  SET THE FLUTE, SHANK AND HOLDER SIZES in CamCraft before trusting it: Cutwork has none, so \
         they are stand-ins made short on purpose, and deep cuts are flagged until you do. Speeds and feeds are the G-code \
         fields' (V-bit: carve feed).\n",
        lib.names.join(", ")
    );
    if !left_out.is_empty() {
        note.push_str(&format!("  not in it: {}\n", left_out.join(", ")));
    }
    let doc = json!({"format": "camcraft-tools", "version": 1, "units": "mm", "tools": lib.tools});
    (serde_json::to_string_pretty(&doc).unwrap_or_default(), note)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(tools: &Tooling, opts: &Opts, number: Option<u32>) -> (Vec<Value>, String) {
        let (text, note) = library(tools, opts, number);
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!((v["format"].as_str(), v["version"].as_u64(), v["units"].as_str()), (Some("camcraft-tools"), Some(1), Some("mm")));
        (v["tools"].as_array().unwrap().clone(), note)
    }

    #[test]
    fn the_tools_go_across_and_saws_are_named_as_left_out() {
        let tools = Tooling {
            router_tool: "R12".into(),
            router_dia: 12.7,
            groove_tools: vec![("R6".into(), 6.35)],
            v_tool: "V90".into(),
            bore_map: vec![(7.0, 8.0), (7.5, 8.0)],
            saw_tool: "SAW4".into(),
            ..Tooling::default()
        };
        let (rows, note) = read(&tools, &Opts::default(), Some(1));
        let names: Vec<&str> = rows.iter().map(|r| r["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["R12 - SET LENGTHS", "R6 - SET LENGTHS", "V90 - SET LENGTHS", "Drill 8 mm - SET LENGTHS"]);
        assert_eq!((rows[0]["number"].as_u64(), rows[1]["number"].as_u64()), (Some(1), Some(11)));
        assert_eq!(rows[0]["definition"]["diameter"], 12.7);
        assert_eq!(rows[0]["definition"]["feed"], 2500.0);
        assert_eq!(rows[2]["definition"]["kind"], "taper");
        assert_eq!(rows[2]["definition"]["tip_angle"], 90.0);
        assert_eq!(rows[3]["definition"]["kind"], "drill");
        assert!(note.contains("not in it: SAW4"), "{note}");
        // stand-ins err short: a 19 mm cut is past every flute, and the holder sits on the flutes
        for row in &rows {
            let d = &row["definition"];
            assert!(d["flute_len"].as_f64().unwrap() <= d["diameter"].as_f64().unwrap());
            assert_eq!((d["shank_len"].as_f64(), d["holder_d"].as_f64()), (Some(0.0), Some(HOLDER_D)));
        }
    }

    #[test]
    fn unnamed_and_clashing_tools_still_make_a_library_camcraft_takes() {
        let tools = Tooling { router_dia: 6.0, groove_tools: vec![("A".into(), 3.0), ("A".into(), 4.0)], ..Tooling::default() };
        let (rows, _) = read(&tools, &Opts { rpm: 0.0, ..Opts::default() }, None);
        let names: Vec<&str> = rows.iter().map(|r| r["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Router 6 mm - SET LENGTHS", "A - SET LENGTHS", "A (2) - SET LENGTHS"]);
        assert_eq!(rows[0]["definition"]["rpm"], RPM);
    }
}
