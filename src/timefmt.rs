//! Zeit anzeigen und eintippen.

pub const MIN_MINUTES: u32 = 1;
pub const MAX_MINUTES: u32 = 24 * 60;
pub const STEP: u32 = 5;
pub const PRESETS: [u32; 6] = [15, 25, 45, 60, 90, 120];

/// 754 -> "12:34", 3754 -> "1:02:34"
pub fn fmt_clock(sec: f64) -> String {
    let s = sec.max(0.0).ceil() as u64; // aufrunden: "00:00" erst, wenn wirklich vorbei
    let (h, m, s) = (s / 3600, s % 3600 / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// 45 -> "45 min", 90 -> "1 h 30", 120 -> "2 h"
pub fn fmt_minutes(m: u32) -> String {
    if m < 60 {
        return format!("{m} min");
    }
    let (h, r) = (m / 60, m % 60);
    if r == 0 {
        format!("{h} h")
    } else {
        format!("{h} h {r:02}")
    }
}

/// Kurzform für die Schnellwahl: 15, 25, 45, 1h, 1h30, 2h
pub fn fmt_chip(m: u32) -> String {
    if m < 60 {
        return m.to_string();
    }
    let (h, r) = (m / 60, m % 60);
    if r == 0 {
        format!("{h}h")
    } else {
        format!("{h}h{r:02}")
    }
}

/// Schritt auf das nächste 5er-Raster, auch von einer eigenen Zeit (52 -> 55 / 50).
pub fn step_minutes(m: u32, up: bool) -> u32 {
    let n = if up {
        (m / STEP + 1) * STEP
    } else {
        m.saturating_sub(1) / STEP * STEP
    };
    n.clamp(MIN_MINUTES, MAX_MINUTES)
}

/// Eigene Zeit lesen: "50", "50 min", "1:15", "1h", "1h30", "1,5 h", "2 std 10", "90m". Ungültig -> None.
pub fn parse_minutes(text: &str) -> Option<u32> {
    let t: String = text.trim().to_lowercase();
    if t.is_empty() {
        return None;
    }
    let v: f64 = if let Some((h, m)) = t.split_once(':') {
        let (h, m) = (h.trim(), m.trim());
        if h.is_empty()
            || m.is_empty()
            || h.len() > 2
            || m.len() > 2
            || !all_digits(h)
            || !all_digits(m)
        {
            return None;
        }
        let m: f64 = m.parse().ok()?;
        if m >= 60.0 {
            return None;
        }
        h.parse::<f64>().ok()? * 60.0 + m
    } else {
        let (num, rest) = split_number(&t)?;
        let rest = rest.trim();
        let num = num.replace(',', ".");
        let x: f64 = num.parse().ok()?;
        if let Some(after) = strip_any(rest, &["stunden", "stunde", "std", "h"]) {
            let after = after.trim();
            if after.is_empty() {
                x * 60.0
            } else {
                let (mm, unit) = split_number(after)?;
                if mm.contains([',', '.'])
                    || !["", "m", "min", "minute", "minuten"].contains(&unit.trim())
                {
                    return None;
                }
                x * 60.0 + mm.parse::<f64>().ok()?
            }
        } else if ["", "m", "min", "minute", "minuten"].contains(&rest) && !num.contains('.') {
            x
        } else {
            return None;
        }
    };
    let v = v.round();
    (v >= MIN_MINUTES as f64 && v <= MAX_MINUTES as f64).then_some(v as u32)
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn split_number(s: &str) -> Option<(String, &str)> {
    let end = s
        .find(|c: char| !(c.is_ascii_digit() || c == ',' || c == '.'))
        .unwrap_or(s.len());
    let num = &s[..end];
    if num.is_empty()
        || !num.starts_with(|c: char| c.is_ascii_digit())
        || num.matches([',', '.']).count() > 1
    {
        return None;
    }
    Some((num.to_string(), &s[end..]))
}

fn strip_any<'a>(s: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    prefixes.iter().find_map(|p| s.strip_prefix(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(fmt_clock(754.0), "12:34");
        assert_eq!(fmt_clock(3754.0), "1:02:34");
        assert_eq!(fmt_clock(0.2), "00:01");
        assert_eq!(fmt_clock(-3.0), "00:00");
        assert_eq!(fmt_minutes(45), "45 min");
        assert_eq!(fmt_minutes(90), "1 h 30");
        assert_eq!(fmt_minutes(120), "2 h");
        assert_eq!(fmt_chip(90), "1h30");
        assert_eq!(fmt_chip(60), "1h");
        assert_eq!(fmt_chip(25), "25");
    }

    #[test]
    fn steps_snap_to_grid() {
        assert_eq!(step_minutes(45, true), 50);
        assert_eq!(step_minutes(45, false), 40);
        assert_eq!(step_minutes(52, true), 55);
        assert_eq!(step_minutes(52, false), 50);
        assert_eq!(step_minutes(3, false), 1);
        assert_eq!(step_minutes(1, true), 5);
        assert_eq!(step_minutes(480, true), 485, "über 8 h hinaus");
        assert_eq!(step_minutes(1440, true), 1440, "Maximum 24 h");
    }

    #[test]
    fn parses_custom_times() {
        let ok = [
            ("50", 50),
            ("50 min", 50),
            ("50min", 50),
            ("90m", 90),
            ("1:15", 75),
            ("0:45", 45),
            ("1h", 60),
            ("1h30", 90),
            ("1 h 30", 90),
            ("1h 30min", 90),
            ("1,5 h", 90),
            ("1.5h", 90),
            ("2 std 10", 130),
            ("2 Stunden", 120),
            ("8h", 480),
            ("  25  ", 25),
            ("1 stunde 5 minuten", 65),
            ("12h", 720),
            ("24h", 1440),
            ("23:59", 1439),
        ];
        for (t, m) in ok {
            assert_eq!(parse_minutes(t), Some(m), "{t}");
        }
        for t in [
            "", "0", "1441", "25h", "24h 1", "abc", "1:75", "1:", ":30", "-5", "1,5", "h", "1h30h",
            "1.5.2h", "1h 2,5", "12:345",
        ] {
            assert_eq!(parse_minutes(t), None, "{t}");
        }
    }
}
