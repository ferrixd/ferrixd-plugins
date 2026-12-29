//! **15-raidguard**: closes a channel to guests while many of them rush in.
//!
//! More than `max_joins` joins of people without an account in `window_secs`
//! are a raid. Then, for `lock_minutes`:
//!
//!   • nobody without an account can join the channel, and
//!   • the channel gets `mode`, by default `+M`: those of them who are in
//!     already cannot speak.
//!
//! The channel and `report_channel` are told. If the raid goes on, the time
//! begins anew; after it, the mode goes away again, unless it was set before.
//! An operator who takes the mode away ends it at once. With a bot, operators
//! also have `/lockdown` and `/unlock`.
//!
//! Only people of this server count: after a netsplit many come back at once,
//! and that is no raid. Neither is it when everybody reconnects after a restart
//! (`startup_secs`). Operators, bots and people with an account always get in.
//!
//! Settings: `channels` to watch (empty: all), `max_joins`, `window_secs`,
//! `lock_minutes`, `mode`, `startup_secs`, `report_channel`, `language`,
//! `text_*`. Grants: `mode`, `send_notice`, `bot`. Needs `[plugins] tick_secs`
//! above 0.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use ferrixd_plugin::{self as fx, Verdict};
use plugin_common::bot::{Call, Command, Opt, Place, Who, Words};
use plugin_common::{
    ACTIONS_PER_CALL, account_of, config_num, fold, in_channels, is_privileged, stored, texts,
    time, with_loaded,
};

texts! {
    CLOSED "closed" "{channel} is open only to people with an account at the moment. Please try again in a few minutes, or log in." "{channel} ist gerade nur mit Konto offen. Bitte versuche es in ein paar Minuten noch einmal oder melde dich an."
    LOCKED_FOR "locked" "Too many people joined at once. For {time}, this channel is open only to people with an account." "Zu viele sind auf einmal beigetreten. Für {time} ist dieser Kanal nur mit Konto offen."
    UNLOCKED "unlocked" "This channel is open to everybody again." "Dieser Kanal ist wieder für alle offen."
    REPORT "report" "{channel} is closed to guests for {time}." "{channel} ist für {time} für Gäste geschlossen."
    NOT_LOCKED "not_locked" "{channel} is not closed." "{channel} ist nicht geschlossen."
    DONE "done" "Done." "Erledigt."
}

const COMMANDS: &[Command] = &[
    Command {
        name: "lockdown",
        about: Words {
            en: "Close this channel to people without an account",
            de: "Schließt diesen Kanal für alle ohne Konto",
        },
        place: Place::Quiet,
        who: Who::Operator,
        options: &[Opt {
            name: "minutes",
            kind: "int",
            required: false,
            about: Words {
                en: "For how long?",
                de: "Wie lange?",
            },
        }],
    },
    Command {
        name: "unlock",
        about: Words {
            en: "Open this channel to everybody again",
            de: "Öffnet diesen Kanal wieder für alle",
        },
        place: Place::Quiet,
        who: Who::Operator,
        options: &[],
    },
];

/// The channels that are closed, as stored: `#a|<until>|M,#b|<until>|`.
const LOCKS: &str = "locks";
const MAX_LOCKS: usize = 50;
/// The longest that somebody can close a channel for: a day.
const MAX_MINUTES: i64 = 1_440;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Lock {
    channel: String,
    until: i64,
    /// The mode to take away again; empty if the channel had it before.
    mode: String,
}

fn decode(raw: &str) -> Vec<Lock> {
    raw.split(',')
        .filter_map(|entry| {
            // From the right: a channel name may hold a `|`, but no comma.
            let mut parts = entry.rsplitn(3, '|');
            let (mode, until, channel) = (parts.next()?, parts.next()?, parts.next()?);
            Some(Lock {
                channel: channel.to_owned(),
                until: until.parse().ok()?,
                mode: mode.to_owned(),
            })
        })
        .collect()
}

fn encode(locks: &[Lock]) -> String {
    let entries = locks
        .iter()
        .map(|l| format!("{}|{}|{}", l.channel, l.until, l.mode));
    entries.collect::<Vec<_>>().join(",")
}

