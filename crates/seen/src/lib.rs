//! **50-seen**: `!seen <nick>` says when somebody was last there.
//!
//! For each nick only **time, kind and channel** are stored, never what was
//! said. Channels with `+s` or `+p` are neither stored nor named in answers.
//! Those in `hide_channels` and those that no longer exist are not named
//! either. At most [`MAX_ENTRIES`] nicks are kept; those that were silent
//! the longest make room, and with `forget_days` all that are older. Messages
//! alone are written once per minute and nick at most.
//!
//! **Who does not want this** says `!seen off`: what is stored about the nick
//! is deleted, nothing new is stored, and nobody gets an answer about it.
//! `!seen on` takes that back. With a bot there are `/seen` and
//! `/seen-privacy`, which others need not see.
//!
//! Settings: `hide_channels`, `forget_days`, `language`, `text_*`. Grants:
//! `send_message`, `bot`. Needs `[plugins] tick_secs = 1` to answer.

use std::cell::RefCell;
use std::collections::HashMap;

use ferrixd_plugin as fx;
use plugin_common::bot::{Call, Command, Opt, Place, Who, Words};
use plugin_common::{
    Text, account_of, answer, channel_is_public, command, config_list, config_num, fold, is_bot,
    is_nick, send_answers, stored, texts,
};

const COMMANDS: &[Command] = &[
    Command {
        name: "seen",
        about: Words {
            en: "Tell when somebody was last here",
            de: "Sagt, wann jemand zuletzt hier war",
        },
        place: Place::Anywhere,
        who: Who::Anybody,
        options: &[Opt {
            name: "nick",
            kind: "user",
            required: true,
            about: Words {
                en: "Who?",
                de: "Wer?",
            },
        }],
    },
    Command {
        name: "seen-privacy",
        about: Words {
            en: "Choose whether others can ask when you were here",
            de: "Legt fest, ob andere fragen können, wann du hier warst",
        },
        place: Place::Alone,
        who: Who::Anybody,
        options: &[Opt {
            name: "hidden",
            kind: "bool",
            required: true,
            about: Words {
                en: "Yes: delete what is stored and store nothing more",
                de: "Ja: Gespeichertes löschen und nichts mehr speichern",
            },
        }],
    },
];

const MAX_ENTRIES: usize = 200;
const INDEX: &str = "idx";
const PERSIST_EVERY_MS: i64 = 60_000;
/// Who does not want to be seen: `nick:account`, separated by commas.
const HIDDEN: &str = "off";
/// As many as surely fit into one stored value of 8 KiB.
const MAX_HIDDEN: usize = 100;

texts! {
    SELF "self" "{nick}: You are here. Quite sure." "{nick}: Du bist hier. Ganz sicher."
    ONLINE "online" "{nick} is online." "{nick} ist gerade online."
    AWAY "away" "{nick} is online, but away." "{nick} ist online, aber abwesend."
    HIDES "hidden" "{nick} does not want to be looked up." "{nick} möchte nicht nachgeschlagen werden."
    NOW_HIDDEN "now_hidden" "{nick}: I deleted what I knew about you and store nothing more. !seen on takes that back." "{nick}: Ich habe alles über dich gelöscht und merke mir nichts mehr. !seen on macht das rückgängig."
    NOW_SHOWN "now_shown" "{nick}: Others can ask about you again." "{nick}: Andere können wieder nach dir fragen."
    NOT_YOURS "not_yours" "{nick}: Somebody with an account hid this nick. Log in to that account first." "{nick}: Diesen Nick hat jemand mit einem Konto verborgen. Melde dich zuerst dort an."
    FULL "full" "{nick}: That is not possible at the moment. Please ask the staff." "{nick}: Das geht gerade nicht. Bitte wende dich an die Betreiber."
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
    /// `msg`, `join`, `part`, `quit`, `nick`, `renamed` or `there`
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
    let list = stored(INDEX).unwrap_or_default();
    let keys = list.split(',').filter(|s| !s.is_empty());
    keys.map(str::to_owned).collect()
}

