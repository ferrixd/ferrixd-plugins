//! **48-poll**: polls in a channel.
//!
//!   • `!poll Pizza tonight? | Yes | No | Only with salad` starts one, and
//!     `!poll 1h Pizza …` one that takes an hour instead of `minutes`.
//!   • `!vote 2` votes, `!vote` with another number changes one's mind.
//!   • `!poll` shows how it stands, `!poll end` ends it: for who started it,
//!     IRC operators and the accounts in `staff`.
//!   • With a bot also as `/poll`, `/vote` and `/poll-end`. Nobody else sees a
//!     vote with `/vote`.
//!
//! There is one poll per channel at a time. A vote counts for the account, or
//! for the nick of people without one, also if they change it; with
//! `accounts_only = "yes"` only people with an account can vote. Stored are
//! checksums of who voted, until the poll ends.
//!
//! Settings: `channels` (empty: all), `minutes`, `accounts_only`, `staff`,
//! `language`, `text_*`. Grants: `send_message`, `bot`. Needs `[plugins]
//! tick_secs = 1`.

use std::cell::RefCell;

use ferrixd_plugin as fx;
use plugin_common::bot::{self, Call, Command, Opt, Place, Who, Words};
use plugin_common::{
    answer, command, config_num, fnv64, fold, identity, in_channels, is_bot, is_staff, parse_hex,
    push_hex, send_answers, stored, texts, time, with_loaded,
};

texts! {
    STARTED "started" "Poll by {nick}: {question} {options}. Vote with !vote <number>, open for {time}." "Umfrage von {nick}: {question} {options}. Abstimmen mit !vote <Nummer>, offen für {time}."
    STANDS "stands" "{question} {results}. Open for {time} more." "{question} {results}. Noch {time} offen."
    RESULT "result" "The poll is over: {question} {results}. Votes: {votes}." "Die Umfrage ist vorbei: {question} {results}. Stimmen: {votes}."
    VOTED "voted" "Your vote in {channel} counts: {option}." "Deine Stimme in {channel} zählt: {option}."
    NO_POLL "no_poll" "There is no poll in {channel}." "In {channel} läuft keine Umfrage."
    RUNNING "running" "There is a poll already. !poll shows it." "Es läuft schon eine Umfrage. !poll zeigt sie."
    USAGE "usage" "Like this: !poll Pizza tonight? | Yes | No (2 to 8 different answers)" "So geht es: !poll Heute Pizza? | Ja | Nein (2 bis 8 verschiedene Antworten)"
    TOO_LONG "too_long" "That is too long for one message." "Das ist zu lang für eine Nachricht."
    TIME "time" "A poll can take between 1 minute and 7 days." "Eine Umfrage kann zwischen 1 Minute und 7 Tagen dauern."
    NUMBER "number" "Please vote with a number from 1 to {max}." "Bitte stimme mit einer Zahl von 1 bis {max} ab."
    ACCOUNT "account" "Only people with an account can vote here." "Hier können nur Leute mit Konto abstimmen."
    DENIED "denied" "Only who started the poll and the staff can end it." "Nur wer die Umfrage gestartet hat und die Betreiber können sie beenden."
    FULL "full" "No more votes can be stored." "Mehr Stimmen können nicht gespeichert werden."
    DONE "done" "Done." "Erledigt."
}

const COMMANDS: &[Command] = &[
    Command {
        name: "poll",
        about: Words {
            en: "Start a poll in this channel",
            de: "Startet eine Umfrage in diesem Kanal",
        },
        place: Place::Channel,
        // The question is for everybody to read.
        who: Who::Account,
        options: &[
            Opt {
                name: "question",
                kind: "string",
                required: true,
                about: Words {
                    en: "What do you want to know?",
                    de: "Was möchtest du wissen?",
                },
            },
            Opt {
                name: "answers",
                kind: "string",
                required: true,
                about: Words {
                    en: "2 to 8 answers with | between them",
                    de: "2 bis 8 Antworten mit | dazwischen",
                },
            },
            Opt {
                name: "time",
                kind: "string",
                required: false,
                about: Words {
                    en: "How long? 10m, 1h, 2d",
                    de: "Wie lange? 10m, 1h, 2d",
                },
            },
        ],
    },
    Command {
        name: "vote",
        about: Words {
            en: "Vote in the poll of this channel, unseen by others",
            de: "Stimmt in der Umfrage dieses Kanals ab, unsichtbar für andere",
        },
        place: Place::Quiet,
        who: Who::Anybody,
        options: &[Opt {
            name: "number",
            kind: "int",
            required: true,
            about: Words {
                en: "The number of the answer",
                de: "Die Nummer der Antwort",
            },
        }],
    },
    Command {
        name: "poll-end",
        about: Words {
            en: "End the poll of this channel and show the result",
            de: "Beendet die Umfrage dieses Kanals und zeigt das Ergebnis",
        },
        place: Place::Channel,
        who: Who::Anybody,
        options: &[],
    },
];

