//! Posts: what turns nested or laid-flat panels into a machine's programs.
//!
//! The job around the programs (nesting, nest sheets, labels, report.txt) is the same for every
//! post and lives here; a post only writes one program per sheet or panel, plus any files the
//! job needs beside them (a worklist). Adding a machine means one `Post` and a line in `by_id`.
//! Every post cuts with the same `Tooling`, and any that writes programs is refused parts nested
//! closer than the router is wide.

use std::collections::VecDeque;
use crate::cix::{file_stem, num_short, unique};
use crate::tooling::{Source, Tooling};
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
    /// Roughly how long `program` runs, seconds (`time`), and at what feed in words; `None` when
    /// the post writes no programs.
    fn run_time(&self, _program: &str, _tools: &Tooling, _options: &Value) -> Option<(f64, String)> {
        None
    }
    /// Whether `program` cuts anything. One that does not is not written: run on the machine it
    /// would look like a finished sheet.
    fn cuts(&self, _program: &str) -> bool {
        true
    }
    /// How far below the board the post's own settings mean a through cut to go, mm (`safety`).
    fn below(&self) -> f64 {
        0.0
    }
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

/// What a line about work by hand in the middle of a program opens with: it goes on the nest sheet too.
pub const BY_HAND: &str = "LOOSE STRIPS:";

/// What stands where a program's name would when there is nothing to run.
pub const NO_PROGRAM: &str = "NO PROGRAM";
/// What a part that its program does not cut free is marked with.
pub const NOT_CUT_OUT: &str = "NOT CUT OUT";

/// Whether a post's skipped line says part `name`'s outline is left uncut.
fn not_cut_out(line: &str, name: &str) -> bool {
    line.starts_with(&format!("NOT CUT  {name}: ")) && line.ends_with("the part is not cut out")
}

/// The posts the form offers, default first.
pub const IDS: &[&str] = &["gcode", "biesse-cix", "dxf", "none"];

/// The post the form's `post` field names (empty or missing: the default), with its own settings
/// from the rest of the form.
pub fn by_id(id: &str, options: &Value) -> Result<Box<dyn Post>, String> {
    match id.trim() {
        "biesse-cix" => Ok(Box::new(crate::cix::BiesseCix)),
        "" | "gcode" => Ok(Box::new(crate::gcode::GCode(crate::gcode::Opts::from_options(options)?))),
        "dxf" => Ok(Box::new(crate::dxf::Dxf)),
        "none" => Ok(Box::new(NoPost)),
        other => Err(format!("unknown post `{other}`: {}", IDS.join(", "))),
    }
}

/// How much narrower than the router the part spacing may be, mm: rounding, not a real gap.
const SPACING_SLACK: f64 = 0.01;

/// Whether parts `spacing` apart are closer than the router that cuts their outlines is wide.
fn narrower_than_router(spacing: f64, tools: &Tooling) -> bool {
    spacing < tools.router_dia - SPACING_SLACK
}

/// Outlines on a sheet are routed with the tool outside the line (CRC 2), so parts nested closer
/// than the router is wide would each be cut into by the outline beside them. Refuses that when
/// the post writes programs; equal is fine (neighbours share one cut). `spacing` is the nest's
/// gap, `None` when nothing is nested (`layout` `panels`); `source` says where the router came from.
fn check_spacing(spacing: Option<f64>, post: &dyn Post, tools: &Tooling, source: &Source) -> Result<(), String> {
    match spacing {
        Some(s) if post.ext().is_some() && narrower_than_router(s, tools) => Err(format!(
            "Part spacing {} mm is narrower than the {} mm router (from {}): each outline would cut into the part beside it. Set Part spacing to at least {} mm.",
            num_short(s),
            num_short(tools.router_dia),
            source.router_from(),
            num_short(tools.router_dia)
        )),
        _ => Ok(()),
    }
}

/// A program's text and the post's lines about it.
type Program = (String, Vec<String>);

