//! **70-matrix-bridge**: connects channels with Matrix rooms.
//!
//! What people write in a channel goes to the room, and the other way round,
//! with the name of who wrote it. On IRC the bot of the plugin speaks, on
//! Matrix an account that you make for it: plugins only send requests, so a
//! bridge with an own user for everybody (an *application service*) is not
//! possible.
//!
//!   • `/me`, bold, italic and the like, answers, edits and several lines work
//!     both ways where the other side has them. Of files it tells the name.
//!   • `/matrix` tells with which room a channel is connected.
//!   • If the homeserver is away, the messages wait, up to [`MAX_WAITING`] of
//!     each channel. After a restart, those from Matrix follow that are not
//!     older than ten minutes (needs `[plugins] state_dir`).
//!
//! Not passed on: end-to-end encrypted messages of either side, deletions,
//! reactions, joins and leaves, private messages.
//!
//! Settings: `homeserver`, `access_token`, `rooms`, `ignore`, `max_lines`,
//! `language`, `text_*`. Grants: `http`, `bot`. Needs `[plugins] tick_secs = 1`.

mod irc;
mod matrix;

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;

use ferrixd_plugin::json::{self, Reader};
use ferrixd_plugin::{self as fx, HttpError, HttpRequest, log_at};
use plugin_common::bot::{self, Call, Command, Place, Who, Words};
use plugin_common::{
    ACTIONS_PER_CALL, config_list, config_num, fold, is_bot, is_member, shorten, stored, texts,
    with_loaded,
};

use irc::Line;
use matrix::{Body, Event, Said};

texts! {
    LINKED "linked" "{channel} is connected with the Matrix room {room}." "{channel} ist mit dem Matrix-Raum {room} verbunden."
    WAITING "waiting" "{channel} belongs to the Matrix room {room}, but the connection is interrupted." "{channel} gehört zum Matrix-Raum {room}, die Verbindung ist aber unterbrochen."
    UNLINKED "unlinked" "This channel is not connected with Matrix." "Dieser Kanal ist nicht mit Matrix verbunden."
    FILE "file" "[file: {name}] {text}" "[Datei: {name}] {text}"
    EDITED "edited" "{text} (edited)" "{text} (geändert)"
    MISSING "missing" "(Some messages from Matrix are missing here.)" "(Hier fehlen einige Nachrichten aus Matrix.)"
    MORE "more" "… ({count} more lines)" "… ({count} weitere Zeilen)"
}

const COMMANDS: &[Command] = &[Command {
    name: "matrix",
    about: Words {
        en: "Show with which Matrix room this channel is connected",
        de: "Zeigt, mit welchem Matrix-Raum dieser Kanal verbunden ist",
    },
    place: Place::Quiet,
    who: Who::Anybody,
    options: &[],
}];

const MAX_ROOMS: usize = 20;
/// So many messages of a channel wait for Matrix; the oldest go first.
const MAX_WAITING: usize = 100;
/// So many lines wait for IRC.
const MAX_LINES_WAITING: usize = 200;
/// One event for Matrix holds up to so many messages, if several wait: the
/// server allows a plugin only two actions per second.
const PER_EVENT: usize = 20;
/// And they have up to so many bytes, or a call takes too many instructions.
const EVENT_SIZE: usize = 1000;
/// Longer answers of a homeserver would, too.
const MAX_ANSWER: usize = 35_000;
/// After one that is longer than this, the rest is for the next tick.
const LONG_ANSWER: usize = 5000;
/// To read an answer and to show all that is in it would be too much for one
/// call as well: so many bytes of messages at once.
const SHOWN_PER_CALL: usize = 8000;
/// How many escapes such as `\n` it may have. Each takes many instructions.
const MAX_ESCAPES: usize = 2500;
/// And so many the JSON of the homeserver in it. Those are in the texts, not
/// also around each of them, and take the most.
const MAX_TEXT_ESCAPES: usize = 1000;
/// What the bot takes at once.
const LINES_PER_SAY: usize = 8;
const MAX_SAY: usize = 4000;
/// Messages from Matrix that are older are not shown any more.
const MAX_AGE: i64 = 10 * 60_000;
/// How long the homeserver waits for news. ferrixd gives up after 30 s.
const POLL: i64 = 25_000;
/// No answer for so long: the call that got it was stopped.
const LOST: i64 = 40_000;
const NO_ANSWER: &str = "no answer";
/// After a refusal that only somebody can repair.
const LONG_WAIT: i64 = 5 * 60_000;

// ------------------------------------------------------------------ state