const MAX_POLLS: usize = 50;
/// 350 × 17 characters fit into one stored value of 8 KiB, with the texts.
const MAX_VOTES: usize = 350;
/// What the announcement, the longest text, may have in bytes: a message holds
/// 400, and the results need a little more.
const MAX_TEXTS: usize = 220;
const INDEX: &str = "idx";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Poll {
    channel: String,
    question: String,
    options: Vec<String>,
    /// The key of who started it.
    by: String,
    until: i64,
    /// Checksums of who voted, and the number of the answer from 0.
    votes: Vec<(u64, usize)>,
}

impl Poll {
    /// One field per line, the votes last: `<checksum><answer>`, each 17
    /// characters. All polls are read at once after a start.
    fn encode(&self) -> String {
        let (channel, question) = (&self.channel, &self.question);
        let options = self.options.join("|");
        let mut out = format!(
            "{channel}\n{question}\n{options}\n{}\n{}\n",
            self.by, self.until
        );
        for (who, what) in &self.votes {
            push_hex(&mut out, *who);
            out.push(char::from(b'0' + *what as u8));
        }
        out
    }

    fn decode(raw: &str) -> Option<Self> {
        let mut fields = raw.splitn(6, '\n');
        let mut field = || fields.next().map(str::to_owned);
        let (channel, question, options, by) = (field()?, field()?, field()?, field()?);
        let until = field()?.parse().ok()?;
        let options: Vec<String> = options.split('|').map(str::to_owned).collect();
        let vote = |vote: &[u8]| {
            let (what, who) = vote.split_last()?;
            let what = usize::from(what.checked_sub(b'0')?);
            (what < options.len()).then_some((parse_hex(who)?, what))
        };
        let votes = fields.next()?.as_bytes().chunks(17).filter_map(vote);
        Some(Self {
            channel,
            question,
            by,
            until,
            votes: votes.collect(),
            options,
        })
    }

    fn save(&self) -> bool {
        fx::kv_set(&key(&self.channel), self.encode())
    }

    /// `1) Yes 2) No`
    fn choices(&self) -> String {
        let numbered = self.options.iter().enumerate();
        let list = numbered.map(|(i, o)| format!("{}) {o}", i + 1));
        list.collect::<Vec<_>>().join(" ")
    }

    /// `Yes 3 (75 %), No 1 (25 %)`, the most votes first.
    fn results(&self) -> String {
        let count = |i| self.votes.iter().filter(|(_, what)| *what == i).count();
        let mut rows: Vec<(usize, &String)> = self
            .options
            .iter()
            .enumerate()
            .map(|(i, option)| (count(i), option))
            .collect();
        rows.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
        let all = self.votes.len().max(1);
        let list = rows
            .iter()
            .map(|(n, option)| format!("{option} {n} ({} %)", (n * 100 + all / 2) / all));
        list.collect::<Vec<_>>().join(", ")
    }

    /// Take a vote; `false` if there is no room for another one.
    fn vote(&mut self, who: &str, what: usize) -> bool {
        let who = fnv64(who);
        if let Some(vote) = self.votes.iter_mut().find(|(w, _)| *w == who) {
            vote.1 = what;
            return true;
        }
        if self.votes.len() >= MAX_VOTES {
            return false;
        }
        self.votes.push((who, what));
        true
    }

    /// A guest has another nick: the vote goes along. If the new nick voted,
    /// too, that is one person, and the vote of the new one goes.
    fn rename(&mut self, old: &str, new: &str) -> bool {
        let (old, new) = (fnv64(old), fnv64(new));
        if !self.votes.iter().any(|(w, _)| *w == old) {
            return false;
        }
        self.votes.retain(|(w, _)| *w != new);
        for vote in self.votes.iter_mut().filter(|(w, _)| *w == old) {
            vote.0 = new;
        }
        true
    }
}

fn key(channel: &str) -> String {
    format!("p:{}", fold(channel))
}

thread_local! {
    static POLLS: RefCell<Option<Vec<Poll>>> = const { RefCell::new(None) };
}

fn polls<T>(work: impl FnOnce(&mut Vec<Poll>) -> T) -> T {
    let load = || {
        let index = stored(INDEX).unwrap_or_default();
        let keys = index.split(',').filter(|k| !k.is_empty());
        keys.filter_map(|k| Poll::decode(&stored(k)?)).collect()
    };
    with_loaded(&POLLS, load, work)
}

