//! Safety checks on the machine programs before anything is written. Each program's text is read
//! back (the G-code or CIX itself, not the model), so a fault in a post is caught too.
//!
//! Two checks always run: a rapid move through the stock, and a cut deeper than the job asks.
//! The rest need limits from Machine setup. A limit that is not entered is listed in report.txt
//! as NOT CHECKED, never as passed. Any problem stops every file being written.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::Value;

use crate::cix::num_short;
use crate::tooling::Tooling;

type P2 = [f64; 2];

/// What a report line and the message open with.
pub const HEAD: &str = "SAFETY CHECKS";

/// Rounding in a program's numbers, mm.
const EPS: f64 = 0.01;
/// How far below the board a CIX through cut and through bore go, mm (`cix`), with rounding.
const THROUGH: f64 = 0.127;

/// The limits from Machine setup. `None` (or a tool left out) is not checked.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Limits {
    /// Farthest X and Y the tool's centre may go from the sheet's zero, mm.
    pub x: Option<f64>,
    pub y: Option<f64>,
    /// How far it may go the other side of zero, mm.
    pub x_back: f64,
    pub y_back: f64,
    /// Highest the tool tip may be sent above the spoilboard, mm.
    pub z: Option<f64>,
    /// Deepest a cut may go below the bottom of the board, mm.
    pub below: Option<f64>,
    /// Deepest each tool may cut, mm, by tool key.
    pub depth: Vec<(String, f64)>,
    /// Each tool's maximum rpm, by tool key.
    pub rpm: Vec<(String, f64)>,
}

/// `router=26, saw=100` as pairs. Keys are those of Tool table numbers, plus the saws and the head;
/// `drill` and `groove` alone stand for every drill or groove router.
fn pairs(text: &str, what: &str) -> Result<Vec<(String, f64)>, String> {
    let mut out: Vec<(String, f64)> = Vec::new();
    for item in text.split([',', ';']).map(str::trim).filter(|i| !i.is_empty()) {
        let bad = || {
            format!("{what}: `{item}` is not like router=26 (the tools are router, vbit, saw, foldsaw, foldhead, drill, drill8, groove, groove6.35)")
        };
        let (key, value) = item.split_once('=').ok_or_else(bad)?;
        let key = key.trim().to_ascii_lowercase();
        let value: f64 = value.trim().parse().ok().filter(|v: &f64| v.is_finite() && *v > 0.0).ok_or_else(bad)?;
        let key = match ["drill", "groove"].iter().find_map(|k| Some((*k, key.strip_prefix(k).filter(|d| !d.is_empty())?))) {
            Some((kind, dia)) => format!("{kind}{}", num_short(dia.trim().parse::<f64>().map_err(|_| bad())?)),
            None if ["router", "vbit", "saw", "foldsaw", "foldhead", "drill", "groove"].contains(&key.as_str()) => key,
            None => return Err(bad()),
        };
        if out.iter().any(|(k, _)| *k == key) {
            return Err(format!("{what}: `{key}` is there twice"));
        }
        out.push((key, value));
    }
    Ok(out)
}

/// A Deepest cut per tool list with its `router=` taken out: that length, and the rest of the
/// list. `None` when it names no router length that reads.
pub(crate) fn split_router(list: &str) -> Option<(f64, String)> {
    let found = pairs(list, "").ok()?.into_iter().find(|p| p.0 == "router")?.1;
    let rest: Vec<&str> = list
        .split([',', ';'])
        .map(str::trim)
        .filter(|i| !i.is_empty() && !i.split_once('=').is_some_and(|p| p.0.trim().eq_ignore_ascii_case("router")))
        .collect();
    Some((found, rest.join(", ")))
}

fn limit_of<'a>(list: &'a [(String, f64)], key: &str) -> Option<f64> {
    let family = key.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    list.iter().find(|l| l.0 == key).or_else(|| list.iter().find(|l| l.0 == family)).map(|l| l.1)
}

impl Limits {
    pub fn from_options(o: &Value) -> Result<Limits, String> {
        // 0 or missing: not entered
        let num = |k: &str, title: &str| -> Result<f64, String> {
            match &o[k] {
                Value::Null => Ok(0.0),
                v => v.as_f64().filter(|v| *v >= 0.0).ok_or_else(|| format!("{title} must be 0 or more")),
            }
        };
        let some = |v: f64| (v > 0.0).then_some(v);
        let mut depth = pairs(o["limit_depth"].as_str().unwrap_or(""), "Deepest cut per tool")?;
        // the router's has a box of its own; the list may still say it, but not something else
        let length = num("router_cut_length", "Router cutting length")?;
        if length > 0.0 {
            match depth.iter().find(|d| d.0 == "router") {
                Some(d) if (d.1 - length).abs() > EPS => {
                    return Err(format!(
                        "Router cutting length says {} mm and Deepest cut per tool says router={}: take one of them out in Machine setup",
                        num_short(length), num_short(d.1)
                    ));
                }
                Some(_) => {}
                None => depth.push(("router".into(), length)),
            }
        }
        Ok(Limits {
            x: some(num("limit_x", "Travel along X")?),
            y: some(num("limit_y", "Travel along Y")?),
            x_back: num("limit_x_back", "Room behind X0")?,
            y_back: num("limit_y_back", "Room behind Y0")?,
            z: some(num("limit_z", "Highest above the spoilboard")?),
            below: some(num("limit_below", "Deepest into the spoilboard")?),
            depth,
            rpm: pairs(o["limit_rpm"].as_str().unwrap_or(""), "Maximum rpm per tool")?,
        })
    }

    /// With the groove saw's limits given to the fold saw too, where they are one blade under one
    /// name and the fold saw has none of its own.
    fn shared(&self, tools: &Tooling) -> Limits {
        let mut l = self.clone();
        if !tools.saw_tool.is_empty() && tools.saw_tool == tools.fold_saw.tool {
            for list in [&mut l.depth, &mut l.rpm] {
                if let (None, Some(v)) = (limit_of(list, "foldsaw"), limit_of(list, "saw")) {
                    list.push(("foldsaw".into(), v));
                }
            }
        }
        l
    }
}