/// A channel and its room.
struct Link {
    /// Folded.
    channel: String,
    /// As in the configuration: an ID or an alias.
    room: String,
    /// The ID, once the account is in the room.
    id: Option<String>,
    /// Whether the room is known not to be encrypted. Nothing is bridged before.
    is_plain: bool,
    /// Ask whether the account is still in the room, although it has an ID.
    in_doubt: bool,
    /// Not to be entered or looked at before.
    retry_at: i64,
    /// For that, while the homeserver has trouble with this room only.
    patience: Patience,
    /// Not to be written to before, as the room refused it. 0: it did not.
    muted_until: i64,
    waiting: VecDeque<Line>,
    /// The event on its way.
    sending: Option<Sending>,
    /// How far the room was read, while the others are read without it: what
    /// came since then has to be asked for.
    behind: Option<String>,
    /// What was found of it so far.
    found: Option<Found>,
    /// What the log has said about it. Once is enough.
    said: String,
}

impl Link {
    /// The ID if messages may go to and fro.
    fn ready(&self) -> Option<&str> {
        self.id.as_deref().filter(|_| self.is_plain)
    }

    /// The ID if it is read together with the others.
    fn current(&self) -> Option<&str> {
        self.ready().filter(|_| self.behind.is_none())
    }

    /// The ID if it is to be asked whether the room is encrypted.
    fn unclear(&self) -> Option<&str> {
        self.id.as_deref().filter(|_| !self.is_plain)
    }
}

/// Waits longer after each failure.
#[derive(Default)]
struct Patience {
    until: i64,
    step: i64,
}

impl Patience {
    fn lose(&mut self, now: i64, at_least: i64) {
        self.step = (self.step * 2).clamp(2000, LONG_WAIT);
        self.until = now + self.step.max(at_least.min(60 * 60_000));
    }

    fn is_over(&self, now: i64) -> bool {
        self.until <= now
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    WhoAmI,
    /// Enter the room of a link, by its number.
    Join(usize),
    /// Ask whether it is encrypted.
    Look(usize),
    /// Read what came while the others were read without it.
    CatchUp(usize),
    Sync,
    Send(usize),
}

impl Job {
    /// The link of which it asks something, if only of one.
    fn asks_of(self) -> Option<usize> {
        match self {
            Self::Join(link) | Self::Look(link) | Self::CatchUp(link) => Some(link),
            Self::WhoAmI | Self::Sync | Self::Send(_) => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Request {
    job: Job,
    method: &'static str,
    /// After `/_matrix/client/v3/`.
    path: String,
    body: String,
}

/// What came in a room while the others were read without it. It is asked for
/// from the latest to the oldest, and an answer can hold less than there is.
struct Found {
    /// Up to where the room is read then.
    until: String,
    /// Where to go on.
    from: String,
    answers: usize,
    /// The latest first.
    events: Vec<Event>,
}

/// An event on its way. The number is the same if it is sent again, so that
/// the room gets it once.
struct Sending {
    number: String,
    body: String,
}

/// ferrixd says this of more than 256 KiB, and we of what takes too long to read.
const TOO_LARGE: &str = "HTTP response too large";

/// What came back.
struct Answer {
    /// 0 if nothing did.
    status: i64,
    body: Body,
    error: String,
    /// The homeserver wants us to wait so many milliseconds.
    wait: i64,
}

impl Answer {
    /// Nothing came back.
    fn none(error: &str) -> Self {
        Self {
            status: 0,
            body: Body::default(),
            error: error.to_owned(),
            wait: 0,
        }
    }

    /// Read what ferrixd tells about an answer; with the number of the request.
    fn read(event: &str) -> (i32, Self) {
        // The number comes at the end, behind what may be too long to read.
        // Inside of texts, the quotes would have a backslash.
        let id = event.rsplit_once("\"id\":").map_or("", |(_, id)| id);
        let id = Reader::new(id).integer() as i32;
        if event.len() > MAX_ANSWER {
            return (id, Self::none(TOO_LARGE));
        }
        let (mut status, mut wait) = (0, 0i64);
        let (mut error, mut body) = (None, Cow::Borrowed(""));
        let mut reader = Reader::new(event).max_escapes(MAX_ESCAPES);
        reader.object(|key, r| match key {
            "status" => status = r.integer(),
            "error" => error = Some(r.string().into_owned()),
            "body" => body = r.string(),
            "headers" => r.object(|key, r| match key {
                "retry-after" => wait = r.string().parse().unwrap_or(0),
                _ => r.skip(),
            }),
            _ => r.skip(),
        });
        if !reader.is_ok() {
            error = Some(TOO_LARGE.to_owned()); // too many escapes
        }
        if let Some(error) = error {
            return (id, Self::none(&error));
        }
        let escapes = || body.bytes().filter(|b| *b == b'\\').count();
        let body = match Body::read(&body) {
            Some(body) => body,
            None if escapes() > MAX_TEXT_ESCAPES => return (id, Self::none(TOO_LARGE)),
            None => Body::default(),
        };
        let answer = Self {
            status,
            error: matrix::clean(&shorten(
                &format!("{status} {} {}", body.errcode, body.error),
                200,
            )),
            wait: wait.saturating_mul(1000).max(body.retry_after_ms),
            body,
        };
        (id, answer)
    }

    fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// Whether another try can help.
    fn is_passing(&self) -> bool {
        matches!(self.status, 0 | 408 | 429 | 500..)
    }
}

/// Something from Matrix that is still to be shown.
struct Unread {
    link: usize,
    /// Who wrote it.
    name: String,
    /// `None`: here, messages are missing.
    event: Option<Event>,
}

#[derive(Default)]
struct Bridge {
    links: Vec<Link>,
    /// Whose messages do not matter, in lower case.
    ignore: Vec<String>,
    max_lines: usize,
    /// The account on Matrix, once the homeserver has said it.
    user: Option<String>,
    /// How far we have read. Empty: not yet.
    since: String,
    /// How often reading from there began without an end. If the answer is too
    /// much for the plugin or the server, it always will be.
    tries: u32,
    /// Requests without an answer yet, by number, with the time.
    open: Vec<(i32, Job, i64)>,
    last_sync: i64,
    sent: u32,
    /// The link whose turn it is to send.
    turn: usize,
    reading: Patience,
    writing: Patience,
    /// Display names, by user ID.
    names: HashMap<String, String>,
    /// Nothing more is read as long as there is something.
    unread: VecDeque<Unread>,
    /// Lines for channels.
    lines: VecDeque<(String, String)>,
    /// For the log.
    news: Vec<(fx::Level, String)>,
}

/// `#channel=room, …`. Every channel and room once.
fn read_links(setting: &str, news: &mut Vec<(fx::Level, String)>) -> Vec<Link> {
    let mut links: Vec<Link> = Vec::new();
    for entry in setting.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let (channel, room) = entry.split_once('=').unwrap_or((entry, ""));
        let (channel, room) = (fold(channel.trim()), room.trim().to_owned());
        let fits = channel.starts_with('#') && room.starts_with(['#', '!']) && room.len() <= 255;
        let taken = links.iter().any(|l| l.channel == channel || l.room == room);
        if !fits || taken || links.len() == MAX_ROOMS {
            news.push((fx::Level::Error, format!("`rooms`: cannot use {entry:?}")));
            continue;
        }
        links.push(Link {
            channel,
            room,
            id: None,
            is_plain: false,
            in_doubt: false,
            retry_at: 0,
            patience: Patience::default(),
            muted_until: 0,
            waiting: VecDeque::new(),
            sending: None,
            behind: None,
            found: None,
            said: String::new(),
        });
    }
    links
}

/// A filter that lets nothing through.
const NOTHING: &str = r#"{"types":[]}"#;
/// The events that matter.
const EVENTS: &str =
    r#""types":["m.room.message","m.sticker","m.room.encryption","m.room.encrypted"]"#;
/// So many of them are read at once.
const PER_ANSWER: usize = 20;
/// So many answers, at most, to read what a room has missed.
const MAX_ANSWERS: usize = 5;

/// For a path or a query.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            for digit in [byte >> 4, byte & 15] {
                out.push(char::from(b"0123456789ABCDEF"[usize::from(digit)]));
            }
        }
    }
    out
}

