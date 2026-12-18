//! Posts: what turns nested or laid-flat panels into a machine's programs.
//!
//! The job around the programs (nesting, nest sheets, labels, report.txt) is the same for every
//! post and lives here; a post only writes one program per sheet or panel, plus any files the
//! job needs beside them (a worklist). Adding a machine means one `Post` and a line in `by_id`.
//! Every post cuts with the same `Tooling`.

use crate::cix::{file_stem, num_short, unique};
use crate::tooling::Tooling;
use serde_json::Value;
use std::fmt::Write as _;

/// One machine's output.
pub trait Post {
    /// The name the form's `post` field picks it by.
    fn id(&self) -> &'static str;
    /// The program files' extension; `None` writes no programs (paperwork only).
    fn ext(&self) -> Option<&'static str>;
    /// What report.txt opens with: what this post leaves to check.
    fn notes(&self, tools: &Tooling) -> String;
    /// One laid-flat panel as a program of its own, and what it left out.
    fn panel(&self, panel: &Value, tools: &Tooling) -> Result<(String, Vec<String>), String>;
    /// One nested sheet as a program, and what it left out.
    fn sheet(&self, sheet: &Value, size: [f64; 2], panels: &[Value], tools: &Tooling) -> Result<(String, Vec<String>), String>;
    /// Files beside the programs, from (file name, program text) in order, named for `job`.
    fn job_files(&self, _programs: &[(String, String)], _params: &Value, _job: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
        Ok(Vec::new())
    }
}

/// No programs: the nest sheets, labels and report only, for a shop that programs elsewhere.
pub struct NoPost;

impl Post for NoPost {
    fn id(&self) -> &'static str {
        "none"
    }
    fn ext(&self) -> Option<&'static str> {
        None
    }
    fn notes(&self, _: &Tooling) -> String {
        "Paperwork only: no machine programs written.\n\n".into()
    }
    fn panel(&self, _: &Value, _: &Tooling) -> Result<(String, Vec<String>), String> {
        Ok((String::new(), Vec::new()))
    }
    fn sheet(&self, _: &Value, _: [f64; 2], _: &[Value], _: &Tooling) -> Result<(String, Vec<String>), String> {
        Ok((String::new(), Vec::new()))
    }
}

/// The posts the form offers, default first.
pub const IDS: &[&str] = &["biesse-cix", "none"];

/// The post the form's `post` field names (empty or missing: the default).
pub fn by_id(id: &str) -> Result<&'static dyn Post, String> {
    match id.trim() {
        "" | "biesse-cix" => Ok(&crate::cix::BiesseCix),
        "none" => Ok(&NoPost),
        other => Err(format!("unknown post `{other}`: {}", IDS.join(" or "))),
    }
}

