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

/// The newest library version CamCraft wrote when this was made (its `tool_library.rs`). CamCraft
/// raises it when an older reader would misjudge a tool, so a newer file is not guessed at.
const NEWEST: u64 = 11;

/// A name as the machine knows it: without the mark Cutwork's own export puts on it.
fn plain(name: &str) -> &str {
    let name = name.trim();
    name.strip_suffix(MARK).map_or(name, str::trim_end)
}

/// One bit looked up in a library.
struct Bit<'a> {
    def: &'a Value,
    dia: f64,
}

/// The bit called `name`, which must be there once and be a `kind` of tool.
fn find<'a>(rows: &'a [Value], file: &str, what: &str, name: &str, kind: &str) -> Result<Bit<'a>, String> {
    let words = |k: &str| match k {
        "end_mill" => "end mill".to_string(),
        "taper" => "V-bit (taper)".to_string(),
        other => other.replace('_', " "),
    };
    let named = |r: &Value| r["name"].as_str().map(|n| plain(n).to_string());
    let hits: Vec<&Value> = rows.iter().filter(|r| named(r).as_deref() == Some(name)).collect();
    let choices = || {
        let all: Vec<String> = (rows.iter())
            .filter(|r| r["definition"]["kind"] == kind)
            .filter_map(|r| Some(format!("{} (Ø{})", named(r)?, num_short(r["definition"]["diameter"].as_f64()?))))
            .collect();
        if all.is_empty() { format!("it has no {}", words(kind)) } else { format!("its {} tools: {}", words(kind), all.join(", ")) }
    };
    let def = match hits.as_slice() {
        [one] => &one["definition"],
        [] if name.is_empty() => return Err(format!("{file}: type the {what}'s name from the library; {}", choices())),
        [] => return Err(format!("{file}: no tool called `{name}` for the {what}; {}", choices())),
        _ => return Err(format!("{file}: {} tools are called `{name}`; rename all but one in CamCraft", hits.len())),
    };
    if def["kind"] != kind {
        let is = words(def["kind"].as_str().unwrap_or("tool with no kind"));
        return Err(format!("{file}: `{name}`, named as the {what}, is listed as {is}, not {}", words(kind)));
    }
    if def["cutter_hand"] == "left" {
        return Err(format!("{file}: the {what} `{name}` is a left-hand cutter, and Cutwork's programs turn the spindle forward"));
    }
    let dia = def["diameter"].as_f64().filter(|d| *d > 0.0).ok_or_else(|| format!("{file}: `{name}` has no diameter"))?;
    Ok(Bit { def, dia })
}