/// One move of a program: `[x, y, height above the top face]` in mm.
struct Move {
    tool: String,
    from: Option<[Option<f64>; 3]>,
    to: [Option<f64>; 3],
    rapid: bool,
    /// Points between, for an arc.
    via: Vec<P2>,
}

/// A program read back for checking.
#[derive(Default)]
struct Read {
    size: P2,
    thickness: f64,
    moves: Vec<Move>,
    /// Speeds the program itself sets: (tool key, rpm).
    speeds: Vec<(String, f64)>,
    /// Tools whose speed is left to the machine or the operator.
    unset: Vec<String>,
    /// Lines that were not understood, and cuts whose travel cannot be told.
    unread: Vec<String>,
}

impl Read {
    fn speed(&mut self, tool: &str, rpm: f64) {
        if !self.speeds.iter().any(|s| s.0 == tool && s.1 == rpm) {
            self.speeds.push((tool.to_string(), rpm));
        }
    }

    fn not_read(&mut self, what: String) {
        if !self.unread.contains(&what) {
            self.unread.push(what);
        }
    }
}

/// A tool's key from the words a G-code program calls it by.
fn key_of(what: &str) -> String {
    let dia = what.split_whitespace().find_map(|w| w.strip_prefix('Ø')?.parse::<f64>().ok()).map(num_short);
    if what.ends_with("drill") {
        format!("drill{}", dia.unwrap_or_default())
    } else if what.ends_with("groove router") {
        format!("groove{}", dia.unwrap_or_default())
    } else if what.ends_with("V-bit") {
        "vbit".into()
    } else {
        "router".into()
    }
}

fn read_gcode(nc: &str) -> Result<Read, String> {
    let mut r = Read::default();
    let (mut unit, mut z0) = (1.0, 0.0);
    let mut tools: BTreeMap<u32, String> = BTreeMap::new();
    let mut tool = String::new();
    let mut at: [Option<f64>; 3] = [None; 3];
    let mut stocked = false;
    let mut spun: Vec<String> = Vec::new();
    let number = |w: &str| w.strip_prefix('T').and_then(|t| t.parse::<u32>().ok());
    for line in nc.lines() {
        let line = line.trim();
        if let Some(comment) = line.strip_prefix('(').and_then(|l| l.strip_suffix(')')) {
            if let Some(stock) = comment.strip_prefix("Stock ") {
                let unit = if stock.contains(" in ") { 25.4 } else { 1.0 };
                let n: Vec<f64> = stock.split_whitespace().filter_map(|w| w.parse().ok()).collect();
                if n.len() >= 3 {
                    r.size = [n[0] * unit, n[1] * unit];
                    r.thickness = n[2] * unit;
                    stocked = true;
                }
                z0 = if stock.ends_with("on the spoilboard") { r.thickness } else { 0.0 };
            } else if let Some(list) = comment.strip_prefix("Tools in order: ") {
                for item in list.split(", ") {
                    if let Some(n) = item.split_whitespace().next().and_then(number) {
                        tools.insert(n, key_of(item));
                    }
                }
            } else if let Some(load) = comment.strip_prefix("Start with ").or_else(|| comment.strip_prefix("Load ")) {
                if let Some(t) = load.split_whitespace().next().and_then(number).and_then(|n| tools.get(&n)) {
                    tool = t.clone();
                }
            }
            continue;
        }
        let code = line.split('(').next().unwrap_or("").trim();
        let mut words = code.split_whitespace();
        let Some(g) = words.next() else { continue };
        match g {
            "G0" | "G1" | "G2" | "G3" => {}
            "G90" => {
                if code.contains("G20") {
                    unit = 25.4;
                }
                continue;
            }
            "M3" => {
                if let Some(s) = words.find_map(|w| w.strip_prefix('S')?.parse::<f64>().ok()) {
                    r.speed(&tool, s);
                    spun.push(tool.clone());
                }
                continue;
            }
            "G4" | "G17" | "G20" | "G21" | "G49" | "G43" | "G54" | "G55" | "G56" | "G57" | "G58" | "G59" | "G94" | "M0" | "M00" | "M5" | "M30" => continue,
            _ => {
                if let Some(t) = number(g).and_then(|n| tools.get(&n)) {
                    // a tool change: the new tool's height is unknown until it is moved
                    tool = t.clone();
                    at[2] = None;
                } else {
                    r.not_read(format!("the line `{code}`"));
                }
                continue;
            }
        }
        let mut to = at;
        let mut ij = [0.0, 0.0];
        let mut across = false;
        for w in words {
            let (letter, value) = w.split_at(1);
            let Ok(v) = value.parse::<f64>() else {
                r.not_read(format!("`{w}`"));
                continue;
            };
            match letter {
                "X" => (to[0], across) = (Some(v * unit), true),
                "Y" => (to[1], across) = (Some(v * unit), true),
                "Z" => to[2] = Some(v * unit - z0),
                "I" => ij[0] = v * unit,
                "J" => ij[1] = v * unit,
                "F" => {}
                _ => r.not_read(format!("`{w}`")),
            }
        }
        if !tool.is_empty() && !spun.contains(&tool) && !r.unset.contains(&tool) && g != "G0" {
            r.unset.push(tool.clone());
        }
        let mut via = Vec::new();
        if let ("G2" | "G3", [Some(x0), Some(y0), _], [Some(x1), Some(y1), _]) = (g, at, to) {
            via = crate::view::arc([x0, y0], [x1, y1], [x0 + ij[0], y0 + ij[1]], g == "G3", std::f64::consts::PI / 36.0);
        }
        // a move that changes nothing sideways says so, for the rapid check
        r.moves.push(Move { tool: tool.clone(), from: across.then_some(at), to, rapid: g == "G0", via });
        at = to;
    }
    if !stocked {
        return Err("its stock line was not found".into());
    }
    Ok(r)
}

