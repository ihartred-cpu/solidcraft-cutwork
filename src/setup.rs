//! Machine setup: what is set once for a machine (tools, G-code settings, passes and onion skin,
//! worklist, label sizes), kept in SolidCraft's per-user settings, so **Write machine files** asks
//! only for what changes from job to job.
//!
//! The setup is the Machine setup form's own values under its own field names, and Write machine
//! files adds its own to them, so the programs are the same as if every setting had been typed
//! into one form.

use serde_json::{json, Map, Value};

use crate::cix::num_short;
use crate::tooling::{self, Tooling};

/// The setup's key in the plugin's per-user settings.
pub const KEY: &str = "setup";

/// Set in the merged settings when tools come from the setup, naming it for report.txt. Never a
/// field of a form.
pub const FROM: &str = "_setup";

/// The one field of the form that is an action, not a setting.
const SAVE_FILE: &str = "save_tooling";

const MANIFEST: &str = include_str!("../plugin.json");

/// The Machine setup form's fields.
fn fields() -> Map<String, Value> {
    let manifest: Value = serde_json::from_str(MANIFEST).unwrap_or_default();
    (manifest["runtime"]["entries"].as_array().into_iter().flatten())
        .find(|e| e["name"] == "setup")
        .and_then(|e| e["input_schema"]["properties"].as_object().cloned())
        .unwrap_or_default()
}

/// Whether `value` still fits `field`: a later version may have changed what a setting takes.
fn fits(field: &Value, value: &Value) -> bool {
    let kind = match field["type"].as_str() {
        Some("string") => value.is_string(),
        Some("boolean") => value.is_boolean(),
        Some("integer") => value.as_i64().is_some(),
        Some("number") => value.is_number(),
        _ => false,
    };
    let listed = field["enum"].as_array().is_none_or(|e| e.contains(value));
    let in_range = value.as_f64().is_none_or(|v| {
        field["minimum"].as_f64().is_none_or(|m| v >= m) && field["maximum"].as_f64().is_none_or(|m| v <= m)
    });
    kind && listed && in_range
}

/// The saved settings that still fit their fields. Nothing saved, or nothing readable, is empty.
pub fn saved_values(saved: Option<&str>) -> Map<String, Value> {
    let fields = fields();
    let saved: Value = saved.and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    (saved.as_object().into_iter().flatten())
        .filter(|(k, v)| k.as_str() != SAVE_FILE && fields.get(*k).is_some_and(|f| fits(f, v)))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// The fields of the two groove routers that have their own.
const GROOVE_FIELDS: [&str; 4] = ["groove1_tool", "groove1_dia", "groove2_tool", "groove2_dia"];

/// The saved settings as the form shows them: a setup saved with every groove router in
/// `groove_tools` has the first two moved into their own fields.
fn shown_values(saved: Option<&str>) -> Map<String, Value> {
    let mut values = saved_values(saved);
    // a V-bit named before there was a tick for it is one the machine has
    if !values.contains_key("has_vbit") && values.get("v_tool").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty()) {
        values.insert("has_vbit".into(), json!(true));
    }
    // the router's cutting length typed in the list before it had a box
    let boxed = values.get("router_cut_length").and_then(Value::as_f64).is_some_and(|v| v > 0.0);
    let listed = values.get("limit_depth").and_then(Value::as_str).and_then(crate::safety::split_router);
    if let (false, Some((length, rest))) = (boxed, listed) {
        values.insert("router_cut_length".into(), json!(length));
        values.insert("limit_depth".into(), json!(rest));
    }
    if GROOVE_FIELDS.iter().any(|k| values.contains_key(*k)) {
        return values;
    }
    let Some((tools, rest)) = values.get("groove_tools").and_then(Value::as_str).and_then(tooling::split_grooves) else {
        return values;
    };
    for (k, (name, dia)) in tools.into_iter().enumerate() {
        values.insert(format!("groove{}_tool", k + 1), json!(name));
        values.insert(format!("groove{}_dia", k + 1), json!(dia));
    }
    values.insert("groove_tools".into(), json!(rest));
    values
}

/// The dialog hook's reply: the saved settings as the form's starting values.
pub fn hook(saved: Option<&str>) -> Value {
    Value::Object(shown_values(saved).into_iter().map(|(k, v)| (k, json!({ "default": v }))).collect())
}

