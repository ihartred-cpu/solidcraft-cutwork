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
//!   "steps":    {"pass_depth": 6, "peck_depth": 10},
//!   "onion_skin": {"thickness": 0.5, "on": "both", "under_area": 0, "cleanup": true, "cleanup_feed": 50}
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
    /// The V-bit's diameter, mm: with its angle, how deep it can carve.
    pub v_dia: f64,
    /// The deepest a V-carve goes, mm; 0 leaves it to the bit and the board.
    pub carve_depth: f64,
    /// The V-bit's cutting feed for carving, mm/min.
    pub carve_feed: f64,
    /// Biesse CIX: carve moves as ISO lines inside the CIX, not native ROUT paths.
    pub carve_iso: bool,
    /// The saw blade for straight grooves that run edge to edge; empty routes every groove.
    pub saw_tool: String,
    /// The blade's kerf (cut width), mm.
    pub saw_kerf: f64,
    /// The blade's diameter, mm: how far its cut runs out past a groove's end at the top face.
    pub saw_dia: f64,
    /// The folding head for miterfolds.
    pub fold: FoldHead,
    /// The big saw that takes most of a miterfold out ahead of the folding head.
    pub fold_saw: FoldSaw,
    /// Bore diameters drilled with another bit: (in the model, on the machine), mm.
    pub bore_map: Vec<(f64, f64)>,
    /// How deep each router pass goes, mm; 0 leaves it to the post (Biesse CIX: the full depth in
    /// one pass; G-code: `gcode_pass_depth`).
    pub pass_depth: f64,
    /// How deep each drill peck goes before the drill comes up to clear chips, mm; 0 leaves it to
    /// the post (Biesse CIX: one plunge; G-code: the pass depth, at most twice the drill).
    pub peck_depth: f64,
    /// A thin skin left under through cuts to hold parts down: see `OnionSkin`.
    pub onion: OnionSkin,
    /// Name each kind of cut in the CIX (`view::MARK`), for the cut path view. Not a tooling
    /// setting: never set for a program that is written to a file.
    pub marks: bool,
}

/// A folding head: a wide V-rimmed cutter that runs with its axis lying flat, as a saw does.
#[derive(Debug, Clone, PartialEq)]
pub struct FoldHead {
    /// Its name in the machine's tool table; empty cuts no folds with it.
    pub tool: String,
    /// Its diameter, mm: how far its cut runs out past the end of a fold.
    pub dia: f64,
    /// Its width across the V, mm: half of it is as deep as it cuts.
    pub width: f64,
    pub rpm: f64,
    /// Working feed, mm/min.
    pub feed: f64,
    /// Passes a fold is cut in.
    pub passes: u32,
}

impl Default for FoldHead {
    /// The head in the CIX file this was written from.
    fn default() -> Self {
        FoldHead { tool: String::new(), dia: 181.8, width: 61.0, rpm: 4000.0, feed: 4000.0, passes: 4 }
    }
}

/// A big saw blade the machine tilts to 45°, for the sides of a miterfold.
#[derive(Debug, Clone, PartialEq)]
pub struct FoldSaw {
    /// Its name in the machine's tool table; empty cuts no folds with it.
    pub tool: String,
    /// Its diameter, mm: how far its cut runs out past the end of a fold.
    pub dia: f64,
    /// Its cut width, mm.
    pub kerf: f64,
}

impl Default for FoldSaw {
    /// The blade in the program this was written from.
    fn default() -> Self {
        FoldSaw { tool: String::new(), dia: 300.0, kerf: 3.2 }
    }
}

/// Which through cuts an onion skin is left under.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SkinOn {
    Both,
    Outlines,
    Cutouts,
}

impl SkinOn {
    fn id(self) -> &'static str {
        match self {
            SkinOn::Both => "both",
            SkinOn::Outlines => "outlines",
            SkinOn::Cutouts => "cutouts",
        }
    }

    fn parse(s: &str, what: &str) -> Result<SkinOn, String> {
        match s.trim() {
            "" | "both" => Ok(SkinOn::Both),
            "outlines" => Ok(SkinOn::Outlines),
            "cutouts" => Ok(SkinOn::Cutouts),
            other => Err(format!("{what} `{other}`: both, outlines or cutouts")),
        }
    }
}