/// Takes the sizes of the named bits from a CamCraft library, so they are typed in one place:
/// the router, the groove routers and the V-bit (when named). Which bit does what stays the
/// form's or the tooling file's, by name, since a library does not say. Lengths, speeds and feeds
/// are not read. Returns report.txt's lines; anything missing or unclear is an error.
pub fn import(bytes: &[u8], file: &str, opts: &Opts, tools: &mut Tooling) -> Result<String, String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("{file}: not a CamCraft tool library (bad JSON: {e})"))?;
    if v["format"] != "camcraft-tools" {
        return Err(format!("{file}: not a CamCraft tool library (no camcraft-tools format tag)"));
    }
    match v["version"].as_u64() {
        Some(1..=NEWEST) => {}
        _ => return Err(format!("{file}: library version {} is not one this Cutwork reads (1 to {NEWEST}); update Cutwork", v["version"])),
    }
    if !v["units"].is_null() && v["units"] != "mm" {
        return Err(format!("{file}: the library's units are {}, not mm", v["units"]));
    }
    let rows = v["tools"].as_array().ok_or_else(|| format!("{file}: the library has no tool list"))?;
    let mut used: Vec<String> = Vec::new();
    // speeds and feeds stay the form's: say so where the library's differ
    let mut note_bit = |what: &str, name: &str, bit: &Bit, feed: f64| {
        let mut line = format!("  {what} {name}: Ø{} mm from the library", num_short(bit.dia));
        let differs = |k: &str, ours: f64| bit.def[k].as_f64().filter(|x| *x > 0.0 && ours > 0.0 && (x - ours).abs() > 0.5);
        if let Some(x) = differs("feed", feed) {
            line.push_str(&format!("; its feed there is {} mm/min, G-code uses {}", num_short(x), num_short(feed)));
        }
        if let Some(x) = differs("rpm", opts.rpm) {
            line.push_str(&format!("; its speed there is {} rpm, G-code uses {}", num_short(x), num_short(opts.rpm)));
        }
        used.push(line);
    };

    let router = plain(&tools.router_tool).to_string();
    let bit = find(rows, file, "router", &router, "end_mill")?;
    if !(1.0..=50.0).contains(&bit.dia) {
        return Err(format!("{file}: the router `{router}` is Ø{} mm; a router is 1 to 50 mm", num_short(bit.dia)));
    }
    note_bit("router", &router, &bit, opts.feed);
    tools.router_tool = router;
    tools.router_dia = bit.dia;

    for (name, dia) in tools.groove_tools.iter_mut() {
        *name = plain(name).to_string();
        let bit = find(rows, file, "groove router", name, "end_mill")?;
        if *dia > 0.0 && (*dia - bit.dia).abs() > 0.01 {
            return Err(format!(
                "{file}: groove router `{name}` is Ø{} mm in the library but typed as {}; leave the size off",
                num_short(bit.dia), num_short(*dia)
            ));
        }
        note_bit("groove router", name, &bit, opts.feed);
        *dia = bit.dia;
    }

    if !tools.v_tool.is_empty() {
        let name = plain(&tools.v_tool).to_string();
        let bit = find(rows, file, "V-bit", &name, "taper")?;
        if bit.def["tip_form"].as_str().is_some_and(|t| t != "sharp") {
            return Err(format!("{file}: V-bit `{name}` has a flat or ball tip; Cutwork only plans for a sharp point"));
        }
        let angle = (bit.def["tip_angle"].as_f64())
            .filter(|a| (10.0..=170.0).contains(a))
            .ok_or_else(|| format!("{file}: V-bit `{name}` needs a tip angle of 10 to 170 degrees"))?;
        note_bit("V-bit", &name, &bit, tools.carve_feed);
        tools.v_tool = name;
        tools.v_angle = angle;
        tools.v_dia = bit.dia;
    }
    Ok(format!(
        "Bit sizes from the CamCraft library {file} (flute lengths are not read; check reach yourself):\n{}\n",
        used.join("\n")
    ))
}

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

    fn library_of(rows: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({"format": "camcraft-tools", "version": 1, "units": "mm", "tools": rows})).unwrap()
    }

    fn row(name: &str, kind: &str, dia: f64, angle: f64) -> Value {
        json!({"name": name, "definition": {"kind": kind, "diameter": dia, "tip_angle": angle, "rpm": 18000.0, "feed": 4000.0}})
    }

    fn named(router: &str, grooves: &[(&str, f64)], v: &str) -> Tooling {
        let groove_tools = grooves.iter().map(|(n, d)| (n.to_string(), *d)).collect();
        Tooling { router_tool: router.into(), groove_tools, v_tool: v.into(), ..Tooling::default() }
    }

    #[test]
    fn named_bits_take_their_sizes_from_the_library() {
        let lib = library_of(json!([row("1_2CS", "end_mill", 12.7, 0.0), row("R6", "end_mill", 6.35, 0.0), row("V60", "taper", 19.0, 60.0)]));
        let mut t = named("1_2CS", &[("R6", 0.0)], "V60");
        let note = import(&lib, "shop.camtools", &Opts::default(), &mut t).unwrap();
        assert_eq!((t.router_dia, t.groove_tools[0].1, t.v_dia, t.v_angle), (12.7, 6.35, 19.0, 60.0));
        assert!(note.contains("its feed there is 4000 mm/min, G-code uses 2500"), "{note}");
    }

    #[test]
    fn cutworks_own_library_reads_back_under_the_machines_names() {
        let tools = Tooling { router_tool: "1_2CS".into(), router_dia: 12.7, groove_tools: vec![("R6".into(), 6.35)], v_tool: "V90".into(), ..Tooling::default() };
        let (text, _) = library(&tools, &Opts::default(), Some(1));
        let mut t = named("1_2CS", &[("R6 - SET LENGTHS", 6.35)], "V90");
        import(text.as_bytes(), FILE, &Opts::default(), &mut t).unwrap();
        assert_eq!((t.router_tool.as_str(), t.router_dia, t.groove_tools[0].0.as_str(), t.v_angle), ("1_2CS", 12.7, "R6", 90.0));
    }

    #[test]
    fn a_missing_wrong_or_doubled_bit_stops_the_run() {
        let lib = library_of(json!([
            row("R12", "end_mill", 12.0, 0.0), row("Twin", "end_mill", 6.0, 0.0), row("Twin - SET LENGTHS", "end_mill", 8.0, 0.0),
            row("D8", "drill", 8.0, 118.0), row("Flat V", "taper", 12.0, 90.0),
        ]));
        let mut flat: Value = serde_json::from_slice(&lib).unwrap();
        flat["tools"][4]["definition"]["tip_form"] = json!("flat");
        let lib = serde_json::to_vec(&flat).unwrap();
        let err = |mut t: Tooling| import(&lib, "shop.camtools", &Opts::default(), &mut t).unwrap_err();
        let e = err(named("", &[], ""));
        assert!(e.contains("type the router's name") && e.contains("R12 (Ø12)"), "{e}");
        assert!(err(named("r12", &[], "")).contains("no tool called `r12`"));
        assert!(err(named("Twin", &[], "")).contains("2 tools are called"));
        assert!(err(named("D8", &[], "")).contains("listed as drill, not end mill"));
        assert!(err(named("R12", &[("R3", 0.0)], "")).contains("no tool called `R3`"));
        assert!(err(named("R12", &[("R12", 6.35)], "")).contains("leave the size off"));
        assert!(err(named("R12", &[], "Flat V")).contains("flat or ball tip"));
        let newer = br#"{"format":"camcraft-tools","version":12,"tools":[]}"#;
        assert!(import(newer, "n", &Opts::default(), &mut named("R12", &[], "")).unwrap_err().contains("version 12"));
        assert!(import(b"{}", "n", &Opts::default(), &mut named("R12", &[], "")).unwrap_err().contains("not a CamCraft"));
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