/// How a line of report.txt about too many tools opens.
pub const SHORT: &str = "TOOLS:";

/// Every tool the written programs call for, in the order first called. G-code lists them in its
/// comments, drills among them; a CIX names them in its routs and saw cuts, and its bores are left
/// to the drill block, which takes no tool position.
pub fn tools_called(programs: &[(String, String)], ext: &str) -> Vec<String> {
    // (what tells one tool from another, what it is called in the report)
    let mut found: Vec<(String, String)> = Vec::new();
    let mut add = |key: &str, label: String| {
        if !found.iter().any(|f| f.0 == key) {
            found.push((key.to_string(), label));
        }
    };
    for (_, text) in programs {
        if ext == "nc" {
            for list in text.lines().filter_map(|l| l.trim().strip_prefix("(Tools in order: ")?.strip_suffix(')')) {
                for item in list.split(", ") {
                    // "T3 name Ø6 mm groove router": the number is the program's own
                    let tool = item.split_once(' ').map_or(item, |t| t.1);
                    add(tool, tool.to_string());
                }
            }
        } else if ext == "cix" {
            let (mut name, mut tnm, mut dia) = ("", "", None);
            for line in text.lines().map(str::trim) {
                if line == "BEGIN MACRO" {
                    (name, tnm, dia) = ("", "", None);
                } else if let Some(n) = line.strip_prefix("NAME=") {
                    name = n;
                } else if let Some(v) = line.strip_prefix("PARAM,NAME=TNM,VALUE=") {
                    tnm = v.trim_matches('"');
                } else if let Some(v) = line.strip_prefix("PARAM,NAME=DIA,VALUE=") {
                    dia = v.parse::<f64>().ok();
                } else if line == "END MACRO" && matches!(name, "ROUT" | "CUT_GEO") {
                    let size = dia.filter(|_| name == "ROUT").map(|d| format!("Ø{}", num_short(d)));
                    match (tnm, size) {
                        ("", Some(size)) => add(&size, format!("a {size} mm router with no name")),
                        ("", None) => {}
                        (tnm, Some(size)) => add(tnm, format!("{tnm} ({size})")),
                        (tnm, None) => add(tnm, tnm.to_string()),
                    }
                }
            }
        }
    }
    found.into_iter().map(|f| f.1).collect()
}

/// What report.txt says of the job's tools against the `positions` the machine holds: nothing when
/// `positions` is 0, a line starting [`SHORT`] when the job needs more.
pub fn positions_line(programs: &[(String, String)], ext: &str, positions: u64) -> String {
    if positions == 0 || programs.is_empty() {
        return String::new();
    }
    if !matches!(ext, "nc" | "cix") {
        return format!("Tool positions: not counted, a {} file names no tools.\n\n", ext.to_uppercase());
    }
    let called = tools_called(programs, ext);
    let n = called.len() as u64;
    let s = if n == 1 { "" } else { "s" };
    let block = if ext == "cix" { " (the drill block not counted)" } else { "" };
    let list = called.join(", ");
    if n > positions {
        format!("{SHORT} this job wants {n} tool{s} and your machine holds {positions}{block}, so plan on swapping: {list}\n\n")
    } else {
        format!("Tool positions: {n} of {positions} used{block}: {list}\n\n")
    }
}

/// Which tool a CIX macro's `TNM` and `DIA` stand for.
fn cix_tool(tnm: &str, dia: f64, tools: &Tooling) -> String {
    let is = |name: &str| !name.is_empty() && tnm == name;
    if is(&tools.router_tool) {
        "router".into()
    } else if is(&tools.v_tool) {
        "vbit".into()
    } else if is(&tools.saw_tool) {
        "saw".into()
    } else if is(&tools.fold_saw.tool) {
        "foldsaw".into()
    } else if is(&tools.fold.tool) {
        "foldhead".into()
    } else if let Some((_, d)) = tools.groove_tools.iter().find(|g| is(&g.0)) {
        format!("groove{}", num_short(*d))
    } else if tnm.is_empty() && (dia - tools.router_dia).abs() < EPS {
        "router".into()
    } else if tnm.is_empty() {
        format!("groove{}", num_short(dia))
    } else {
        format!("unknown tool {tnm}")
    }
}