/// Onion skin: through cuts (outlines, cut-outs) stop `thickness` above the bottom of the board,
/// so the skin holds the part (and a cut-out's waste) in place while the rest of the sheet is
/// cut. With `cleanup`, one last pass at full depth round each skinned path, after every part is
/// cut, takes the skin off; without it the parts are broken out and the skin trimmed by hand.
/// A path with a skin gets no tabs: the skin does their job.
#[derive(Debug, Clone, PartialEq)]
pub struct OnionSkin {
    /// mm left under the cut; 0 is off.
    pub thickness: f64,
    pub on: SkinOn,
    /// Only parts smaller than this, m² (their outline's area); 0 is every part.
    pub under_area: f64,
    /// A final pass round each skinned path that cuts the skin away.
    pub cleanup: bool,
    /// The cleanup pass's feed, % of the cutting feed (posts that write feeds: G-code).
    pub cleanup_feed: f64,
}

impl Default for OnionSkin {
    fn default() -> Self {
        OnionSkin { thickness: 0.0, on: SkinOn::Both, under_area: 0.0, cleanup: false, cleanup_feed: 50.0 }
    }
}

/// What a through cut does about an onion skin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Skin {
    /// Cut through as usual.
    None,
    /// Stop this many mm above the bottom.
    Leave(f64),
    /// A skin was asked for but is not thinner than the board: cut through, and say so.
    TooThick,
}

impl OnionSkin {
    /// The skin for a through cut in a board `t` thick, on a part `area` mm² in size;
    /// `cutout` for an inside cut-out, else the outline.
    pub fn for_cut(&self, t: f64, area: f64, cutout: bool) -> Skin {
        let kind = match self.on {
            SkinOn::Both => true,
            SkinOn::Outlines => !cutout,
            SkinOn::Cutouts => cutout,
        };
        if self.thickness <= 0.0 || !kind || (self.under_area > 0.0 && area >= self.under_area * 1e6) {
            Skin::None
        } else if self.thickness >= t - 0.01 {
            Skin::TooThick
        } else {
            Skin::Leave(self.thickness)
        }
    }

    /// One line for report.txt; empty when off.
    pub fn summary(&self) -> String {
        if self.thickness <= 0.0 {
            return String::new();
        }
        let on = match self.on {
            SkinOn::Both => "outlines and cut-outs",
            SkinOn::Outlines => "outlines",
            SkinOn::Cutouts => "cut-outs",
        };
        let under = if self.under_area > 0.0 { format!(" of parts under {} m²", crate::cix::num_short(self.under_area)) } else { String::new() };
        let end = if self.cleanup {
            format!("cut away by a last pass at {}% feed", crate::cix::num_short(self.cleanup_feed))
        } else {
            "left for the operator".to_string()
        };
        format!("  onion skin {} mm under {on}{under}, {end}\n", crate::cix::num_short(self.thickness))
    }
}

impl Default for Tooling {
    fn default() -> Self {
        Tooling {
            router_tool: String::new(),
            router_dia: 12.0,
            groove_tools: Vec::new(),
            v_tool: String::new(),
            v_angle: 90.0,
            v_dia: 12.7,
            carve_depth: 0.0,
            carve_feed: 2500.0,
            carve_iso: false,
            v_extra: 0.3,
            saw_tool: String::new(),
            saw_kerf: 4.0,
            saw_dia: 120.0,
            fold: FoldHead::default(),
            fold_saw: FoldSaw::default(),
            bore_map: Vec::new(),
            pass_depth: 0.0,
            peck_depth: 0.0,
            onion: OnionSkin::default(),
            marks: false,
        }
    }
}

/// `NAME:DIA` pairs, comma separated (`R6:6.35, R3:3.175`). A pair that does not read is
/// an error naming it.
pub fn parse_tools(s: &str) -> Result<Vec<(String, f64)>, String> {
    parse_groove_tools(s, false)
}

/// `parse_tools`, but with `sized_later` a bare `NAME` is taken too (size 0), for a CamCraft
/// library to fill in.
fn parse_groove_tools(s: &str, sized_later: bool) -> Result<Vec<(String, f64)>, String> {
    s.split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            if sized_later && !p.contains(':') {
                return Ok((p.to_string(), 0.0));
            }
            let (name, dia) = p.rsplit_once(':').ok_or_else(|| format!("groove tool `{p}`: write NAME:DIA"))?;
            let dia: f64 = dia.trim().parse().map_err(|_| format!("groove tool `{p}`: the diameter is not a number"))?;
            if name.trim().is_empty() || dia <= 0.0 {
                return Err(format!("groove tool `{p}`: needs a name and a diameter above 0"));
            }
            Ok((name.trim().to_string(), dia))
        })
        .collect()
}