impl Bridge {
    fn load() -> Self {
        let mut news = Vec::new();
        let links = read_links(&fx::config_or("rooms", ""), &mut news);
        Self {
            links,
            ignore: config_list("ignore"),
            max_lines: config_num("max_lines", 6).clamp(1, 50) as usize,
            tries: stored("tries").and_then(|n| n.parse().ok()).unwrap_or(0),
            news,
            ..Self::default()
        }
    }

    fn is_open(&self, job: Job) -> bool {
        self.open.iter().any(|(_, open, _)| *open == job)
    }

    // ---------------------------------------------------------- what to ask

    /// What to ask the homeserver now. Call [`Self::asked`] if it was sent.
    fn next(&mut self, now: i64) -> Option<Request> {
        if self.links.is_empty() {
            return None;
        }
        if self.user.is_none() {
            let wanted = self.reading.is_over(now) && !self.is_open(Job::WhoAmI);
            return wanted.then(|| Request {
                job: Job::WhoAmI,
                method: "GET",
                path: "account/whoami".to_owned(),
                body: String::new(),
            });
        }
        let request = self.next_event(now);
        if request.is_some() {
            return request;
        }
        if !self.reading.is_over(now) {
            return None;
        }
        let out = |(i, link): (usize, &Link)| {
            let wanted = link.id.is_none() || link.in_doubt;
            (wanted && link.retry_at <= now && !self.is_open(Job::Join(i))).then_some(i)
        };
        if let Some(i) = self.links.iter().enumerate().find_map(out) {
            return Some(Request {
                job: Job::Join(i),
                method: "POST",
                path: format!("join/{}", quoted(&self.links[i].room)),
                body: "{}".to_owned(),
            });
        }
        for (i, link) in self.links.iter().enumerate() {
            if let Some(id) = link.unclear()
                && link.retry_at <= now
                && !self.is_open(Job::Look(i))
            {
                return Some(Request {
                    job: Job::Look(i),
                    method: "GET",
                    path: format!("rooms/{}/state/m.room.encryption", quoted(id)),
                    body: String::new(),
                });
            }
        }
        if !self.unread.is_empty() {
            return None;
        }
        self.next_catch_up(now).or_else(|| self.next_sync(now))
    }

