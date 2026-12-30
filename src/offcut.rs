//! Offcuts: the leftover pieces on the rack, listed in a CSV in the output folder and filled
//! before new sheets are opened. Each takes its own material and thickness only, and becomes a
//! sheet of its own, with its own program, nest sheet and labels.
//!
//! `length` runs along the grain and is loaded along the machine's X, as a full sheet's is, from
//! the same stops. Its edges are not to be trusted, so it keeps its own trim clear.

use serde_json::{json, Value};

/// The list's usual name.
pub const FILE: &str = "offcuts.csv";
/// The least kept clear at every edge of an offcut, mm, unless the form says otherwise.
pub const MARGIN: f64 = 12.7;
/// How far an offcut's thickness may be from the parts', mm: 3/4 in is 19.05 to a board of 19.
const SAME_THICKNESS: f64 = 0.2;

/// One piece on the rack, in mm.
#[derive(Clone, Debug, PartialEq)]
pub struct Offcut {
    /// What is written on the piece.
    pub id: String,
    pub length: f64,
    pub width: f64,
    pub thickness: f64,
    pub material: String,
}

impl Offcut {
    /// Whether parts of `material`, `thickness` thick, may be cut from it.
    pub fn takes(&self, material: &Value, thickness: f64) -> bool {
        material.as_str().is_some_and(|m| m.trim().eq_ignore_ascii_case(&self.material))
            && (self.thickness - thickness).abs() <= SAME_THICKNESS
    }

    pub fn to_json(&self) -> Value {
        json!({"id": self.id, "length": self.length, "width": self.width,
               "thickness": self.thickness, "material": self.material})
    }

    pub fn from_json(v: &Value) -> Option<Offcut> {
        Some(Offcut {
            id: v["id"].as_str()?.to_string(),
            length: v["length"].as_f64()?,
            width: v["width"].as_f64()?,
            thickness: v["thickness"].as_f64()?,
            material: v["material"].as_str()?.to_string(),
        })
    }
}

/// A size as typed: `24`, `23.5`, `24 1/4`, `24-1/4`, `3/4`, with `mm`, `in` or `"` after it.
/// A bare number is in `unit` mm (25.4 for inches, 1 for mm).
fn size(text: &str, unit: f64) -> Option<f64> {
    let t = text.trim().to_ascii_lowercase();
    let (t, unit) = if let Some(n) = t.strip_suffix("mm") {
        (n, 1.0)
    } else if let Some(n) = t.strip_suffix("in").or_else(|| t.strip_suffix('"')) {
        (n, 25.4)
    } else {
        (t.as_str(), unit)
    };
    let mut total = 0.0;
    let words: Vec<&str> = t.trim().split([' ', '-']).filter(|w| !w.is_empty()).collect();
    // a whole number, a fraction, or a whole number and then a fraction
    if words.is_empty() || words.len() > 2 || t.trim().starts_with('-') {
        return None;
    }
    for (i, w) in words.iter().enumerate() {
        total += match w.split_once('/') {
            Some((a, b)) if i + 1 == words.len() => {
                let (a, b) = (a.parse::<u32>().ok()?, b.parse::<u32>().ok()?);
                if b == 0 || a >= b {
                    return None;
                }
                f64::from(a) / f64::from(b)
            }
            None if i == 0 => {
                let n: f64 = w.parse().ok()?;
                // `24 5` is two numbers, not one
                if words.len() == 2 && !words[1].contains('/') {
                    return None;
                }
                n
            }
            _ => return None,
        };
    }
    let mm = total * unit;
    (mm.is_finite() && mm > 0.0).then_some(mm)
}

/// A line's fields: commas, with `"…"` for a field that holds one (`""` is one quote).
fn fields(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let last = out.last_mut().unwrap();
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                last.push('"');
                chars.next();
            }
            '"' if quoted => quoted = false,
            // a quote opens a field; anywhere else it is an inch mark
            '"' if last.trim().is_empty() => quoted = true,
            ',' if !quoted => out.push(String::new()),
            c => last.push(c),
        }
    }
    out.iter().map(|f| f.trim().to_string()).collect()
}

