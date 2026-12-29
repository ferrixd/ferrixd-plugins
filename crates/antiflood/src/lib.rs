//! **10-antiflood**: slows down floods in channels.
//!
//! These rules hold per nick and over all channels together, because a flood
//! over several channels is one, too:
//!
//!   • Rate: more than `max_messages` messages in `window_secs` seconds.
//!   • Repetition: the same text for the `repeat_limit`-th time in a row within
//!     `repeat_window_secs`.
//!   • Mentions: more than `max_mentions` people of the channel in one message.
//!   • Reactions: more than `max_reactions` in `window_secs`. They are dropped,
//!     but nobody is kicked for them.
//!
//! A blocked message is neither delivered nor stored, and the sender is told.
//! Whoever goes on collects strikes, at most one every 5 s; `strikes_to_kick`
//! of them within `strike_window_secs` lead to a kick, and with `ban_minutes`
//! to a ban that ends by itself. Operators and bots are exempt, and so are
//! `exempt_accounts` and `exempt_channels`.
//!
//! More settings: `language`, `text_*`. Grants: `send_notice` (at the first
//! strike), `kick`, `mode` (for the ban).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};

use ferrixd_plugin::{self as fx, Json, Verdict};
use plugin_common::{account_of, config_list, config_num, fnv64, fold, is_privileged, texts};

texts! {
    RATE "rate" "Slower please: too many messages in a short time." "Langsam bitte – zu viele Nachrichten in kurzer Zeit."
    REPEAT "repeat" "Please do not repeat the same message." "Bitte nicht dieselbe Nachricht wiederholen."
    MENTIONS "mentions" "Please do not mention so many people at once." "Bitte nicht so viele Leute auf einmal erwähnen."
    REACTIONS "reactions" "Slower please: too many reactions in a short time." "Langsam bitte – zu viele Reaktionen in kurzer Zeit."
    WARNING "warning" "Your messages are being blocked (too fast, repeated, or with too many names). If you go on, you will be removed from the channel." "Hinweis: Deine Nachrichten werden gerade blockiert (zu schnell, wiederholt oder mit zu vielen Namen). Wer weitermacht, fliegt aus dem Kanal."
    KICK "kick" "Flood, a little slower please" "Flood – bitte etwas langsamer"
}

/// The settings in `[plugins.config."10-antiflood"]`.
#[derive(Clone, Copy)]
struct Limits {
    max_messages: usize,
    window_ms: i64,
    repeat_limit: u32,
    repeat_window_ms: i64,
    strikes_to_kick: usize,
    strike_window_ms: i64,
    max_mentions: usize,
    max_reactions: usize,
    ban_minutes: i64,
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
            max_mentions: config_num("max_mentions", 8).clamp(0, 500) as usize,
            max_reactions: config_num("max_reactions", 12).clamp(0, 500) as usize,
            ban_minutes: config_num("ban_minutes", 0).clamp(0, 43_200),
        }
    }
}

/// Least time between two strikes: 20 lines in one second must not lead to a
/// kick at once.
const STRIKE_SPACING_MS: i64 = 5_000;

#[derive(Default)]
struct Track {
    times: VecDeque<i64>,
    reactions: VecDeque<i64>,
    last_hash: u64,
    last_text_at: i64,
    repeats: u32,
    strikes: VecDeque<i64>,
    last_seen: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    Rate,
    Repeat,
    Mentions,
}

#[derive(Debug, PartialEq, Eq)]
enum Judgement {
    Allow,
    /// `strike` is the number of a new strike, or 0; `kick` is to do it now.
    Block {
        rule: Rule,
        strike: usize,
        kick: bool,
    },
}

/// Add `now` and forget what left the window. Returns how many there are.
fn count(times: &mut VecDeque<i64>, now: i64, window_ms: i64) -> usize {
    while times.front().is_some_and(|&t| now - t > window_ms) {
        times.pop_front();
    }
    times.push_back(now);
    times.len()
}

impl Track {
    /// Whether a reaction is one too many.
    fn reaction(&mut self, limits: &Limits, now: i64) -> bool {
        self.last_seen = now;
        let count = count(&mut self.reactions, now, limits.window_ms);
        limits.max_reactions > 0 && count > limits.max_reactions
    }

