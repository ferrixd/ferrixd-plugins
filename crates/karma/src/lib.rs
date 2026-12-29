//! **40-karma**: `nick++`, `nick--` and `!karma`.
//!
//!   • `Ada++` and `Ada--` count if Ada is in the channel, so `c++` does not.
//!     `Ada++ for the patch` remembers the reason, if the channel is public.
//!   • `!karma` (one's own), `!karma Ada`, `!karma top` and `!karma bottom`
//!     (five each). With a bot also as `/karma` and `/karma-list`.
//!
//! Points belong to the account, or to the nick of people without one.
//! Nobody can praise themselves, and rate the same person only every
//! `cooldown_secs`. What bots say does not count. At most 3 votes per message
//! and [`MAX_ENTRIES`] entries; then the one closest to zero makes room.
//!
//! More settings: `channels`, `minus`, `announce`, `language`, `text_*`.
//! Grants: `send_message`, `bot`. Needs `[plugins] tick_secs = 1` to answer.

use std::cell::RefCell;
use std::collections::HashMap;

use ferrixd_plugin as fx;
use plugin_common::bot::{Call, Command, Opt, Place, Who, Words};
use plugin_common::{
    answer, channel_is_public, command, config_num, identity, in_channels, is_bot, is_member,
    is_nick, send_answers, shorten, stored, texts,
};

texts! {
    NOBODY "nobody" "Nobody has karma yet." "Noch hat niemand Karma."
    TOP "top" "Most karma: {list}" "Karma-Bestenliste: {list}"
    BOTTOM "bottom" "Least karma: {list}" "Am wenigsten Karma: {list}"
    SCORE "score" "{nick} has {score} karma." "{nick} hat {score} Karma."
    REASON "reason" "{nick} has {score} karma, the last time {reason}." "{nick} hat {score} Karma, zuletzt {reason}."
    NONE "none" "{nick} has no karma yet." "{nick} hat noch kein Karma."
    NEW_SCORE "new_score" "{nick} now has {score} karma." "{nick} hat jetzt {score} Karma."
    SELF "self" "{nick}: You cannot praise yourself." "{nick}: Eigenlob zählt nicht."
}

const COMMANDS: &[Command] = &[
    Command {
        name: "karma",
        about: Words {
            en: "Show the karma of somebody, or your own",
            de: "Zeigt das Karma von jemandem oder dein eigenes",
        },
        place: Place::Anywhere,
        who: Who::Anybody,
        options: &[Opt {
            name: "nick",
            kind: "user",
            required: false,
            about: Words {
                en: "Whose? Without it, your own",
                de: "Wessen? Ohne Angabe dein eigenes",
            },
        }],
    },
    Command {
        name: "karma-list",
        about: Words {
            en: "Show who has the most karma",
            de: "Zeigt, wer am meisten Karma hat",
        },
        place: Place::Anywhere,
        who: Who::Anybody,
        options: &[Opt {
            name: "bottom",
            kind: "bool",
            required: false,
            about: Words {
                en: "The least instead of the most",
                de: "Am wenigsten statt am meisten",
            },
        }],
    },
];

const MAX_REASON: usize = 80;
const MAX_ENTRIES: usize = 200;
const INDEX: &str = "idx";

thread_local! {
    static LAST_VOTE: RefCell<HashMap<(String, String), i64>> = RefCell::new(HashMap::new());
}

/// One `nick++` or `nick--` in a message.
#[derive(Debug, PartialEq, Eq)]
struct Vote {
    nick: String,
    delta: i64,
}

/// The reason in `Ada++ for the patch`. Only if the vote comes first and is
/// the only one: else it is not clear what belongs to it.
fn parse_reason(text: &str) -> Option<String> {
    let (_, rest) = text.split_once(char::is_whitespace)?;
    let word = rest.split_whitespace().next()?;
    let known = ["for", "because", "für", "fürs", "weil", "wegen"];
    if !known.contains(&word.to_lowercase().as_str()) {
        return None;
    }
    let plain: String = rest.chars().filter(|c| !c.is_control()).collect();
    Some(shorten(
        plain.trim().trim_end_matches(['.', '!']),
        MAX_REASON,
    ))
}

/// The reason, if the message begins with the vote that it is for.
fn reason_for(vote: &Vote, text: &str) -> Option<String> {
    let first = text.split_whitespace().next().and_then(parse_vote)?;
    parse_reason(text).filter(|_| first == *vote)
}