/// The list's offcuts, bare sizes in inches when `inches`. The first line names the columns:
/// `id`, `length` (along the grain), `width`, `thickness`, `material`, and `qty` if wanted.
/// Lines starting `#` and empty lines are passed over. Anything else that does not read is an
/// error naming its line: a list read half right would nest parts on the wrong piece.
pub fn parse(bytes: &[u8], file: &str, inches: bool) -> Result<Vec<Offcut>, String> {
    let unit = if inches { 25.4 } else { 1.0 };
    let text = std::str::from_utf8(bytes).map_err(|_| format!("{file} is not plain text: save it as CSV (UTF-8)"))?;
    let mut lines = text
        .trim_start_matches('\u{feff}')
        .lines()
        .enumerate()
        .filter(|(_, l)| {
            let l = l.trim();
            !l.is_empty() && !l.starts_with('#') && l.chars().any(|c| c != ',')
        });
    let head = lines.next().map(|(_, l)| fields(l)).unwrap_or_default();
    let column = |name: &str| head.iter().position(|h| h.eq_ignore_ascii_case(name));
    let need = |name: &str| {
        column(name).ok_or_else(|| {
            format!("{file}: the first line must name the columns id,length,width,thickness,material (and qty if wanted); `{name}` is missing")
        })
    };
    let (id, length, width, thickness, material) =
        (need("id")?, need("length")?, need("width")?, need("thickness")?, need("material")?);
    let qty = column("qty");
    let mut out: Vec<Offcut> = Vec::new();
    for (n, line) in lines {
        let f = fields(line);
        let bad = |why: String| format!("{file} line {}: {why}", n + 1);
        let get = |i: usize| f.get(i).map_or("", String::as_str);
        let dim = |i: usize, name: &str| {
            size(get(i), unit).ok_or_else(|| bad(format!("{name} `{}` is not a size", get(i))))
        };
        let count = match qty.map(get).unwrap_or("") {
            "" => 1,
            q => q.parse::<u32>().ok().filter(|q| (1..=50).contains(q)).ok_or_else(|| bad(format!("qty `{q}` is not 1 to 50")))?,
        };
        if get(id).is_empty() {
            return Err(bad("no id: give each piece a mark and write it on the piece".to_string()));
        }
        if get(material).is_empty() {
            return Err(bad("no material".to_string()));
        }
        let piece = Offcut {
            id: get(id).to_string(),
            length: dim(length, "length")?,
            width: dim(width, "width")?,
            thickness: dim(thickness, "thickness")?,
            material: get(material).to_string(),
        };
        for k in 1..=count {
            let mut p = piece.clone();
            if count > 1 {
                p.id = format!("{}-{k}", piece.id);
            }
            if out.iter().any(|o| o.id.eq_ignore_ascii_case(&p.id)) {
                return Err(bad(format!("the id {} is used twice", p.id)));
            }
            out.push(p);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_the_shop_types_them() {
        for (text, mm) in [("24", 609.6), ("23.5", 596.9), ("24 1/4", 615.95), ("24-1/4", 615.95), ("3/4", 19.05), ("18mm", 18.0), ("2\"", 50.8), ("2 in", 50.8)] {
            assert!((size(text, 25.4).unwrap() - mm).abs() < 1e-9, "{text}");
        }
        assert_eq!(size("600", 1.0), Some(600.0));
        for text in ["", "0", "-4", "4/0", "5/4", "24 5", "1/2 3", "x", "nan", "inf"] {
            assert_eq!(size(text, 25.4), None, "{text}");
        }
    }

    #[test]
    fn a_list_reads_and_a_bad_line_is_named() {
        let text = "\u{feff}id,length,width,thickness,material,qty\n# rack 2\nA,48,24,3/4,\"Ply, birch\",\n\nB,30,20,18mm,MDF,2\n,,,,,\n";
        let got = parse(text.as_bytes(), FILE, true).unwrap();
        assert_eq!(got.len(), 3);
        assert_eq!((got[0].id.as_str(), got[0].material.as_str()), ("A", "Ply, birch"));
        assert_eq!((got[1].id.as_str(), got[2].id.as_str(), got[2].thickness), ("B-1", "B-2", 18.0));
        assert!(got[0].takes(&json!("ply, BIRCH "), 19.0) && !got[0].takes(&json!("Ply, birch"), 18.0));
        assert!(!got[1].takes(&Value::Null, 18.0));
        let err = |t: &str| parse(t.as_bytes(), "o.csv", true).unwrap_err();
        assert!(err("length,width\n1,2\n").contains("`id` is missing"));
        assert_eq!(err("id,length,width,thickness,material\nA,48,wide,3/4,Ply\n"), "o.csv line 2: width `wide` is not a size");
        assert!(err("id,length,width,thickness,material\nA,48,24,3/4,Ply\na,30,20,3/4,Ply\n").contains("used twice"));
        assert!(err("id,length,width,thickness,material\n,48,24,3/4,Ply\n").contains("no id"));
    }
}
