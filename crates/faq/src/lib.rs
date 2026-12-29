//! **45-faq**: short answers to what is asked again and again.
//!
//!   • `!faq rules`, or just `!rules`, shows the text for `rules`; `!faq` lists
//!     what there is. With a bot also as `/faq`, for the caller alone if they
//!     like.
//!   • `!faq set rules Be kind.` and `!faq del rules` change it, for IRC
//!     operators and the accounts in `editors`. With a bot also as `/faq-set`
//!     and `/faq-del`.
//!
//! The same text comes only once in `cooldown_secs` per channel. There are at
//! most [`MAX_TOPICS`] texts of [`MAX_TEXT`] characters, for all channels
//! together.
//!
//! Settings: `channels` (empty: all), `editors`, `shortcuts`, `cooldown_secs`,
//! `language`, `text_*`. Grants: `send_message`, `bot`. Needs `[plugins]
//! tick_secs = 1` to answer.

use std::cell::RefCell;
use std::collections::HashMap;

use ferrixd_plugin as fx;
use plugin_common::bot::{Call, Command, Opt, Place, Who, Words};
use plugin_common::{
    answer, command, config_list, config_num, fold, in_channels, is_bot, is_staff, send_answers,
    stored, texts,
};

texts! {
    LIST "list" "I know about: {topics}. Ask with !faq <topic>." "Ich weiß etwas über: {topics}. Frage mit !faq <Thema>."
    EMPTY "empty" "There are no texts yet." "Es gibt noch keine Texte."
    UNKNOWN "unknown" "I know nothing about {topic}." "Über {topic} weiß ich nichts."
    SAVED "saved" "Saved: {topic}." "Gespeichert: {topic}."
    DELETED "deleted" "Deleted: {topic}." "Gelöscht: {topic}."
    DENIED "denied" "Only editors can change the texts." "Nur Redakteure können die Texte ändern."
    INVALID "invalid" "A topic has up to 24 letters, digits and hyphens, a text up to 350 characters." "Ein Thema hat bis zu 24 Buchstaben, Ziffern und Bindestriche, ein Text bis zu 350 Zeichen."
    FULL "full" "There is no room for more texts." "Es ist kein Platz für weitere Texte."
}

const TOPIC: Opt = Opt {
    name: "topic",
    kind: "string",
    required: true,
    about: Words {
        en: "One word",
        de: "Ein Wort",
    },
};

const COMMANDS: &[Command] = &[
    Command {
        name: "faq",
        about: Words {
            en: "Show a text, or which ones there are",
            de: "Zeigt einen Text oder welche es gibt",
        },
        place: Place::Anywhere,
        who: Who::Anybody,
        options: &[Opt {
            required: false,
            about: Words {
                en: "About what? Without it, the list",
                de: "Worüber? Ohne Angabe die Liste",
            },
            ..TOPIC
        }],
    },
    Command {
        name: "faq-set",
        about: Words {
            en: "Save a text (editors only)",
            de: "Speichert einen Text (nur Redakteure)",
        },
        place: Place::Alone,
        who: Who::Account,
        options: &[
            TOPIC,
            Opt {
                name: "text",
                kind: "string",
                required: true,
                about: Words {
                    en: "What to answer",
                    de: "Die Antwort",
                },
            },
        ],
    },
    Command {
        name: "faq-del",
        about: Words {
            en: "Delete a text (editors only)",
            de: "Löscht einen Text (nur Redakteure)",
        },
        place: Place::Alone,
        who: Who::Account,
        options: &[TOPIC],
    },
];

const MAX_TOPICS: usize = 100;
const MAX_TEXT: usize = 350;
const INDEX: &str = "idx";
/// What `!faq` itself understands, so no topics.
const RESERVED: [&str; 2] = ["set", "del"];

thread_local! {
    /// When each text was last shown in each channel.
    static SHOWN: RefCell<HashMap<(String, String), i64>> = RefCell::new(HashMap::new());
}

