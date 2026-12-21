//! The machine's tools, kept apart from any one post so every post reads the same set.
//!
//! Tooling comes from the export form, or from `tooling.json` in the output folder so a shop
//! types its tool table once. Nothing shop-specific is a default: names and the bore map belong
//! to each machine. The file is a plain tool list:
//!
//! ```json
//! {
//!   "router":   {"name": "R12", "dia": 12.7},
//!   "grooves":  [{"name": "R6", "dia": 6.35}],
//!   "v_bit":    {"name": "V90", "angle": 90, "below": 0.3},
//!   "saw":      {"name": "SAW", "kerf": 4.0, "dia": 120},
//!   "bore_map": [{"model": 7, "machine": 8}],
//!   "steps":    {"pass_depth": 6, "peck_depth": 10}
//! }
//! ```
//!
//! Every key is optional; a missing one keeps the form's default.

use serde_json::{json, Value};

/// The tooling file's name in the output folder, unless the form names another.
pub const FILE: &str = "tooling.json";

/// The tools a post cuts with.
#[derive(Debug, Clone, PartialEq)]
pub struct Tooling {
    /// The router's tool name in the machine's tool table; empty leaves it to the machine.
    pub router_tool: String,
    /// The router's diameter, mm.
    pub router_dia: f64,
    /// Smaller routers for grooves narrower than the main one: (tool name, diameter mm).
    pub groove_tools: Vec<(String, f64)>,
    /// The V-bit for mitred ends; empty writes no V cuts and cuts mitred ends square.
    pub v_tool: String,
    /// The V-bit's included angle, degrees: 90 cuts a 45° mitre.
    pub v_angle: f64,
    /// How far the V-bit's tip goes below the board, mm, so the mitre is cut clean through.
    pub v_extra: f64,
    /// The saw blade for straight grooves that run edge to edge; empty routes every groove.
    pub saw_tool: String,
    /// The blade's kerf (cut width), mm.
    pub saw_kerf: f64,
    /// The blade's diameter, mm: how far its cut runs out past a groove's end at the top face.
    pub saw_dia: f64,
    /// Bore diameters drilled with another bit: (in the model, on the machine), mm.
    pub bore_map: Vec<(f64, f64)>,
    /// How deep each router pass goes, mm; 0 leaves it to the post (Biesse CIX: the full depth in
    /// one pass; G-code: `gcode_pass_depth`).
    pub pass_depth: f64,
    /// How deep each drill peck goes before the drill comes up to clear chips, mm; 0 leaves it to
    /// the post (Biesse CIX: one plunge; G-code: the pass depth, at most twice the drill).
    pub peck_depth: f64,
}

impl Default for Tooling {
    fn default() -> Self {
        Tooling {
            router_tool: String::new(),
            router_dia: 12.0,
            groove_tools: Vec::new(),
            v_tool: String::new(),
            v_angle: 90.0,
            v_extra: 0.3,
            saw_tool: String::new(),
            saw_kerf: 4.0,
            saw_dia: 120.0,
            bore_map: Vec::new(),
            pass_depth: 0.0,
            peck_depth: 0.0,
        }
    }
}

/// `NAME:DIA` pairs, comma separated (`R6:6.35, R3:3.175`). A pair that does not read is
/// an error naming it.
pub fn parse_tools(s: &str) -> Result<Vec<(String, f64)>, String> {
    s.split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (name, dia) = p.rsplit_once(':').ok_or_else(|| format!("groove tool `{p}`: write NAME:DIA"))?;
            let dia: f64 = dia.trim().parse().map_err(|_| format!("groove tool `{p}`: the diameter is not a number"))?;
            if name.trim().is_empty() || dia <= 0.0 {
                return Err(format!("groove tool `{p}`: needs a name and a diameter above 0"));
            }
            Ok((name.trim().to_string(), dia))
        })
        .collect()
}

/// `MODEL=MACHINE` diameter pairs, comma separated (`7=8`).
pub fn parse_bore_map(s: &str) -> Result<Vec<(f64, f64)>, String> {
    s.split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (a, b) = p.split_once('=').ok_or_else(|| format!("bore map `{p}`: write MODEL=MACHINE, as 7=8"))?;
            match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
                (Ok(a), Ok(b)) if a > 0.0 && b > 0.0 => Ok((a, b)),
                _ => Err(format!("bore map `{p}`: both sides must be diameters above 0")),
            }
        })
        .collect()
}