/// Whether a router size of 0 stands for "not typed".
fn drop_unsized(settings: &mut Map<String, Value>) {
    if settings.get("router_dia").and_then(Value::as_f64).is_some_and(|d| d <= 0.0) {
        settings.remove("router_dia");
    }
}

/// The `setup` entry: checks the form, and gives back what to save and what to tell. With
/// `save_tooling` the tools are also written to the tooling file.
pub fn save(params: &Value, saved: Option<&str>, read: tooling::Read, write: crate::Write) -> Result<(String, Value), String> {
    let before = shown_values(saved);
    let fields = fields();
    let mut after = before.clone();
    // a script that gives the list alone means it to be every groove router
    if params.get("groove_tools").is_some() && GROOVE_FIELDS.iter().all(|k| params.get(k).is_none()) {
        for k in GROOVE_FIELDS {
            after.remove(k);
        }
    }
    for (k, v) in params.as_object().into_iter().flatten() {
        if k != SAVE_FILE && fields.contains_key(k) {
            after.insert(k.clone(), v.clone());
        }
    }
    // a script that gives a router length in the list alone means that one
    if params.get("router_cut_length").is_none()
        && params.get("limit_depth").and_then(Value::as_str).and_then(crate::safety::split_router).is_some()
    {
        after.remove("router_cut_length");
    }
    drop_unsized(&mut after);
    let settings = Value::Object(after.clone());
    let text = |k: &str| settings[k].as_str().unwrap_or("").trim().to_string();
    let library = text("camtools_file");
    let file = settings["tooling_file"].as_str().unwrap_or(tooling::FILE).trim().to_string();
    let use_file = settings["use_tooling_file"].as_bool().unwrap_or(false);
    // every setting a run would refuse is refused now
    let mut tools = Tooling::from_options(&settings)?;
    let opts = crate::gcode::Opts::from_options(&settings)?;
    crate::safety::Limits::from_options(&settings)?;
    crate::safety::Limits::from_options(&settings)?;
    let mut notes = Vec::new();
    let mut sized = after.contains_key("router_dia");
    if use_file && !file.is_empty() {
        match read(&file)? {
            Some(bytes) => {
                let v: Value = serde_json::from_slice(&bytes).map_err(|e| format!("{file}: not JSON: {e}"))?;
                tools = Tooling::from_json(&v, &tools).map_err(|e| format!("{file}: {e}"))?;
                sized |= v["router"]["dia"].is_number();
                notes.push(format!("{file} is read by every Write machine files, and its tools win over the ones typed here"));
            }
            None => notes.push(format!("{file} is not in the output folder yet (or the folder cannot be read): the tools typed here are used")),
        }
    }
    if !library.is_empty() {
        let bytes = read(&library)?.ok_or_else(|| {
            format!("{library} was not read: put it in the output folder, and allow the plugin to read that folder")
        })?;
        crate::camcraft::import(&bytes, &library, &opts, &mut tools)?;
        sized = true;
    }
    if !sized {
        return Err("Type the router's diameter (Router diameter), measured off the bit in the machine".into());
    }
    let mut written = Vec::new();
    if params[SAVE_FILE].as_bool().unwrap_or(false) {
        if file.is_empty() {
            return Err("Also save tooling.json needs a Tooling file name".into());
        }
        let text = serde_json::to_string_pretty(&tools.to_json()).unwrap_or_default();
        write(&file, text.as_bytes()).map_err(|e| format!("could not write {file}: {e}"))?;
        written.push(file.clone());
    }
    // what differs from the last save, so a setting put back by mistake is seen
    let title = |k: &str| fields.get(k).and_then(|f| f["title"].as_str()).unwrap_or(k).to_string();
    let shown = |v: Option<&Value>| match v {
        None => "not set".to_string(),
        Some(Value::String(s)) if s.is_empty() => "empty".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => (if *b { "on" } else { "off" }).to_string(),
        Some(v) => v.as_f64().map_or_else(|| v.to_string(), num_short),
    };
    let same = |a: Option<&Value>, b: Option<&Value>| match (a.and_then(Value::as_f64), b.and_then(Value::as_f64)) {
        (Some(a), Some(b)) => (a - b).abs() < 1e-9,
        _ => a == b,
    };
    let changed: Vec<String> = if before.is_empty() {
        Vec::new()
    } else {
        (fields.keys())
            .filter(|k| !same(before.get(*k), after.get(*k)))
            .map(|k| format!("{}: {} → {}", title(k), shown(before.get(k)), shown(after.get(k))))
            .collect()
    };
    let router = router_line(&tools);
    let mut message = format!("Machine setup saved. {router}.");
    if !changed.is_empty() {
        message.push_str(&format!(" Changed: {}.", changed.join("; ")));
    } else if !before.is_empty() {
        message.push_str(" Nothing changed.");
    }
    for n in &notes {
        message.push_str(&format!(" {n}."));
    }
    let away = tooling::grooves_put_away(&settings);
    if !away.is_empty() {
        message.push_str(&format!(" Tool positions keeps these saved but not used: {}.", away.join(", ")));
    }
    if !written.is_empty() {
        message.push_str(&format!(" Also wrote {} to the output folder.", written.join(", ")));
    }
    let saved = Value::Object(after).to_string();
    Ok((saved, json!({"message": message, "changed": changed, "written": written})))
}