fn parse_vote(token: &str) -> Option<Vote> {
    let token = token.trim_end_matches([',', '.', '!', '?', ';', ':', ')']);
    let (nick, delta) = if let Some(n) = token.strip_suffix("++") {
        (n, 1)
    } else {
        (token.strip_suffix("--")?, -1)
    };
    let nick = nick.trim_start_matches('@');
    is_nick(nick).then(|| Vote {
        nick: nick.to_owned(),
        delta,
    })
}

fn parse_votes(text: &str) -> Vec<Vote> {
    text.split_whitespace()
        .filter_map(parse_vote)
        .take(3)
        .collect()
}

/// Stored as `"<points>|<name to show>"`, and after a space the last reason.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    score: i64,
    name: String,
    reason: String,
}

impl Entry {
    fn encode(&self) -> String {
        let line = format!("{}|{} {}", self.score, self.name, self.reason);
        line.trim_end().to_owned()
    }

    fn decode(raw: &str) -> Option<Self> {
        let (score, rest) = raw.split_once('|')?;
        let (name, reason) = rest.split_once(' ').unwrap_or((rest, ""));
        Some(Self {
            score: score.parse().ok()?,
            name: name.to_owned(),
            reason: reason.to_owned(),
        })
    }
}

fn read(key: &str) -> Option<Entry> {
    Entry::decode(&stored(&format!("k:{key}"))?)
}

fn index() -> Vec<String> {
    let list = stored(INDEX).unwrap_or_default();
    let keys = list.split(',').filter(|s| !s.is_empty());
    keys.map(str::to_owned).collect()
}

fn write(key: &str, entry: &Entry) {
    let mut idx = index();
    if !idx.iter().any(|k| k == key) {
        if idx.len() >= MAX_ENTRIES {
            // The one closest to zero makes room.
            if let Some((pos, _)) = idx
                .iter()
                .enumerate()
                .min_by_key(|(_, k)| read(k).map_or(0, |e| e.score.abs()))
            {
                let old = idx.remove(pos);
                fx::kv_delete(&format!("k:{old}"));
            }
        }
        idx.push(key.to_owned());
        fx::kv_set(INDEX, idx.join(","));
    }
    fx::kv_set(&format!("k:{key}"), entry.encode());
}

/// The five with the most points, or with the least.
fn ranking(bottom: bool) -> String {
    // Up to 200 entries: only the five that are shown are read completely.
    let score = |raw: &str| raw.split_once('|')?.0.parse::<i64>().ok();
    let mut rows: Vec<(i64, String)> = index()
        .iter()
        .filter_map(|key| {
            let raw = stored(&format!("k:{key}"))?;
            Some((score(&raw)?, raw))
        })
        .collect();
    if rows.is_empty() {
        return NOBODY.get();
    }
    rows.sort_unstable_by(|a, b| {
        let by_score = a.0.cmp(&b.0);
        let by_score = if bottom { by_score } else { by_score.reverse() };
        by_score.then_with(|| a.1.cmp(&b.1))
    });
    let rows = rows
        .iter()
        .take(5)
        .filter_map(|(_, raw)| Entry::decode(raw));
    let list: Vec<String> = rows
        .map(|e| format!("{} ({:+})", e.name, e.score))
        .collect();
    let text = if bottom { BOTTOM } else { TOP };
    text.fill(&[("list", &list.join(", "))])
}

fn score_of((key, name): (String, String)) -> String {
    let Some(entry) = read(&key) else {
        return NONE.fill(&[("nick", &name)]);
    };
    let text = if entry.reason.is_empty() {
        SCORE
    } else {
        REASON
    };
    text.fill(&[
        ("nick", &entry.name),
        ("score", &format!("{:+}", entry.score)),
        ("reason", &entry.reason),
    ])
}

/// The answer to `!karma <argument>`, if it is one.
fn asked(source: &str, argument: &str) -> Option<String> {
    match argument.to_ascii_lowercase().as_str() {
        "" => Some(score_of(identity(source))),
        "top" => Some(ranking(false)),
        "bottom" => Some(ranking(true)),
        _ => is_nick(argument).then(|| score_of(identity(argument))),
    }
}

/// Whether `giver` may rate `key` again.
fn may_vote(giver: &str, key: &str) -> bool {
    let cooldown = config_num("cooldown_secs", 60).max(0) * 1000;
    let now = fx::now_ms();
    LAST_VOTE.with_borrow_mut(|last| {
        last.retain(|_, t| now - *t < cooldown);
        let pair = (giver.to_owned(), key.to_owned());
        last.insert(pair, now).is_none_or(|before| {
            last.insert((giver.to_owned(), key.to_owned()), before);
            false
        })
    })
}