thread_local! {
    /// When guests joined each channel.
    static JOINS: RefCell<HashMap<String, VecDeque<i64>>> = RefCell::new(HashMap::new());
    static LOCKED: RefCell<Option<Vec<Lock>>> = const { RefCell::new(None) };
}

/// Work with the locks. They are stored, so that a restart in the middle of a
/// raid does not leave a channel closed for ever.
fn locks<T>(work: impl FnOnce(&mut Vec<Lock>) -> T) -> T {
    let load = || decode(&stored(LOCKS).unwrap_or_default());
    with_loaded(&LOCKED, load, |locks| {
        let before = locks.clone();
        let result = work(locks);
        if *locks != before {
            fx::kv_set(LOCKS, encode(locks));
        }
        result
    })
}

/// Count a join; `true` if it is one too many.
fn too_many(joins: &mut VecDeque<i64>, now: i64, max: usize, window_ms: i64) -> bool {
    while joins.front().is_some_and(|&t| now - t > window_ms) {
        joins.pop_front();
    }
    joins.push_back(now);
    // More need not be known, and a raid can be long.
    while joins.len() > max + 1 {
        joins.pop_front();
    }
    joins.len() > max
}

fn rush(channel: &str, now: i64) -> bool {
    let max = config_num("max_joins", 8).clamp(2, 500) as usize;
    let window = config_num("window_secs", 15).clamp(1, 600) * 1000;
    JOINS.with_borrow_mut(|all| {
        if all.len() > 500 {
            all.retain(|_, joins| joins.back().is_some_and(|&t| now - t <= window));
        }
        too_many(all.entry(fold(channel)).or_default(), now, max, window)
    })
}

/// The mode for the time of a lock: one of `M`, `m`, `i`, or none.
fn lock_mode() -> String {
    let mode = fx::config_or("mode", "M");
    let mode = mode.trim().trim_start_matches('+');
    if ["M", "m", "i"].contains(&mode) {
        mode.to_owned()
    } else {
        String::new()
    }
}

fn has_mode(channel: &str, mode: &str) -> bool {
    fx::channel_info(channel).is_some_and(|info| {
        let flags = info.str("modes").split(' ').next().unwrap_or("");
        flags.contains(mode)
    })
}

/// Close a channel, or go on doing so.
fn lock(channel: &str, now: i64, minutes: i64) {
    let until = now + minutes * 60_000;
    let key = fold(channel);
    let known = locks(|locks| match locks.iter_mut().find(|l| l.channel == key) {
        Some(lock) => {
            lock.until = until.max(lock.until);
            true
        }
        None => false,
    });
    // One that is not remembered would never be opened again.
    if known || locks(|locks| locks.len() >= MAX_LOCKS) {
        return;
    }
    let mut mode = lock_mode();
    if mode.is_empty() || has_mode(channel, &mode) || !fx::set_mode(channel, &format!("+{mode}")) {
        mode.clear();
    }
    locks(|locks| {
        locks.push(Lock {
            channel: key,
            until,
            mode,
        });
    });
    let time = time::show(minutes * 60);
    fx::send_notice(channel, &LOCKED_FOR.fill(&[("time", &time)]));
    let report = fx::config_or("report_channel", "");
    if !report.trim().is_empty() {
        let text = REPORT.fill(&[("channel", channel), ("time", &time)]);
        fx::send_notice(report.trim(), &text);
    }
    let line = format!("raidguard: {channel} is closed to guests for {minutes} min");
    fx::log_at(fx::Level::Warn, &line);
}

/// Open a channel again; `false` if it was not closed. `keep` leaves the mode
/// as it is.
fn unlock(channel: &str, keep: bool) -> bool {
    let key = fold(channel);
    let lock = locks(|locks| {
        let at = locks.iter().position(|l| l.channel == key)?;
        Some(locks.remove(at))
    });
    let Some(lock) = lock else { return false };
    JOINS.with_borrow_mut(|joins| joins.remove(&key));
    if !keep && !lock.mode.is_empty() {
        fx::set_mode(channel, &format!("-{}", lock.mode));
    }
    fx::send_notice(channel, &UNLOCKED.get());
    fx::log(&format!("raidguard: {channel} is open again"));
    true
}

fn is_locked(channel: &str) -> bool {
    let key = fold(channel);
    locks(|locks| locks.iter().any(|l| l.channel == key))
}