fn read_cix(text: &str, tools: &Tooling) -> Result<Read, String> {
    let mut r = Read::default();
    let mut name = "";
    let mut params: std::collections::HashMap<&str, &str> = Default::default();
    let mut lpz: Option<f64> = None;
    let mut in_macro = false;
    // the path being read: (tool key, CRC, DIA) of a ROUT, none for a GEO's
    let mut rout: Option<(String, u32, f64)> = None;
    let mut path: Vec<[f64; 3]> = Vec::new();
    let mut geo: Option<String> = None;
    let mut lines: std::collections::HashMap<String, (P2, P2)> = Default::default();
    let mut iso: [Option<f64>; 3] = [None; 3];
    let mut iso_tool = String::new();
    let value = |v: &str, lpz: f64| match v.strip_prefix("LPZ") {
        Some("") => Some(lpz),
        Some(rest) => rest.parse::<f64>().ok().map(|d| lpz + d),
        None => v.parse().ok(),
    };
    for line in text.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("LPX=") {
            r.size[0] = v.parse().unwrap_or(0.0);
        } else if let Some(v) = line.strip_prefix("LPY=") {
            r.size[1] = v.parse().unwrap_or(0.0);
        } else if let Some(v) = line.strip_prefix("LPZ=") {
            lpz = v.parse().ok();
        } else if line == "BEGIN MACRO" {
            in_macro = true;
            name = "";
            params.clear();
        } else if in_macro && line.starts_with("NAME=") {
            name = &line[5..];
        } else if let Some(p) = line.strip_prefix("PARAM,NAME=") {
            if let Some((k, v)) = p.split_once(",VALUE=") {
                params.insert(k, v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v));
            }
        } else if line == "END MACRO" {
            in_macro = false;
            let lpz = lpz.ok_or("its panel thickness was not found")?;
            let get = |k: &str| params.get(k).and_then(|v| value(v, lpz));
            let word = |k: &str| params.get(k).copied().unwrap_or("");
            // a point at `depth` below the top face
            let point = |x: f64, y: f64, depth: f64| [Some(x), Some(y), Some(-depth)];
            match name {
                "BG" => match (get("X"), get("Y"), get("DP"), get("DIA")) {
                    (Some(x), Some(y), Some(dp), Some(dia)) => {
                        let tool = format!("drill{}", num_short(dia));
                        r.unset.push(tool.clone());
                        r.moves.push(Move { tool, from: None, to: point(x, y, dp), rapid: false, via: Vec::new() });
                    }
                    _ => r.not_read("a bore".into()),
                },
                "ROUT" => {
                    let dia = get("DIA").unwrap_or(0.0);
                    let tool = cix_tool(word("TNM"), dia, tools);
                    r.unset.push(tool.clone());
                    iso_tool = tool.clone();
                    rout = Some((tool, get("CRC").unwrap_or(0.0) as u32, dia));
                    path.clear();
                    path.push([0.0, 0.0, get("DP").unwrap_or(0.0)]);
                    geo = None;
                }
                "GEO" => {
                    geo = Some(word("ID").to_string());
                    rout = None;
                    path.clear();
                }
                "START_POINT" => {
                    let (x, y) = (get("X").unwrap_or(0.0), get("Y").unwrap_or(0.0));
                    match path.first_mut() {
                        Some(p) => (p[0], p[1]) = (x, y),
                        None => path.push([x, y, 0.0]),
                    }
                }
                "LINE_EP" => {
                    let last = path.last().copied().unwrap_or([0.0; 3]);
                    // a rout's ZE is the change in depth
                    let depth = if rout.is_some() { last[2] + get("ZE").unwrap_or(0.0) } else { 0.0 };
                    path.push([get("XE").unwrap_or(last[0]), get("YE").unwrap_or(last[1]), depth]);
                }
                "ENDPATH" => {
                    if let Some((tool, crc, dia)) = rout.take() {
                        let run = if crc == 0 {
                            path.clone()
                        } else {
                            crate::view::compensated(&path, dia / 2.0 * if crc == 1 { -1.0 } else { 1.0 })
                        };
                        for w in run.windows(2) {
                            let (a, b) = (point(w[0][0], w[0][1], w[0][2]), point(w[1][0], w[1][1], w[1][2]));
                            r.moves.push(Move { tool: tool.clone(), from: Some(a), to: b, rapid: false, via: Vec::new() });
                        }
                    } else if let (Some(id), true) = (geo.take(), path.len() >= 2) {
                        lines.insert(id, ([path[0][0], path[0][1]], [path[1][0], path[1][1]]));
                    }
                }
                "CUT_GEO" => {
                    let (Some(&(a, b)), Some(dp)) = (lines.get(word("GID")), get("DP")) else {
                        r.not_read("a saw or folding head cut".into());
                        continue;
                    };
                    let tilt = get("AZ").unwrap_or(0.0).abs();
                    let mut tool = cix_tool(word("TNM"), 0.0, tools);
                    // one blade can be both saws, under one name: only the fold's cuts are tilted
                    if tool == "saw" && tilt > EPS && tools.saw_tool == tools.fold_saw.tool {
                        tool = "foldsaw".into();
                    }
                    // a tilted cut's line is at the bottom face, and its DP is up from there
                    let depth = if tilt > EPS { lpz + dp } else { dp };
                    let (dia, along_blade) = match tool.as_str() {
                        "saw" => (tools.saw_dia, depth),
                        "foldsaw" => (tools.fold_saw.dia, depth / tilt.to_radians().cos().max(0.1)),
                        _ => (tools.fold.dia, depth),
                    };
                    match get("RSP").filter(|s| *s > 0.0) {
                        Some(s) => r.speed(&tool, s),
                        None => r.unset.push(tool.clone()),
                    }
                    // the blade runs out past each end of its line
                    let out = crate::cix::saw_run_out(dia, along_blade);
                    let len = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-9);
                    let u = [(b[0] - a[0]) / len * out, (b[1] - a[1]) / len * out];
                    let (p, q) = (point(a[0] - u[0], a[1] - u[1], depth), point(b[0] + u[0], b[1] + u[1], depth));
                    r.moves.push(Move { tool: tool.clone(), from: Some(p), to: q, rapid: false, via: Vec::new() });
                    // the reach a tilted blade needs is along the blade, not straight down
                    if along_blade > depth {
                        r.moves.push(Move { tool: format!("{tool}@blade"), from: None, to: point(a[0], a[1], along_blade), rapid: false, via: Vec::new() });
                    }
                    r.not_read("where the 5-axis head itself has to be for saw and folding head cuts (only the cut line is checked)".into());
                }
                "ISO" => {
                    let code = word("ISO");
                    let mut words = code.split_whitespace();
                    let g = words.next().unwrap_or("");
                    if g == "G179" {
                        continue;
                    }
                    if !matches!(g, "G00" | "G01") {
                        r.not_read(format!("the ISO line `{code}`"));
                        continue;
                    }
                    let mut to = iso;
                    let mut across = false;
                    for w in words {
                        let (letter, v) = w.split_at(1);
                        let Ok(v) = v.parse::<f64>() else { continue };
                        match letter {
                            "X" => (to[0], across) = (Some(v), true),
                            "Y" => (to[1], across) = (Some(v), true),
                            "Z" => to[2] = Some(v),
                            _ => {}
                        }
                    }
                    r.moves.push(Move { tool: iso_tool.clone(), from: across.then_some(iso), to, rapid: g == "G00", via: Vec::new() });
                    iso = to;
                }
                other => r.not_read(format!("a {other} macro")),
            }
        }
    }
    if lpz.is_none() {
        return Err("its panel thickness was not found".into());
    }
    r.thickness = lpz.unwrap_or(0.0);
    Ok(r)
}