/// The topics, in the order of the alphabet.
fn topics() -> Vec<String> {
    let list = stored(INDEX).unwrap_or_default();
    let topics = list.split(',').filter(|s| !s.is_empty());
    topics.map(str::to_owned).collect()
}

/// A topic as it is stored, if it can be one.
fn topic(text: &str) -> Option<String> {
    let topic = text.trim().trim_start_matches('!').to_lowercase();
    let valid = (1..=24).contains(&topic.chars().count())
        && topic.chars().all(|c| c.is_alphanumeric() || c == '-')
        && !RESERVED.contains(&topic.as_str());
    valid.then_some(topic)
}

fn read(topic: &str) -> Option<String> {
    stored(&format!("t:{topic}"))
}

fn set(name: &str, text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    let text = text.trim();
    let fits = !text.is_empty() && text.chars().count() <= MAX_TEXT;
    let Some(topic) = topic(name).filter(|_| fits) else {
        return INVALID.get();
    };
    let mut all = topics();
    if let Err(at) = all.binary_search(&topic) {
        all.insert(at, topic.clone());
    }
    if all.len() > MAX_TOPICS || !fx::kv_set(&format!("t:{topic}"), text) {
        return FULL.get();
    }
    fx::kv_set(INDEX, all.join(","));
    SAVED.fill(&[("topic", &topic)])
}

fn delete(name: &str) -> String {
    let topic = topic(name).unwrap_or_else(|| name.to_owned());
    let mut all = topics();
    let Ok(at) = all.binary_search(&topic) else {
        return UNKNOWN.fill(&[("topic", &topic)]);
    };
    all.remove(at);
    fx::kv_set(INDEX, all.join(","));
    fx::kv_delete(&format!("t:{topic}"));
    DELETED.fill(&[("topic", &topic)])
}

fn list() -> String {
    let all = topics();
    if all.is_empty() {
        return EMPTY.get();
    }
    // One message is all there is room for.
    let mut shown = String::new();
    for topic in &all {
        if shown.len() + topic.len() > 280 {
            shown.push_str(", …");
            break;
        }
        if !shown.is_empty() {
            shown.push_str(", ");
        }
        shown.push_str(topic);
    }
    LIST.fill(&[("topics", &shown)])
}

fn show(name: &str) -> String {
    if name.is_empty() {
        return list();
    }
    let known = topic(name).and_then(|t| read(&t));
    known.unwrap_or_else(|| UNKNOWN.fill(&[("topic", name)]))
}

/// What counts as the same answer: a topic, the list (empty), or `?` for all
/// that there is no topic for.
fn same(name: &str, known: impl Fn(&str) -> bool) -> String {
    if name.is_empty() {
        return String::new();
    }
    topic(name)
        .filter(|t| known(t))
        .unwrap_or_else(|| "?".to_owned())
}

/// Whether a text may come again in a channel.
fn may_show(channel: &str, name: &str) -> bool {
    let cooldown = config_num("cooldown_secs", 10).clamp(0, 3_600) * 1000;
    let now = fx::now_ms();
    SHOWN.with_borrow_mut(|shown| {
        shown.retain(|_, at| now - *at < cooldown);
        let key = (fold(channel), same(name, |t| read(t).is_some()));
        if shown.contains_key(&key) {
            return false;
        }
        shown.insert(key, now);
        true
    })
}

