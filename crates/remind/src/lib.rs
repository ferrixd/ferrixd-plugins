//! **47-remind**: `!remind 20m the pizza` reminds you in twenty minutes.
//!
//!   • `!remind <time> <text>`: a reminder in the same channel. A time is
//!     `45s`, `20m`, `1h30m` or `2d`; a number alone means minutes.
//!   • `!remind list` and `!remind cancel <number>`, for one's own.
//!   • With a bot, `/remind`, `/reminders` and `/remind-cancel` do the same in
//!     private: nobody else sees the reminder, now or later.
//!
//! A private reminder comes when its owner is online, if need be after the
//! next login, and is dropped a week later. Those of people without an account
//! are for the nick and end when they leave: the next one with that nick may
//! be somebody else. They are only for people of this server.
//!
//! Everybody can have `max_each` reminders for up to `max_days`; there are at
//! most [`MAX_ALL`]. They survive a restart.
//!
//! Settings: `channels` (empty: all), `max_each`, `max_days`, `language`,
//! `text_*`. Grants: `send_message`, `bot`. Needs `[plugins] tick_secs = 1`.

use std::cell::RefCell;

use ferrixd_plugin as fx;
use plugin_common::bot::{self, Call, Command, Opt, Place, Who, Words};
use plugin_common::{
    ACTIONS_PER_CALL, account_of, answer, command, config_num, fold, in_channels, is_bot,
    send_some, shorten, stored, texts, time, with_loaded,
};

texts! {
    SET "set" "{nick}: I will remind you in {time} (number {id})." "{nick}: Ich erinnere dich in {time} (Nummer {id})."
    REMINDER "reminder" "{nick}, a reminder: {text}" "{nick}, Erinnerung: {text}"
    LIST "list" "{nick}: {list}" "{nick}: {list}"
    ITEM "item" "{id}: in {time}: {text}" "{id}: in {time}: {text}"
    PRIVATE "private" "(private)" "(privat)"
    NOTHING "nothing" "{nick}: You have no reminders." "{nick}: Du hast keine Erinnerungen."
    CANCELLED "cancelled" "{nick}: Reminder {id} is cancelled." "{nick}: Erinnerung {id} ist gelöscht."
    UNKNOWN "unknown" "{nick}: You have no reminder {id}." "{nick}: Du hast keine Erinnerung {id}."
    USAGE "usage" "{nick}: Like this: !remind 1h30m take a break" "{nick}: So geht es: !remind 1h30m Pause machen"
    TOO_FAR "too_far" "{nick}: Between 10 seconds and {time}, please." "{nick}: Bitte zwischen 10 Sekunden und {time}."
    TOO_MANY "too_many" "{nick}: You have too many reminders already." "{nick}: Du hast schon zu viele Erinnerungen."
    REMOTE "remote" "That works only for people who are connected to this server." "Das geht nur für Leute, die mit diesem Server verbunden sind."
    FULL "full" "{nick}: I cannot remember any more at the moment." "{nick}: Ich kann mir gerade nicht mehr merken."
}

const COMMANDS: &[Command] = &[
    Command {
        name: "remind",
        about: Words {
            en: "Remind you of something later, in private",
            de: "Erinnert dich später an etwas, nur für dich",
        },
        place: Place::Alone,
        who: Who::Anybody,
        options: &[
            Opt {
                name: "in",
                kind: "string",
                required: true,
                about: Words {
                    en: "When? 20m, 1h30m, 2d",
                    de: "Wann? 20m, 1h30m, 2d",
                },
            },
            Opt {
                name: "text",
                kind: "string",
                required: true,
                about: Words {
                    en: "Of what?",
                    de: "Woran?",
                },
            },
        ],
    },
    Command {
        name: "reminders",
        about: Words {
            en: "Show your reminders",
            de: "Zeigt deine Erinnerungen",
        },
        place: Place::Alone,
        who: Who::Anybody,
        options: &[],
    },
    Command {
        name: "remind-cancel",
        about: Words {
            en: "Delete one of your reminders",
            de: "Löscht eine deiner Erinnerungen",
        },
        place: Place::Alone,
        who: Who::Anybody,
        options: &[Opt {
            name: "number",
            kind: "int",
            required: true,
            about: Words {
                en: "Its number",
                de: "Ihre Nummer",
            },
        }],
    },
];

const MAX_ALL: usize = 100;
const MAX_TEXT: usize = 250;
const MIN_SECS: i64 = 10;
/// How long a private reminder waits for its owner.
const KEEP_MS: i64 = 7 * 86_400_000;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Reminder {
    /// 1 to [`MAX_ALL`]; a number is used again.
    id: usize,
    at: i64,
    nick: String,
    /// Empty for people without one.
    account: String,
    /// Empty if it is private.
    channel: String,
}