/// The worst case of one kind of problem in one program.
struct Found {
    count: usize,
    worst: f64,
    text: String,
}

#[derive(Default)]
struct Problems(BTreeMap<(String, String), Found>);

impl Problems {
    /// `by`: how bad, so the worst is the one told.
    fn add(&mut self, file: &str, kind: &str, by: f64, text: impl FnOnce() -> String) {
        let found = self.0.entry((file.to_string(), kind.to_string())).or_insert(Found { count: 0, worst: f64::MIN, text: String::new() });
        found.count += 1;
        if by > found.worst {
            found.worst = by;
            found.text = text();
        }
    }

    fn lines(&self) -> Vec<String> {
        self.0
            .iter()
            .map(|((file, _), f)| {
                let more = if f.count > 1 { format!(" ({} such moves, this is the worst)", f.count) } else { String::new() };
                format!("{file}: {}{more}", f.text)
            })
            .collect()
    }
}

/// What the checks found: report.txt's section, or why nothing may be written.
pub struct Checked {
    pub report: String,
}

fn at(p: P2) -> String {
    format!("X{} Y{}", num_short(p[0]), num_short(p[1]))
}

/// Checks the programs, as (file name, text), of the post `ext` (`nc` or `cix`). `below` is how far
/// the post's settings mean a through cut to go below the board (G-code's Through cuts below).
/// `Err` when anything is wrong: then no file may be written.
pub fn check(programs: &[(String, String)], ext: &str, tools: &Tooling, below: f64, limits: &Limits, also: &[String]) -> Result<Checked, String> {
    let limits = &limits.shared(tools);
    let mut problems = Problems::default();
    let mut unread: Vec<String> = also.to_vec();
    // per tool: the deepest it cuts; the speeds the programs set; the tools left to the machine
    let mut deepest: BTreeMap<String, f64> = BTreeMap::new();
    let mut speeds: BTreeMap<String, f64> = BTreeMap::new();
    let mut unset: Vec<String> = Vec::new();
    for (file, text) in programs {
        let read = match ext {
            "nc" => read_gcode(text),
            "cix" => read_cix(text, tools),
            _ => return Ok(Checked { report: format!("{HEAD}: NOT DONE for .{ext} files: they hold no tool paths. Check them in the program that makes the tool paths.\n\n") }),
        };
        let r = match read {
            Ok(r) => r,
            Err(why) => {
                problems.add(file, "unread", 0.0, || format!("it could not be checked: {why}"));
                continue;
            }
        };
        let t = r.thickness;
        for u in r.unread {
            if !unread.contains(&u) {
                unread.push(u);
            }
        }
        for (tool, rpm) in r.speeds {
            let max = speeds.entry(tool.clone()).or_insert(0.0);
            *max = max.max(rpm);
            if let Some(limit) = limit_of(&limits.rpm, &tool).filter(|l| rpm > *l + 0.5) {
                problems.add(file, &format!("rpm {tool}"), rpm, || {
                    format!("{tool} is set to {} rpm, above its maximum of {}", num_short(rpm), num_short(limit))
                });
            }
        }
        for tool in r.unset {
            if !unset.contains(&tool) {
                unset.push(tool);
            }
        }
        for m in &r.moves {
            // a tilted blade's reach, given as a move of its own
            let (tool, reach_only) = match m.tool.strip_suffix("@blade") {
                Some(tool) => (tool, true),
                None => (m.tool.as_str(), false),
            };
            let place = [m.to[0].unwrap_or(0.0), m.to[1].unwrap_or(0.0)];
            let low = [m.from.and_then(|f| f[2]), m.to[2]].into_iter().flatten().fold(f64::INFINITY, f64::min);
            if reach_only {
                let need = -low;
                let d = deepest.entry(tool.to_string()).or_insert(0.0);
                *d = d.max(need);
                if let Some(limit) = limit_of(&limits.depth, tool).filter(|l| need > *l + EPS) {
                    problems.add(file, &format!("reach {tool}"), need, || {
                        format!("{tool} must reach {} mm along its tilted blade, more than its {} mm", num_short(need), num_short(limit))
                    });
                }
                continue;
            }
            if m.rapid {
                // across the sheet only above the top, and never down into it
                if m.from.is_some() {
                    let from = m.from.and_then(|f| f[2]);
                    match (from, m.to[2]) {
                        (Some(a), Some(b)) if a > EPS && b > EPS => {}
                        (None, _) | (_, None) => problems.add(file, "rapid blind", 0.0, || {
                            format!("a rapid move to {} with the tool's height unknown", at(place))
                        }),
                        _ => problems.add(file, "rapid", -low, || format!("a rapid move through the stock, to {}", at(place))),
                    }
                } else if m.to[2].is_some_and(|z| z < -EPS) {
                    problems.add(file, "rapid down", -low, || format!("a rapid move down into the stock at {}", at(place)));
                }
            } else if low.is_finite() && low < 0.0 {
                let depth = -low;
                let d = deepest.entry(tool.to_string()).or_insert(0.0);
                *d = d.max(depth);
                let extra = if tool == "vbit" { below.max(tools.v_extra) } else { below };
                let meant = t + extra.max(THROUGH);
                if depth > meant + EPS {
                    problems.add(file, "too deep", depth, || {
                        format!("{tool} cuts {} mm deep near {}, but this job never means to pass {} mm ({} mm board)",
                            num_short(depth), at(place), num_short(meant), num_short(t))
                    });
                }
                if let Some(limit) = limits.below.filter(|l| depth > t + l + EPS) {
                    problems.add(file, "spoilboard", depth, || {
                        format!("{tool} goes {} mm below the board near {}, more than the {} mm allowed into the spoilboard",
                            num_short(depth - t), at(place), num_short(limit))
                    });
                }
                if let Some(limit) = limit_of(&limits.depth, tool).filter(|l| depth > *l + EPS) {
                    problems.add(file, &format!("reach {tool}"), depth, || {
                        format!("{tool} cuts {} mm deep near {}, more than its {} mm", num_short(depth), at(place), num_short(limit))
                    });
                }
            }
            // travel: the end of the move, and the arc on the way
            let ends = m.from.into_iter().chain([m.to]);
            let points = ends.map(|p| [p[0], p[1]]).chain(m.via.iter().map(|p| [Some(p[0]), Some(p[1])]));
            for p in points {
                for (k, axis, max, back) in [(0, "X", limits.x, limits.x_back), (1, "Y", limits.y, limits.y_back)] {
                    let (Some(v), Some(max)) = (p[k], max) else { continue };
                    let over = (v - max).max(-back - v);
                    if over > EPS {
                        problems.add(file, &format!("travel {axis}"), over, || {
                            format!("{tool} goes to {axis}{}, outside the travel of {axis}{} to {axis}{}",
                                num_short(v), num_short(if back > 0.0 { -back } else { 0.0 }), num_short(max))
                        });
                    }
                }
            }
            if let Some(max) = limits.z {
                // Z0 of `to[2]` is the top face
                let high = [m.from.and_then(|f| f[2]), m.to[2]].into_iter().flatten().fold(f64::NEG_INFINITY, f64::max) + t;
                if high > max + EPS {
                    problems.add(file, "travel Z", high, || {
                        format!("{tool} is sent {} mm above the spoilboard, higher than the {} mm allowed", num_short(high), num_short(max))
                    });
                }
            }
        }
    }
    let found = problems.lines();
    if !found.is_empty() {
        const SHOWN: usize = 12;
        let mut list: String = found.iter().take(SHOWN).map(|l| format!("\n  - {l}")).collect();
        if found.len() > SHOWN {
            let _ = write!(list, "\n  - and {} more", found.len() - SHOWN);
        }
        return Err(format!(
            "Nothing written: {} safety problem{} (no review code passes these). Fix the job or the settings; if a limit is wrong, correct it in Machine setup:{list}",
            found.len(),
            if found.len() == 1 { "" } else { "s" }
        ));
    }
    Ok(Checked { report: report(programs.len(), ext, limits, &deepest, &speeds, &unset, &unread) })
}

