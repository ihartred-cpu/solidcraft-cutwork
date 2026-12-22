//! The review before machine files are written. What flatten and nest found is sorted three
//! ways: critical problems (a part that did not fit, a slot the router cannot cut) stop the files
//! being written, whatever is ticked; warnings (a part that could not be laid flat, a cut left
//! out, a slot that will not seat) are written only once the review code is entered, and that code
//! comes from the warnings themselves, so a changed job asks again; notes are only reported.

use serde_json::{json, Value};

fn texts(v: &Value) -> impl Iterator<Item = String> + '_ {
    v.as_array().into_iter().flatten().filter_map(|s| s.as_str().map(String::from))
}

/// The review of a `nest` (or `flatten`) result: `{critical, warnings, notes, code}`.
pub fn review(out: &Value) -> Value {
    let mut critical: Vec<String> = texts(&out["checks"]["critical"]).collect();
    let mut warnings: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    for u in out["unplaced"].as_array().into_iter().flatten() {
        let id = u["id"].as_str().unwrap_or("?");
        let why = u["reason"].as_str().unwrap_or("did not fit");
        if why.starts_with("a whole sheet") {
            notes.push(format!("{id}: {why}"));
        } else {
            critical.push(format!("{id} is on no sheet ({why}): set Sheet sizing to automatic, use a bigger sheet or leave it out"));
        }
    }
    for f in out["failed"].as_array().into_iter().flatten() {
        warnings.push(format!(
            "{} could not be laid flat and is not in the files: {}",
            f["name"].as_str().unwrap_or("?"),
            f["reason"].as_str().unwrap_or("")
        ));
    }
    warnings.extend(texts(&out["checks"]["warnings"]));
    warnings.extend(texts(&out["warnings"]));
    for p in out["panels"].as_array().into_iter().flatten() {
        let name = p["name"].as_str().unwrap_or("?");
        warnings.extend(texts(&p["warnings"]).map(|w| format!("{name}: {w}")));
    }
    for b in out["bent"].as_array().into_iter().flatten() {
        notes.push(format!("{}: {}", b["name"].as_str().unwrap_or("?"), b["note"].as_str().unwrap_or("left out")));
    }
    for l in out["left_out"].as_array().into_iter().flatten() {
        notes.push(format!(
            "{} x {}: {}",
            l["name"].as_str().unwrap_or("?"),
            l["count"].as_u64().unwrap_or(1),
            l["note"].as_str().unwrap_or("left out")
        ));
    }
    notes.extend(texts(&out["notes"]));
    notes.extend(texts(&out["checks"]["notes"]));
    let code = if warnings.is_empty() { String::new() } else { code_of(&warnings) };
    json!({"critical": critical, "warnings": warnings, "notes": notes, "code": code})
}

/// The review with more warnings, and the code for them all.
pub fn with(mut r: Value, more: Vec<String>) -> Value {
    if more.is_empty() {
        return r;
    }
    let warnings: Vec<String> = texts(&r["warnings"]).chain(more).collect();
    r["code"] = json!(code_of(&warnings));
    r["warnings"] = json!(warnings);
    r
}

/// Six letters and digits standing for this exact set of warnings (FNV-1a over them, sorted).
pub fn code_of(warnings: &[String]) -> String {
    let mut sorted: Vec<&String> = warnings.iter().collect();
    sorted.sort();
    let mut h: u32 = 0x811c_9dc5;
    for w in sorted {
        for b in w.bytes().chain(std::iter::once(b'\n')) {
            h ^= b as u32;
            h = h.wrapping_mul(0x0100_0193);
        }
    }
    // no 0/O or 1/I, so it reads off the screen
    const DIGITS: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
    (0..6).map(|i| DIGITS[((h >> (i * 5)) & 31) as usize] as char).collect()
}

/// A one-line count for the entry's message: `review: 1 critical, 3 warnings (code K7Q2MX)`.
pub fn summary(r: &Value) -> String {
    let n = |k: &str| r[k].as_array().map_or(0, Vec::len);
    match (n("critical"), n("warnings")) {
        (0, 0) => "review: clear".into(),
        (c, 0) => format!("review: {c} critical"),
        (0, w) => format!("review: {w} warning{} (code {})", if w == 1 { "" } else { "s" }, r["code"].as_str().unwrap_or("")),
        (c, w) => format!("review: {c} critical, {w} warning{}", if w == 1 { "" } else { "s" }),
    }
}

fn listed(lines: &[String]) -> String {
    const SHOWN: usize = 12;
    let mut s: String = lines.iter().take(SHOWN).map(|l| format!("\n  - {l}")).collect();
    if lines.len() > SHOWN {
        s.push_str(&format!("\n  - and {} more (report.txt lists them all once written)", lines.len() - SHOWN));
    }
    s
}