impl Reminder {
    /// Fields with tabs between them, which none can hold. All reminders are
    /// read at once after a start. To keep that short, the texts are stored
    /// apart, and this is no JSON.
    fn encode(&self) -> String {
        let (nick, account, channel) = (&self.nick, &self.account, &self.channel);
        format!("{}\t{nick}\t{account}\t{channel}", self.at)
    }

    fn decode(id: usize, raw: &str) -> Option<Self> {
        let mut fields = raw.split('\t');
        let at = fields.next()?.parse().ok()?;
        let mut field = || fields.next().map(str::to_owned);
        Some(Self {
            id,
            at,
            nick: field()?,
            account: field()?,
            channel: field()?,
        })
    }

    fn save(&self) -> bool {
        fx::kv_set(&format!("r:{}", self.id), self.encode())
    }

    fn text(&self) -> String {
        stored(&format!("t:{}", self.id)).unwrap_or_default()
    }

    /// Whether it goes with its owner. Nobody can tell a guest who comes back
    /// from another one with the same nick.
    fn is_fleeting(&self) -> bool {
        self.account.is_empty() && self.channel.is_empty()
    }

    /// Whether it belongs to somebody. An account's reminder belongs to the
    /// account under any nick, a guest's to nobody who is logged in.
    fn is_of(&self, nick: &str, account: &str) -> bool {
        if self.account.is_empty() {
            account.is_empty() && fold(&self.nick) == fold(nick)
        } else {
            fold(&self.account) == fold(account)
        }
    }
}

thread_local! {
    static ALL: RefCell<Option<Vec<Reminder>>> = const { RefCell::new(None) };
}

fn all<T>(work: impl FnOnce(&mut Vec<Reminder>) -> T) -> T {
    let load = |id| Reminder::decode(id, &stored(&format!("r:{id}"))?);
    with_loaded(&ALL, || (1..=MAX_ALL).filter_map(load).collect(), work)
}

fn delete_fleeting(all: &mut Vec<Reminder>, of: impl Fn(&Reminder) -> bool) {
    let gone = all.iter().filter(|r| r.is_fleeting() && of(r));
    for id in gone.map(|r| r.id).collect::<Vec<_>>() {
        delete(all, id);
    }
}

fn delete(all: &mut Vec<Reminder>, id: usize) {
    all.retain(|r| r.id != id);
    fx::kv_delete(&format!("r:{id}"));
    fx::kv_delete(&format!("t:{id}"));
}

// ------------------------------------------------------------ what one wants

/// Who asks, and where the reminder is to come.
struct Person<'a> {
    nick: &'a str,
    account: String,
    /// Empty: in private.
    channel: &'a str,
}

impl Person<'_> {
    fn add(&self, span: &str, text: &str) -> String {
        let nick = ("nick", self.nick);
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        let text = text.trim();
        let Some(secs) = time::parse(span).filter(|_| !text.is_empty()) else {
            return USAGE.fill(&[nick]);
        };
        let max = config_num("max_days", 30).clamp(1, 366) * 86_400;
        if !(MIN_SECS..=max).contains(&secs) {
            return TOO_FAR.fill(&[nick, ("time", &time::show(max))]);
        }
        let max_each = config_num("max_each", 5).clamp(1, 50) as usize;
        let now = fx::now_ms();
        all(|all| {
            let own = all.iter().filter(|r| r.is_of(self.nick, &self.account));
            if own.count() >= max_each {
                return TOO_MANY.fill(&[nick]);
            }
            let free = (1..=MAX_ALL).find(|id| all.iter().all(|r| r.id != *id));
            let Some(id) = free else {
                return FULL.fill(&[nick]);
            };
            let reminder = Reminder {
                id,
                at: now + secs * 1000,
                nick: self.nick.to_owned(),
                account: self.account.clone(),
                channel: self.channel.to_owned(),
            };
            let text = shorten(text, MAX_TEXT);
            if !fx::kv_set(&format!("t:{id}"), text) || !reminder.save() {
                return FULL.fill(&[nick]);
            }
            all.push(reminder);
            SET.fill(&[nick, ("time", &time::show(secs)), ("id", &id.to_string())])
        })
    }

    fn list(&self) -> String {
        let nick = ("nick", self.nick);
        let now = fx::now_ms();
        let mut own: Vec<Reminder> = all(|all| {
            let own = all.iter().filter(|r| r.is_of(self.nick, &self.account));
            own.cloned().collect()
        });
        if own.is_empty() {
            return NOTHING.fill(&[nick]);
        }
        own.sort_by_key(|r| r.at);
        let items = own.iter().take(8).map(|r| {
            // Not here what was said elsewhere.
            let shown = self.channel.is_empty() || fold(&r.channel) == fold(self.channel);
            let text = if shown {
                shorten(&r.text(), 30)
            } else {
                PRIVATE.get()
            };
            ITEM.fill(&[
                ("id", &r.id.to_string()),
                ("time", &time::show((r.at - now) / 1000)),
                ("text", &text),
            ])
        });
        let list = items.collect::<Vec<_>>().join("; ");
        LIST.fill(&[nick, ("list", &list)])
    }

    fn cancel(&self, number: &str) -> String {
        let values = [("nick", self.nick), ("id", number)];
        let found = all(|all| {
            let own = |r: &&Reminder| r.is_of(self.nick, &self.account);
            let id = all.iter().filter(own).find(|r| r.id.to_string() == number);
            let id = id.map(|r| r.id)?;
            delete(all, id);
            Some(id)
        });
        let text = if found.is_some() { CANCELLED } else { UNKNOWN };
        text.fill(&values)
    }
}