impl Tooling {
    /// From the export form's tool fields.
    pub fn from_options(options: &Value) -> Result<Tooling, String> {
        let text = |k: &str| options[k].as_str().unwrap_or("").trim().to_string();
        Ok(Tooling {
            router_tool: text("router_tool"),
            router_dia: options["router_dia"].as_f64().unwrap_or(12.7),
            groove_tools: parse_tools(&text("groove_tools"))?,
            v_tool: text("v_tool"),
            v_angle: options["v_angle"].as_f64().unwrap_or(90.0),
            v_extra: options["v_extra"].as_f64().unwrap_or(0.3).max(0.0),
            saw_tool: text("saw_tool"),
            saw_kerf: options["saw_kerf"].as_f64().filter(|k| *k > 0.0).unwrap_or(4.0),
            saw_dia: options["saw_dia"].as_f64().filter(|d| *d > 0.0).unwrap_or(120.0),
            bore_map: parse_bore_map(&text("bore_map"))?,
            pass_depth: step(options, "pass_depth", "Router depth per pass")?,
            peck_depth: step(options, "peck_depth", "Drill peck depth")?,
        })
    }

    /// From a tooling file (see the module notes). A key that is missing keeps `base`'s value;
    /// one that is there but does not read is an error naming it.
    pub fn from_json(v: &Value, base: &Tooling) -> Result<Tooling, String> {
        if !v.is_object() {
            return Err("the tooling file is not a JSON object".into());
        }
        let mut t = base.clone();
        let name = |v: &Value, what: &str| -> Result<String, String> {
            match &v["name"] {
                Value::Null => Ok(String::new()),
                Value::String(s) => Ok(s.trim().to_string()),
                _ => Err(format!("tooling file: {what} name must be text")),
            }
        };
        let positive = |v: &Value, what: &str| -> Result<f64, String> {
            v.as_f64().filter(|d| *d > 0.0).ok_or_else(|| format!("tooling file: {what} must be a number above 0"))
        };
        let r = &v["router"];
        if !r.is_null() {
            t.router_tool = name(r, "router")?;
            if !r["dia"].is_null() {
                t.router_dia = positive(&r["dia"], "router dia")?;
            }
        }
        if let Some(gs) = v.get("grooves") {
            let gs = gs.as_array().ok_or("tooling file: grooves must be a list")?;
            t.groove_tools = gs
                .iter()
                .map(|g| {
                    let n = name(g, "groove")?;
                    if n.is_empty() {
                        return Err("tooling file: every groove router needs a name".to_string());
                    }
                    Ok((n, positive(&g["dia"], "groove dia")?))
                })
                .collect::<Result<_, String>>()?;
        }
        let vb = &v["v_bit"];
        if !vb.is_null() {
            t.v_tool = name(vb, "v_bit")?;
            if !vb["angle"].is_null() {
                t.v_angle = positive(&vb["angle"], "v_bit angle")?;
            }
            if !vb["below"].is_null() {
                t.v_extra = vb["below"].as_f64().filter(|d| *d >= 0.0).ok_or("tooling file: v_bit below must be 0 or more")?;
            }
        }
        let sw = &v["saw"];
        if !sw.is_null() {
            t.saw_tool = name(sw, "saw")?;
            if !sw["kerf"].is_null() {
                t.saw_kerf = positive(&sw["kerf"], "saw kerf")?;
            }
            if !sw["dia"].is_null() {
                t.saw_dia = positive(&sw["dia"], "saw dia")?;
            }
        }
        let st = &v["steps"];
        if !st.is_null() {
            if !st.is_object() {
                return Err("tooling file: steps must be an object".into());
            }
            for (key, slot) in [("pass_depth", &mut t.pass_depth), ("peck_depth", &mut t.peck_depth)] {
                if !st[key].is_null() {
                    *slot = st[key].as_f64().filter(|d| *d >= 0.0).ok_or_else(|| format!("tooling file: steps {key} must be 0 or more"))?;
                }
            }
        }
        if let Some(bm) = v.get("bore_map") {
            let bm = bm.as_array().ok_or("tooling file: bore_map must be a list")?;
            t.bore_map = bm
                .iter()
                .map(|b| Ok((positive(&b["model"], "bore_map model")?, positive(&b["machine"], "bore_map machine")?)))
                .collect::<Result<_, String>>()?;
        }
        Ok(t)
    }

