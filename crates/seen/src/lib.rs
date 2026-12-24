//! **50-seen**: `!seen <nick>` says when somebody was last there.
//!
//! For each nick only **time, kind and channel** are stored, never what was
//! said. Channels with `+s` or `+p` are neither stored nor named in answers.
//! Those in `hide_channels` and those that no longer exist are not named
//! either. At most [`MAX_ENTRIES`] nicks are kept; those that were silent
//! the longest make room. Messages alone are written once per minute and nick
//! at most.
//!
//! Settings: `hide_channels`, `language`, `text_*`. Grants: `send_message`.
//! Needs `[plugins] tick_secs = 1` to answer.

use std::cell::RefCell;
use std::collections::HashMap;

use ferrixd_plugin as fx;
use plugin_common::{Text, answer, channel_is_public, config_list, fold, is_nick, send_answers};

const MAX_ENTRIES: usize = 200;
const INDEX: &str = "idx";
const PERSIST_EVERY_MS: i64 = 60_000;

macro_rules! texts {
    ($($name:ident $key:literal $en:literal $de:literal)*) => {
        $(const $name: Text = Text { key: $key, en: $en, de: $de };)*
    };
}

texts! {
    SELF "self" "{nick}: You are here. Quite sure." "{nick}: Du bist hier. Ganz sicher."
    ONLINE "online" "{nick} is online." "{nick} ist gerade online."
    AWAY "away" "{nick} is online, but away." "{nick} ist online, aber abwesend."
    NEVER "never" "I have not seen {nick} here yet." "{nick} habe ich hier noch nicht gesehen."
    LAST "last" "{nick} was last seen {ago}: {what}." "{nick} wurde zuletzt {ago} gesehen: {what}."
    WROTE "wrote" "wrote in {channel}" "hat in {channel} geschrieben"
    WROTE_PRIVATE "wrote_private" "wrote in a private channel" "hat in einem privaten Kanal geschrieben"
    JOINED "joined" "joined {channel}" "hat {channel} betreten"
    JOINED_PRIVATE "joined_private" "joined a private channel" "hat einen privaten Kanal betreten"
    LEFT "left" "left {channel}" "hat {channel} verlassen"
    LEFT_PRIVATE "left_private" "left a private channel" "hat einen privaten Kanal verlassen"
    QUIT "quit" "left the network" "hat das Netz verlassen"
    RENAMED "renamed" "changed the nick to {other}" "hat den Nick zu {other} gewechselt"
    CAME_AS "came_as" "came as {nick} (before: {other})" "kam als {nick} (vorher {other})"
    THERE "there" "was there" "war da"
    AGO_NOW "ago_now" "just now" "gerade eben"
    AGO_MINUTES "ago_minutes" "{m} min ago" "vor {m} Min."
    AGO_HOURS "ago_hours" "{h} h {m} min ago" "vor {h} Std. {m} Min."
    AGO_DAY "ago_day" "1 day {h} h ago" "vor 1 Tag {h} Std."
    AGO_DAYS "ago_days" "{d} days ago" "vor {d} Tagen"
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Sighting {
    nick: String,
    at: i64,
    /// `msg`, `join`, `part`, `quit`, `nick` or `renamed`
    kind: String,
    /// The channel (empty if it was not public), or the other nick for `nick`
    /// and `renamed`.
    detail: String,
}

impl Sighting {
    fn encode(&self) -> String {
        format!("{}|{}|{}|{}", self.at, self.kind, self.detail, self.nick)
    }

    fn decode(raw: &str) -> Option<Self> {
        let mut parts = raw.splitn(4, '|');
        Some(Self {
            at: parts.next()?.parse().ok()?,
            kind: parts.next()?.to_owned(),
            detail: parts.next()?.to_owned(),
            nick: parts.next()?.to_owned(),
        })
    }
}

thread_local! {
    /// When and where each nick was last stored, to write less often.
    static PERSISTED: RefCell<HashMap<String, (i64, String)>> = RefCell::new(HashMap::new());
}

fn index() -> Vec<String> {
    let list = fx::kv_get_string(INDEX).unwrap_or_default();
    let keys = list.split(',').filter(|s| !s.is_empty());
    keys.map(str::to_owned).collect()
}

fn record(nick: &str, kind: &str, detail: &str) {
    if nick.is_empty() {
        return;
    }
    let key = fold(nick);
    let now = fx::now_ms();
    // Coming and going is always stored, messages only now and then.
    let skip = kind == "msg"
        && PERSISTED.with_borrow(|p| {
            p.get(&key)
                .is_some_and(|(at, d)| now - at < PERSIST_EVERY_MS && d == detail)
        });
    if skip {
        return;
    }
    PERSISTED.with_borrow_mut(|p| {
        if p.len() > 2 * MAX_ENTRIES {
            p.clear();
        }
        p.insert(key.clone(), (now, detail.to_owned()));
    });

    let sighting = Sighting {
        nick: nick.to_owned(),
        at: now,
        kind: kind.to_owned(),
        detail: detail.to_owned(),
    };
    // The last one seen comes first.
    let mut idx = index();
    idx.retain(|k| k != &key);
    idx.insert(0, key.clone());
    while idx.len() > MAX_ENTRIES {
        if let Some(old) = idx.pop() {
            fx::kv_delete(&format!("s:{old}"));
        }
    }
    fx::kv_set(INDEX, idx.join(","));
    fx::kv_set(&format!("s:{key}"), sighting.encode());
}

/// Record something in a channel, without its name if that is not public.
fn record_in(nick: &str, kind: &str, channel: &str) {
    // One that does not exist yet is about to be created by a join.
    let public = channel_is_public(channel) != Some(false);
    record(nick, kind, if public { channel } else { "" });
}

/// Whether answers may name the channel. One that is gone may have been
/// secret at the end.
fn may_name(channel: &str) -> bool {
    !config_list("hide_channels").contains(&fold(channel))
        && channel_is_public(channel) == Some(true)
}

fn ago(ms: i64) -> String {
    let mins = (ms / 60_000).max(0);
    let (hours, days) = (mins / 60, mins / 1440);
    match (days, hours, mins) {
        (_, _, 0) => AGO_NOW.get(),
        (_, 0, m) => AGO_MINUTES.fill(&[("m", &m.to_string())]),
        (0, h, m) => AGO_HOURS.fill(&[("h", &h.to_string()), ("m", &(m % 60).to_string())]),
        (1, h, _) => AGO_DAY.fill(&[("h", &(h - 24).to_string())]),
        (d, _, _) => AGO_DAYS.fill(&[("d", &d.to_string())]),
    }
}

fn describe(s: &Sighting, now: i64, may_name: impl Fn(&str) -> bool) -> String {
    let at_channel = |open: Text, private: Text| {
        if !s.detail.is_empty() && may_name(&s.detail) {
            open.fill(&[("channel", &s.detail)])
        } else {
            private.get()
        }
    };
    let names = [("nick", s.nick.as_str()), ("other", s.detail.as_str())];
    let what = match s.kind.as_str() {
        "msg" => at_channel(WROTE, WROTE_PRIVATE),
        "join" => at_channel(JOINED, JOINED_PRIVATE),
        "part" => at_channel(LEFT, LEFT_PRIVATE),
        "quit" => QUIT.get(),
        "nick" => RENAMED.fill(&names),
        "renamed" => CAME_AS.fill(&names),
        _ => THERE.get(),
    };
    LAST.fill(&[
        ("nick", &s.nick),
        ("ago", &ago(now - s.at)),
        ("what", &what),
    ])
}

fn reply(source: &str, query: &str) -> String {
    if fold(query) == fold(source) {
        return SELF.fill(&[("nick", source)]);
    }
    if let Some(info) = fx::user_info(query) {
        let nick = info.opt_str("nick").unwrap_or(query);
        let away = info.get("away").as_bool() == Some(true);
        let text = if away { AWAY } else { ONLINE };
        return text.fill(&[("nick", nick)]);
    }
    let stored = fx::kv_get_string(&format!("s:{}", fold(query)));
    match stored.as_deref().and_then(Sighting::decode) {
        Some(sighting) => describe(&sighting, fx::now_ms(), may_name),
        None => NEVER.fill(&[("nick", query)]),
    }
}

fx::hook!(ferrix_on_message_v2, |ev| {
    let (source, channel) = (ev.str("source"), ev.str("target"));
    if !channel.starts_with('#') {
        return;
    }
    if let Some(rest) = ev.str("text").trim().strip_prefix("!seen ") {
        let query = rest.split_whitespace().next().unwrap_or("");
        if is_nick(query) {
            answer(channel, &reply(source, query));
        }
    }
    record_in(source, "msg", channel);
});

fx::hook!(ferrix_on_timer, |_ev| send_answers());

fx::hook!(ferrix_on_join, |ev| record_in(
    ev.str("nick"),
    "join",
    ev.str("channel")
));

fx::hook!(ferrix_on_part, |ev| record_in(
    ev.str("nick"),
    "part",
    ev.str("channel")
));

fx::hook!(ferrix_on_quit, |ev| record(ev.str("nick"), "quit", ""));

fx::hook!(ferrix_on_nick, |ev| {
    let (old, new) = (ev.str("old"), ev.str("new"));
    record(old, "nick", new);
    record(new, "renamed", old);
});

#[cfg(test)]
mod tests {
    use super::*;

    fn sighting(kind: &str, detail: &str) -> Sighting {
        Sighting {
            nick: "A|b".into(),
            at: 0,
            kind: kind.into(),
            detail: detail.into(),
        }
    }

    #[test]
    fn roundtrip() {
        let s = sighting("msg", "#tech");
        assert_eq!(Sighting::decode(&s.encode()), Some(s));
    }

    #[test]
    fn answers() {
        const HOUR: i64 = 3_600_000;
        for (kind, detail, expected) in [
            (
                "quit",
                "",
                "A|b was last seen 2 h 0 min ago: left the network.",
            ),
            ("msg", "#x", "A|b was last seen 2 h 0 min ago: wrote in #x."),
            (
                "nick",
                "Cy",
                "A|b was last seen 2 h 0 min ago: changed the nick to Cy.",
            ),
        ] {
            let s = sighting(kind, detail);
            assert_eq!(describe(&s, 2 * HOUR, |_| true), expected);
        }
    }

    #[test]
    fn only_public_channels_are_named() {
        let private = "A|b was last seen just now: wrote in a private channel.";
        assert_eq!(describe(&sighting("msg", "#x"), 0, |_| false), private);
        // Not public when it was stored, whatever it is now.
        assert_eq!(describe(&sighting("msg", ""), 0, |_| true), private);
        // Without a server there are no channels: `#x` is one that is gone.
        assert_eq!(describe(&sighting("msg", "#x"), 0, may_name), private);
    }

    #[test]
    fn times() {
        for (ms, expected) in [
            (-5, "just now"),
            (5_000, "just now"),
            (5 * 60_000, "5 min ago"),
            (3_720_000, "1 h 2 min ago"),
            (25 * 3_600_000, "1 day 1 h ago"),
            (3 * 86_400_000, "3 days ago"),
        ] {
            assert_eq!(ago(ms), expected);
        }
    }
}