/// The form's groove routers: the two with their own name and diameter fields, then any more
/// listed in `groove_tools`. One named twice with the same size counts once.
fn form_grooves(options: &Value) -> Result<Vec<(String, f64)>, String> {
    let text = |k: &str| options[k].as_str().unwrap_or("").trim().to_string();
    let sized_later = !text("camtools_file").is_empty();
    let mut out: Vec<(String, f64)> = Vec::new();
    let shown = groove_boxes(options);
    for n in 1..=shown.min(2) {
        let name = text(&format!("groove{n}_tool"));
        let dia = options[format!("groove{n}_dia").as_str()].as_f64().unwrap_or(0.0);
        if name.is_empty() {
            if dia > 0.0 {
                return Err(format!(
                    "Groove router {n} has a diameter ({dia}) but no name: type its name, or set the diameter to 0"
                ));
            }
        } else if dia > 0.0 || sized_later {
            out.push((name, dia.max(0.0)));
        } else {
            return Err(format!(
                "Groove router {n} ({name}) has no diameter: type the size measured off the bit, or clear the name"
            ));
        }
    }
    let more = if shown > 2 { text("groove_tools") } else { String::new() };
    for tool in parse_groove_tools(&more, sized_later)? {
        if !out.contains(&tool) {
            out.push(tool);
        }
    }
    Ok(out)
}

/// How many groove router boxes a machine holding `tool_positions` tools shows: none at 1, one at
/// 2, and at 3 the two boxes and the list, as when the tools are not counted (0).
fn groove_boxes(options: &Value) -> u64 {
    match options["tool_positions"].as_u64() {
        Some(n @ 1..=2) => n - 1,
        _ => 3,
    }
}

/// The groove routers saved but put away by the tool position count, for the report.
pub(crate) fn grooves_put_away(options: &Value) -> Vec<String> {
    let mut all = options.clone();
    all["tool_positions"] = Value::Null;
    let used = form_grooves(options).unwrap_or_default();
    form_grooves(&all).unwrap_or_default().into_iter().filter(|t| !used.contains(t)).map(|t| t.0).collect()
}

