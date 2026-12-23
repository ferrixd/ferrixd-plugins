//! **30-greeter**: welcomes newcomers.
//!
//! Whoever joins one of the `channels` (empty: any) for the first time gets a
//! notice with `message`. *First* is per account, or per nick for people
//! without one. Only 64-bit checksums are stored, no names; there are at most
//! [`MAX_REMEMBERED`], and the oldest make room for new ones.
//!
//! Settings: `channels`, `message` (with `{nick}` and `{channel}`),
//! `language`. Grants: `send_notice`.

use std::cell::RefCell;

use ferrixd_plugin as fx;
use plugin_common::{Text, account_of, config_list, fill, fnv64, fold};

/// 900 × 17 characters ≈ 15 KiB, in two stored values of 8 KiB at most.
const MAX_REMEMBERED: usize = 900;
const CHUNK: usize = 450;
const KEYS: [&str; 2] = ["seen.0", "seen.1"];

const WELCOME: Text = Text {
    key: "welcome",
    en: "Welcome to {channel}, {nick}! With an account (/REGISTER <account> * <password>) \
         you keep your nick and see the history on all your devices.",
    de: "Willkommen in {channel}, {nick}! Schön, dass du da bist. Tipp: Mit einem Konto \
         (/REGISTER <konto> * <passwort>) behältst du deinen Nick und siehst den Verlauf \
         auf allen Geräten.",
};

thread_local! {
    /// The checksums, oldest first, once loaded.
    static SEEN: RefCell<Option<Vec<u64>>> = const { RefCell::new(None) };
}

fn load() -> Vec<u64> {
    KEYS.iter()
        .filter_map(|key| fx::kv_get_string(key))
        .flat_map(|value| {
            value
                .split(',')
                .filter_map(|h| u64::from_str_radix(h, 16).ok())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn save(seen: &[u64]) {
    for (i, key) in KEYS.iter().enumerate() {
        let part = seen.iter().skip(i * CHUNK).take(CHUNK);
        let part: Vec<String> = part.map(|h| format!("{h:x}")).collect();
        if !fx::kv_set(key, part.join(",")) {
            fx::log_at(fx::Level::Warn, "greeter: could not store who was greeted");
        }
    }
}

/// Remember somebody; `true` if they are new.
fn remember(identity: &str) -> bool {
    let hash = fnv64(identity);
    SEEN.with_borrow_mut(|cell| {
        let seen = cell.get_or_insert_with(load);
        if seen.contains(&hash) {
            return false;
        }
        seen.push(hash);
        let excess = seen.len().saturating_sub(MAX_REMEMBERED);
        seen.drain(..excess);
        save(seen);
        true
    })
}

fx::hook!(ferrix_on_join, |ev| {
    let (nick, channel) = (ev.str("nick"), ev.str("channel"));
    let channels = config_list("channels");
    if !channels.is_empty() && !channels.contains(&fold(channel)) {
        return fx::Verdict::Allow;
    }
    // People of this server only.
    let Some(info) = fx::user_info(nick) else {
        return fx::Verdict::Allow;
    };
    if info.get("bot").as_bool() == Some(true) {
        return fx::Verdict::Allow;
    }
    let identity = match account_of(&info) {
        Some(account) => format!("a:{}", fold(&account)),
        None => format!("n:{}", fold(nick)),
    };
    if remember(&identity) {
        let values = [("nick", nick), ("channel", channel)];
        let text = match fx::config("message") {
            Some(own) => fill(&own, &values),
            None => WELCOME.fill(&values),
        };
        fx::send_notice(nick, &text);
    }
    fx::Verdict::Allow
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
    fn remembers_once() {
        assert!(remember("n:ada"));
        assert!(!remember("n:ada"));
        assert!(remember("a:ada"));
    }
}