    /// The tooling file for this set, read back by `from_json`.
    pub fn to_json(&self) -> Value {
        json!({
            "router": {"name": self.router_tool, "dia": self.router_dia},
            "grooves": self.groove_tools.iter().map(|(n, d)| json!({"name": n, "dia": d})).collect::<Vec<_>>(),
            "v_bit": {"name": self.v_tool, "angle": self.v_angle, "below": self.v_extra},
            "saw": {"name": self.saw_tool, "kerf": self.saw_kerf, "dia": self.saw_dia},
            "bore_map": self.bore_map.iter().map(|(m, b)| json!({"model": m, "machine": b})).collect::<Vec<_>>(),
            "steps": {"pass_depth": self.pass_depth, "peck_depth": self.peck_depth},
        })
    }

    /// The machine's diameter for a bore the model has at `dia`.
    pub fn bore_dia(&self, dia: f64) -> f64 {
        self.bore_map.iter().find(|(m, _)| (m - dia).abs() < 0.01).map_or(dia, |&(_, b)| b)
    }

    /// One line per tool, for report.txt.
    pub fn summary(&self) -> String {
        let or_none = |s: &str| if s.is_empty() { "(no name)".to_string() } else { s.to_string() };
        let mut s = format!("  router {} Ø{}\n", or_none(&self.router_tool), self.router_dia);
        for (n, d) in &self.groove_tools {
            s.push_str(&format!("  groove {n} Ø{d}\n"));
        }
        if !self.v_tool.is_empty() {
            s.push_str(&format!("  V-bit {} {}°\n", self.v_tool, self.v_angle));
        }
        if !self.saw_tool.is_empty() {
            s.push_str(&format!("  saw {} kerf {} Ø{}\n", self.saw_tool, self.saw_kerf, self.saw_dia));
        }
        for (m, b) in &self.bore_map {
            s.push_str(&format!("  bore Ø{m} drilled Ø{b}\n"));
        }
        if self.pass_depth > 0.0 {
            s.push_str(&format!("  router passes {} deep\n", self.pass_depth));
        }
        if self.peck_depth > 0.0 {
            s.push_str(&format!("  drill pecks {} deep\n", self.peck_depth));
        }
        s
    }
}

/// A step depth from the form: missing is 0 (the post's own), below 0 is an error.
fn step(options: &Value, key: &str, title: &str) -> Result<f64, String> {
    match &options[key] {
        Value::Null => Ok(0.0),
        v => v.as_f64().filter(|d| *d >= 0.0).ok_or_else(|| format!("{title} must be 0 or more")),
    }
}

/// Reads a file from the output folder: `Ok(None)` when it is not there.
pub type Read<'a> = &'a mut dyn FnMut(&str) -> Result<Option<Vec<u8>>, String>;

/// Where the tooling for a run came from, for report.txt.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Form,
    File(String),
    Saved(String),
}

impl Source {
    /// Where the router's size came from, for a message: the tooling file by name, else the form.
    pub fn router_from(&self) -> &str {
        match self {
            Source::File(f) => f,
            Source::Form | Source::Saved(_) => "the form",
        }
    }

    /// report.txt's tooling lines: where the tools came from, then one line per tool.
    pub fn note(&self, tools: &Tooling) -> String {
        let head = match self {
            Source::Form => "Tooling from the form:\n".to_string(),
            Source::File(f) => format!("Tooling from {f} (the form's tool fields were not used):\n"),
            Source::Saved(f) => format!("Tooling from the form, saved to {f}:\n"),
        };
        head + &tools.summary()
    }
}

