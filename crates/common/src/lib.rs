//! What the plugins of this repository share on top of the
//! [SDK](https://docs.rs/ferrixd-plugin): settings, texts in two languages,
//! answers that come after the question, and small helpers.

use std::cell::RefCell;
use std::collections::VecDeque;

use ferrixd_plugin::{self as fx, Json};

// --------------------------------------------------------------- settings

/// A number from the configuration; an invalid one counts as unset.
#[must_use]
pub fn config_num(key: &str, default: i64) -> i64 {
    fx::config(key)
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

/// A list from the configuration, separated by commas, in lower case.
#[must_use]
pub fn config_list(key: &str) -> Vec<String> {
    fx::config_or(key, "")
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

// ------------------------------------------------------------------ texts

/// Something a plugin says. The operator chooses the language with
/// `language = "de"` (default: English) and replaces single texts with
/// `text_<key> = "…"`. `{name}` is a placeholder.
pub struct Text {
    pub key: &'static str,
    pub en: &'static str,
    pub de: &'static str,
}

impl Text {
    /// The text with its placeholders filled in.
    #[must_use]
    pub fn fill(&self, values: &[(&str, &str)]) -> String {
        let own = fx::config(&format!("text_{}", self.key));
        let template = own.unwrap_or_else(|| {
            self.in_language(&fx::config_or("language", "en"))
                .to_owned()
        });
        fill(&template, values)
    }

    /// The text without placeholders.
    #[must_use]
    pub fn get(&self) -> String {
        self.fill(&[])
    }

    /// The text of a language: German for `de` and `de-AT`, else English.
    #[must_use]
    pub fn in_language(&self, language: &str) -> &'static str {
        let language = language.trim().to_ascii_lowercase();
        if language == "de" || language.starts_with("de-") {
            self.de
        } else {
            self.en
        }
    }
}

/// Replace `{name}` in one pass, so that a value (nicks may contain braces)
/// is never taken for a placeholder. Unknown ones stay as they are.
#[must_use]
pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let known = rest.find('}').and_then(|end| {
            let value = values.iter().find(|(name, _)| *name == &rest[1..end])?;
            Some((end + 1, value.1))
        });
        let (used, value) = known.unwrap_or((1, "{"));
        out.push_str(value);
        rest = &rest[used..];
    }
    out + rest
}

// ------------------------------------------------------- users and channels

/// Whether somebody is an IRC operator or a bot. Rules do not apply to them.
#[must_use]
pub fn is_privileged(info: &Json) -> bool {
    ["oper", "bot"]
        .iter()
        .any(|key| info.get(key).as_bool() == Some(true))
}

/// The account of somebody who is logged in.
#[must_use]
pub fn account_of(info: &Json) -> Option<String> {
    info.opt_str("account")
        .filter(|a| !a.is_empty())
        .map(str::to_owned)
}

/// Whether a channel is neither secret nor private (`+s`, `+p`). `None` if it
/// does not exist: nobody knows then what it was.
#[must_use]
pub fn channel_is_public(channel: &str) -> Option<bool> {
    let info = fx::channel_info(channel)?;
    let flags = info.str("modes").split(' ').next().unwrap_or("");
    Some(!flags.contains(['s', 'p']))
}

/// Make nicks, accounts and channel names comparable.
#[must_use]
pub fn fold(name: &str) -> String {
    name.to_ascii_lowercase()
}

/// Whether `text` can be a nick (for arguments of commands and `nick++`).
#[must_use]
pub fn is_nick(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let special = |c: char| "[]\\`_^{|}".contains(c);
    text.len() <= 30
        && (first.is_ascii_alphabetic() || special(first))
        && chars.all(|c| c.is_ascii_alphanumeric() || special(c) || c == '-')
}

/// FNV-1a with 64 bits, for compact lists of what was there before. Not for
/// cryptography.
#[must_use]
pub fn fnv64(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

// ------------------------------------------------------------ late answers

thread_local! {
    static LATER: RefCell<VecDeque<(String, String)>> = const { RefCell::new(VecDeque::new()) };
}

/// Answer at the next timer tick.
///
/// ferrixd carries out what a plugin wants *before* it delivers the message
/// that led to it, so an immediate answer would stand above the question.
/// With `[plugins] tick_secs = 1` and [`send_answers`] in `ferrix_on_timer`,
/// it comes up to a second later, and below.
pub fn answer(target: &str, text: &str) {
    LATER.with_borrow_mut(|queue| {
        if queue.len() < 32 {
            queue.push_back((target.to_owned(), text.to_owned()));
        }
    });
}

/// Send the waiting answers: four per call, as the server allows no more.
pub fn send_answers() {
    LATER.with_borrow_mut(|queue| {
        for (target, text) in queue.drain(..queue.len().min(4)) {
            fx::send_message(&target, &text);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nicks() {
        assert!(is_nick("Alice"));
        assert!(is_nick("[bot]_x-1"));
        for bad in ["1abc", "c++", ""] {
            assert!(!is_nick(bad), "{bad}");
        }
    }

    #[test]
    fn placeholders_are_filled_once() {
        let values = [("nick", "a{channel}"), ("channel", "#x")];
        assert_eq!(
            fill("Hi {nick} in {channel}, {who}? {", &values),
            "Hi a{channel} in #x, {who}? {"
        );
    }

    #[test]
    fn languages() {
        const HI: Text = Text {
            key: "hi",
            en: "Hello",
            de: "Hallo",
        };
        assert_eq!(HI.get(), "Hello");
        for (language, text) in [("de", "Hallo"), ("de-AT", "Hallo"), ("fr", "Hello")] {
            assert_eq!(HI.in_language(language), text);
        }
    }
}