/// Whether a mode change (`"+o-M ada"`) takes `mode` away.
fn takes_away(modes: &str, mode: &str) -> bool {
    let mut adding = true;
    let flags = modes.split_whitespace().next().unwrap_or("");
    flags.chars().any(|c| {
        if c == '+' || c == '-' {
            adding = c == '+';
        }
        !adding && mode.contains(c)
    })
}

fn lock_minutes() -> i64 {
    config_num("lock_minutes", 5).clamp(1, MAX_MINUTES)
}

fx::hook!(ferrix_on_join, |ev| {
    let (nick, channel) = (ev.str("nick"), ev.str("channel"));
    // `/lockdown` works in every channel, also in one that is not watched.
    let watched = channel.starts_with('#') && in_channels(channel);
    if !watched && !is_locked(channel) {
        return Verdict::Allow;
    }
    match fx::user_info(nick) {
        Some(info) if !is_privileged(&info) && account_of(&info).is_none() => {}
        _ => return Verdict::Allow,
    }
    let now = fx::now_ms();
    if watched && rush(channel, now) {
        let uptime = fx::server_info().and_then(|i| i.get("uptime_secs").as_i64());
        let startup = config_num("startup_secs", 120).clamp(0, 3_600);
        if is_locked(channel) || uptime.is_none_or(|secs| secs >= startup) {
            lock(channel, now, lock_minutes());
        }
    }
    if !is_locked(channel) {
        return Verdict::Allow;
    }
    fx::set_reason(&CLOSED.fill(&[("channel", channel)]));
    Verdict::Block
});

fx::hook!(ferrix_on_mode, |ev| {
    let channel = fold(ev.str("channel"));
    let lock = locks(|locks| locks.iter().find(|l| l.channel == channel).cloned());
    if lock.is_some_and(|l| takes_away(ev.str("modes"), &l.mode)) {
        unlock(&channel, true);
    }
});

fx::hook!(ferrix_on_timer, |_ev| {
    let now = fx::now_ms();
    let due: Vec<String> = locks(|locks| {
        let due = locks.iter().filter(|l| l.until <= now);
        // Each takes two actions: the mode and the notice.
        due.take(ACTIONS_PER_CALL / 2)
            .map(|l| l.channel.clone())
            .collect()
    });
    for channel in due {
        unlock(&channel, false);
    }
});

fx::hook!(ferrix_on_bot_command, |ev| {
    let call = Call::read(ev);
    let channel = call.channel.unwrap_or("");
    let minutes = call.number("minutes").unwrap_or_else(lock_minutes);
    call.answer(&if call.command == "lockdown" {
        lock(channel, fx::now_ms(), minutes.clamp(1, MAX_MINUTES));
        DONE.get()
    } else if unlock(channel, false) {
        DONE.get()
    } else {
        NOT_LOCKED.fill(&[("channel", channel)])
    });
});

plugin_common::bot_plugin!(COMMANDS);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rush_is_more_than_max_in_the_window() {
        let mut joins = VecDeque::new();
        let mut count = |now| too_many(&mut joins, now, 3, 10_000);
        // One every 5 s is a lively channel.
        for i in 0..10 {
            assert!(!count(i * 5_000));
        }
        assert!(!count(100_000));
        assert!(!count(100_001));
        assert!(!count(100_002));
        assert!(count(100_003));
        assert!(count(100_004));
        assert!(!count(120_000));
    }

    #[test]
    fn locks_are_stored() {
        let locks = vec![
            Lock {
                channel: "#a|b".into(),
                until: 5,
                mode: "M".into(),
            },
            Lock {
                channel: "#c".into(),
                until: 7,
                mode: String::new(),
            },
        ];
        assert_eq!(decode(&encode(&locks)), locks);
        assert_eq!(decode(""), []);
    }

    #[test]
    fn operators_end_it_with_the_mode() {
        for (modes, expected) in [
            ("-M", true),
            ("+o-tM ada", true),
            ("+M", false),
            ("-m+M", false),
            ("-b M", false),
        ] {
            assert_eq!(takes_away(modes, "M"), expected, "{modes}");
        }
        assert!(!takes_away("-M", ""));
    }
}