// ------------------------------------------------------ who wants to hide

/// The account that hid each nick, empty for people without one.
fn hidden() -> Vec<(String, String)> {
    let list = stored(HIDDEN).unwrap_or_default();
    list.split(',')
        .filter_map(|entry| entry.split_once(':'))
        .map(|(nick, account)| (nick.to_owned(), account.to_owned()))
        .collect()
}

fn is_hidden(nick: &str) -> bool {
    // This runs for every message: no list of texts just to look into it.
    let key = fold(nick);
    let list = stored(HIDDEN).unwrap_or_default();
    list.split(',')
        .any(|entry| entry.split_once(':').is_some_and(|(nick, _)| nick == key))
}

/// Hide a nick or show it again. An account's choice for a nick stands until
/// the same account changes it: the nick can be somebody else's tomorrow.
fn choose(list: &mut Vec<(String, String)>, nick: &str, account: &str, hide: bool) -> Text {
    let (nick, account) = (fold(nick), fold(account));
    let old = list.iter().position(|(n, _)| *n == nick);
    match old {
        Some(at) if !list[at].1.is_empty() && list[at].1 != account => return NOT_YOURS,
        Some(at) => {
            list.remove(at);
        }
        None => {}
    }
    if !hide {
        return NOW_SHOWN;
    }
    if list.len() >= MAX_HIDDEN {
        return FULL;
    }
    list.push((nick, account));
    NOW_HIDDEN
}

fn set_hidden(nick: &str, account: &str, hide: bool) -> String {
    let mut list = hidden();
    let said = choose(&mut list, nick, account, hide);
    let list: Vec<String> = list.iter().map(|(n, a)| format!("{n}:{a}")).collect();
    let stored = fx::kv_set(HIDDEN, list.join(","));
    if is_hidden(nick) {
        forget_all(nick);
    }
    let said = if stored { said } else { FULL };
    said.fill(&[("nick", nick)])
}

/// Whether a sighting of somebody else tells another nick of `key`.
fn names(s: &Sighting, key: &str) -> bool {
    matches!(s.kind.as_str(), "nick" | "renamed") && fold(&s.detail) == key
}

/// The sighting without the other nick: "was there".
fn anonymous(s: Sighting) -> Sighting {
    Sighting {
        kind: "there".to_owned(),
        detail: String::new(),
        ..s
    }
}

/// Forget somebody who hides, also where others are said to have changed to
/// this nick or from it.
fn forget_all(nick: &str) {
    let hides = fold(nick);
    forget(&hides);
    for key in index() {
        if let Some(s) = read(&key).filter(|s| names(s, &hides)) {
            fx::kv_set(&format!("s:{key}"), anonymous(s).encode());
        }
    }
}

fn forget(key: &str) {
    let mut idx = index();
    idx.retain(|k| k != key);
    fx::kv_set(INDEX, idx.join(","));
    fx::kv_delete(&format!("s:{key}"));
}

/// The oldest time that still counts (`forget_days`).
fn horizon(now: i64) -> i64 {
    match config_num("forget_days", 0).clamp(0, 36_500) {
        0 => i64::MIN,
        days => now - days * 86_400_000,
    }
}

fn read(key: &str) -> Option<Sighting> {
    Sighting::decode(&stored(&format!("s:{key}"))?)
}

/// Delete what is too old. The oldest are at the end of the index; a few at a
/// time are enough, as this runs with every timer tick.
fn expire() {
    let horizon = horizon(fx::now_ms());
    if horizon == i64::MIN {
        return;
    }
    for _ in 0..5 {
        match index().pop() {
            Some(last) if read(&last).is_none_or(|s| s.at < horizon) => forget(&last),
            _ => return,
        }
    }
}

// ------------------------------------------------------------- what is seen