fn report(programs: usize, ext: &str, l: &Limits, deepest: &BTreeMap<String, f64>, speeds: &BTreeMap<String, f64>, unset: &[String], unread: &[String]) -> String {
    let mut done: Vec<String> = Vec::new();
    let mut not: Vec<String> = Vec::new();
    if programs == 0 {
        return format!("{HEAD}: NOT DONE, no machine program was written.\n\n");
    }
    if ext == "nc" {
        done.push("no rapid move through the stock".into());
    } else {
        done.push("no rapid move through the stock in any ISO line".into());
        not.push("the other rapid moves: a CIX leaves them to the machine".into());
    }
    done.push("no cut deeper than the job asks".into());
    for (axis, max, back) in [("X", l.x, l.x_back), ("Y", l.y, l.y_back)] {
        match max {
            Some(max) => done.push(format!(
                "tool centre within {axis}{} to {axis}{} of the sheet's zero",
                num_short(if back > 0.0 { -back } else { 0.0 }), num_short(max)
            )),
            None => not.push(format!("travel along {axis}: no limit entered")),
        }
    }
    match l.z {
        Some(z) => done.push(format!("the program's heights no more than {} mm above the spoilboard", num_short(z))),
        None => not.push("travel in Z: no limit entered".into()),
    }
    match l.below {
        Some(b) => done.push(format!("no more than {} mm into the spoilboard", num_short(b))),
        None => not.push("depth into the spoilboard: no limit entered".into()),
    }
    let mut no_reach = Vec::new();
    for (tool, depth) in deepest {
        match limit_of(&l.depth, tool) {
            Some(max) => done.push(format!("{tool} cuts {} mm deep, within its {} mm", num_short(*depth), num_short(max))),
            None => no_reach.push(format!("{tool} (cuts {} mm deep)", num_short(*depth))),
        }
    }
    if !no_reach.is_empty() {
        not.push(format!("tool reach, no limit entered: {}", no_reach.join(", ")));
    }
    let mut no_rpm = Vec::new();
    for (tool, rpm) in speeds {
        match limit_of(&l.rpm, tool) {
            Some(max) => done.push(format!("{tool} at {} rpm, within its {} rpm", num_short(*rpm), num_short(max))),
            None => no_rpm.push(format!("{tool} (set to {} rpm)", num_short(*rpm))),
        }
    }
    if !no_rpm.is_empty() {
        not.push(format!("speed, no maximum entered: {}", no_rpm.join(", ")));
    }
    let mut left: Vec<&str> = unset.iter().map(String::as_str).filter(|t| !speeds.contains_key(*t)).collect();
    left.sort_unstable();
    left.dedup();
    if !left.is_empty() {
        let who = if ext == "cix" { "the machine's tool table" } else { "the operator or the controller" };
        not.push(format!("speed of {}: the program sets none, it comes from {who}", left.join(", ")));
    }
    not.extend(unread.iter().cloned());
    let mut s = if not.is_empty() {
        format!("{HEAD}: passed\n")
    } else {
        format!("{HEAD}: {} NOT DONE\n", not.len())
    };
    for n in &not {
        let _ = writeln!(s, "  NOT CHECKED  {n}");
    }
    for d in &done {
        let _ = writeln!(s, "  passed       {d}");
    }
    s.push_str("These checks do not replace simulating the program and cutting air first. Clamps, pods, the holder and the head are not checked.\n\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn program(moves: &str) -> String {
        format!(
            "(Sheet 1)\n(Stock 1000 x 500 x 20 mm - X0 Y0 its corner, Z0 on top of the stock)\n(Tools in order: T1 Ø10 mm router)\nG90 G94 G17 G21\nG54\nG0 Z10\n(Start with T1 Ø10 mm router loaded, set Z0)\nM3 S15000\n{moves}M5\nM30\n"
        )
    }

    const CUT: &str = "G0 X100 Y100\nG1 Z-20.5 F600\nG1 X300 F2500\nG0 Z10\n";

    fn nc(moves: &str, limits: Value) -> Result<String, String> {
        let limits = Limits::from_options(&limits).unwrap();
        check(&[("a.nc".into(), program(moves))], "nc", &Tooling::default(), 0.5, &limits, &[]).map(|c| c.report)
    }

    #[test]
    fn with_no_limits_every_one_is_said_to_be_not_checked() {
        let r = nc(CUT, json!({})).unwrap();
        assert!(r.starts_with("SAFETY CHECKS: 6 NOT DONE\n"), "{r}");
        for part in ["travel along X: no limit", "travel along Y: no limit", "travel in Z: no limit", "into the spoilboard: no limit",
                     "tool reach, no limit entered: router (cuts 20.5 mm deep)", "speed, no maximum entered: router (set to 15000 rpm)"] {
            assert!(r.contains(&format!("NOT CHECKED  {part}")) || r.contains(part), "{part}: {r}");
        }
    }

    fn all() -> Value {
        json!({"limit_x": 1100, "limit_y": 600, "limit_z": 100, "limit_below": 1, "limit_depth": "router=25", "limit_rpm": "router=18000"})
    }

    #[test]
    fn a_job_inside_every_limit_passes() {
        let r = nc(CUT, all()).unwrap();
        assert!(r.starts_with("SAFETY CHECKS: passed\n") && !r.contains("NOT CHECKED"), "{r}");
    }

    #[test]
    fn each_problem_stops_the_files() {
        let stops = |moves: &str, change: Value, says: &str| {
            let mut limits = all();
            limits.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
            let e = nc(moves, limits).unwrap_err();
            assert!(e.starts_with("Nothing written") && e.contains(says), "{says}: {e}");
        };
        stops("G0 X100 Y100\nG1 Z-5 F600\nG0 X300\nG0 Z10\n", json!({}), "rapid move through the stock");
        stops("G0 X100 Y100\nG0 Z-5\nG0 Z10\n", json!({}), "rapid move down into the stock");
        stops("G0 X100 Y100\nG1 Z-21 F600\nG0 Z10\n", json!({}), "never means to pass 20.5 mm");
        stops(CUT, json!({"limit_x": 250}), "goes to X300, outside the travel of X0 to X250");
        stops("G0 X-6 Y100\n", json!({}), "outside the travel of X0");
        stops(CUT, json!({"limit_z": 25}), "30 mm above the spoilboard");
        stops(CUT, json!({"limit_below": 0.2}), "0.5 mm below the board");
        stops(CUT, json!({"limit_depth": "router=19"}), "more than its 19 mm");
        stops(CUT, json!({"limit_rpm": "router=12000"}), "above its maximum of 12000");
        // an arc that bulges past the travel, both ends inside it
        stops("G0 X1000 Y100\nG1 Z-5 F600\nG3 X1000 Y300 I0 J100\nG0 Z10\n", json!({"limit_x": 1050}), "outside the travel");
        // room behind zero is what lets a move go there
        let mut limits = all();
        limits["limit_x_back"] = json!(10);
        nc("G0 X-6 Y100\n", limits).unwrap();
    }

    #[test]
    fn a_line_it_cannot_read_is_said_not_passed() {
        let r = nc("G81 X1\n", all()).unwrap();
        assert!(r.starts_with("SAFETY CHECKS: 1 NOT DONE") && r.contains("G81 X1"), "{r}");
        assert!(check(&[("a.nc".into(), "G0 X1".into())], "nc", &Tooling::default(), 0.0, &Limits::default(), &[]).is_err());
    }

    #[test]
    fn a_mistyped_limit_is_refused() {
        for bad in ["router", "ruoter=20", "router=-1", "router=1, router=2", "drillx=3"] {
            assert!(Limits::from_options(&json!({"limit_depth": bad})).is_err(), "{bad}");
        }
        assert!(Limits::from_options(&json!({"limit_x": -5})).is_err());
        let l = Limits::from_options(&json!({"limit_depth": "drill=30; drill8=35, groove6.35=12"})).unwrap();
        assert_eq!((limit_of(&l.depth, "drill5"), limit_of(&l.depth, "drill8"), limit_of(&l.depth, "groove6.35")), (Some(30.0), Some(35.0), Some(12.0)));
        assert_eq!(limit_of(&l.depth, "router"), None);
    }

    fn cix_tools() -> Tooling {
        Tooling { router_tool: "R".into(), router_dia: 10.0, saw_tool: "S".into(), saw_dia: 200.0,
            fold: crate::tooling::FoldHead { tool: "H".into(), ..Default::default() }, ..Default::default() }
    }

    fn cix(macros: &[(&str, &str)], limits: Value) -> Result<String, String> {
        cix_with(&cix_tools(), macros, limits)
    }

    fn cix_with(tools: &Tooling, macros: &[(&str, &str)], limits: Value) -> Result<String, String> {
        let mut text = String::from("LPX=1000\nLPY=500\nLPZ=20\n");
        for (name, params) in macros {
            text.push_str(&format!("BEGIN MACRO\nNAME={name}\n"));
            for p in params.split_whitespace() {
                let (k, v) = p.split_once('=').unwrap();
                text.push_str(&format!("PARAM,NAME={k},VALUE={v}\n"));
            }
            text.push_str("END MACRO\n");
        }
        let limits = Limits::from_options(&limits).unwrap();
        check(&[("a.cix".into(), text)], "cix", tools, 0.0, &limits, &[]).map(|c| c.report)
    }

    const SAW: &[(&str, &str)] = &[
        ("GEO", "ID=\"G1\""), ("START_POINT", "X=100 Y=100"), ("LINE_EP", "XE=900 YE=100"), ("ENDPATH", ""),
        ("CUT_GEO", "GID=\"G1\" DP=8 AZ=0 TNM=\"S\""),
    ];

    #[test]
    fn a_saws_run_out_counts_as_travel_and_its_speed_is_not_checked() {
        // 8 mm deep with a 200 blade runs 39.2 mm past each end
        let r = cix(SAW, json!({"limit_x": 940, "limit_x_back": 0, "limit_depth": "saw=60"})).unwrap();
        assert!(r.contains("saw cuts 8 mm deep, within its 60 mm"), "{r}");
        assert!(r.contains("NOT CHECKED  speed of saw") && r.contains("5-axis head"), "{r}");
        let e = cix(SAW, json!({"limit_x": 930})).unwrap_err();
        assert!(e.contains("saw goes to X939.19"), "{e}");
    }

    #[test]
    fn a_tilted_cut_is_the_fold_saws_even_when_both_saws_are_one_blade() {
        let one = Tooling { fold_saw: crate::tooling::FoldSaw { tool: "S".into(), dia: 200.0, kerf: 3.0 }, ..cix_tools() };
        let tilted = |limits: Value| {
            let mut macros = SAW.to_vec();
            macros[4].1 = "GID=\"G1\" DP=-2 AZ=45 TNM=\"S\"";
            cix_with(&one, &macros, limits)
        };
        // 18 mm deep at 45 degrees is 25.46 mm along the blade, so it runs 66.67 mm past each end
        let r = tilted(json!({"limit_x": 970, "limit_depth": "saw=60"})).unwrap();
        assert!(r.contains("foldsaw cuts 25.46 mm deep, within its 60 mm") && !r.contains("no limit entered: foldsaw"), "{r}");
        let e = tilted(json!({"limit_x": 960})).unwrap_err();
        assert!(e.contains("foldsaw goes to X966.6"), "{e}");
        // its reach is along the blade, and a limit of its own wins over the shared one
        let e = tilted(json!({"limit_depth": "saw=20"})).unwrap_err();
        assert!(e.contains("foldsaw must reach 25.46 mm along its tilted blade"), "{e}");
        assert!(tilted(json!({"limit_depth": "saw=60, foldsaw=20"})).is_err());
        // the same blade standing upright is still the groove saw
        let r = cix_with(&one, SAW, json!({"limit_depth": "saw=60"})).unwrap();
        assert!(r.contains("saw cuts 8 mm deep, within its 60 mm") && !r.contains("foldsaw"), "{r}");
    }

    #[test]
    fn a_folding_heads_written_speed_and_a_bore_too_deep_are_caught() {
        let head: &[(&str, &str)] = &[
            ("GEO", "ID=\"G1\""), ("START_POINT", "X=100 Y=100"), ("LINE_EP", "XE=900 YE=100"), ("ENDPATH", ""),
            ("CUT_GEO", "GID=\"G1\" DP=LPZ-1 TNM=\"H\" RSP=4000"),
        ];
        let e = cix(head, json!({"limit_rpm": "foldhead=3500"})).unwrap_err();
        assert!(e.contains("foldhead is set to 4000 rpm"), "{e}");
        let e = cix(&[("BG", "X=10 Y=10 DP=20.1 DIA=8")], json!({"limit_depth": "drill=15"})).unwrap_err();
        assert!(e.contains("drill8 cuts 20.1 mm deep"), "{e}");
        let e = cix(&[("BG", "X=10 Y=10 DP=25 DIA=8")], json!({})).unwrap_err();
        assert!(e.contains("never means to pass"), "{e}");
    }

    #[test]
    fn each_tool_counts_once_whatever_the_sheet_and_bores_take_no_position() {
        let nc = |list: &str| ("a.nc".to_string(), format!("(Sheet)\n(Tools in order: {list})\n"));
        let programs = [nc("T1 Ø10 mm router, T2 Ø5 mm drill"), nc("T3 Ø10 mm router, T1 Ø8 mm drill")];
        assert_eq!(tools_called(&programs, "nc"), ["Ø10 mm router", "Ø5 mm drill", "Ø8 mm drill"]);
        let mac = |name: &str, params: &str| format!("BEGIN MACRO\n\tNAME={name}\n{params}END MACRO\n");
        let p = |k: &str, v: &str| format!("\tPARAM,NAME={k},VALUE={v}\n");
        let cix = mac("BG", &p("DIA", "5"))
            + &mac("ROUT", &(p("TNM", "\"R11\"") + &p("DIA", "11.2000")))
            + &mac("ROUT", &(p("TNM", "\"R11\"") + &p("DIA", "11.2000")))
            + &mac("ROUT", &p("DIA", "6.0000"))
            + &mac("CUT_GEO", &p("TNM", "\"SAW\""));
        let programs = [("a.cix".to_string(), cix.clone()), ("b.cix".to_string(), cix)];
        assert_eq!(tools_called(&programs, "cix"), ["R11 (Ø11.2)", "a Ø6 mm router with no name", "SAW"]);
        assert!(positions_line(&programs, "cix", 2).starts_with("TOOLS: this job wants 3 tools and your machine holds 2"));
        assert!(positions_line(&programs, "cix", 3).starts_with("Tool positions: 3 of 3 used"));
        assert_eq!(positions_line(&programs, "cix", 0), "");
    }
}
