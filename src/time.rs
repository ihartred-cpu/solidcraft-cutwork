//! How long a written program runs, roughly: each move's length over its feed, measured from the
//! program's own text so it counts exactly what the machine is told to do. Acceleration, tool
//! changes and loading are not counted, so a real sheet takes longer.

use std::collections::HashMap;

/// Rapid moves, mm/min: a hobby router's, and a nesting centre's.
const GCODE_RAPID: f64 = 5_000.0;
const CIX_RAPID: f64 = 40_000.0;
/// Biesse CIX: the plunge feed assumed for bores, mm/min, and the seconds each operation takes to
/// come down and lift again.
const CIX_PLUNGE: f64 = 3_000.0;
const CIX_OP_SECONDS: f64 = 1.0;
/// The CIX cutting feed assumed when the form gives none, mm/min: a CIX leaves feeds to the
/// machine's tool table.
pub const CIX_FEED: f64 = 10_000.0;

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt()
}

/// G-code words of one line, comments dropped.
fn words(line: &str) -> Vec<(char, f64)> {
    let code = line.split('(').next().unwrap_or("");
    code.split_whitespace()
        .filter_map(|w| {
            let mut c = w.chars();
            let letter = c.next()?.to_ascii_uppercase();
            Some((letter, c.as_str().parse().ok()?))
        })
        .collect()
}

/// Seconds a `.nc` program of this plugin's runs: feeds as written, `G4` dwells included.
pub fn gcode(program: &str) -> f64 {
    let (mut at, mut feed, mut scale, mut seconds) = ([0.0f64; 3], 0.0f64, 1.0f64, 0.0f64);
    for line in program.lines() {
        let w = words(line);
        let get = |l: char| w.iter().find(|x| x.0 == l).map(|x| x.1);
        let g = get('G').map(|g| g.round() as i64);
        match g {
            Some(20) => scale = 25.4,
            Some(21) => scale = 1.0,
            Some(4) => seconds += get('P').unwrap_or(0.0),
            _ => {}
        }
        if let Some(f) = get('F') {
            feed = f * scale;
        }
        let Some(mode @ 0..=3) = g else { continue };
        let mut to = at;
        for (k, l) in ['X', 'Y', 'Z'].into_iter().enumerate() {
            if let Some(v) = get(l) {
                to[k] = v * scale;
            }
        }
        let length = if mode >= 2 {
            let c = [at[0] + get('I').unwrap_or(0.0) * scale, at[1] + get('J').unwrap_or(0.0) * scale];
            let r = (at[0] - c[0]).hypot(at[1] - c[1]);
            let angle = |p: [f64; 3]| (p[1] - c[1]).atan2(p[0] - c[0]);
            let mut sweep = if mode == 3 { angle(to) - angle(at) } else { angle(at) - angle(to) };
            // an arc back to where it started is a whole circle
            while sweep <= 1e-6 {
                sweep += std::f64::consts::TAU;
            }
            (r * sweep).hypot(to[2] - at[2])
        } else {
            dist(at, to)
        };
        let speed = if mode == 0 { GCODE_RAPID } else { feed };
        if speed > 0.0 {
            seconds += length / speed * 60.0;
        }
        at = to;
    }
    seconds
}

/// Each macro of a CIX file: its name and its parameters, quotes dropped.
fn macros(program: &str) -> Vec<(&str, HashMap<&str, &str>)> {
    let mut out = Vec::new();
    let mut open: Option<(&str, HashMap<&str, &str>)> = None;
    for line in program.lines().map(str::trim) {
        if line == "BEGIN MACRO" {
            open = Some(("", HashMap::new()));
        } else if line == "END MACRO" {
            out.extend(open.take());
        } else if let Some(m) = open.as_mut() {
            if let Some(name) = line.strip_prefix("NAME=") {
                m.0 = name;
            } else if let Some((k, v)) = line.strip_prefix("PARAM,NAME=").and_then(|p| p.split_once(",VALUE=")) {
                m.1.insert(k, v.trim_matches('"'));
            }
        }
    }
    out
}