    fn judge(&mut self, limits: &Limits, now: i64, text: &str, mentions: usize) -> Judgement {
        self.last_seen = now;
        let rate = count(&mut self.times, now, limits.window_ms) > limits.max_messages;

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

        let rule = if rate {
            Rule::Rate
        } else if repeat {
            Rule::Repeat
        } else if limits.max_mentions > 0 && mentions > limits.max_mentions {
            Rule::Mentions
        } else {
            return Judgement::Allow;
        };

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
            rule,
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

/// How many of `members` a message names.
fn mentions(text: &str, members: &[String]) -> usize {
    let nick = |c: char| c.is_ascii_alphanumeric() || "[]\\`_^{|}-".contains(c);
    let words: HashSet<String> = text.split(|c| !nick(c)).map(fold).collect();
    members.iter().filter(|m| words.contains(&fold(m))).count()
}

/// Whom the rules do not concern. Of users on other servers this one knows too
/// little.
fn exempt(info: Option<&Json>, channel: &str) -> bool {
    let Some(info) = info else { return true };
    let listed = |account: String| config_list("exempt_accounts").contains(&fold(&account));
    is_privileged(info)
        || config_list("exempt_channels").contains(&fold(channel))
        || account_of(info).is_some_and(listed)
}

/// The mode that keeps somebody out for a while: by account, or by host.
fn ban(info: &Json, minutes: i64) -> Option<String> {
    let mask = match account_of(info) {
        Some(account) => format!("~a:{account}"),
        None => format!("*!*@{}", info.opt_str("host").filter(|h| !h.is_empty())?),
    };
    let ban = format!("~t:{minutes}:{mask}");
    // The server takes no longer ones, and would take none of it.
    (ban.len() <= 64).then(|| format!("+b {ban}"))
}

fx::hook!(ferrix_on_message_v2, |ev| {
    let (nick, channel) = (ev.str("source"), ev.str("target"));
    if nick.is_empty() || !channel.starts_with(['#', '&']) {
        return Verdict::Allow;
    }
    let info = fx::user_info(nick);
    let Some(info) = info.filter(|i| !exempt(Some(i), channel)) else {
        return Verdict::Allow;
    };

    let (limits, text) = (limits(), ev.str("text"));
    // With fewer words than that it cannot name too many.
    let mentions = if limits.max_mentions > 0 && text.len() > 2 * limits.max_mentions {
        mentions(text, &fx::channel_members(channel).unwrap_or_default())
    } else {
        0
    };
    let now = fx::now_ms();
    let judgement = TRACKS.with_borrow_mut(|tracks| {
        prune(tracks, now);
        let track = tracks.entry(fold(nick)).or_default();
        track.judge(&limits, now, text, mentions)
    });
    let Judgement::Block { rule, strike, kick } = judgement else {
        return Verdict::Allow;
    };
    let reason = match rule {
        Rule::Rate => RATE,
        Rule::Repeat => REPEAT,
        Rule::Mentions => MENTIONS,
    };
    fx::set_reason(&reason.get());
    if kick {
        // The ban first, or a client that comes back at once gets in.
        let ban = (limits.ban_minutes > 0).then(|| ban(&info, limits.ban_minutes));
        let banned = ban
            .flatten()
            .is_some_and(|mode| fx::set_mode(channel, &mode));
        fx::kick(channel, nick, &KICK.get());
        let what = if banned {
            "kicked and banned"
        } else {
            "kicked"
        };
        let line = format!("antiflood: {what} {nick} from {channel}");
        fx::log_at(fx::Level::Warn, &line);
    } else if strike == 1 && limits.strikes_to_kick > 0 {
        fx::send_notice(nick, &WARNING.get());
    }
    Verdict::Block
});

// Reactions. (Typing notices come here only if the server is set to that; they
// are frequent and harmless.)
fx::hook!(ferrix_on_tagmsg, |ev| {
    let (nick, channel) = (ev.str("source"), ev.str("target"));
    let reaction = !ev.get("tags").get("+draft/react").is_null();
    if !reaction || !channel.starts_with(['#', '&']) {
        return Verdict::Allow;
    }
    if exempt(fx::user_info(nick).as_ref(), channel) {
        return Verdict::Allow;
    }
    let (limits, now) = (limits(), fx::now_ms());
    let too_many = TRACKS.with_borrow_mut(|tracks| {
        prune(tracks, now);
        let track = tracks.entry(fold(nick)).or_default();
        track.reaction(&limits, now)
    });
    if !too_many {
        return Verdict::Allow;
    }
    fx::set_reason(&REACTIONS.get());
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
        max_mentions: 2,
        max_reactions: 2,
        ban_minutes: 0,
    };

    fn judge(t: &mut Track, now: i64, text: &str) -> Judgement {
        t.judge(&L, now, text, 0)
    }

    #[test]
    fn normal_chat_passes() {
        let mut t = Track::default();
        for (i, text) in ["hi", "how are you", "fine", "and you"].iter().enumerate() {
            assert_eq!(judge(&mut t, i as i64 * 2_000, text), Judgement::Allow);
        }
    }

    #[test]
    fn burst_is_blocked() {
        let mut t = Track::default();
        for i in 0..3 {
            assert_eq!(judge(&mut t, i * 100, &format!("m{i}")), Judgement::Allow);
        }
        assert_eq!(
            judge(&mut t, 400, "m4"),
            Judgement::Block {
                rule: Rule::Rate,
                strike: 1,
                kick: false
            }
        );
        // One more right after it: blocked, but no second strike.
        assert_eq!(
            judge(&mut t, 500, "m5"),
            Judgement::Block {
                rule: Rule::Rate,
                strike: 0,
                kick: false
            }
        );
    }

    #[test]
    fn repeats_are_blocked_case_insensitive() {
        let mut t = Track::default();
        assert_eq!(judge(&mut t, 0, "Buy gold"), Judgement::Allow);
        assert_eq!(judge(&mut t, 10_000, "buy   gold"), Judgement::Allow);
        assert!(matches!(
            judge(&mut t, 20_000, "BUY GOLD"),
            Judgement::Block {
                rule: Rule::Repeat,
                ..
            }
        ));
    }

    #[test]
    fn mass_mentions_are_blocked() {
        let members = ["Ada", "bob", "c[y]", "dan"].map(str::to_owned);
        for (text, count) in [
            ("ada, BOB: c[y]!", 3),
            ("@ada ada ada", 1),
            ("adam and bobby", 0),
        ] {
            assert_eq!(mentions(text, &members), count, "{text}");
        }
        let mut t = Track::default();
        assert_eq!(t.judge(&L, 0, "ada bob", 2), Judgement::Allow);
        let Judgement::Block { rule, .. } = t.judge(&L, 9_000, "ada bob dan", 3) else {
            panic!("allowed");
        };
        assert_eq!(rule, Rule::Mentions);
    }

    #[test]
    fn reactions_have_their_own_limit() {
        let mut t = Track::default();
        let blocked = [0, 10, 20, 9_000].map(|now| t.reaction(&L, now));
        assert_eq!(blocked, [false, false, true, false]);
        assert_eq!(judge(&mut t, 9_001, "hi"), Judgement::Allow);
    }

    #[test]
    fn bans_end() {
        let user = |account: &str, host: &str| {
            fx::json::object([("account", account.into()), ("host", host.into())])
        };
        let mode = |info: &Json| ban(info, 10);
        assert_eq!(mode(&user("ada", "h.example")).unwrap(), "+b ~t:10:~a:ada");
        assert_eq!(
            mode(&user("", "h.example")).unwrap(),
            "+b ~t:10:*!*@h.example"
        );
        // Never everybody, and never what the server would not take.
        assert_eq!(mode(&user("", "")), None);
        assert_eq!(mode(&user("", &"x".repeat(80))), None);
    }

    #[test]
    fn persistent_flooder_is_kicked() {
        let mut t = Track::default();
        let mut kicked = false;
        let mut now = 0;
        for i in 0..200 {
            now += 500;
            if let Judgement::Block { kick: true, .. } = judge(&mut t, now, &format!("x{i}")) {
                kicked = true;
                break;
            }
        }
        assert!(kicked);
        // Three strikes at least 5 s apart: after about 10 s at the earliest.
        assert!(now >= 10_000, "kicked too early: {now}");
    }
}