/// Whether the files may be written. `review` (the form's Review): `acknowledge` (the default)
/// needs `review_code` to match the warnings' code; `critical_only` passes warnings unread.
/// Critical problems are never passed.
pub fn gate(r: &Value, params: &Value) -> Result<(), String> {
    let list = |k: &str| texts(&r[k]).collect::<Vec<_>>();
    let critical = list("critical");
    if !critical.is_empty() {
        return Err(format!(
            "Nothing written: {} critical problem{} to fix first (no review code passes these):{}",
            critical.len(),
            if critical.len() == 1 { "" } else { "s" },
            listed(&critical)
        ));
    }
    let warnings = list("warnings");
    let mode = params["review"].as_str().unwrap_or("acknowledge");
    if warnings.is_empty() || mode == "critical_only" {
        return Ok(());
    }
    let code = r["code"].as_str().unwrap_or("");
    let given = params["review_code"].as_str().unwrap_or("").trim().to_ascii_uppercase();
    if given == code {
        return Ok(());
    }
    let again = if given.is_empty() { String::new() } else { format!(" The code {given} was for an earlier version of this job.") };
    Err(format!(
        "Nothing written: {} warning{} to review.{again}{}\nOnce you have read them, enter review code {code} under Review and write again. The code changes whenever the warnings do.",
        warnings.len(),
        if warnings.len() == 1 { "" } else { "s" },
        listed(&warnings)
    ))
}

/// The review as report lines.
pub fn report(r: &Value, params: &Value) -> String {
    let mut s = String::from("Review before writing:\n");
    let mut section = |title: &str, k: &str| {
        let lines: Vec<String> = texts(&r[k]).collect();
        if !lines.is_empty() {
            s.push_str(&format!("  {title}:\n"));
            for l in lines {
                s.push_str(&format!("    {l}\n"));
            }
        }
    };
    section("warnings", "warnings");
    section("notes", "notes");
    let code = r["code"].as_str().unwrap_or("");
    if !code.is_empty() {
        let how = if params["review"] == "critical_only" { "passed unread (Review: critical only)" } else { "acknowledged with code" };
        s.push_str(&format!("  warnings {how} {code}\n"));
    } else {
        s.push_str("  clear: no critical problems or warnings\n");
    }
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out() -> Value {
        json!({
            "unplaced": [{"id": "Top", "reason": "larger than the sheet inside its margin"},
                         {"id": "Backer", "reason": "a whole sheet: use it as it comes, no cutting"}],
            "failed": [{"name": "Lump", "reason": "not a flat board"}],
            "warnings": ["true-shape nesting failed its check (x): nested by boxes"],
            "panels": [{"name": "Side", "warnings": ["a slanted face near (1, 2) does not run from face to face: not cut"]},
                       {"name": "Back", "warnings": []}],
            "bent": [{"name": "Bow front", "note": "bent part"}],
            "left_out": [{"name": "Cladding 1 Slat", "count": 4, "note": "strip"}],
            "checks": {"critical": [], "warnings": ["A-1: 2 slots with square inner corners"], "notes": []},
        })
    }

    #[test]
    fn sorts_findings_and_a_whole_sheet_is_only_a_note() {
        let r = review(&out());
        assert_eq!(r["critical"].as_array().unwrap().len(), 1);
        assert!(r["critical"][0].as_str().unwrap().starts_with("Top is on no sheet"));
        assert_eq!(r["warnings"].as_array().unwrap().len(), 4);
        assert!(r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().starts_with("Side: a slanted")));
        assert_eq!(r["notes"].as_array().unwrap().len(), 3);
        assert_eq!(r["code"].as_str().unwrap().len(), 6);
    }

    #[test]
    fn critical_blocks_even_with_the_code() {
        let r = review(&out());
        let code = r["code"].as_str().unwrap();
        let err = gate(&r, &json!({"review_code": code})).unwrap_err();
        assert!(err.contains("1 critical problem"), "{err}");
        assert!(gate(&r, &json!({"review": "critical_only"})).is_err());
    }

    #[test]
    fn warnings_need_their_own_code() {
        let mut o = out();
        o["unplaced"] = json!([]);
        let r = review(&o);
        let code = r["code"].as_str().unwrap().to_string();
        let err = gate(&r, &json!({})).unwrap_err();
        assert!(err.contains(&format!("enter review code {code}")), "{err}");
        assert!(gate(&r, &json!({"review_code": code.to_lowercase()})).is_ok());
        assert!(gate(&r, &json!({"review": "critical_only"})).is_ok());
        // a changed job changes the code, and the old one no longer passes
        o["failed"] = json!([]);
        let r2 = review(&o);
        assert_ne!(r2["code"], r["code"]);
        let err = gate(&r2, &json!({"review_code": code})).unwrap_err();
        assert!(err.contains("was for an earlier version"), "{err}");
        // the order of the warnings does not matter
        let a = vec!["x".to_string(), "y".to_string()];
        let b = vec!["y".to_string(), "x".to_string()];
        assert_eq!(code_of(&a), code_of(&b));
    }

    #[test]
    fn a_clean_job_needs_nothing() {
        let r = review(&json!({"panels": [{"name": "Side", "warnings": []}], "unplaced": [], "failed": []}));
        assert_eq!(r["code"], "");
        assert!(gate(&r, &json!({})).is_ok());
        assert_eq!(summary(&r), "review: clear");
    }
}
