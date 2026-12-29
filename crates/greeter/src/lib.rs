//! **30-greeter**: welcomes newcomers.
//!
//! Whoever joins one of the `channels` (empty: any) for the first time gets a
//! notice with `message`, or with `message #channel` in a channel that has its
//! own. A `|` starts a new line, up to [`MAX_LINES`]. *First* is per account,
//! or per nick for people without one, and with `per_channel = "yes"` for each
//! channel. Who logs in later is not greeted a second time. Only 64-bit
//! checksums are stored, no names; there are between
//! 900 and 1800, and the oldest make room for new ones.
//!
//! Settings: `channels`, `message` and `message #channel` (with `{nick}`,
//! `{channel}` and `{topic}`), `per_channel`, `language`. Grants:
//! `send_notice`.

use std::cell::RefCell;

use ferrixd_plugin as fx;
use plugin_common::{Text, account_of, fill, fnv64, fold, in_channels, parse_hex, with_loaded};

/// 900 checksums of 8 bytes fit into one stored value of 8 KiB.
const CHUNK: usize = 900;
/// The older ones and the newer ones. When the newer ones are full, they
/// become the older ones, so that only one of the two changes for a newcomer.
const KEYS: [&str; 2] = ["old", "new"];
/// Where version 2 kept them, as text.
const BEFORE: [&str; 2] = ["seen.0", "seen.1"];
/// The server takes four notices per call.
const MAX_LINES: usize = 4;

const WELCOME: Text = Text {
    key: "welcome",
    en: "Welcome to {channel}, {nick}! With an account (/REGISTER <account> * <password>) \
         you keep your nick and see the history on all your devices.",
    de: "Willkommen in {channel}, {nick}! Schön, dass du da bist. Tipp: Mit einem Konto \
         (/REGISTER <konto> * <passwort>) behältst du deinen Nick und siehst den Verlauf \
         auf allen Geräten.",
};

/// The checksums, oldest first in each of the two.
type Seen = [Vec<u64>; 2];

thread_local! {
    static SEEN: RefCell<Option<Seen>> = const { RefCell::new(None) };
}

fn load() -> Seen {
    let read = |key| {
        let bytes = fx::kv_get(key).unwrap_or_default();
        let hashes = bytes.as_chunks().0.iter();
        hashes.map(|b| u64::from_le_bytes(*b)).collect::<Vec<_>>()
    };
    let mut seen = KEYS.map(read);
    let before = BEFORE.map(|key| fx::kv_get(key).unwrap_or_default());
    if before.iter().any(|b| !b.is_empty()) {
        let hashes = before.iter().flat_map(|b| b.split(|c| *c == b','));
        let old: Vec<u64> = hashes.filter_map(parse_hex).collect();
        if seen[0].is_empty() {
            seen[0] = old;
        }
        if store(&seen, 0) {
            BEFORE.iter().for_each(|key| {
                fx::kv_delete(key);
            });
        }
    }
    seen
}

fn store(seen: &Seen, at: usize) -> bool {
    let bytes: Vec<u8> = seen[at].iter().flat_map(|h| h.to_le_bytes()).collect();
    let stored = fx::kv_set(KEYS[at], bytes);
    if !stored {
        fx::log_at(fx::Level::Warn, "greeter: could not store who was greeted");
    }
    stored
}

fn is_in(seen: &Seen, hash: u64) -> bool {
    seen.iter().any(|part| part.contains(&hash))
}

/// Remember somebody; `true` if they are new.
fn remember(identity: &str) -> bool {
    let hash = fnv64(identity);
    with_loaded(&SEEN, load, |seen| {
        if is_in(seen, hash) {
            return false;
        }
        if seen[1].len() >= CHUNK {
            seen[0] = std::mem::take(&mut seen[1]);
            store(seen, 0);
        }
        seen[1].push(hash);
        store(seen, 1);
        true
    })
}

fn knows(identity: &str) -> bool {
    let hash = fnv64(identity);
    with_loaded(&SEEN, load, |seen| is_in(seen, hash))
}