fn save_index(polls: &[Poll]) -> bool {
    let keys: Vec<String> = polls.iter().map(|p| key(&p.channel)).collect();
    fx::kv_set(INDEX, keys.join(","))
}

/// Work with the poll of a channel, if there is one.
fn poll<T>(channel: &str, work: impl FnOnce(&mut Poll) -> T) -> Option<T> {
    let channel = fold(channel);
    polls(|polls| {
        let poll = polls.iter_mut().find(|p| fold(&p.channel) == channel)?;
        Some(work(poll))
    })
}

fn no_poll(channel: &str) -> String {
    NO_POLL.fill(&[("channel", channel)])
}

/// Question and answers without what would break a line, or `None` if they are
/// no poll.
fn parse(question: &str, answers: &str) -> Option<(String, Vec<String>)> {
    let clean = |text: &str| {
        let plain: String = text.chars().filter(|c| !c.is_control()).collect();
        plain.trim().to_owned()
    };
    let question = clean(question);
    let options: Vec<String> = answers.split('|').map(clean).collect();
    let different = options
        .iter()
        .enumerate()
        .all(|(i, o)| !o.is_empty() && options[..i].iter().all(|b| b != o));
    (!question.is_empty() && different && (2..=8).contains(&options.len()))
        .then_some((question, options))
}