/// The cuts `post` leaves out for want of a tool (its `NOT CUT` lines) and the cut-outs whose
/// middle comes loose, by part. Nested sheets'
/// programs are kept in `made`, in sheet order, so they are not worked out a second time.
fn not_cut(out: &Value, layout: &str, saw: bool, panels: &[Value], post: &dyn Post, tools: &Tooling, made: &mut VecDeque<Program>) -> Result<Vec<String>, String> {
    let mut lines: Vec<String> = Vec::new();
    if post.ext().is_none() {
        return Ok(lines);
    }
    let mut add = |skipped: Vec<String>| {
        for s in skipped.into_iter().filter(|s| s.starts_with("NOT CUT") || s.starts_with(crate::cix::LOOSE)) {
            if !lines.contains(&s) {
                lines.push(s);
            }
        }
    };
    if layout == "sheets" && !saw {
        for sheet in out["sheets"].as_array().into_iter().flatten() {
            let size = crate::nest::size_of(out, sheet);
            let program = post.sheet(sheet, size, panels, tools)?;
            add(program.1.clone());
            made.push_back(program);
        }
    } else {
        for panel in panels {
            add(post.panel(panel, tools)?.1);
        }
    }
    Ok(lines)
}

/// The job's files, as (file name, bytes): a program per sheet (`layout` `sheets`, nested by the
/// plugin's own `nest`) or per panel (`panels`), the paperwork and `report.txt`, which opens with
/// the post's notes, then the tooling (from `source`) and the part spacing. Refuses a nest whose
/// spacing is narrower than the router before anything is laid flat (`check_spacing`). The names
/// returned are without `lead`, which the caller puts on them.
pub fn files(
    options: &Value,
    run: crate::Run,
    post: &dyn Post,
    tools: &Tooling,
    source: &Source,
    mut wanted: Option<&mut crate::view::Wanted>,
    lead: &str,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let layout = options["layout"].as_str().unwrap_or("sheets");
    // sheets cut on the beam saw: the router only bores and shapes each part, a program per part
    let saw = if layout == "sheets" && crate::saw::wanted(options) { Some(crate::saw::saw_of(options)?) } else { None };
    // the gap nest keeps between parts; a panel per program nests nothing, the saw's kerf is no router
    let spacing = if layout == "sheets" && saw.is_none() { Some(crate::nest::sheet_of(options)?.spacing) } else { None };
    check_spacing(spacing, post, tools, source)?;
    // a mistyped limit is refused before anything is worked out
    let limits = crate::safety::Limits::from_options(options)?;
    let mut out = match layout {
        "sheets" => crate::nest::entry(options, run)?,
        "panels" => crate::execute("flatten", options, run)?,
        other => return Err(format!("unknown layout `{other}`: sheets or panels")),
    };
    let mut panels = out["panels"].as_array().cloned().unwrap_or_default();
    // case back grooves no bit is narrow enough for are cut a little wider, toward the back
    let widened = crate::backgroove::widen(&mut panels, tools);
    if panels.is_empty() {
        return Err("no panels to write: nothing matched, or none could be laid flat".into());
    }
    // critical problems stop here; warnings need the review code (review::gate)
    let review = if out["review"].is_object() { out["review"].clone() } else { crate::review::review(&out) };
    // what this post cannot cut with these tools is only known once it has tried: a groove
    // narrower than every router must be read before the files are written, not found after
    let mut made = VecDeque::new();
    let cannot = not_cut(&out, layout, saw.is_some(), &panels, post, tools, &mut made)?;
    // stop here, before the rest of the run's processing is spent on a plan that is short
    if crate::carve::gave_up() {
        return Err(crate::carve::TOO_BIG.into());
    }
    let review = crate::review::with(review, cannot);
    crate::review::gate(&review, options)?;
    if let Some(wanted) = wanted.as_deref_mut() {
        // the rows are spaced for the largest sheet, so an offcut's picture never lies on another
        for sheet in out["sheets"].as_array().into_iter().flatten() {
            let size = crate::nest::size_of(&out, sheet);
            let job = [out["sheet"]["length"].as_f64().unwrap_or(0.0), out["sheet"]["width"].as_f64().unwrap_or(0.0)];
            wanted.stock = [0, 1].map(|k| wanted.stock[k].max(size[k]).max(job[k]));
        }
        wanted.parts = panels
            .iter()
            .flat_map(|p| match p["members"].as_array() {
                Some(m) => m.iter().map(|m| &m["name"]).collect(),
                None => vec![&p["name"]],
            })
            .filter_map(|n| n.as_str().map(String::from))
            .collect();
    }
    // with a picture wanted, `post` names each kind of cut in the programs, for the picture only
    let marked = wanted.is_some();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut report = post.notes(tools);
    report.push_str(&source.note(tools));
    if let Some(s) = spacing {
        // only a post with no programs gets here with parts closer than the router
        let warn = if narrower_than_router(s, tools) {
            ", narrower than the router: routed outside the line, each outline would cut into the part beside it"
        } else {
            ""
        };
        let _ = writeln!(report, "  part spacing {} mm{warn}", num_short(s));
    }
    if let Some(saw) = &saw {
        let _ = writeln!(
            report,
            "Sheets cut on the beam saw (saw_patterns in nest_sheets.html, saw_cuts.csv, saw_parts.csv):\n  kerf {} mm, edge trim {} mm, {} cut levels, first cuts {}\n  {}",
            num_short(saw.kerf),
            num_short(saw.trim),
            saw.levels,
            match saw.first {
                crate::saw::First::Auto => "the better way",
                crate::saw::First::Along => "along the sheet",
                crate::saw::First::Across => "across the sheet",
            },
            if post.ext().is_some() { "a program per part for its drilling and shaping, run after the saw" } else { "no programs written" }
        );
    }
    if !widened.is_empty() {
        report.push_str("\nCase back grooves:\n");
        for line in &widened {
            let _ = writeln!(report, "  {line}");
        }
    }
    report.push('\n');
    report.push_str(&crate::review::report(&review, options));
    // where the safety checks go, once the programs they read exist
    let checks_at = report.len();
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
    // `lead` goes on the front of every file the caller writes (the job's name), so the operator
    // must read it wherever a program is named: the report, the nest sheets and the labels
    let named = |stem: &str| format!("{lead}{stem}");
    // what the report calls a program, or the run of them it was written as
    let listed = |stem: &str, text: &str| match text.split(crate::gcode::NEXT_FILE).count() {
        1 => file_name(&named(stem)),
        n => format!("{} to {} (run in order, set Z0 before each)", file_name(&named(&format!("{stem}_1of{n}"))), file_name(&named(&format!("{stem}_{n}of{n}")))),
    };
    let push = |files: &mut Vec<(String, Vec<u8>)>, stem: &str, text: String| {
        if post.ext().is_some() {
            let text = if marked { crate::view::unmarked(&text) } else { text };
            // one program per bit: numbered in the order to run them
            let each: Vec<&str> = text.split(crate::gcode::NEXT_FILE).collect();
            if each.len() == 1 {
                files.push((file_name(stem), text.into_bytes()));
            } else {
                for (k, part) in each.iter().enumerate() {
                    files.push((file_name(&format!("{stem}_{}of{}", k + 1, each.len())), part.as_bytes().to_vec()));
                }
            }
        }
    };
    if layout == "sheets" {
        let mut by_hand: Vec<Option<String>> = Vec::new();
        let mut times: Vec<Option<(f64, String)>> = Vec::new();
        for sheet in out["sheets"].as_array().into_iter().flatten() {
            let material = sheet["material"].as_str().unwrap_or("");
            let size = crate::nest::size_of(&out, sheet);
            let offcut = sheet["offcut"]["id"].as_str();
            let lead = if saw.is_some() { "Saw" } else if offcut.is_some() { "Offcut" } else { "Sheet" };
            let mark = offcut.map(|id| format!("{id}_")).unwrap_or_default();
            let stem = unique(
                file_stem(&format!("{lead}{:02}_{mark}{}_{}", sheet["index"].as_u64().unwrap_or(0), material, num_short(sheet["thickness"].as_f64().unwrap_or(0.0)))),
                &mut taken,
            );
            let names: Vec<&str> = sheet["parts"].as_array().into_iter().flatten().filter_map(|p| p["id"].as_str()).collect();
            if saw.is_some() {
                // the pattern is the saw's; each part's own program follows
                let _ = writeln!(report, "{} (saw pattern)  {} parts: {}", named(&stem), names.len(), names.join(", "));
                for (k, name) in names.iter().enumerate() {
                    let program = match (post.ext(), panels.iter().find(|p| p["name"] == *name)) {
                        (Some(_), Some(panel)) => {
                            let pstem = unique(file_stem(name), &mut taken);
                            let (text, skipped) = post.panel(panel, tools)?;
                            let _ = writeln!(report, "  {}  {name}{}", listed(&pstem, &text), if panel["flipped"] == true { "  (turned over)" } else { "" });
                            note(&mut report, &skipped);
                            push(&mut files, &pstem, text);
                            named(&pstem)
                        }
                        _ => named(&stem),
                    };
                    labels.push(crate::paper::Label { panel: name.to_string(), program, number: k + 1, sheet: sheet["index"].as_u64().unwrap_or(0), offcut: None });
                }
                programs.push(named(&stem));
                continue;
            }
            let (text, skipped) = match made.pop_front() {
                Some(program) => program,
                None => post.sheet(sheet, size, &panels, tools)?,
            };
            let written = post.ext().is_none() || post.cuts(&text);
            if let Some(wanted) = wanted.as_deref_mut() {
                wanted.take(sheet["index"].as_u64().unwrap_or(0), written.then_some(text.as_str()));
            }
            let uncut: Vec<&str> = names.iter().copied().filter(|n| !written || skipped.iter().any(|s| not_cut_out(s, n))).collect();
            for (k, name) in names.iter().enumerate() {
                labels.push(crate::paper::Label {
                    panel: name.to_string(),
                    program: if uncut.contains(name) { NOT_CUT_OUT.to_string() } else { named(&stem) },
                    number: k + 1,
                    sheet: sheet["index"].as_u64().unwrap_or(0),
                    offcut: offcut.map(String::from),
                });
            }
            programs.push(if written { named(&stem) } else { NO_PROGRAM.to_string() });
            let head = if written { file_name(&named(&stem)) } else { format!("{NO_PROGRAM} for {} (nothing on it can be cut)", named(&stem)) };
            let _ = writeln!(report, "{head}  {} parts: {}", names.len(), names.join(", "));
            if let Some(id) = offcut {
                let _ = writeln!(
                    report,
                    "    OFFCUT {id}, {} x {} mm: load the piece marked {id}, its {} mm side along X",
                    num_short(size[0]), num_short(size[1]), num_short(size[0])
                );
            }
            if !uncut.is_empty() {
                let _ = writeln!(report, "    {} of {} parts are {NOT_CUT_OUT}: {}", uncut.len(), names.len(), uncut.join(", "));
            }
            note(&mut report, &skipped);
            let time = if written { post.run_time(&text, tools, options) } else { None };
            if let Some((seconds, _)) = &time {
                let _ = writeln!(report, "    cut time about {}", crate::time::text(*seconds));
            }
            times.push(time);
            let mut lines: Vec<String> = Vec::new();
            if !written {
                lines.push(format!("{NO_PROGRAM}: nothing on this sheet is cut"));
            } else if !uncut.is_empty() {
                lines.push(format!("{NOT_CUT_OUT} by this program: {}", uncut.join(", ")));
            }
            if text.contains(crate::gcode::NEXT_FILE) {
                let n = text.split(crate::gcode::NEXT_FILE).count();
                let stem = named(&stem);
                lines.push(format!("{n} PROGRAMS, {stem}_1of{n} to {n}of{n}: run in order, set Z0 for each bit"));
                let _ = writeln!(report, "    written as {n} programs, one per bit, {stem}_1of{n} to {stem}_{n}of{n}: run in order, set Z0 before each");
            }
            lines.extend(skipped.into_iter().find(|s| s.starts_with(BY_HAND)));
            by_hand.push((!lines.is_empty()).then(|| lines.join(". ")));
            if written {
                push(&mut files, &stem, text);
            }
        }
        for (k, line) in by_hand.into_iter().enumerate() {
            if let Some(line) = line {
                out["sheets"][k]["by_hand"] = line.into();
            }
        }
        let total: f64 = times.iter().flatten().map(|t| t.0).sum();
        if let Some((_, at)) = times.iter().flatten().next() {
            let _ = writeln!(
                report,
                "Cut time about {} for all sheets, {at}. Moves only: acceleration, tool changes and loading are not counted.",
                crate::time::text(total)
            );
        }
        for (k, time) in times.into_iter().enumerate() {
            if let Some((seconds, at)) = time {
                out["sheets"][k]["run_time"] = format!("about {} {at}", crate::time::text(seconds)).into();
            }
        }
        if saw.is_some() {
            files.push(("saw_cuts.csv".into(), crate::paper::saw_cuts_csv(&out, &programs).into_bytes()));
            files.push(("saw_parts.csv".into(), crate::paper::saw_parts_csv(&out, &programs, &panels, &paper_opts).into_bytes()));
        }
        if out["offcuts"].is_object() {
            let list = |v: &Value| v.as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
            let used = list(&out["offcuts"]["used"]);
            let margin = options["offcut_margin"].as_f64().unwrap_or(crate::offcut::MARGIN).max(out["sheet"]["margin"].as_f64().unwrap_or(0.0));
            let _ = writeln!(report, "\nOffcuts ({} mm kept clear at every edge):", num_short(margin));
            if used.is_empty() {
                let _ = writeln!(report, "  none used");
            } else {
                let _ = writeln!(report, "  used: {used}. Cross them off the list once they are cut; Cutwork does not change it.");
            }
            for u in out["offcuts"]["unused"].as_array().into_iter().flatten() {
                let _ = writeln!(report, "  not used: {} ({} {}): {}", u["id"].as_str().unwrap_or("?"), num_short(u["thickness"].as_f64().unwrap_or(0.0)), u["material"].as_str().unwrap_or(""), u["why"].as_str().unwrap_or(""));
            }
            let stock: Vec<String> = out["offcuts"]["job_stock"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| format!("{} {}", num_short(s["thickness"].as_f64().unwrap_or(0.0)), s["material"].as_str().unwrap_or("(no material)")))
                .collect();
            let _ = writeln!(report, "  this job's materials, to copy into the list (mm): {}", stock.join("; "));
        }
        for u in out["unplaced"].as_array().into_iter().flatten() {
            let _ = writeln!(report, "NOT NESTED  {}: {}", u["id"].as_str().unwrap_or("?"), u["reason"].as_str().unwrap_or(""));
            if let Some(id) = u["id"].as_str() {
                labels.push(crate::paper::Label { panel: id.into(), program: "NOT NESTED".into(), number: 0, sheet: 0, offcut: None });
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
            labels.push(crate::paper::Label { panel: name.into(), program: named(&stem), number: 0, sheet: 0, offcut: None });
            let (text, skipped) = post.panel(panel, tools)?;
            let _ = writeln!(report, "{}  {name}{}", listed(&stem, &text), if panel["flipped"] == true { "  (turned over)" } else { "" });
            note(&mut report, &skipped);
            push(&mut files, &stem, text);
        }
    }
    // what each panel's own flattening said, once, whatever the layout
    for panel in &panels {
        let k = &panel["kerf"];
        if k.is_object() {
            let n = |key: &str| num_short(k[key].as_f64().unwrap_or(0.0));
            let _ = writeln!(
                report,
                "KERF BEND  {}: {} kerfs {} wide, {} deep ({} left), {} apart, in the inside face; bend to radius {} (outside) through {} degrees",
                panel["name"].as_str().unwrap_or("?"), k["count"], n("width"), n("depth"), n("left"), n("pitch"), n("radius"), n("angle")
            );
        }
        let f = &panel["fold"];
        if f.is_object() {
            let list = |v: &Value| v.as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
            let _ = writeln!(report, "MITERFOLD  {}: one piece of {}", panel["name"].as_str().unwrap_or("?"), list(&f["boards"]));
            for l in f["folds"].as_array().into_iter().flatten() {
                let n = |v: &Value| num_short(v.as_f64().unwrap_or(0.0));
                let _ = writeln!(
                    report, "    {} from ({}, {}) to ({}, {}) on the piece, folds {} degrees, V {} deep leaves {}",
                    l["label"].as_str().unwrap_or(""), n(&l["from"][0]), n(&l["from"][1]), n(&l["to"][0]), n(&l["to"][1]),
                    n(&l["angle"]), n(&l["depth"]), n(&f["left"])
                );
            }
        }
        let w = warnings_of(panel);
        if !w.is_empty() {
            let _ = writeln!(report, "{}:", panel["name"].as_str().unwrap_or("?"));
            note(&mut report, &w);
        }
    }
    for f in out["failed"].as_array().into_iter().flatten() {
        let _ = writeln!(report, "NOT WRITTEN  {}: {}", f["name"].as_str().unwrap_or("?"), f["reason"].as_str().unwrap_or(""));
    }
    for b in out["bent"].as_array().into_iter().flatten() {
        let _ = writeln!(report, "BENT PART  {}: {}", b["name"].as_str().unwrap_or("?"), b["note"].as_str().unwrap_or(""));
    }
    for l in out["left_out"].as_array().into_iter().flatten() {
        let _ = writeln!(report, "LEFT OUT  {} x{}: {}", l["name"].as_str().unwrap_or("?"), l["count"], l["note"].as_str().unwrap_or(""));
    }
    for n in out["notes"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let _ = writeln!(report, "NOTE  {n}");
    }
    if paperwork {
        files.push(("labels.html".into(), crate::paper::labels(&labels, &panels, &paper_opts).into_bytes()));
    }
    // every program is read back and checked before any file is given out to be written
    if let Some(ext) = post.ext() {
        let programs: Vec<(String, String)> = files
            .iter()
            .filter(|(n, _)| n.ends_with(&format!(".{ext}")))
            .map(|(n, b)| (n.clone(), String::from_utf8_lossy(b).into_owned()))
            .collect();
        let by_hand: Vec<String> = saw.iter().map(|_| "the beam saw's cuts: they are a pattern, not a machine program".into()).collect();
        let checked = crate::safety::check(&programs, ext, tools, post.below(), &limits, &by_hand)?;
        report.insert_str(checks_at, &checked.report);
        let positions = options["tool_positions"].as_u64().unwrap_or(0);
        report.insert_str(checks_at, &crate::safety::positions_line(&programs, ext, positions));
    }
    files.push(("report.txt".into(), report.into_bytes()));
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posts_are_picked_by_id() {
        let o = Value::Null;
        assert_eq!(by_id("", &o).unwrap().id(), "gcode");
        assert_eq!(by_id("none", &o).unwrap().ext(), None);
        assert_eq!(by_id("gcode", &o).unwrap().ext(), Some("nc"));
        assert_eq!(by_id("dxf", &o).unwrap().ext(), Some("dxf"));
        assert!(by_id("fanuc", &o).err().unwrap().contains("gcode"));
        for id in IDS {
            assert_eq!(by_id(id, &o).unwrap().id(), *id);
        }
    }
}
