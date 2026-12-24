//! **10-antiflood**: slows down floods in channels.
//!
//! Two rules, per nick and over all channels together, because a flood over
//! several channels is one, too:
//!
//!   • Rate: more than `max_messages` messages in `window_secs` seconds.
//!   • Repetition: the same text for the `repeat_limit`-th time in a row within
//!     `repeat_window_secs`.
//!
//! A blocked message is neither delivered nor stored, and the sender is told.
//! Whoever goes on collects strikes, at most one every 5 s; `strikes_to_kick`
//! of them within `strike_window_secs` lead to a kick. Operators and bots are
//! exempt.
//!
//! More settings: `language`, `text_*`. Grants: `send_notice` (at the first
//! strike), `kick`.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use ferrixd_plugin::{self as fx, Verdict};
use plugin_common::{Text, config_num, fnv64, fold, is_privileged};

const RATE: Text = Text {
    key: "rate",
    en: "Slower please: too many messages in a short time.",
    de: "Langsam bitte – zu viele Nachrichten in kurzer Zeit.",
};
const REPEAT: Text = Text {
    key: "repeat",
    en: "Please do not repeat the same message.",
    de: "Bitte nicht dieselbe Nachricht wiederholen.",
};
const WARNING: Text = Text {
    key: "warning",
    en: "Your messages are being blocked (too fast, or repeated). \
         If you go on, you will be removed from the channel.",
    de: "Hinweis: Deine Nachrichten werden gerade blockiert (zu schnell oder wiederholt). \
         Wer weitermacht, fliegt aus dem Kanal.",
};
const KICK: Text = Text {
    key: "kick",
    en: "Flood, a little slower please",
    de: "Flood – bitte etwas langsamer",
};

/// The settings in `[plugins.config."10-antiflood"]`.
#[derive(Clone, Copy)]
struct Limits {
    max_messages: usize,
    window_ms: i64,
    repeat_limit: u32,
    repeat_window_ms: i64,
    strikes_to_kick: usize,
    strike_window_ms: i64,
}

impl Limits {
    fn load() -> Self {
        Self {
            max_messages: config_num("max_messages", 6).clamp(2, 100) as usize,
            window_ms: config_num("window_secs", 8).clamp(1, 600) * 1000,
            repeat_limit: config_num("repeat_limit", 3).clamp(2, 50) as u32,
            repeat_window_ms: config_num("repeat_window_secs", 60).clamp(1, 3600) * 1000,
            strikes_to_kick: config_num("strikes_to_kick", 3).clamp(0, 50) as usize,
            strike_window_ms: config_num("strike_window_secs", 300).clamp(10, 86_400) * 1000,
        }
    }
}

/// Least time between two strikes: 20 lines in one second must not lead to a
/// kick at once.
const STRIKE_SPACING_MS: i64 = 5_000;

#[derive(Default)]
struct Track {
    times: VecDeque<i64>,
    last_hash: u64,
    last_text_at: i64,
    repeats: u32,
    strikes: VecDeque<i64>,
    last_seen: i64,
}

#[derive(Debug, PartialEq, Eq)]
enum Judgement {
    Allow,
    /// `strike` is the number of a new strike, or 0; `kick` is to do it now.
    Block {
        rate: bool,
        strike: usize,
        kick: bool,
    },
}

impl Track {
    fn judge(&mut self, limits: &Limits, now: i64, text: &str) -> Judgement {
        self.last_seen = now;

        // Forget what left the window.
        while self
            .times
            .front()
            .is_some_and(|&t| now - t > limits.window_ms)
        {
            self.times.pop_front();
        }
        self.times.push_back(now);
        let rate = self.times.len() > limits.max_messages;

        // Case and white space make no difference.
        let normalized: String = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let hash = fnv64(&normalized);
        if hash == self.last_hash && now - self.last_text_at <= limits.repeat_window_ms {
            self.repeats += 1;
        } else {
            self.repeats = 1;
            self.last_hash = hash;
        }
        self.last_text_at = now;
        let repeat = self.repeats >= limits.repeat_limit;

        if !rate && !repeat {
            return Judgement::Allow;
        }

        while self
            .strikes
            .front()
            .is_some_and(|&t| now - t > limits.strike_window_ms)
        {
            self.strikes.pop_front();
        }
        let new_strike = self
            .strikes
            .back()
            .is_none_or(|&t| now - t >= STRIKE_SPACING_MS);
        if new_strike {
            self.strikes.push_back(now);
        }
        let kick = new_strike
            && limits.strikes_to_kick > 0
            && self.strikes.len() >= limits.strikes_to_kick;
        if kick {
            self.strikes.clear();
            self.times.clear();
        }
        Judgement::Block {
            rate,
            strike: if new_strike {
                self.strikes.len().max(1)
            } else {
                0
            },
            kick,
        }
    }
}