fx::hook!(ferrix_on_message_v2, |ev| {
    let (nick, channel) = (ev.str("source"), ev.str("target"));
    if !channel.starts_with('#') || !in_channels(channel) {
        return;
    }
    let Some(rest) = command(ev.str("text"), "!remind") else {
        return;
    };
    if is_bot(nick) {
        return;
    }
    let account = fx::user_info(nick).as_ref().and_then(account_of);
    let person = Person {
        nick,
        account: account.unwrap_or_default(),
        channel,
    };
    let (first, more) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let reply = match first.to_ascii_lowercase().as_str() {
        "list" => person.list(),
        "cancel" => person.cancel(more.trim()),
        _ => person.add(first, more),
    };
    answer(channel, &reply);
});

fx::hook!(ferrix_on_bot_command, |ev| {
    let call = Call::read(ev);
    // Of people on linked servers this one does not know when they are there.
    if fx::user_info(call.source).is_none() {
        call.answer(&REMOTE.get());
        return;
    }
    let person = Person {
        nick: call.source,
        account: call.account.unwrap_or_default().to_owned(),
        channel: "",
    };
    call.answer(&match call.command {
        "remind" => person.add(call.text("in"), call.text("text")),
        "reminders" => person.list(),
        _ => {
            let number = call.number("number").unwrap_or(0);
            person.cancel(&number.to_string())
        }
    });
});

// All guests of the time before are gone. If the server was killed, it did not
// say so (`ferrix_on_quit`).
fx::hook!(ferrix_on_load, |_ev| {
    bot::describe(COMMANDS);
    all(|all| delete_fleeting(all, |_| true));
});

fx::hook!(ferrix_on_bot_status, |ev| bot::status(ev));

// ---------------------------------------------------------------- reminding

/// What to do with a reminder that is due.
#[derive(Debug, PartialEq, Eq)]
enum Fate {
    Send(String),
    Wait,
    Drop,
}

/// `online` is the account of whoever has the nick now (empty: none), if
/// somebody has it.
fn fate(r: &Reminder, now: i64, channel_exists: bool, online: Option<&str>) -> Fate {
    if !r.channel.is_empty() {
        return if channel_exists {
            Fate::Send(r.channel.clone())
        } else {
            Fate::Drop
        };
    }
    if online.is_some_and(|account| r.is_of(&r.nick, account)) {
        Fate::Send(r.nick.clone())
    } else if now - r.at > KEEP_MS {
        Fate::Drop
    } else {
        Fate::Wait
    }
}

fx::hook!(ferrix_on_timer, |_ev| {
    let mut budget = ACTIONS_PER_CALL;
    let now = fx::now_ms();
    all(|all| {
        let due: Vec<Reminder> = all.iter().filter(|r| r.at <= now).cloned().collect();
        // Half of it for reminders: many questions must not hold them up.
        let share = ACTIONS_PER_CALL / if due.is_empty() { 1 } else { 2 };
        budget -= send_some(share);
        for r in due {
            if budget == 0 {
                return;
            }
            let exists = !r.channel.is_empty() && fx::channel_info(&r.channel).is_some();
            let online = fx::user_info(&r.nick).map(|i| account_of(&i).unwrap_or_default());
            match fate(&r, now, exists, online.as_deref()) {
                Fate::Wait => {}
                Fate::Drop => delete(all, r.id),
                Fate::Send(target) => {
                    let text = REMINDER.fill(&[("nick", &r.nick), ("text", &r.text())]);
                    budget -= 1;
                    // Refused (too much at once): again at the next tick.
                    if bot::say(&target, &text) {
                        delete(all, r.id);
                    }
                }
            }
        }
    });
    send_some(budget);
});