fx::hook!(ferrix_on_message_v2, |ev| {
    let (source, channel) = (ev.str("source"), ev.str("target"));
    let text = ev.str("text").trim();
    if source.is_empty() || !channel.starts_with('#') || !in_channels(channel) {
        return;
    }
    let asks = command(text, "!karma");
    let mut votes = parse_votes(text);
    if asks.is_none() && votes.is_empty() || is_bot(source) {
        return;
    }
    if let Some(argument) = asks {
        if let Some(reply) = asked(source, argument) {
            answer(channel, &reply);
        }
        return;
    }

    if fx::config_or("minus", "yes").trim() == "no" {
        votes.retain(|v| v.delta > 0);
    }
    // Nobody of that name here: probably `c++` or the like.
    votes.retain(|v| is_member(channel, &v.nick));
    let reason = match &votes[..] {
        [only] if channel_is_public(channel) == Some(true) => reason_for(only, text),
        _ => None,
    };
    let (giver, _) = identity(source);
    let mut replies = Vec::new();
    for vote in &votes {
        let (key, name) = identity(&vote.nick);
        if key == giver {
            replies.push(SELF.fill(&[("nick", source)]));
        } else if may_vote(&giver, &key) {
            let before = read(&key);
            let entry = Entry {
                score: before.as_ref().map_or(0, |e| e.score) + vote.delta,
                name,
                reason: reason
                    .clone()
                    .or(before.map(|e| e.reason))
                    .unwrap_or_default(),
            };
            write(&key, &entry);
            if fx::config_or("announce", "yes").trim() != "no" {
                let score = format!("{:+}", entry.score);
                replies.push(NEW_SCORE.fill(&[("nick", &entry.name), ("score", &score)]));
            }
        } // else: too early. Saying so would only add noise.
    }
    if !replies.is_empty() {
        answer(channel, &replies.join(" "));
    }
});

fx::hook!(ferrix_on_bot_command, |ev| {
    let call = Call::read(ev);
    let reply = match (call.command, call.text("nick")) {
        ("karma-list", _) => ranking(call.flag("bottom")),
        (_, "") => score_of(call.identity()),
        (_, nick) => score_of(identity(nick)),
    };
    call.answer(&reply);
});

plugin_common::bot_plugin!(COMMANDS);

fx::hook!(ferrix_on_timer, |_ev| {
    send_answers();
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn votes() {
        assert_eq!(
            parse_votes("thanks Ada++ and Bob--, but not c++"),
            vec![
                Vote {
                    nick: "Ada".into(),
                    delta: 1
                },
                Vote {
                    nick: "Bob".into(),
                    delta: -1
                },
                Vote {
                    nick: "c".into(),
                    delta: 1
                },
            ]
        );
        assert!(parse_votes("i++ 1++ ++").iter().all(|v| v.nick == "i"));
        assert_eq!(parse_votes("a++ b++ c++ d++").len(), 3);
    }

    #[test]
    fn reasons() {
        for (text, reason) in [
            ("Ada++ for the patch!", Some("for the patch")),
            ("Ada++ weil es läuft", Some("weil es läuft")),
            ("Ada++", None),
            ("Ada++ and so on", None),
        ] {
            assert_eq!(parse_reason(text).as_deref(), reason, "{text}");
        }
        let ada = Vote {
            nick: "Ada".into(),
            delta: 1,
        };
        for (text, reason) in [
            ("@Ada++: for the patch", Some("for the patch")),
            ("Absent++ because Ada++ helped", None),
            ("Thanks for Ada++", None),
        ] {
            assert_eq!(reason_for(&ada, text).as_deref(), reason, "{text}");
        }
        let long = parse_reason(&format!("Ada++ for {}", "x".repeat(200))).unwrap();
        assert_eq!(long.chars().count(), MAX_REASON);
    }

    #[test]
    fn entries_are_stored() {
        // As version 2 stored them: a nick may hold a `|`.
        let old = Entry::decode("-3|a|b").unwrap();
        assert_eq!((old.score, old.name.as_str()), (-3, "a|b"));
        assert_eq!(old.reason, "");
        let new = Entry {
            reason: "for a | b".to_owned(),
            ..old
        };
        assert_eq!(Entry::decode(&new.encode()), Some(new));
    }

    #[test]
    fn a_second_vote_has_to_wait() {
        assert!(may_vote("a.ada", "a.bob"));
        assert!(!may_vote("a.ada", "a.bob"));
        assert!(may_vote("a.ada", "a.cy"));
        assert!(may_vote("a.bob", "a.ada"));
    }
}