/// The job's files, as (file name, bytes): a program per sheet (`layout` `sheets`, nested by the
/// plugin's own `nest`) or per panel (`panels`), the paperwork and `report.txt`, which opens with
/// the post's notes, then `tooling_note` (where the tooling came from, or empty).
pub fn files(options: &Value, run: crate::Run, post: &dyn Post, tools: &Tooling, tooling_note: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    let layout = options["layout"].as_str().unwrap_or("sheets");
    let out = match layout {
        "sheets" => crate::nest::entry(options, run)?,
        "panels" => crate::execute("layflat", options, run)?,
        other => return Err(format!("unknown layout `{other}`: sheets or panels")),
    };
    let panels = out["panels"].as_array().cloned().unwrap_or_default();
    if panels.is_empty() {
        return Err("no panels to write: nothing matched, or none could be laid flat".into());
    }
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut report = post.notes(tools);
    report.push_str(tooling_note);
    let file_name = |stem: &str| match post.ext() {
        Some(ext) => format!("{stem}.{ext}"),
        None => stem.to_string(),
    };
    let paper_opts = crate::paper::Opts::from_options(options);
    let paperwork = options["paperwork"].as_bool().unwrap_or(true);
    let mut programs: Vec<String> = Vec::new();
    let mut labels: Vec<crate::paper::Label> = Vec::new();
    let mut taken = Vec::new();
    let note = |report: &mut String, lines: &[String]| {
        for s in lines {
            let _ = writeln!(report, "    {s}");
        }
    };
    let warnings_of = |v: &Value| -> Vec<String> {
        v["warnings"].as_array().into_iter().flatten().filter_map(|s| s.as_str()).map(String::from).collect()
    };
    let push = |files: &mut Vec<(String, Vec<u8>)>, stem: &str, text: String| {
        if post.ext().is_some() {
            files.push((file_name(stem), text.into_bytes()));
        }
    };
    if layout == "sheets" {
        let size = [out["sheet"]["length"].as_f64().unwrap_or(0.0), out["sheet"]["width"].as_f64().unwrap_or(0.0)];
        for sheet in out["sheets"].as_array().into_iter().flatten() {
            let material = sheet["material"].as_str().unwrap_or("");
            let stem = unique(
                file_stem(&format!("Sheet{:02}_{}_{}", sheet["index"].as_u64().unwrap_or(0), material, num_short(sheet["thickness"].as_f64().unwrap_or(0.0)))),
                &mut taken,
            );
            let (text, skipped) = post.sheet(sheet, size, &panels, tools)?;
            let names: Vec<&str> = sheet["parts"].as_array().into_iter().flatten().filter_map(|p| p["id"].as_str()).collect();
            for (k, name) in names.iter().enumerate() {
                labels.push(crate::paper::Label {
                    panel: name.to_string(),
                    program: stem.clone(),
                    number: k + 1,
                    sheet: sheet["index"].as_u64().unwrap_or(0),
                });
            }
            programs.push(stem.clone());
            let _ = writeln!(report, "{}  {} parts: {}", file_name(&stem), names.len(), names.join(", "));
            note(&mut report, &skipped);
            push(&mut files, &stem, text);
        }
        for u in out["unplaced"].as_array().into_iter().flatten() {
            let _ = writeln!(report, "NOT NESTED  {}: {}", u["id"].as_str().unwrap_or("?"), u["reason"].as_str().unwrap_or(""));
            if let Some(id) = u["id"].as_str() {
                labels.push(crate::paper::Label { panel: id.into(), program: "NOT NESTED".into(), number: 0, sheet: 0 });
            }
        }
        if paperwork {
            files.push(("nest_sheets.html".into(), crate::paper::nest_sheets(&out, &programs, &panels, &paper_opts).into_bytes()));
        }
        note(&mut report, &warnings_of(&out));
    }
    if layout == "panels" {
        for panel in &panels {
            let name = panel["name"].as_str().unwrap_or("panel");
            let stem = unique(file_stem(name), &mut taken);
            labels.push(crate::paper::Label { panel: name.into(), program: stem.clone(), number: 0, sheet: 0 });
            let (text, skipped) = post.panel(panel, tools)?;
            let _ = writeln!(report, "{}  {name}{}", file_name(&stem), if panel["flipped"] == true { "  (turned over)" } else { "" });
            note(&mut report, &skipped);
            push(&mut files, &stem, text);
        }
    }
    // what each panel's own lay-flat said, once, whatever the layout
    for panel in &panels {
        let w = warnings_of(panel);
        if !w.is_empty() {
            let _ = writeln!(report, "{}:", panel["name"].as_str().unwrap_or("?"));
            note(&mut report, &w);
        }
    }
    for f in out["failed"].as_array().into_iter().flatten() {
        let _ = writeln!(report, "NOT WRITTEN  {}: {}", f["name"].as_str().unwrap_or("?"), f["reason"].as_str().unwrap_or(""));
    }
    if paperwork {
        files.push(("labels.html".into(), crate::paper::labels(&labels, &panels, &paper_opts).into_bytes()));
    }
    files.push(("report.txt".into(), report.into_bytes()));
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posts_are_picked_by_id() {
        assert_eq!(by_id("").unwrap().id(), "biesse-cix");
        assert_eq!(by_id("none").unwrap().ext(), None);
        assert!(by_id("fanuc").err().unwrap().contains("biesse-cix"));
        for id in IDS {
            assert_eq!(by_id(id).unwrap().id(), *id);
        }
    }
}