/// The first two of a `groove_tools` list as the form's own name and diameter fields, and the
/// rest as a list again: what a setup saved before there were such fields shows. `None` when the
/// list does not read, or is empty.
pub(crate) fn split_grooves(list: &str) -> Option<(Vec<(String, f64)>, String)> {
    let mut tools = parse_groove_tools(list, true).ok().filter(|t| !t.is_empty())?;
    let rest = tools.split_off(tools.len().min(2));
    let rest: Vec<String> = rest.into_iter().map(|(n, d)| if d > 0.0 { format!("{n}:{d}") } else { n }).collect();
    Some((tools, rest.join(",")))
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
    /// What V-carving is planned with; `stepover` is the router's, as a share of it.
    pub(crate) fn cutters(&self, stepover: f64) -> crate::carve::Cutters {
        crate::carve::Cutters { angle: self.v_angle, dia: self.v_dia, max_depth: self.carve_depth, router: self.router_dia, stepover }
    }

    /// From the export form's tool fields.
    pub fn from_options(options: &Value) -> Result<Tooling, String> {
        let text = |k: &str| options[k].as_str().unwrap_or("").trim().to_string();
        Ok(Tooling {
            router_tool: text("router_tool"),
            router_dia: options["router_dia"].as_f64().unwrap_or(12.7),
            groove_tools: form_grooves(options)?,
            // unticked in Machine setup: the name is kept there, and no V-bit is used
            v_tool: if options["has_vbit"] == false { String::new() } else { text("v_tool") },
            v_angle: options["v_angle"].as_f64().unwrap_or(90.0),
            v_extra: options["v_extra"].as_f64().unwrap_or(0.3).max(0.0),
            v_dia: options["v_dia"].as_f64().filter(|d| *d > 0.0).unwrap_or(12.7),
            carve_depth: step(options, "carve_depth", "V-carve depth limit")?,
            carve_feed: options["carve_feed"].as_f64().filter(|f| *f > 0.0).unwrap_or(2500.0),
            carve_iso: options["carve_motion"].as_str() == Some("iso"),
            saw_tool: text("saw_tool"),
            saw_kerf: options["saw_kerf"].as_f64().filter(|k| *k > 0.0).unwrap_or(4.0),
            saw_dia: options["saw_dia"].as_f64().filter(|d| *d > 0.0).unwrap_or(120.0),
            fold: {
                let d = FoldHead::default();
                let num = |k: &str, or: f64| options[k].as_f64().filter(|v| *v > 0.0).unwrap_or(or);
                FoldHead {
                    tool: text("fold_tool"), dia: num("fold_dia", d.dia), width: num("fold_width", d.width),
                    rpm: num("fold_rpm", d.rpm), feed: num("fold_feed", d.feed), passes: num("fold_passes", d.passes as f64).round().max(1.0) as u32,
                }
            },
            fold_saw: {
                let d = FoldSaw::default();
                let num = |k: &str, or: f64| options[k].as_f64().filter(|v| *v > 0.0).unwrap_or(or);
                FoldSaw { tool: text("fold_saw_tool"), dia: num("fold_saw_dia", d.dia), kerf: num("fold_saw_kerf", d.kerf) }
            },
            bore_map: parse_bore_map(&text("bore_map"))?,
            pass_depth: step(options, "pass_depth", "Router depth per pass")?,
            peck_depth: step(options, "peck_depth", "Drill peck depth")?,
            onion: OnionSkin {
                thickness: step(options, "onion_skin", "Onion skin")?,
                on: SkinOn::parse(options["onion_skin_on"].as_str().unwrap_or(""), "Onion skin on")?,
                under_area: step(options, "onion_skin_under", "Onion skin only on parts under")?,
                cleanup: options["onion_skin_cleanup"].as_bool().unwrap_or(false),
                cleanup_feed: match &options["onion_skin_cleanup_feed"] {
                    Value::Null => 50.0,
                    v => v.as_f64().filter(|f| *f > 0.0 && *f <= 100.0).ok_or("Cleanup pass feed must be above 0 and at most 100 %")?,
                },
            },
            marks: false,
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
                    // no size: a CamCraft library's to give (checked by `resolve`)
                    let dia = if g["dia"].is_null() { 0.0 } else { positive(&g["dia"], "groove dia")? };
                    Ok((n, dia))
                })
                .collect::<Result<_, String>>()?;
        }
        let vb = &v["v_bit"];
        if !vb.is_null() {
            t.v_tool = name(vb, "v_bit")?;
            if !vb["angle"].is_null() {
                t.v_angle = positive(&vb["angle"], "v_bit angle")?;
            }
            if !vb["dia"].is_null() {
                t.v_dia = positive(&vb["dia"], "v_bit dia")?;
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
        let fh = &v["folding_head"];
        if !fh.is_null() {
            t.fold.tool = name(fh, "folding_head")?;
            for (key, slot) in [("dia", &mut t.fold.dia), ("width", &mut t.fold.width), ("rpm", &mut t.fold.rpm), ("feed", &mut t.fold.feed)] {
                if !fh[key].is_null() {
                    *slot = positive(&fh[key], &format!("folding_head {key}"))?;
                }
            }
            if !fh["passes"].is_null() {
                t.fold.passes = positive(&fh["passes"], "folding_head passes")?.round().max(1.0) as u32;
            }
        }
        let fs = &v["folding_saw"];
        if !fs.is_null() {
            t.fold_saw.tool = name(fs, "folding_saw")?;
            for (key, slot) in [("dia", &mut t.fold_saw.dia), ("kerf", &mut t.fold_saw.kerf)] {
                if !fs[key].is_null() {
                    *slot = positive(&fs[key], &format!("folding_saw {key}"))?;
                }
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
        let os = &v["onion_skin"];
        if !os.is_null() {
            if !os.is_object() {
                return Err("tooling file: onion_skin must be an object".into());
            }
            let o = &mut t.onion;
            for (key, slot) in [("thickness", &mut o.thickness), ("under_area", &mut o.under_area)] {
                if !os[key].is_null() {
                    *slot = os[key].as_f64().filter(|d| *d >= 0.0).ok_or_else(|| format!("tooling file: onion_skin {key} must be 0 or more"))?;
                }
            }
            if !os["on"].is_null() {
                o.on = SkinOn::parse(os["on"].as_str().ok_or("tooling file: onion_skin on must be text")?, "tooling file: onion_skin on")?;
            }
            if !os["cleanup"].is_null() {
                o.cleanup = os["cleanup"].as_bool().ok_or("tooling file: onion_skin cleanup must be true or false")?;
            }
            if !os["cleanup_feed"].is_null() {
                o.cleanup_feed = os["cleanup_feed"]
                    .as_f64()
                    .filter(|f| *f > 0.0 && *f <= 100.0)
                    .ok_or("tooling file: onion_skin cleanup_feed must be above 0 and at most 100")?;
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
            "v_bit": {"name": self.v_tool, "angle": self.v_angle, "dia": self.v_dia, "below": self.v_extra},
            "saw": {"name": self.saw_tool, "kerf": self.saw_kerf, "dia": self.saw_dia},
            "folding_head": {"name": self.fold.tool, "dia": self.fold.dia, "width": self.fold.width, "rpm": self.fold.rpm,
                             "feed": self.fold.feed, "passes": self.fold.passes},
            "folding_saw": {"name": self.fold_saw.tool, "dia": self.fold_saw.dia, "kerf": self.fold_saw.kerf},
            "bore_map": self.bore_map.iter().map(|(m, b)| json!({"model": m, "machine": b})).collect::<Vec<_>>(),
            "steps": {"pass_depth": self.pass_depth, "peck_depth": self.peck_depth},
            "onion_skin": {
                "thickness": self.onion.thickness, "on": self.onion.on.id(), "under_area": self.onion.under_area,
                "cleanup": self.onion.cleanup, "cleanup_feed": self.onion.cleanup_feed,
            },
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
        if !self.fold.tool.is_empty() {
            let f = &self.fold;
            s.push_str(&format!("  folding head {} Ø{}, {} wide, {} rpm, feed {}, {} passes\n", f.tool, f.dia, f.width, f.rpm, f.feed, f.passes));
        }
        if !self.fold_saw.tool.is_empty() {
            let f = &self.fold_saw;
            s.push_str(&format!("  folding saw {} Ø{}, kerf {} (after it the folding head makes one pass, at the tool table's speeds)\n", f.tool, f.dia, f.kerf));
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
        s.push_str(&self.onion.summary());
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
    /// The machine setup, as `setup::merge` names it.
    Setup(String),
    File(String),
    Saved(String),
}

impl Source {
    /// Where the router's size came from, for a message: the tooling file by name, else the form.
    pub fn router_from(&self) -> &str {
        match self {
            Source::File(f) => f,
            Source::Setup(_) => "the machine setup",
            Source::Form | Source::Saved(_) => "the form",
        }
    }

    /// report.txt's tooling lines: where the tools came from, then one line per tool.
    pub fn note(&self, tools: &Tooling) -> String {
        let head = match self {
            Source::Form => "Tooling from the form:\n".to_string(),
            Source::Setup(s) => format!("Tooling from {s}:\n"),
            Source::File(f) => format!("Tooling from {f} (the tool settings typed in were not used):\n"),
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
    let (tools, source) = resolve_named(options, read)?;
    let library = options["camtools_file"].as_str().unwrap_or("").trim();
    match tools.groove_tools.iter().find(|g| g.1 <= 0.0) {
        Some((name, _)) if library.is_empty() => Err(format!("groove router `{name}` has no diameter")),
        _ => Ok((tools, source)),
    }
}

/// `resolve` before a CamCraft library has had its say: groove routers may still be unsized.
fn resolve_named(options: &Value, read: Read) -> Result<(Tooling, Source), String> {
    let form = Tooling::from_options(options)?;
    let typed = match options[crate::setup::FROM].as_str() {
        Some(from) => Source::Setup(from.to_string()),
        None => Source::Form,
    };
    let file = options["tooling_file"].as_str().unwrap_or(FILE).trim().to_string();
    if file.is_empty() {
        return Ok((form, typed));
    }
    if options["save_tooling"].as_bool().unwrap_or(false) {
        return Ok((form, Source::Saved(file)));
    }
    if !options["use_tooling_file"].as_bool().unwrap_or(false) {
        return Ok((form, typed));
    }
    match read(&file)? {
        None => Ok((form, typed)),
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
            marks: false,
            router_tool: "R12".into(),
            router_dia: 12.7,
            groove_tools: vec![("R6".into(), 6.35)],
            v_tool: "V90".into(),
            v_angle: 90.0,
            v_dia: 12.7,
            carve_depth: 0.0,
            carve_feed: 2500.0,
            carve_iso: false,
            v_extra: 0.5,
            saw_tool: "SAW4".into(),
            saw_kerf: 4.0,
            saw_dia: 120.0,
            fold: FoldHead { tool: "FOLD".into(), dia: 180.0, width: 60.0, rpm: 3500.0, feed: 3000.0, passes: 6 },
            fold_saw: FoldSaw { tool: "BIGSAW".into(), dia: 250.0, kerf: 3.0 },
            bore_map: vec![(7.0, 8.0)],
            pass_depth: 6.0,
            peck_depth: 10.0,
            onion: OnionSkin { thickness: 0.4, on: SkinOn::Outlines, under_area: 0.25, cleanup: true, cleanup_feed: 40.0 },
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
    fn onion_skin_comes_from_the_form_or_the_file() {
        // off unless asked
        let t = Tooling::from_options(&json!({})).unwrap();
        assert_eq!(t.onion, OnionSkin::default());
        assert_eq!(t.onion.for_cut(18.0, 1e5, false), Skin::None);
        let t = Tooling::from_options(&json!({
            "onion_skin": 0.5, "onion_skin_on": "cutouts", "onion_skin_under": 0.1,
            "onion_skin_cleanup": true, "onion_skin_cleanup_feed": 30
        }))
        .unwrap();
        assert_eq!(t.onion, OnionSkin { thickness: 0.5, on: SkinOn::Cutouts, under_area: 0.1, cleanup: true, cleanup_feed: 30.0 });
        assert!(Tooling::from_options(&json!({"onion_skin_on": "edges"})).unwrap_err().contains("Onion skin on"));
        assert!(Tooling::from_options(&json!({"onion_skin": -1})).unwrap_err().contains("Onion skin"));
        assert!(Tooling::from_options(&json!({"onion_skin_cleanup_feed": 0})).is_err());
        // the file sets only what it names
        let t = Tooling::from_json(&json!({"onion_skin": {"thickness": 0.8}}), &shop()).unwrap();
        assert_eq!((t.onion.thickness, t.onion.on, t.onion.cleanup), (0.8, SkinOn::Outlines, true));
        assert!(Tooling::from_json(&json!({"onion_skin": {"on": "sides"}}), &shop()).is_err());
        assert!(Tooling::from_json(&json!({"onion_skin": 1}), &shop()).is_err());
        assert!(shop().summary().contains("onion skin 0.4 mm under outlines of parts under 0.25 m², cut away by a last pass at 40% feed"));
    }

    #[test]
    fn onion_skin_picks_its_cuts() {
        let all = OnionSkin { thickness: 0.5, ..OnionSkin::default() };
        assert_eq!(all.for_cut(18.0, 1e6, false), Skin::Leave(0.5));
        assert_eq!(all.for_cut(18.0, 1e6, true), Skin::Leave(0.5));
        // no thinner than the board: cut through, flagged
        assert_eq!(all.for_cut(0.5, 1e6, false), Skin::TooThick);
        let outlines = OnionSkin { on: SkinOn::Outlines, ..all.clone() };
        assert_eq!(outlines.for_cut(18.0, 1e6, true), Skin::None);
        let cutouts = OnionSkin { on: SkinOn::Cutouts, ..all.clone() };
        assert_eq!(cutouts.for_cut(18.0, 1e6, false), Skin::None);
        // small parts only: 0.1 m² is 100 000 mm²
        let small = OnionSkin { under_area: 0.1, ..all };
        assert_eq!(small.for_cut(18.0, 99_999.0, false), Skin::Leave(0.5));
        assert_eq!(small.for_cut(18.0, 100_000.0, false), Skin::None);
    }

    #[test]
    fn parse_errors_name_the_pair() {
        assert!(parse_tools("R6").unwrap_err().contains("R6"));
        assert_eq!(parse_bore_map("7=8, 5=5").unwrap(), vec![(7.0, 8.0), (5.0, 5.0)]);
        assert!(parse_bore_map("7-8").is_err());
    }
}