fn record(nick: &str, kind: &str, detail: &str) {
    if nick.is_empty() || is_hidden(nick) {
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
    let before = stored(INDEX).unwrap_or_default();
    if before.split(',').next() != Some(&key) {
        let others = before.split(',').filter(|k| !k.is_empty() && *k != key);
        let mut idx = key.clone();
        for (i, other) in others.enumerate() {
            if i + 1 < MAX_ENTRIES {
                idx.push(',');
                idx.push_str(other);
            } else {
                fx::kv_delete(&format!("s:{other}"));
            }
        }
        fx::kv_set(INDEX, idx);
    }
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
    if is_hidden(query) {
        return HIDES.fill(&[("nick", query)]);
    }
    if let Some(info) = fx::user_info(query) {
        let nick = info.opt_str("nick").unwrap_or(query);
        let away = info.get("away").as_bool() == Some(true);
        let text = if away { AWAY } else { ONLINE };
        return text.fill(&[("nick", nick)]);
    }
    let now = fx::now_ms();
    match read(&fold(query)) {
        Some(sighting) if sighting.at >= horizon(now) => describe(&sighting, now, may_name),
        _ => NEVER.fill(&[("nick", query)]),
    }
}

fx::hook!(ferrix_on_message_v2, |ev| {
    let (source, channel) = (ev.str("source"), ev.str("target"));
    if !channel.starts_with('#') {
        return;
    }
    if let Some(rest) = command(ev.str("text"), "!seen")
        && !is_bot(source)
    {
        let query = rest.split_whitespace().next().unwrap_or("");
        let hide = match query.to_ascii_lowercase().as_str() {
            "off" => Some(true),
            "on" => Some(false),
            _ => None,
        };
        if let Some(hide) = hide {
            let account = fx::user_info(source).as_ref().and_then(account_of);
            let account = account.unwrap_or_default();
            answer(channel, &set_hidden(source, &account, hide));
        } else if is_nick(query) {
            answer(channel, &reply(source, query));
        }
    }
    record_in(source, "msg", channel);
});

fx::hook!(ferrix_on_bot_command, |ev| {
    let call = Call::read(ev);
    call.answer(&if call.command == "seen-privacy" {
        let account = call.account.unwrap_or_default();
        set_hidden(call.source, account, call.flag("hidden"))
    } else {
        reply(call.source, call.text("nick"))
    });
});

plugin_common::bot_plugin!(COMMANDS);

fx::hook!(ferrix_on_timer, |_ev| {
    send_answers();
    expire();
});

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
    // Each names the other one: nobody who hides is to be found that way.
    if !is_hidden(old) && !is_hidden(new) {
        record(old, "nick", new);
        record(new, "renamed", old);
    }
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
    fn who_hides_is_not_named_elsewhere() {
        for kind in ["nick", "renamed"] {
            let s = sighting(kind, "Ada");
            assert!(names(&s, "ada"));
            assert!(!names(&s, "a|b"));
            let said = describe(&anonymous(s), 0, |_| true);
            assert_eq!(said, "A|b was last seen just now: was there.");
        }
        assert!(!names(&sighting("msg", "#ada"), "#ada"));
    }

    #[test]
    fn a_choice_belongs_to_the_account() {
        let mut list = Vec::new();
        assert_eq!(choose(&mut list, "Ada", "ada", true).key, "now_hidden");
        // Somebody else has the nick now.
        for account in ["", "bob"] {
            assert_eq!(choose(&mut list, "ada", account, false).key, "not_yours");
        }
        assert_eq!(list.len(), 1);
        assert_eq!(choose(&mut list, "ADA", "Ada", false).key, "now_shown");
        assert!(list.is_empty());

        // Twice is once, and an account can take over what a guest said.
        for account in ["", "", "cy"] {
            assert_eq!(choose(&mut list, "cy", account, true).key, "now_hidden");
        }
        assert_eq!(list, [("cy".to_owned(), "cy".to_owned())]);

        list = vec![(String::new(), String::new()); MAX_HIDDEN];
        assert_eq!(choose(&mut list, "ada", "", true).key, "full");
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