/// What somebody is remembered as: `n:ada`, `a:ada`, or `a:ada #lobby` if each
/// channel greets for itself.
fn key(nick: &str, account: Option<&str>, channel: Option<&str>) -> String {
    let who = match account {
        Some(account) => format!("a:{}", fold(account)),
        None => format!("n:{}", fold(nick)),
    };
    match channel {
        Some(channel) => format!("{who} {}", fold(channel)),
        None => who,
    }
}

fn per_channel() -> bool {
    fx::config_or("per_channel", "no").trim() == "yes"
}

/// The lines of a greeting, without empty ones.
fn lines(template: &str, values: &[(&str, &str)]) -> Vec<String> {
    let lines = template.split('|').map(str::trim).filter(|l| !l.is_empty());
    // Filled in afterwards: a nick may hold a `|`.
    let lines = lines.map(|l| fill(l, values));
    lines.filter(|l| !l.is_empty()).take(MAX_LINES).collect()
}

fx::hook!(ferrix_on_join, |ev| {
    let (nick, channel) = (ev.str("nick"), ev.str("channel"));
    if !in_channels(channel) {
        return;
    }
    // People of this server only.
    let Some(info) = fx::user_info(nick) else {
        return;
    };
    if info.get("bot").as_bool() == Some(true) {
        return;
    }
    let account = account_of(&info);
    if !remember(&key(
        nick,
        account.as_deref(),
        per_channel().then_some(channel),
    )) {
        return;
    }
    let info = fx::channel_info(channel);
    let topic = info.as_ref().map_or("", |i| i.str("topic"));
    let values = [("nick", nick), ("channel", channel), ("topic", topic)];
    let own = fx::config(&format!("message {}", fold(channel))).or_else(|| fx::config("message"));
    let greeting = match own {
        Some(own) => lines(&own, &values),
        None => vec![WELCOME.fill(&values)],
    };
    for line in greeting {
        fx::send_notice(nick, &line);
    }
});

// Who was greeted as a guest and logs in then is no newcomer.
fx::hook!(ferrix_on_account, |ev| {
    let nick = ev.str("nick");
    let Some(account) = ev.opt_str("account").filter(|a| !a.is_empty()) else {
        return;
    };
    if !per_channel() {
        if knows(&key(nick, None, None)) {
            remember(&key(nick, Some(account), None));
        }
        return;
    }
    for channel in fx::user_channels(nick).unwrap_or_default() {
        if knows(&key(nick, None, Some(&channel))) {
            remember(&key(nick, Some(account), Some(&channel)));
        }
    }
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_greeting_names_nick_and_channel() {
        let text = WELCOME.fill(&[("nick", "Ada"), ("channel", "#lobby")]);
        assert!(text.starts_with("Welcome to #lobby, Ada!"), "{text}");
    }

    #[test]
    fn a_greeting_can_have_lines() {
        let values = [("nick", "a|b"), ("topic", "")];
        assert_eq!(
            lines("Hi {nick}! | {topic} || Read the rules.", &values),
            ["Hi a|b!", "Read the rules."]
        );
        assert_eq!(lines("1|2|3|4|5", &[]).len(), MAX_LINES);
    }

    #[test]
    fn keys() {
        assert_eq!(key("Ada", None, None), "n:ada");
        assert_eq!(key("x", Some("Ada"), Some("#Lobby")), "a:ada #lobby");
    }

    #[test]
    fn the_oldest_make_room() {
        for i in 0..=2 * CHUNK {
            assert!(remember(&format!("n:{i}")));
        }
        assert!(!knows("n:0"));
        assert!(knows(&format!("n:{CHUNK}")));
        assert!(knows(&format!("n:{}", 2 * CHUNK)));
    }

    #[test]
    fn remembers_once() {
        assert!(remember("n:ada"));
        assert!(!remember("n:ada"));
        assert!(remember("a:ada"));
    }
}