/// Seconds a `.cix` program of this plugin's runs at `feed` mm/min. A rout on the V bit `v_tool`
/// goes at `carve_feed`, and a saw cut that names its own feed (`WSP`) at that.
pub fn cix(program: &str, feed: f64, v_tool: &str, carve_feed: f64) -> f64 {
    let mut seconds = 0.0;
    let mut at: Option<[f64; 2]> = None;
    // the operation whose path is being read: its start, and its length so far
    let mut lines: HashMap<&str, ([f64; 2], [f64; 2])> = HashMap::new();
    let mut geo: Option<&str> = None;
    let mut rout: Option<(f64, f64)> = None; // feed, passes
    let mut pos = [0.0f64; 2];
    let mut length = 0.0;
    let mut iso = String::new();
    let travel = |seconds: &mut f64, at: &mut Option<[f64; 2]>, from: [f64; 2], to: [f64; 2]| {
        if let Some(p) = *at {
            *seconds += (from[0] - p[0]).hypot(from[1] - p[1]) / CIX_RAPID * 60.0;
        }
        *seconds += CIX_OP_SECONDS;
        *at = Some(to);
    };
    for (name, p) in macros(program) {
        let text = |k: &str| p.get(k).copied().unwrap_or("");
        let num = |k: &str| text(k).parse::<f64>().unwrap_or(0.0);
        let passes = num("VTR").max(1.0);
        match name {
            "BG" => {
                seconds += num("DP").abs() / CIX_PLUNGE * 60.0;
                travel(&mut seconds, &mut at, [num("X"), num("Y")], [num("X"), num("Y")]);
            }
            "ROUT" => {
                let f = if !v_tool.is_empty() && text("TNM") == v_tool { carve_feed } else { feed };
                rout = Some((f, passes));
                geo = None;
            }
            "GEO" => {
                geo = p.get("ID").copied();
                rout = None;
            }
            "START_POINT" => {
                pos = [num("X"), num("Y")];
                length = 0.0;
                if let Some(id) = geo {
                    lines.insert(id, (pos, pos));
                }
            }
            "LINE_EP" => {
                let to = [num("XE"), num("YE")];
                if let Some(id) = geo {
                    if let Some(line) = lines.get_mut(id) {
                        line.1 = to;
                    }
                } else {
                    length += (to[0] - pos[0]).hypot(to[1] - pos[1]).hypot(num("ZE"));
                }
                pos = to;
            }
            "ENDPATH" => {
                if let Some((f, n)) = rout.take() {
                    seconds += length * n / f.max(1.0) * 60.0;
                    // where it started is where the START_POINT put it: close enough to travel to
                    travel(&mut seconds, &mut at, pos, pos);
                }
                geo = None;
            }
            "CUT_GEO" => {
                if let Some(&(a, b)) = lines.get(text("GID")) {
                    let f = if num("WSP") > 0.0 { num("WSP") } else { feed };
                    seconds += (b[0] - a[0]).hypot(b[1] - a[1]) * passes / f.max(1.0) * 60.0;
                    travel(&mut seconds, &mut at, a, b);
                }
            }
            "ISO" => {
                iso.push_str(&text("ISO").replace("G00", "G0").replace("G01", "G1"));
                iso.push('\n');
            }
            _ => {}
        }
    }
    seconds + gcode(&iso)
}

/// "under 1 min", "12 min", "1 h 05 min".
pub fn text(seconds: f64) -> String {
    let m = (seconds / 60.0).round() as u64;
    match m {
        0 => "under 1 min".into(),
        1..=59 => format!("{m} min"),
        _ => format!("{} h {:02} min", m / 60, m % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gcode_time_is_length_over_feed() {
        // 2500 mm at 2500 mm/min is a minute; a whole circle of radius 100 at the same feed
        let straight = gcode("G21\nG1 X2500 F2500\n");
        assert!((straight - 60.0).abs() < 1e-6, "{straight}");
        let circle = gcode("G21\nG1 X100 F600\nG3 X100 Y0 I-100 J0\n");
        assert!((circle - (10.0 + std::f64::consts::TAU * 10.0)).abs() < 1e-6, "{circle}");
        // inches, a rapid and a dwell
        let inch = gcode("G20\nG0 X10\nG4 P2 (spin up)\nG1 X20 F100\n");
        assert!((inch - (254.0 / 5000.0 * 60.0 + 2.0 + 6.0)).abs() < 1e-6, "{inch}");
    }

    #[test]
    fn cix_time_counts_passes_bores_and_saw_cuts() {
        let m = |name: &str, p: &[(&str, &str)]| {
            let mut s = format!("BEGIN MACRO\n        NAME={name}\n");
            for (k, v) in p {
                s.push_str(&format!("        PARAM,NAME={k},VALUE={v}\n"));
            }
            s + "END MACRO\n\n"
        };
        let rout = m("ROUT", &[("ID", "\"P1\""), ("VTR", "2"), ("TNM", "\"R12\"")])
            + &m("START_POINT", &[("X", "0"), ("Y", "0")])
            + &m("LINE_EP", &[("XE", "5000"), ("YE", "0"), ("ZE", "0")])
            + &m("ENDPATH", &[]);
        // 5000 mm twice at 10 m/min is a minute, and one second to come down
        assert!((cix(&rout, 10_000.0, "", 0.0) - 61.0).abs() < 1e-6);
        // the same on the V bit goes at the carve feed
        assert!((cix(&rout, 10_000.0, "R12", 5_000.0) - 121.0).abs() < 1e-6);
        let bore = m("BG", &[("X", "0"), ("Y", "0"), ("DP", "15")]);
        assert!((cix(&bore, 10_000.0, "", 0.0) - 1.3).abs() < 1e-6);
        let saw = m("GEO", &[("ID", "\"G1\"")])
            + &m("START_POINT", &[("X", "0"), ("Y", "0")])
            + &m("LINE_EP", &[("XE", "4000"), ("YE", "0")])
            + &m("ENDPATH", &[])
            + &m("CUT_GEO", &[("GID", "\"G1\""), ("WSP", "4000")]);
        assert!((cix(&saw, 10_000.0, "", 0.0) - 61.0).abs() < 1e-6);
    }

    #[test]
    fn times_read_in_minutes_and_hours() {
        assert_eq!(text(20.0), "under 1 min");
        assert_eq!(text(12.0 * 60.0), "12 min");
        assert_eq!(text(65.0 * 60.0), "1 h 05 min");
    }
}