/// The run's tooling: with `save_tooling`, the form's fields (which the caller then writes to the
/// file); otherwise, with `use_tooling_file`, the tooling file when it is there, filling in over the
/// form; otherwise the form. `tooling_file` names the file (empty: never read or save one).
/// The file is read only when asked: SolidCraft cancels the whole run (the form's preview too) on
/// a read the folder's grant does not allow, even when the plugin would carry on without the file.
pub fn resolve(options: &Value, read: Read) -> Result<(Tooling, Source), String> {
    let form = Tooling::from_options(options)?;
    let file = options["tooling_file"].as_str().unwrap_or(FILE).trim().to_string();
    if file.is_empty() {
        return Ok((form, Source::Form));
    }
    if options["save_tooling"].as_bool().unwrap_or(false) {
        return Ok((form, Source::Saved(file)));
    }
    if !options["use_tooling_file"].as_bool().unwrap_or(false) {
        return Ok((form, Source::Form));
    }
    match read(&file)? {
        None => Ok((form, Source::Form)),
        Some(bytes) => {
            let v: Value = serde_json::from_slice(&bytes).map_err(|e| format!("{file}: not JSON: {e}"))?;
            Ok((Tooling::from_json(&v, &form).map_err(|e| format!("{file}: {e}"))?, Source::File(file)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shop() -> Tooling {
        Tooling {
            router_tool: "R12".into(),
            router_dia: 12.7,
            groove_tools: vec![("R6".into(), 6.35)],
            v_tool: "V90".into(),
            v_angle: 90.0,
            v_extra: 0.5,
            saw_tool: "SAW4".into(),
            saw_kerf: 4.0,
            saw_dia: 120.0,
            bore_map: vec![(7.0, 8.0)],
            pass_depth: 6.0,
            peck_depth: 10.0,
        }
    }

    #[test]
    fn the_file_reads_back_what_it_wrote() {
        let t = shop();
        assert_eq!(Tooling::from_json(&t.to_json(), &Tooling::default()).unwrap(), t);
    }

    #[test]
    fn a_missing_key_keeps_the_form() {
        let base = shop();
        let t = Tooling::from_json(&json!({"router": {"name": "R10", "dia": 10}}), &base).unwrap();
        assert_eq!((t.router_tool.as_str(), t.router_dia), ("R10", 10.0));
        assert_eq!(t.groove_tools, base.groove_tools);
        assert_eq!(t.bore_map, base.bore_map);
    }

    #[test]
    fn a_bad_entry_is_named() {
        let e = Tooling::from_json(&json!({"grooves": [{"name": "R6", "dia": -1}]}), &Tooling::default()).unwrap_err();
        assert!(e.contains("groove dia"), "{e}");
        assert!(Tooling::from_json(&json!([1]), &Tooling::default()).is_err());
    }

    #[test]
    fn resolve_prefers_the_file_unless_saving() {
        let file = serde_json::to_vec(&shop().to_json()).unwrap();
        let mut read = |p: &str| Ok(if p == FILE { Some(file.clone()) } else { None });
        // never read unless asked
        let mut never = |_: &str| -> Result<Option<Vec<u8>>, String> { panic!("read without use_tooling_file") };
        assert_eq!(resolve(&json!({"router_tool": "X"}), &mut never).unwrap().1, Source::Form);
        let (t, src) = resolve(&json!({"use_tooling_file": true}), &mut read).unwrap();
        assert_eq!((t, src), (shop(), Source::File(FILE.into())));
        let (t, src) = resolve(&json!({"router_tool": "X", "save_tooling": true}), &mut read).unwrap();
        assert_eq!((t.router_tool.as_str(), src), ("X", Source::Saved(FILE.into())));
        let (t, src) = resolve(&json!({"router_tool": "X", "tooling_file": "", "use_tooling_file": true}), &mut read).unwrap();
        assert_eq!((t.router_tool.as_str(), src), ("X", Source::Form));
        // no file there: the form
        let mut none = |_: &str| Ok(None);
        assert_eq!(resolve(&json!({"router_tool": "X", "use_tooling_file": true}), &mut none).unwrap().1, Source::Form);
    }

    #[test]
    fn steps_come_from_the_form_or_the_file() {
        let t = Tooling::from_options(&json!({"pass_depth": 6, "peck_depth": 9.5})).unwrap();
        assert_eq!((t.pass_depth, t.peck_depth), (6.0, 9.5));
        // missing: the post's own
        let t = Tooling::from_options(&json!({})).unwrap();
        assert_eq!((t.pass_depth, t.peck_depth), (0.0, 0.0));
        assert!(Tooling::from_options(&json!({"peck_depth": -1})).unwrap_err().contains("Drill peck depth"));
        // a file without steps keeps the form's; one with steps sets them
        let base = shop();
        let t = Tooling::from_json(&json!({"router": {"name": "R10"}}), &base).unwrap();
        assert_eq!((t.pass_depth, t.peck_depth), (6.0, 10.0));
        let t = Tooling::from_json(&json!({"steps": {"peck_depth": 4}}), &base).unwrap();
        assert_eq!((t.pass_depth, t.peck_depth), (6.0, 4.0));
        assert!(Tooling::from_json(&json!({"steps": {"pass_depth": -2}}), &base).is_err());
        assert!(shop().summary().contains("drill pecks 10 deep"));
    }

    #[test]
    fn parse_errors_name_the_pair() {
        assert!(parse_tools("R6").unwrap_err().contains("R6"));
        assert_eq!(parse_bore_map("7=8, 5=5").unwrap(), vec![(7.0, 8.0), (5.0, 5.0)]);
        assert!(parse_bore_map("7-8").is_err());
    }
}