/// Change the nick of the reminders that `which` picks.
fn rename(which: impl Fn(&Reminder) -> bool, nick: &str) {
    all(|all| {
        for r in all.iter_mut().filter(|r| r.nick != nick && which(r)) {
            nick.clone_into(&mut r.nick);
            r.save();
        }
    });
}

/// An account is here under this nick.
fn arrived(nick: &str, account: &str) {
    if !account.is_empty() {
        rename(|r| fold(&r.account) == fold(account), nick);
    }
}

fx::hook!(ferrix_on_connect, |ev| arrived(
    ev.str("nick"),
    ev.str("account")
));

fx::hook!(ferrix_on_account, |ev| arrived(
    ev.str("nick"),
    ev.str("account")
));

fx::hook!(ferrix_on_nick, |ev| {
    let (old, new) = (fold(ev.str("old")), ev.str("new"));
    rename(|r| fold(&r.nick) == old, new);
});

fx::hook!(ferrix_on_quit, |ev| {
    let nick = fold(ev.str("nick"));
    all(|all| delete_fleeting(all, |r| fold(&r.nick) == nick));
});

#[cfg(test)]
mod tests {
    use super::*;

    fn reminder(account: &str, channel: &str) -> Reminder {
        Reminder {
            id: 3,
            at: 1_000,
            nick: "Ada".into(),
            account: account.into(),
            channel: channel.into(),
        }
    }

    #[test]
    fn they_are_stored() {
        let r = reminder("ada", "#x");
        assert_eq!(Reminder::decode(3, &r.encode()), Some(r));
    }

    #[test]
    fn those_of_guests_go_with_them() {
        let mut all = vec![reminder("", ""), reminder("ada", ""), reminder("", "#x")];
        for (i, r) in all.iter_mut().enumerate() {
            r.id = i;
        }
        delete_fleeting(&mut all, |r| r.nick == "Eve");
        assert_eq!(all.len(), 3);
        delete_fleeting(&mut all, |_| true);
        assert_eq!(all.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn they_reach_only_their_owner() {
        let send = |target: &str| Fate::Send(target.to_owned());
        for (account, channel, online, expected) in [
            ("ada", "", Some("ada"), send("Ada")),
            ("ada", "", Some("eve"), Fate::Wait),
            ("ada", "", Some(""), Fate::Wait),
            ("ada", "", None, Fate::Wait),
            ("", "", Some(""), send("Ada")),
            ("", "", Some("eve"), Fate::Wait),
            ("ada", "#x", None, send("#x")),
        ] {
            let r = reminder(account, channel);
            assert_eq!(fate(&r, 2_000, true, online), expected, "{r:?} {online:?}");
        }
        let r = reminder("ada", "");
        assert_eq!(fate(&r, KEEP_MS + 2_000, true, None), Fate::Drop);
        assert_eq!(fate(&reminder("", "#x"), 2_000, false, None), Fate::Drop);
    }

    #[test]
    fn one_can_add_list_and_cancel() {
        let ada = Person {
            nick: "Ada",
            account: "ada".into(),
            channel: "",
        };
        assert_eq!(ada.list(), "Ada: You have no reminders.");
        assert!(ada.add("soon", "tea").contains("Like this"));
        assert!(ada.add("1h", " ").contains("Like this"));
        assert!(ada.add("5s", "tea").contains("Between"));
        assert!(ada.add("400d", "tea").contains("Between"));
        assert_eq!(
            ada.add("1h30m", "tea"),
            "Ada: I will remind you in 1 h 30 min (number 1)."
        );
        // The same person in a channel: others need not know what it is.
        let public = Person {
            nick: "ada_",
            account: "Ada".into(),
            channel: "#x",
        };
        assert_eq!(public.list(), "ada_: 1: in 1 h 30 min: (private)");
        assert_eq!(ada.list(), "Ada: 1: in 1 h 30 min: ");

        let eve = Person {
            nick: "Ada",
            account: String::new(),
            channel: "",
        };
        assert!(eve.cancel("1").contains("no reminder"));
        assert!(public.cancel("1").contains("cancelled"));
        for _ in 0..5 {
            assert!(ada.add("1h", "tea").contains("number"));
        }
        assert!(ada.add("1h", "tea").contains("too many"));
    }
}