/// The time at the beginning of `1h Pizza?`. A number needs its unit here, as
/// it can belong to the question.
fn split_time(text: &str) -> (Option<i64>, &str) {
    let (first, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    let unit = first.ends_with(|c: char| c.is_ascii_alphabetic());
    match time::parse(first).filter(|_| unit) {
        Some(secs) => (Some(secs), rest.trim()),
        None => (None, text),
    }
}

/// Start a poll: the announcement for the channel, or why there is none.
fn start(
    channel: &str,
    (nick, by): (&str, String),
    secs: Option<i64>,
    question: &str,
    answers: &str,
) -> Result<String, String> {
    let secs = secs.unwrap_or_else(|| config_num("minutes", 10).clamp(1, 10_080) * 60);
    if !(60..=7 * 86_400).contains(&secs) {
        return Err(TIME.get());
    }
    let (question, options) = parse(question, answers).ok_or_else(|| USAGE.get())?;
    if question.len() + options.iter().map(String::len).sum::<usize>() > MAX_TEXTS {
        return Err(TOO_LONG.get());
    }
    let poll = Poll {
        channel: channel.to_owned(),
        question,
        options,
        by,
        until: fx::now_ms() + secs * 1000,
        votes: Vec::new(),
    };
    polls(|polls| {
        if polls.iter().any(|p| fold(&p.channel) == fold(channel)) {
            return Err(RUNNING.get());
        }
        if polls.len() >= MAX_POLLS || !poll.save() {
            return Err(FULL.get());
        }
        let text = STARTED.fill(&[
            ("nick", nick),
            ("question", &poll.question),
            ("options", &poll.choices()),
            ("time", &time::show(secs)),
        ]);
        polls.push(poll);
        save_index(polls);
        Ok(text)
    })
}

/// How the poll of a channel stands.
fn stands(channel: &str) -> String {
    let now = fx::now_ms();
    let text = poll(channel, |p| {
        STANDS.fill(&[
            ("question", &p.question),
            ("results", &p.results()),
            ("time", &time::show((p.until - now) / 1000)),
        ])
    });
    text.unwrap_or_else(|| no_poll(channel))
}

fn vote(channel: &str, who: &str, number: Option<i64>) -> String {
    if fx::config_or("accounts_only", "no").trim() == "yes" && who.starts_with("n.") {
        return ACCOUNT.get();
    }
    let text = poll(channel, |p| {
        let number = number.and_then(|n| usize::try_from(n).ok());
        let Some(what) = number.filter(|n| (1..=p.options.len()).contains(n)) else {
            return NUMBER.fill(&[("max", &p.options.len().to_string())]);
        };
        if !p.vote(who, what - 1) || !p.save() {
            return FULL.get();
        }
        VOTED.fill(&[("channel", &p.channel), ("option", &p.options[what - 1])])
    });
    text.unwrap_or_else(|| no_poll(channel))
}

/// End a poll and say so. `false` if there is none, or if too many answers are
/// waiting: then it stays, so that its result is not lost.
fn finish(channel: &str) -> bool {
    let channel = fold(channel);
    polls(|polls| {
        let Some(at) = polls.iter().position(|p| fold(&p.channel) == channel) else {
            return false;
        };
        let p = &polls[at];
        let text = RESULT.fill(&[
            ("question", &p.question),
            ("results", &p.results()),
            ("votes", &p.votes.len().to_string()),
        ]);
        if !answer(&p.channel, &text) {
            return false;
        }
        let ended = polls.remove(at);
        save_index(polls);
        fx::kv_delete(&key(&ended.channel));
        true
    })
}

/// Whether somebody may end the poll of a channel. `None` if there is none.
fn may_end(channel: &str, nick: &str, who: &str) -> Option<bool> {
    let own = poll(channel, |p| p.by == who)?;
    Some(own || is_staff(nick, "staff"))
}

fx::hook!(ferrix_on_message_v2, |ev| {
    let (nick, channel, text) = (ev.str("source"), ev.str("target"), ev.str("text"));
    if !channel.starts_with('#') || !in_channels(channel) {
        return;
    }
    if let Some(number) = command(text, "!vote") {
        if !is_bot(nick) {
            // To the voter alone: a line for each vote would be too much.
            let said = vote(channel, &identity(nick).0, number.parse().ok());
            answer(nick, &said);
        }
        return;
    }
    let Some(rest) = command(text, "!poll") else {
        return;
    };
    if is_bot(nick) {
        return;
    }
    let (who, _) = identity(nick);
    let reply = match rest.to_ascii_lowercase().as_str() {
        "" => stands(channel),
        "end" => match may_end(channel, nick, &who) {
            Some(true) => {
                finish(channel);
                return;
            }
            Some(false) => DENIED.get(),
            None => no_poll(channel),
        },
        _ => {
            let (secs, rest) = split_time(rest);
            let (question, answers) = rest.split_once('|').unwrap_or((rest, ""));
            match start(channel, (nick, who), secs, question, answers) {
                Ok(text) | Err(text) => text,
            }
        }
    };
    answer(channel, &reply);
});

fx::hook!(ferrix_on_bot_command, |ev| {
    let call = Call::read(ev);
    let channel = call.channel.unwrap_or("");
    let (who, _) = call.identity();
    let reply = match call.command {
        _ if !in_channels(channel) => no_poll(channel),
        "vote" => vote(channel, &who, call.number("number")),
        "poll-end" => match may_end(channel, call.source, &who) {
            Some(true) if finish(channel) => DONE.get(),
            Some(true) => FULL.get(),
            Some(false) => DENIED.get(),
            None => no_poll(channel),
        },
        _ => {
            let span = call.text("time");
            let secs = match span {
                "" => None,
                // Not a time at all: the same answer as for one that is too short.
                span => Some(time::parse(span).unwrap_or(0)),
            };
            let by = (call.source, who);
            let (question, answers) = (call.text("question"), call.text("answers"));
            match start(channel, by, secs, question, answers) {
                // Everybody is to see it, also if the call was private.
                Ok(text) if !call.public => {
                    bot::say(channel, &text);
                    DONE.get()
                }
                Ok(text) | Err(text) => text,
            }
        }
    };
    call.answer(&reply);
});

plugin_common::bot_plugin!(COMMANDS);

fx::hook!(ferrix_on_nick, |ev| {
    let (old, new) = (fold(ev.str("old")), fold(ev.str("new")));
    let (old, new) = (format!("n.{old}"), format!("n.{new}"));
    if old == new {
        return;
    }
    polls(|polls| {
        for p in polls {
            let started = p.by == old;
            if started {
                p.by.clone_from(&new);
            }
            if p.rename(&old, &new) || started {
                p.save();
            }
        }
    });
});

fx::hook!(ferrix_on_timer, |_ev| {
    let now = fx::now_ms();
    let due: Vec<String> = polls(|polls| {
        let due = polls.iter().filter(|p| p.until <= now);
        due.map(|p| p.channel.clone()).collect()
    });
    // Those there is no room for end at one of the next ticks.
    let _ = due.iter().all(|channel| finish(channel));
    send_answers();
});

#[cfg(test)]
mod tests {
    use super::*;

    fn pizza() -> Poll {
        Poll {
            channel: "#Lobby".into(),
            question: "Pizza?".into(),
            options: vec!["Yes".into(), "No".into(), "\"Maybe\"".into()],
            by: "a.ada".into(),
            until: 5,
            votes: Vec::new(),
        }
    }

    #[test]
    fn everybody_has_one_vote() {
        let mut p = pizza();
        for (who, what) in [
            ("a.ada", 0),
            ("n.bob", 1),
            ("a.cy", 1),
            ("a.ada", 1),
            ("n.dan", 0),
        ] {
            assert!(p.vote(who, what));
        }
        assert_eq!(p.results(), "No 3 (75 %), Yes 1 (25 %), \"Maybe\" 0 (0 %)");
        assert_eq!(p.choices(), "1) Yes 2) No 3) \"Maybe\"");
        assert_eq!(Poll::decode(&p.encode()), Some(p));
    }

    #[test]
    fn another_nick_is_no_second_vote() {
        let mut p = pizza();
        p.vote("n.bob", 0);
        p.vote("n.rob", 1);
        assert!(p.rename("n.bob", "n.rob"));
        assert_eq!(p.votes, [(fnv64("n.rob"), 0)]);
        assert!(!p.rename("n.bob", "n.eve"));
    }

    #[test]
    fn a_full_poll_fits_into_the_store() {
        let mut p = pizza();
        p.question = "\"".repeat(MAX_TEXTS);
        for i in 0..=MAX_VOTES {
            assert_eq!(p.vote(&format!("n.{i}"), 0), i < MAX_VOTES);
        }
        assert!(p.encode().len() <= 8_192, "{}", p.encode().len());
    }

    #[test]
    fn questions_are_read() {
        let (question, options) = parse(" Pizza? ", "Yes | No").unwrap();
        assert_eq!((question.as_str(), options.len()), ("Pizza?", 2));
        for (question, answers) in [
            ("Pizza?", ""),
            ("Pizza?", "Yes"),
            ("Pizza?", "Yes | Yes"),
            ("Pizza?", "Yes | | No"),
            ("", "Yes | No"),
            ("Pizza?", "1|2|3|4|5|6|7|8|9"),
        ] {
            assert_eq!(parse(question, answers), None, "{question} {answers}");
        }
        assert_eq!(split_time("1h Pizza?"), (Some(3_600), "Pizza?"));
        assert_eq!(split_time("5 pizzas?"), (None, "5 pizzas?"));
        assert_eq!(split_time("Pizza?"), (None, "Pizza?"));
    }

    #[test]
    fn a_poll_runs_and_ends() {
        let ada = || ("Ada", "a.ada".to_owned());
        let begin = |secs, answers| start("#p", ada(), secs, "Pizza?", answers);
        assert_eq!(begin(Some(5), "Yes|No"), Err(TIME.get()));
        assert_eq!(begin(None, "x|x|x"), Err(USAGE.get()));
        let long = format!("{}|b", "a".repeat(MAX_TEXTS));
        assert_eq!(begin(None, &long), Err(TOO_LONG.get()));
        assert_eq!(
            begin(None, "Yes|No").unwrap(),
            "Poll by Ada: Pizza? 1) Yes 2) No. Vote with !vote <number>, open for 10 min."
        );
        assert_eq!(begin(None, "Yes|No"), Err(RUNNING.get()));
        assert_eq!(vote("#P", "n.bob", Some(1)), "Your vote in #p counts: Yes.");
        for bad in [None, Some(0), Some(3), Some(-1)] {
            assert!(vote("#p", "n.bob", bad).contains("1 to 2"), "{bad:?}");
        }
        assert_eq!(may_end("#p", "Eve", "a.eve"), Some(false));
        assert_eq!(may_end("#p", "Ada", "a.ada"), Some(true));
        assert!(finish("#p"));
        assert!(!finish("#p"));
        assert_eq!(vote("#p", "n.bob", Some(1)), "There is no poll in #p.");
    }

    #[test]
    fn a_result_waits_until_there_is_room() {
        let by = ("Ada", "a.ada".to_owned());
        start("#full", by, None, "Pizza?", "Yes|No").unwrap();
        while answer("#other", "hi") {}
        assert!(!finish("#full"));
        assert!(poll("#full", |_| ()).is_some());
        send_answers();
        assert!(finish("#full"));
        assert!(poll("#full", |_| ()).is_none());
    }

    #[test]
    fn announcements_fit_into_one_message() {
        let options: Vec<String> = (0..8).map(|i| i.to_string().repeat(25)).collect();
        let question = "?".repeat(MAX_TEXTS - 200);
        let (nick, by) = ("n".repeat(30), "n.x".to_owned());
        let text = start("#long", (&nick, by), None, &question, &options.join("|")).unwrap();
        assert!(text.len() <= 400, "{}", text.len());
        let result = poll("#long", |p| {
            for i in 0..MAX_VOTES {
                p.vote(&i.to_string(), i % 8);
            }
            p.results().len() + p.question.len() + 60
        });
        assert!(result.unwrap() <= 400, "{result:?}");
    }
}