/// The router by diameter and name, for a message.
pub fn router_line(tools: &Tooling) -> String {
    let name = if tools.router_tool.is_empty() { "no name".to_string() } else { tools.router_tool.clone() };
    format!("Router: Ø{} mm ({name})", num_short(tools.router_dia))
}

/// The settings of a Write machine files run: the saved setup with the run's own settings over it.
/// The two forms share no field (SolidCraft refuses a tool setting passed to `cix`).
pub fn merge(params: &Value, saved: Option<&str>) -> Value {
    let mut settings = saved_values(saved);
    let have = !settings.is_empty();
    for (k, v) in params.as_object().into_iter().flatten() {
        settings.insert(k.clone(), v.clone());
    }
    if have {
        settings.insert(FROM.into(), json!("the machine setup"));
    }
    Value::Object(settings)
}

/// Write machine files: `write_cix` with the saved setup. Refused when nothing says how wide the
/// router is and programs would be written, since a guessed size cuts parts the wrong size.
pub fn write_machine_files(
    params: &Value,
    saved: Option<&str>,
    run: crate::Run,
    read: tooling::Read,
    write: crate::Write,
) -> Result<Value, String> {
    let settings = merge(params, saved);
    // paperwork alone cuts nothing, so it needs no router
    let none = settings["post"].as_str().map(str::trim) == Some("none");
    let sized = settings["router_dia"].as_f64().is_some_and(|d| d > 0.0)
        || settings["camtools_file"].as_str().is_some_and(|f| !f.trim().is_empty());
    if !none && !sized && !file_sizes_router(&settings, &mut *read)? {
        return Err(if settings["use_tooling_file"].as_bool().unwrap_or(false) {
            "The router's size is not known: the tooling file was not read or gives none. Put it in the output folder, or type Router diameter in Cutwork > Machine setup".into()
        } else {
            "No machine setup yet, so the router's size is not known: run Cutwork > Machine setup once, then Write machine files again. If you keep a tooling.json, turn on Use tooling file there".into()
        });
    }
    let carving = settings["carve_faces"].as_array().is_some_and(|f| !f.is_empty())
        || settings["carve_faces"].as_str().is_some_and(|f| !f.trim().is_empty());
    if !none && carving && settings["has_vbit"] == false {
        return Err("Faces to V-carve are picked, and V-bit is not ticked in Machine setup: tick it and name the bit, or clear Faces to V-carve".into());
    }
    crate::write_cix(&settings, run, read, write)
}

/// Whether the tooling file is read and gives the router's size.
fn file_sizes_router(settings: &Value, read: tooling::Read) -> Result<bool, String> {
    let file = settings["tooling_file"].as_str().unwrap_or(tooling::FILE).trim();
    if file.is_empty() || !settings["use_tooling_file"].as_bool().unwrap_or(false) {
        return Ok(false);
    }
    // a file that does not read is reported by write_cix, naming what is wrong
    Ok(read(file)?.is_some_and(|b| serde_json::from_slice::<Value>(&b).map_or(true, |v| v["router"]["dia"].is_number())))
}