thread_local! {
    static LIMITS: RefCell<Option<Limits>> = const { RefCell::new(None) };
    static TRACKS: RefCell<HashMap<String, Track>> = RefCell::new(HashMap::new());
}

fn limits() -> Limits {
    LIMITS.with_borrow_mut(|cell| *cell.get_or_insert_with(Limits::load))
}

/// Forget old entries, so that memory does not grow with every visitor.
fn prune(tracks: &mut HashMap<String, Track>, now: i64) {
    if tracks.len() > 500 {
        tracks.retain(|_, t| now - t.last_seen < 30 * 60_000);
    }
}

fx::hook!(ferrix_on_message_v2, |ev| {
    let (nick, channel) = (ev.str("source"), ev.str("target"));
    if nick.is_empty() || !channel.starts_with(['#', '&']) {
        return Verdict::Allow;
    }
    // Users of this server only.
    match fx::user_info(nick) {
        Some(info) if !is_privileged(&info) => {}
        _ => return Verdict::Allow,
    }

    let limits = limits();
    let now = fx::now_ms();
    let judgement = TRACKS.with_borrow_mut(|tracks| {
        prune(tracks, now);
        let track = tracks.entry(fold(nick)).or_default();
        track.judge(&limits, now, ev.str("text"))
    });
    let Judgement::Block { rate, strike, kick } = judgement else {
        return Verdict::Allow;
    };
    fx::set_reason(&if rate { RATE } else { REPEAT }.get());
    if kick {
        fx::kick(channel, nick, &KICK.get());
        let line = format!("antiflood: kicked {nick} from {channel}");
        fx::log_at(fx::Level::Warn, &line);
    } else if strike == 1 {
        fx::send_notice(nick, &WARNING.get());
    }
    Verdict::Block
});

// Who leaves is forgotten: it saves memory, and a session starts clean.
fx::hook!(ferrix_on_quit, |ev| {
    TRACKS.with_borrow_mut(|tracks| tracks.remove(&fold(ev.str("nick"))));
});

// A new nick takes the count along, or `/nick` would be a way around it.
fx::hook!(ferrix_on_nick, |ev| {
    TRACKS.with_borrow_mut(|tracks| {
        if let Some(track) = tracks.remove(&fold(ev.str("old"))) {
            tracks.insert(fold(ev.str("new")), track);
        }
    });
});

#[cfg(test)]
mod tests {
    use super::*;

    const L: Limits = Limits {
        max_messages: 3,
        window_ms: 5_000,
        repeat_limit: 3,
        repeat_window_ms: 60_000,
        strikes_to_kick: 3,
        strike_window_ms: 300_000,
    };

    #[test]
    fn normal_chat_passes() {
        let mut t = Track::default();
        for (i, text) in ["hi", "how are you", "fine", "and you"].iter().enumerate() {
            assert_eq!(t.judge(&L, i as i64 * 2_000, text), Judgement::Allow);
        }
    }

    #[test]
    fn burst_is_blocked() {
        let mut t = Track::default();
        for i in 0..3 {
            assert_eq!(t.judge(&L, i * 100, &format!("m{i}")), Judgement::Allow);
        }
        assert_eq!(
            t.judge(&L, 400, "m4"),
            Judgement::Block {
                rate: true,
                strike: 1,
                kick: false
            }
        );
        // One more right after it: blocked, but no second strike.
        assert_eq!(
            t.judge(&L, 500, "m5"),
            Judgement::Block {
                rate: true,
                strike: 0,
                kick: false
            }
        );
    }

    #[test]
    fn repeats_are_blocked_case_insensitive() {
        let mut t = Track::default();
        assert_eq!(t.judge(&L, 0, "Buy gold"), Judgement::Allow);
        assert_eq!(t.judge(&L, 10_000, "buy   gold"), Judgement::Allow);
        assert!(matches!(
            t.judge(&L, 20_000, "BUY GOLD"),
            Judgement::Block { rate: false, .. }
        ));
    }

    #[test]
    fn persistent_flooder_is_kicked() {
        let mut t = Track::default();
        let mut kicked = false;
        let mut now = 0;
        for i in 0..200 {
            now += 500;
            if let Judgement::Block { kick: true, .. } = t.judge(&L, now, &format!("x{i}")) {
                kicked = true;
                break;
            }
        }
        assert!(kicked);
        // Three strikes at least 5 s apart: after about 10 s at the earliest.
        assert!(now >= 10_000, "kicked too early: {now}");
    }
}