    /// What came in a room while the others were read without it.
    fn next_catch_up(&mut self, now: i64) -> Option<Request> {
        // An open one may move the place up to which the room is missing.
        if self.since.is_empty() || self.is_open(Job::Sync) {
            return None;
        }
        for i in 0..self.links.len() {
            let job = Job::CatchUp(i);
            if self.links[i].retry_at > now || self.is_open(job) {
                continue;
            }
            let link = &mut self.links[i];
            if link.found.is_none() && link.behind.as_ref() == Some(&self.since) {
                link.behind = None;
            }
            if link.ready().is_none() || link.behind.is_none() {
                continue;
            }
            let found = link.found.get_or_insert_with(|| Found {
                until: self.since.clone(),
                from: self.since.clone(),
                answers: 0,
                events: Vec::new(),
            });
            let limit = PER_ANSWER - found.events.len();
            let from = quoted(&found.from);
            if let (Some(id), Some(to)) = (link.ready(), &link.behind) {
                let filter = format!(r#"{{{EVENTS},"lazy_load_members":true}}"#);
                let path = format!(
                    "rooms/{}/messages?dir=b&limit={limit}&from={from}&to={}&filter={}",
                    quoted(id),
                    quoted(to),
                    quoted(&filter)
                );
                return Some(Request {
                    job,
                    method: "GET",
                    path,
                    body: String::new(),
                });
            }
        }
        None
    }

    /// The event on its way, or a new one from what waits.
    fn next_event(&mut self, now: i64) -> Option<Request> {
        let sending = |(_, job, _): &(i32, Job, i64)| matches!(job, Job::Send(_));
        if !self.writing.is_over(now) || self.open.iter().any(sending) {
            return None;
        }
        let count = self.links.len();
        let at = (0..count).map(|i| (self.turn + i) % count).find(|i| {
            let link = &self.links[*i];
            let wanted = link.sending.is_some() || !link.waiting.is_empty();
            link.ready().is_some() && link.muted_until <= now && wanted
        })?;
        self.turn = at + 1;
        let link = &mut self.links[at];
        if link.sending.is_none() {
            let waiting = &mut link.waiting;
            let bot = waiting[0].bot;
            let mut size = 0;
            let fits = |line: &&Line| {
                let first = size == 0;
                size += line.nick.len() + line.text.len() + 10;
                line.bot == bot && (first || size <= EVENT_SIZE)
            };
            let lines = waiting.iter().take(PER_EVENT).take_while(fits).count();
            let lines: Vec<Line> = waiting.drain(..lines).collect();
            self.sent += 1;
            link.sending = Some(Sending {
                number: format!("ferrixd-{now}-{}", self.sent),
                body: irc::event(&lines),
            });
        }
        let sending = link.sending.as_ref()?;
        let id = link.ready()?;
        Some(Request {
            job: Job::Send(at),
            method: "PUT",
            path: format!(
                "rooms/{}/send/m.room.message/{}",
                quoted(id),
                sending.number
            ),
            body: sending.body.clone(),
        })
    }

    /// Wait for news of all rooms.
    fn next_sync(&mut self, now: i64) -> Option<Request> {
        // The rooms begin together, but the others do not wait for one that has
        // failed.
        let first = |(_, job, _): &(i32, Job, i64)| match job {
            Job::Send(_) => false,
            job => job
                .asks_of()
                .is_none_or(|link| self.links[link].patience.step == 0),
        };
        if self.open.iter().any(first) || now - self.last_sync < 1000 {
            return None;
        }
        let ids: Vec<String> = self
            .links
            .iter()
            .filter_map(|l| Some(json::quote(l.current()?)))
            .collect();
        if ids.is_empty() {
            return None;
        }
        // A failure counts once, an answer that is too large twice.
        if self.tries >= 6 {
            // What is there cannot be read. Go on with what comes now.
            self.news.push((
                fx::Level::Warn,
                "skipped messages from Matrix that are too large".to_owned(),
            ));
            self.since.clear();
            self.tries = 0;
        }
        let ids = ids.join(",");
        // At first only the place to go on from, without any messages.
        let (timeline, state) = if self.since.is_empty() {
            (NOTHING.to_owned(), NOTHING)
        } else {
            let limit = [PER_ANSWER, PER_ANSWER, 4, 4, 1, 1][self.tries as usize];
            // Not those that we have left, or could not enter.
            let late =
                |l: &&mut Link| l.current().is_none() && (l.id.is_some() || l.patience.step > 0);
            for link in self.links.iter_mut().filter(late) {
                link.behind.get_or_insert_with(|| self.since.clone());
            }
            (
                format!(r#"{{{EVENTS},"limit":{limit}}}"#),
                // The names of those who wrote something.
                r#"{"types":["m.room.member"],"lazy_load_members":true,"include_redundant_members":true}"#,
            )
        };
        let filter = format!(
            r#"{{"presence":{NOTHING},"account_data":{NOTHING},"room":{{"rooms":[{ids}],"timeline":{timeline},"state":{state},"ephemeral":{NOTHING},"account_data":{NOTHING}}}}}"#
        );
        let mut path = format!("sync?filter={}", quoted(&filter));
        if !self.since.is_empty() {
            path += &format!("&timeout={POLL}&since={}", quoted(&self.since));
        }
        Some(Request {
            job: Job::Sync,
            method: "GET",
            path,
            body: String::new(),
        })
    }

    fn asked(&mut self, id: i32, job: Job, now: i64) {
        self.open.push((id, job, now));
        if job == Job::Sync {
            self.last_sync = now;
            self.set_tries(self.tries + 1);
        }
    }

    // --------------------------------------------------------- what came back

    fn answered(&mut self, id: i32, answer: &Answer, now: i64) {
        let Some(at) = self.open.iter().position(|(open, _, _)| *open == id) else {
            return;
        };
        let (_, job, _) = self.open.swap_remove(at);
        self.finish(job, answer, now);
    }

    /// Give up requests whose answer never came.
    fn tidy(&mut self, now: i64) {
        let lost = |(_, _, since): &(i32, Job, i64)| now - since > LOST;
        while let Some(at) = self.open.iter().position(lost) {
            let (_, job, _) = self.open.swap_remove(at);
            self.finish(job, &Answer::none(NO_ANSWER), now);
        }
    }

    fn finish(&mut self, job: Job, answer: &Answer, now: i64) {
        if answer.status == 401 {
            // The token is wrong or no longer good. Somebody may repair it on
            // the side of the homeserver.
            self.trouble(job, answer, now, LONG_WAIT);
            self.user = None;
            return;
        }
        match job {
            Job::WhoAmI if answer.is_ok() && !answer.body.user_id.is_empty() => {
                self.enter(&answer.body.user_id);
            }
            Job::WhoAmI => self.trouble(job, answer, now, 0),
            Job::Join(link) => self.joined(link, answer, now),
            Job::Look(link) => self.looked(link, answer, now),
            Job::CatchUp(link) => self.caught_up(link, answer, now),
            Job::Send(link) => self.delivered(link, answer, now),
            Job::Sync => self.synced(answer, now),
        }
    }

    /// Something is wrong: wait, longer each time, and say so once.
    fn trouble(&mut self, job: Job, answer: &Answer, now: i64, at_least: i64) {
        let patience = if matches!(job, Job::Send(_)) {
            &mut self.writing
        } else {
            &mut self.reading
        };
        if patience.step == 0 {
            let what = match job {
                Job::WhoAmI => "the homeserver does not accept us",
                Job::Join(_) => "cannot enter a room",
                Job::Look(_) => "cannot ask whether a room is encrypted",
                Job::CatchUp(_) | Job::Sync => "cannot read from Matrix",
                Job::Send(_) => "cannot write to Matrix",
            };
            self.news
                .push((fx::Level::Warn, format!("{what}: {}", answer.error)));
        }
        patience.lose(now, at_least.max(answer.wait));
    }

    /// We know who we are. Go on where that account was.
    fn enter(&mut self, user: &str) {
        self.reading = Patience::default();
        self.news
            .push((fx::Level::Info, format!("connected to Matrix as {user}")));
        let since = stored("since").unwrap_or_default();
        self.since = match since.split_once('\t') {
            Some((of, since)) if of == user => since.to_owned(),
            _ => String::new(),
        };
        self.user = Some(user.to_owned());
    }

    fn joined(&mut self, link: usize, answer: &Answer, now: i64) {
        let id = &answer.body.room_id;
        if answer.is_ok() && self.link_of(id).is_some_and(|other| other != link) {
            // By its alias and by its ID. What is found out about the room
            // would reach only one of them.
            let room = &self.links[link].room;
            let why = format!("cannot use {room}: another channel has the same room");
            self.leave(link, now, why);
        } else if answer.is_ok() && !id.is_empty() {
            let joined = &mut self.links[link];
            joined.in_doubt = false;
            joined.patience = Patience::default();
            if joined.id.as_ref() != Some(id) {
                // What is known of the room before says nothing of this one,
                // nor does an answer that is still to come.
                if joined.id.is_some() {
                    joined.behind = None;
                    joined.found = None;
                }
                joined.id = Some(id.clone());
                joined.is_plain = false;
                if !self.since.is_empty() {
                    // The others may just be read without it.
                    joined.behind.get_or_insert_with(|| self.since.clone());
                }
                self.forget(link);
            }
        } else if answer.is_passing() {
            let what = format!("cannot enter {}", self.links[link].room);
            self.stumble(link, &what, answer, now);
        } else {
            let room = self.links[link].room.clone();
            self.leave(link, now, format!("cannot enter {room}: {}", answer.error));
        }
    }

    /// People in an encrypted room rely on it that nobody else reads along.
    fn looked(&mut self, link: usize, answer: &Answer, now: i64) {
        let room = &self.links[link].room;
        if answer.status == 404 && answer.body.errcode == "M_NOT_FOUND" {
            let link = &mut self.links[link];
            link.is_plain = true;
            link.patience = Patience::default();
            link.said.clear();
            return;
        }
        let unknown = format!("cannot tell if {room} is encrypted");
        if answer.is_passing() {
            self.stumble(link, &unknown, answer, now);
            return;
        }
        let why = if answer.is_ok() {
            format!("{room} is encrypted: the bridge cannot be used there")
        } else {
            format!("{unknown}: {}", answer.error)
        };
        let channel = &self.links[link].channel;
        self.lines.retain(|(of, _)| of != channel);
        self.unread.retain(|unread| unread.link != link);
        self.leave(link, now, why);
    }

    fn caught_up(&mut self, link: usize, answer: &Answer, now: i64) {
        let body = &answer.body;
        // Another try would be too much, too.
        let is_lost = answer.error.contains(TOO_LARGE) || answer.error == NO_ANSWER;
        if !answer.is_ok() && !is_lost && answer.is_passing() {
            let what = format!("cannot read from {}", self.links[link].room);
            self.stumble(link, &what, answer, now);
            return;
        }
        self.learn_names(&body.state);
        let late = &mut self.links[link];
        let Some(mut found) = late.found.take() else {
            return;
        };
        late.patience = Patience::default();
        found.answers += 1;
        found.events.extend(body.chunk.iter().cloned());
        found.events.truncate(PER_ANSWER);
        // Those before one that is too old would not be shown anyway.
        let is_old = |event: &Event| now - event.sent > MAX_AGE;
        let there_is_more = !found.events.last().is_some_and(is_old)
            && !body.end.is_empty()
            && body.end != found.from
            && late.behind.as_ref() != Some(&body.end);
        if answer.is_ok() {
            late.said.clear();
            if there_is_more && found.events.len() < PER_ANSWER && found.answers < MAX_ANSWERS {
                found.from.clone_from(&body.end);
                late.found = Some(found);
                return;
            }
        } else {
            self.complain(link, format!("lost messages: {}", answer.error));
        }
        // The others may have been read further since.
        self.links[link].behind = Some(found.until);
        if there_is_more || !answer.is_ok() {
            self.miss(link);
        }
        self.read_room(link, found.events.iter().rev(), now);
    }

    /// What was asked about the room of a link does not matter any more.
    fn forget(&mut self, link: usize) {
        self.open.retain(|(_, job, _)| job.asks_of() != Some(link));
    }

    /// A request for one room failed, but can work later. The others go on.
    fn stumble(&mut self, link: usize, what: &str, answer: &Answer, now: i64) {
        let patience = &mut self.links[link].patience;
        let first = patience.step == 0;
        patience.lose(now, answer.wait);
        self.links[link].retry_at = self.links[link].patience.until;
        if first {
            self.complain(link, format!("{what}: {}", answer.error));
        }
    }

    fn complain(&mut self, link: usize, text: String) {
        let link = &mut self.links[link];
        if link.said != text {
            link.said.clone_from(&text);
            self.news.push((fx::Level::Warn, text));
        }
    }

    /// We are not in a room, or no longer. The others go on.
    fn leave(&mut self, link: usize, now: i64, why: String) {
        let left = &mut self.links[link];
        left.id = None;
        left.is_plain = false;
        left.in_doubt = false;
        left.patience = Patience::default();
        left.retry_at = now + LONG_WAIT;
        left.sending = None;
        left.behind = None;
        left.found = None;
        self.forget(link);
        self.complain(link, why);
    }

    fn delivered(&mut self, at: usize, answer: &Answer, now: i64) {
        if !answer.is_ok() && answer.is_passing() {
            self.trouble(Job::Send(at), answer, now, 0);
            return;
        }
        self.writing = Patience::default();
        let link = &mut self.links[at];
        if link.sending.take().is_none() {
            return; // we have left the room since
        }
        if answer.is_ok() {
            link.muted_until = 0;
            link.said.clear();
        } else {
            if answer.status == 403 {
                // Not allowed to write, or no longer there: then the answer to
                // another JOIN tells. Until then, go on reading.
                link.muted_until = now + LONG_WAIT;
                link.in_doubt = true;
                link.retry_at = now;
            }
            let why = format!("{} does not take a message: {}", link.room, answer.error);
            self.complain(at, why);
        }
    }

    fn synced(&mut self, answer: &Answer, now: i64) {
        let next = answer.body.next_batch.as_str();
        if !answer.is_ok() || next.is_empty() {
            if answer.status == 400 {
                self.since.clear(); // of a homeserver that was set up anew
            }
            if answer.error.contains(TOO_LARGE) {
                // Again at once, for the latest messages only, or then without.
                let text = "too much news from Matrix: older messages are left out";
                self.news.push((fx::Level::Warn, text.to_owned()));
                self.set_tries(self.tries + 1);
                return;
            }
            // The answer counts only if it can be at fault.
            if !answer.is_ok() && answer.error != NO_ANSWER {
                self.set_tries(0);
            }
            self.trouble(Job::Sync, answer, now, 0);
            return;
        }
        self.reading = Patience::default();
        self.set_tries(0);
        let first = self.since.is_empty();
        if next != self.since {
            next.clone_into(&mut self.since);
            let user = self.user.as_deref().unwrap_or_default();
            // Before the messages: rather one too few than one for ever.
            fx::kv_set("since", format!("{user}\t{next}"));
        }
        for id in &answer.body.left {
            if let Some(link) = self.link_of(id) {
                let why = format!("no longer in {}", self.links[link].room);
                self.leave(link, now, why);
            }
        }
        for room in answer.body.joined.iter().filter(|_| !first) {
            if let Some(link) = self.link_of(&room.id) {
                self.learn_names(&room.state);
                // Fine if the first is so old that those before it would not be shown.
                let oldest = room.timeline.first().map_or(0, |event| event.sent);
                if room.limited && now - oldest <= MAX_AGE {
                    self.miss(link);
                }
                self.read_room(link, room.timeline.iter(), now);
            }
        }
    }

    fn link_of(&self, id: &str) -> Option<usize> {
        self.links.iter().position(|l| l.id.as_deref() == Some(id))
    }

    fn set_tries(&mut self, tries: u32) {
        if self.tries != tries {
            self.tries = tries;
            fx::kv_set("tries", tries.to_string());
        }
    }

    fn learn_names(&mut self, state: &[Event]) {
        if self.names.len() > 500 {
            self.names.clear();
        }
        for event in state.iter().filter(|e| e.kind == "m.room.member") {
            let name = matrix::name(&event.content.displayname, &event.state_key);
            self.names.insert(event.state_key.clone(), name);
        }
    }

    /// Tell the channel that messages are missing here.
    fn miss(&mut self, link: usize) {
        self.unread.push_back(Unread {
            link,
            name: String::new(),
            event: None,
        });
    }

    /// The news of a room, the oldest first.
    fn read_room<'a>(&mut self, link: usize, news: impl Iterator<Item = &'a Event>, now: i64) {
        for event in news {
            let sender = event.sender.as_str();
            if event.kind.starts_with("m.room.encrypt") {
                // Anybody can claim that: ask the homeserver. Until it answers,
                // the lines for the channel wait, too.
                self.links[link].is_plain = false;
                continue;
            }
            if self.user.as_deref() == Some(sender)
                || self.ignore.contains(&sender.to_ascii_lowercase())
                || now - event.sent > MAX_AGE
            {
                continue;
            }
            let name = match self.names.get(sender) {
                Some(name) => name.clone(),
                None => matrix::name("", sender),
            };
            self.unread.push_back(Unread {
                link,
                name,
                event: Some(event.clone()),
            });
        }
    }

    /// Show what was read, as much as one call may.
    fn show_unread(&mut self) {
        let mut size = 0;
        while size < SHOWN_PER_CALL {
            let Some(Unread { link, name, event }) = self.unread.pop_front() else {
                break;
            };
            let Some(event) = event else {
                self.put(link, MISSING.get());
                continue;
            };
            size += event.content.size();
            if let Some(said) = Said::read(&event) {
                self.show(link, &name, &said);
            }
        }
    }

    /// Put a message into the channel.
    fn show(&mut self, link: usize, name: &str, said: &Said) {
        let mut text = said.text.clone();
        if let Some(file) = &said.file {
            text = FILE.fill(&[("name", file), ("text", &text)]);
        }
        if said.edited {
            text = EDITED.fill(&[("text", &text)]);
        }
        let more = |count: usize| MORE.fill(&[("count", &count.to_string())]);
        for line in matrix::lines(name, said.action, &text, self.max_lines, more) {
            self.put(link, line);
        }
    }

    fn put(&mut self, link: usize, line: String) {
        if self.lines.len() == MAX_LINES_WAITING {
            self.lines.pop_front();
        }
        self.lines
            .push_back((self.links[link].channel.clone(), line));
    }

    // --------------------------------------------------------------- IRC

    /// Somebody wrote in a channel. `line` is asked for only if it is one of
    /// ours.
    fn heard(&mut self, channel: &str, line: impl FnOnce() -> Option<Line>) -> bool {
        let channel = fold(channel);
        let Some(link) = self.links.iter_mut().find(|l| l.channel == channel) else {
            return false;
        };
        let Some(line) = line() else {
            return false;
        };
        if link.waiting.len() == MAX_WAITING {
            link.waiting.pop_front();
        }
        link.waiting.push_back(line);
        true
    }

    /// The next lines for one channel, as many as the bot can say at once, and
    /// where they are in `lines`.
    fn next_lines(&self) -> Option<(&str, String, Range<usize>)> {
        let waits = |channel: &str| {
            let mut links = self.links.iter();
            links.any(|l| l.channel == channel && l.unclear().is_some())
        };
        let start = self.lines.iter().position(|(of, _)| !waits(of))?;
        let (channel, first) = &self.lines[start];
        let (mut text, mut end) = (first.clone(), start + 1);
        for (other, line) in self.lines.iter().skip(end).take(LINES_PER_SAY - 1) {
            if other != channel || text.len() + 1 + line.len() > MAX_SAY {
                break;
            }
            text.push('\n');
            text.push_str(line);
            end += 1;
        }
        Some((channel, text, start..end))
    }

    /// Do what is to be done, as much as the server allows in one call.
    fn work(&mut self, now: i64) {
        self.tidy(now);
        self.show_unread();
        let mut left = ACTIONS_PER_CALL;
        while left > 0 {
            let Some((channel, text, lines)) = self.next_lines() else {
                break;
            };
            // It may have been kicked, or [plugins.bots] does not name it.
            let missing = bot::nick().is_some_and(|bot| !is_member(channel, &bot));
            if missing && (left < 2 || !fx::bot_join(channel)) || !fx::bot_send(channel, &text) {
                break;
            }
            self.lines.drain(lines);
            left -= 1 + usize::from(missing);
        }
        while left > 0 {
            let Some(request) = self.next(now) else {
                break;
            };
            match send(&request) {
                Ok(id) => self.asked(id, request.job, now),
                Err(HttpError::Busy) => break,
                Err(_) => {
                    let refused = Answer::none(
                        "ferrixd refused the request; look at `homeserver`, \
                         [plugins.grants] and [plugins.http]",
                    );
                    self.trouble(request.job, &refused, now, LONG_WAIT);
                }
            }
            left -= 1;
        }
        for (level, text) in self.news.drain(..) {
            log_at(level, &format!("matrix-bridge: {text}"));
        }
    }

    fn describe(&self, channel: &str) -> String {
        let channel = fold(channel);
        let Some(link) = self.links.iter().find(|l| l.channel == channel) else {
            return UNLINKED.get();
        };
        let works = link.ready().is_some()
            && link.muted_until == 0
            && link.patience.step == 0
            && self.reading.step == 0
            && self.writing.step == 0;
        let text = if works { LINKED } else { WAITING };
        text.fill(&[("channel", &link.channel), ("room", &link.room)])
    }
}

/// Send a request; returns its number.
fn send(request: &Request) -> Result<i32, HttpError> {
    let server = fx::config_or("homeserver", "");
    let server = server.trim().trim_end_matches('/');
    let url = format!("{server}/_matrix/client/v3/{}", request.path);
    let token = fx::config_or("access_token", "");
    fx::http_request(&HttpRequest {
        method: request.method,
        url: &url,
        headers: &[
            ("Authorization", &format!("Bearer {}", token.trim())),
            ("Content-Type", "application/json"),
        ],
        body: &request.body,
    })
}

// ------------------------------------------------------------------ hooks

thread_local! {
    static BRIDGE: RefCell<Option<Bridge>> = const { RefCell::new(None) };
}

fn bridge<T>(work: impl FnOnce(&mut Bridge) -> T) -> T {
    with_loaded(&BRIDGE, Bridge::load, work)
}

plugin_common::bot_plugin!(COMMANDS);

fx::hook!(ferrix_on_message_v2, |ev| {
    let (nick, channel) = (ev.str("source"), ev.str("target"));
    bridge(|bridge| {
        let heard = bridge.heard(channel, || {
            if bot::nick().is_some_and(|own| fold(&own) == fold(nick)) {
                return None;
            }
            // Nobody in such a channel (`+a`) sees who writes.
            let modes = fx::channel_info(channel);
            let modes = modes.as_ref().map_or("", |info| info.str("modes"));
            let hidden = modes.split(' ').next().unwrap_or("").contains('a');
            let shown = if hidden { "anonymous" } else { nick };
            Line::read(shown, is_bot(nick), ev.str("text"))
        });
        if heard {
            bridge.work(fx::now_ms());
        }
    });
});

// As a text: a tree of the JSON would take too many instructions.
fx::hook_raw!(ferrix_on_http_response, |event| {
    let (id, answer) = Answer::read(event);
    let now = fx::now_ms();
    bridge(|bridge| {
        bridge.answered(id, &answer, now);
        if event.len() <= LONG_ANSWER {
            bridge.work(now);
        }
    });
});

fx::hook!(ferrix_on_timer, |_ev| bridge(
    |bridge| bridge.work(fx::now_ms())
));

fx::hook!(ferrix_on_bot_command, |ev| {
    let call = Call::read(ev);
    // The name of a room is for those who are in the channel.
    let channel = call.channel.filter(|c| is_member(c, call.source));
    call.answer(&channel.map_or_else(
        || UNLINKED.get(),
        |channel| bridge(|bridge| bridge.describe(channel)),
    ));
});

#[cfg(test)]
mod tests;
