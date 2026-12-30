//! What the plugins of this repository share on top of the
//! [SDK](https://docs.rs/ferrixd-plugin): settings, texts in two languages,
//! commands of bots, answers that come after the question, and small helpers.

pub mod bot;
pub mod time;

/// The SDK, for the macros of this crate.
pub use ferrixd_plugin as fx_sdk;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::thread::LocalKey;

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

// ------------------------------------------------------------------ store

/// A stored text. Each call of a hook may take only so many instructions
/// (`[plugins] fuel`); this takes a fraction of what `kv_get_string` does,
/// which counts for plugins that read all they have at once.
#[must_use]
pub fn stored(key: &str) -> Option<String> {
    String::from_utf8(fx::kv_get(key)?).ok()
}

/// Whether somebody is in a channel. `channel_members` ends after 512 nicks, so
/// it is asked only for people of linked servers.
#[must_use]
pub fn is_member(channel: &str, nick: &str) -> bool {
    let (list, wanted) = match fx::user_channels(nick) {
        Some(channels) => (channels, channel),
        None => (fx::channel_members(channel).unwrap_or_default(), nick),
    };
    let wanted = fold(wanted);
    list.iter().any(|entry| fold(entry) == wanted)
}

/// What a plugin keeps in memory of the store.
pub type Loaded<T> = LocalKey<RefCell<Option<T>>>;

/// Work with it; the first time, `load` it. It is taken out meanwhile: if the
/// server stops the call (too many instructions), it is not left locked, but
/// loaded anew by the next one. So `work` must not come back here.
pub fn with_loaded<T, R>(
    kept: &'static Loaded<T>,
    load: impl FnOnce() -> T,
    work: impl FnOnce(&mut T) -> R,
) -> R {
    let mut value = kept.take().unwrap_or_else(load);
    let result = work(&mut value);
    kept.set(Some(value));
    result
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

/// Many texts at once: `NAME "key" "English" "German"`, one per line.
#[macro_export]
macro_rules! texts {
    ($($name:ident $key:literal $en:literal $de:literal)*) => {
        $(const $name: $crate::Text = $crate::Text { key: $key, en: $en, de: $de };)*
    };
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

/// Whether somebody is a bot, of this server at least. What bots say is no
/// command and does not count, or two of them could go on for ever.
#[must_use]
pub fn is_bot(nick: &str) -> bool {
    fx::user_info(nick).is_some_and(|i| i.get("bot").as_bool() == Some(true))
}

/// Who somebody is, as a key to store things under, and as a name: the account,
/// or the nick of people without one and of those on other servers.
#[must_use]
pub fn identity(nick: &str) -> (String, String) {
    identity_of(nick, fx::user_info(nick).as_ref().and_then(account_of))
}

/// The same if the account is known already.
#[must_use]
pub fn identity_of(nick: &str, account: Option<String>) -> (String, String) {
    match account {
        Some(account) => (format!("a.{}", fold(&account)), account),
        None => (format!("n.{}", fold(nick)), nick.to_owned()),
    }
}

/// Whether somebody is an IRC operator or has one of the accounts in the
/// setting `key`.
#[must_use]
pub fn is_staff(nick: &str, key: &str) -> bool {
    let Some(info) = fx::user_info(nick) else {
        return false;
    };
    let listed = |account: String| config_list(key).contains(&fold(&account));
    info.get("oper").as_bool() == Some(true) || account_of(&info).is_some_and(listed)
}

/// Whether the plugin is to work in a channel: `channels`, or all if empty.
#[must_use]
pub fn in_channels(channel: &str) -> bool {
    let channels = config_list("channels");
    channels.is_empty() || channels.contains(&fold(channel))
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

/// Append a checksum with all its 16 digits. (`{:016x}` takes ten times as
/// many instructions, and there can be hundreds.)
pub fn push_hex(out: &mut String, hash: u64) {
    for shift in (0..16).rev() {
        let digit = (hash >> (4 * shift)) as u8 & 0xf;
        out.push(char::from(if digit < 10 {
            b'0' + digit
        } else {
            b'a' - 10 + digit
        }));
    }
}

/// Read a checksum with up to 16 digits.
#[must_use]
pub fn parse_hex(digits: &[u8]) -> Option<u64> {
    if digits.is_empty() || digits.len() > 16 {
        return None;
    }
    digits.iter().try_fold(0, |hash, digit| {
        let value = match digit {
            b'0'..=b'9' => digit - b'0',
            b'a'..=b'f' => digit - b'a' + 10,
            _ => return None,
        };
        Some(hash << 4 | u64::from(value))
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
/// it comes up to a second later, and below. `false` if too many are waiting
/// already: then this one is lost.
pub fn answer(target: &str, text: &str) -> bool {
    LATER.with_borrow_mut(|queue| {
        let room = queue.len() < MAX_WAITING;
        if room {
            queue.push_back((target.to_owned(), text.to_owned()));
        }
        room
    })
}

/// So many answers wait at most.
pub const MAX_WAITING: usize = 32;

/// The server takes no more actions per call.
pub const ACTIONS_PER_CALL: usize = 4;

/// Send the waiting answers, as many as the server allows in one call.
/// Returns how many more actions this call may take.
pub fn send_answers() -> usize {
    ACTIONS_PER_CALL - send_some(ACTIONS_PER_CALL)
}

/// Send up to `max` of the waiting answers. Returns how many it were.
pub fn send_some(max: usize) -> usize {
    LATER.with_borrow_mut(|queue| {
        let n = queue.len().min(max);
        for (target, text) in queue.drain(..n) {
            bot::say(&target, &text);
        }
        n
    })
}

/// The first `max` characters, with `…` if there were more.
#[must_use]
pub fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut starts = text.char_indices().map(|(at, _)| at);
    let end = starts.nth(max.saturating_sub(1)).unwrap_or(0);
    text[..end].trim_end().to_owned() + "…"
}

/// The rest of a message that begins with the command `name` (`!seen Ada` →
/// `Ada`), whatever its case. `None` if it is another message.
#[must_use]
pub fn command<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let text = text.trim();
    let (word, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    word.eq_ignore_ascii_case(name).then(|| rest.trim())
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
    fn checksums_are_read_back() {
        for hash in [0, 1, 0xabc_def0, u64::MAX] {
            let mut text = String::new();
            push_hex(&mut text, hash);
            assert_eq!(text, format!("{hash:016x}"));
            assert_eq!(parse_hex(text.as_bytes()), Some(hash));
        }
        // As they were stored before, without zeros in front.
        assert_eq!(parse_hex(b"1f"), Some(0x1f));
        for bad in [&b""[..], b"1g", b"00112233445566778"] {
            assert_eq!(parse_hex(bad), None);
        }
    }

    #[test]
    fn commands_are_whole_words() {
        assert_eq!(command(" !Seen  Ada ", "!seen"), Some("Ada"));
        assert_eq!(command("!seen", "!seen"), Some(""));
        assert_eq!(command("!seenit Ada", "!seen"), None);
    }

    #[test]
    fn answers_wait_for_their_turn() {
        for i in 0..=MAX_WAITING {
            assert_eq!(answer("#x", "hi"), i < MAX_WAITING);
        }
        assert_eq!(send_some(1), 1);
        assert_eq!(send_answers(), 0);
        while send_some(ACTIONS_PER_CALL) > 0 {}
        assert_eq!(send_answers(), ACTIONS_PER_CALL);
    }

    #[test]
    fn long_texts_are_cut_between_characters() {
        assert_eq!(shorten("übermäßig", 9), "übermäßig");
        assert_eq!(shorten("übermäßig", 5), "über…");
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