/// What a message asks for.
#[derive(Debug, PartialEq, Eq)]
enum Request<'a> {
    Show(&'a str),
    Set(&'a str, &'a str),
    Delete(&'a str),
    /// `!rules`: maybe a topic, maybe the command of another plugin.
    Shortcut(&'a str),
}

fn request(text: &str) -> Option<Request<'_>> {
    let word = |text| str::split_once(text, char::is_whitespace);
    if let Some(rest) = command(text, "!faq") {
        let (first, more) = word(rest).unwrap_or((rest, ""));
        let more = more.trim();
        return Some(match first.to_ascii_lowercase().as_str() {
            "set" => {
                let (name, text) = word(more).unwrap_or((more, ""));
                Request::Set(name, text)
            }
            "del" => Request::Delete(more),
            _ => Request::Show(first),
        });
    }
    let name = text.trim().strip_prefix('!')?;
    (!name.is_empty() && !name.contains(char::is_whitespace)).then_some(Request::Shortcut(name))
}

fx::hook!(ferrix_on_message_v2, |ev| {
    let (source, channel) = (ev.str("source"), ev.str("target"));
    if !channel.starts_with('#') || !in_channels(channel) {
        return;
    }
    let Some(request) = request(ev.str("text")) else {
        return;
    };
    if is_bot(source) {
        return;
    }
    let reply = match request {
        Request::Set(..) | Request::Delete(_) if !is_staff(source, "editors") => DENIED.get(),
        Request::Set(name, text) => set(name, text),
        Request::Delete(name) => delete(name),
        Request::Show(name) => {
            if !may_show(channel, name) {
                return;
            }
            show(name)
        }
        Request::Shortcut(name) => {
            let known = topic(name).and_then(|t| read(&t));
            let Some(text) = known.filter(|_| fx::config_or("shortcuts", "yes").trim() != "no")
            else {
                return;
            };
            if !may_show(channel, name) {
                return;
            }
            text
        }
    };
    answer(channel, &reply);
});

fx::hook!(ferrix_on_bot_command, |ev| {
    let call = Call::read(ev);
    let name = call.text("topic");
    let editor = || {
        let listed = |a: &str| config_list("editors").contains(&fold(a));
        call.account.is_some_and(listed) || is_staff(call.source, "editors")
    };
    if call.public
        && !call
            .channel
            .is_some_and(|c| in_channels(c) && may_show(c, name))
    {
        return;
    }
    call.answer(&match call.command {
        "faq" => show(name),
        _ if !editor() => DENIED.get(),
        "faq-set" => set(name, call.text("text")),
        _ => delete(name),
    });
});

plugin_common::bot_plugin!(COMMANDS);

fx::hook!(ferrix_on_timer, |_ev| {
    send_answers();
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests() {
        for (text, expected) in [
            ("!faq", Some(Request::Show(""))),
            ("!FAQ rules please", Some(Request::Show("rules"))),
            (
                "!faq set rules  Be kind. Always.",
                Some(Request::Set("rules", " Be kind. Always.")),
            ),
            ("!faq set", Some(Request::Set("", ""))),
            ("!faq del rules", Some(Request::Delete("rules"))),
            ("!rules", Some(Request::Shortcut("rules"))),
            ("!seen ada", None),
            ("!", None),
            ("hello!", None),
        ] {
            assert_eq!(request(text), expected, "{text}");
        }
    }

    #[test]
    fn topics_are_single_words() {
        assert_eq!(
            topic("!Regeln-Übersicht").as_deref(),
            Some("regeln-übersicht")
        );
        for bad in ["", "a b", "a,b", "a:b", "set", &"x".repeat(25)] {
            assert_eq!(topic(bad), None, "{bad}");
        }
        assert_eq!(set("rules", &"x".repeat(MAX_TEXT + 1)), INVALID.get());
        assert_eq!(set("rules", " \u{2} "), INVALID.get());
        assert_eq!(set("rules", "Be kind."), "Saved: rules.");
    }

    #[test]
    fn a_text_comes_once_in_a_while() {
        assert!(may_show("#a", "rules"));
        assert!(!may_show("#A", "Rules"));
        assert!(may_show("#b", "rules"));
        assert!(may_show("#a", ""));

        let known = |topic: &str| topic == "rules";
        for name in ["rules", "!Rules", "!!rules"] {
            assert_eq!(same(name, known), "rules");
        }
        // Else everybody could fill the memory with what does not exist.
        for name in ["other", "a:b", "set"] {
            assert_eq!(same(name, known), "?");
        }
        assert_eq!(same("", known), "");
    }
}
