//! Spans of time: `1h30m` and back.

use ferrixd_plugin as fx;

const UNITS: [(char, i64); 4] = [('d', 86_400), ('h', 3_600), ('m', 60), ('s', 1)];

/// Seconds of `1h30m`, `2d` or `45s`. A number alone means minutes.
#[must_use]
pub fn parse(text: &str) -> Option<i64> {
    let text = text.trim().to_ascii_lowercase();
    if text.is_empty() || text.len() > 20 {
        return None;
    }
    if let Ok(minutes) = text.parse::<u32>() {
        return Some(i64::from(minutes) * 60);
    }
    let (mut total, mut number) = (0i64, String::new());
    for c in text.chars() {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        let (_, seconds) = UNITS.iter().find(|(unit, _)| *unit == c)?;
        // Up to nine digits: no overflow with four units and more.
        let n: u32 = number.parse().ok().filter(|n| *n < 1_000_000_000)?;
        total += i64::from(n) * seconds;
        number.clear();
    }
    number.is_empty().then_some(total)
}

/// `1 d 2 h`: the two largest units.
#[must_use]
pub fn show(seconds: i64) -> String {
    show_in(seconds, &fx::config_or("language", "en"))
}

fn show_in(seconds: i64, language: &str) -> String {
    let german = language.trim().to_ascii_lowercase().starts_with("de");
    let names = if german {
        ["Tg.", "Std.", "Min.", "Sek."]
    } else {
        ["d", "h", "min", "s"]
    };
    let mut rest = seconds.max(0);
    let mut parts = Vec::new();
    for ((_, size), name) in UNITS.iter().zip(names) {
        if rest >= *size {
            parts.push(format!("{} {name}", rest / size));
            rest %= size;
        }
    }
    parts.truncate(2);
    if parts.is_empty() {
        format!("0 {}", names[3])
    } else {
        parts.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_are_read() {
        for (text, seconds) in [
            ("20", 1_200),
            ("20m", 1_200),
            ("1h30m", 5_400),
            ("2D", 172_800),
            ("45s", 45),
            ("0", 0),
        ] {
            assert_eq!(parse(text), Some(seconds), "{text}");
        }
        for text in ["", "h", "5x", "1h30", "-5", "1.5h", "99999999999999d", "ä"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn spans_are_shown() {
        assert_eq!(show_in(5_400, "en"), "1 h 30 min");
        assert_eq!(show_in(90_061, "de"), "1 Tg. 1 Std.");
        assert_eq!(show_in(-1, "en"), "0 s");
    }
}
