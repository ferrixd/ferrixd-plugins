//! **40-karma**: `nick++`, `nick--` and `!karma`.
//!
//!   • `Ada++` and `Ada--` count if Ada is in the channel, so `c++` does not.
//!   • `!karma` (one's own), `!karma Ada`, `!karma top` (the best five).
//!
//! Points belong to the account, or to the nick of people without one.
//! Nobody can praise themselves, and rate the same person only every
//! `cooldown_secs`. At most 3 votes per message and [`MAX_ENTRIES`] entries;
//! then the one closest to zero makes room.
//!
//! More settings: `language`, `text_*`. Grants: `send_message`. Needs
//! `[plugins] tick_secs = 1` to answer.

use std::cell::RefCell;
use std::collections::HashMap;

use ferrixd_plugin as fx;
use plugin_common::{Text, account_of, answer, config_num, fold, is_nick, send_answers};

const NOBODY: Text = Text {
    key: "nobody",
    en: "Nobody has karma yet.",
    de: "Noch hat niemand Karma.",
};
const TOP: Text = Text {
    key: "top",
    en: "Most karma: {list}",
    de: "Karma-Bestenliste: {list}",
};
const SCORE: Text = Text {
    key: "score",
    en: "{nick} has {score} karma.",
    de: "{nick} hat {score} Karma.",
};
const NONE: Text = Text {
    key: "none",
    en: "{nick} has no karma yet.",
    de: "{nick} hat noch kein Karma.",
};
const NEW_SCORE: Text = Text {
    key: "new_score",
    en: "{nick} now has {score} karma.",
    de: "{nick} hat jetzt {score} Karma.",
};
const SELF: Text = Text {
    key: "self",
    en: "{nick}: You cannot praise yourself.",
    de: "{nick}: Eigenlob zählt nicht.",
};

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

fn parse_votes(text: &str) -> Vec<Vote> {
    text.split_whitespace()
        .filter_map(|token| {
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
        })
        .take(3)
        .collect()
}

/// Stored as `"<points>|<name to show>"`.
fn read(key: &str) -> Option<(i64, String)> {
    let raw = fx::kv_get_string(&format!("k:{key}"))?;
    let (score, name) = raw.split_once('|')?;
    Some((score.parse().ok()?, name.to_owned()))
}

fn index() -> Vec<String> {
    let list = fx::kv_get_string(INDEX).unwrap_or_default();
    let keys = list.split(',').filter(|s| !s.is_empty());
    keys.map(str::to_owned).collect()
}

fn write(key: &str, score: i64, name: &str) {
    let mut idx = index();
    if !idx.iter().any(|k| k == key) {
        if idx.len() >= MAX_ENTRIES {
            // The one closest to zero makes room.
            if let Some((pos, _)) = idx
                .iter()
                .enumerate()
                .min_by_key(|(_, k)| read(k).map_or(0, |(s, _)| s.abs()))
            {
                let old = idx.remove(pos);
                fx::kv_delete(&format!("k:{old}"));
            }
        }
        idx.push(key.to_owned());
        fx::kv_set(INDEX, idx.join(","));
    }
    fx::kv_set(&format!("k:{key}"), format!("{score}|{name}"));
}

/// Key and name of a nick: its account if it is logged in.
fn identity(nick: &str) -> (String, String) {
    match fx::user_info(nick).as_ref().and_then(account_of) {
        Some(account) => (format!("a.{}", fold(&account)), account),
        None => (format!("n.{}", fold(nick)), nick.to_owned()),
    }
}

fn top() -> String {
    let mut rows: Vec<(i64, String)> = index().iter().filter_map(|k| read(k)).collect();
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    if rows.is_empty() {
        return NOBODY.get();
    }
    let list: Vec<String> = rows
        .iter()
        .take(5)
        .map(|(s, n)| format!("{n} ({s:+})"))
        .collect();
    TOP.fill(&[("list", &list.join(", "))])
}

/// The answer to `!karma <argument>`, if it is one.
fn asked(source: &str, argument: &str) -> Option<String> {
    if argument.eq_ignore_ascii_case("top") {
        return Some(top());
    }
    let who = if argument.is_empty() {
        source
    } else {
        argument
    };
    if !is_nick(who) {
        return None;
    }
    let (key, name) = identity(who);
    Some(match read(&key) {
        Some((score, name)) => SCORE.fill(&[("nick", &name), ("score", &format!("{score:+}"))]),
        None => NONE.fill(&[("nick", &name)]),
    })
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
    if source.is_empty() || !channel.starts_with('#') {
        return;
    }
    if let Some(rest) = text.strip_prefix("!karma") {
        if (rest.is_empty() || rest.starts_with(' '))
            && let Some(reply) = asked(source, rest.trim())
        {
            answer(channel, &reply);
        }
        return;
    }

    let votes = parse_votes(text);
    if votes.is_empty() {
        return;
    }
    let members = fx::channel_members(channel).unwrap_or_default();
    let present = |nick: &str| members.iter().any(|m| fold(m) == fold(nick));
    let (giver, _) = identity(source);
    let mut replies = Vec::new();
    // Nobody of that name here: probably `c++` or the like.
    for vote in votes.iter().filter(|v| present(&v.nick)) {
        let (key, name) = identity(&vote.nick);
        if key == giver {
            replies.push(SELF.fill(&[("nick", source)]));
        } else if may_vote(&giver, &key) {
            let score = read(&key).map_or(0, |(s, _)| s) + vote.delta;
            write(&key, score, &name);
            let score = format!("{score:+}");
            replies.push(NEW_SCORE.fill(&[("nick", &name), ("score", &score)]));
        } // else: too early. Saying so would only add noise.
    }
    if !replies.is_empty() {
        answer(channel, &replies.join(" "));
    }
});

fx::hook!(ferrix_on_timer, |_ev| send_answers());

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
    fn a_second_vote_has_to_wait() {
        assert!(may_vote("a.ada", "a.bob"));
        assert!(!may_vote("a.ada", "a.bob"));
        assert!(may_vote("a.ada", "a.cy"));
        assert!(may_vote("a.bob", "a.ada"));
    }
}
