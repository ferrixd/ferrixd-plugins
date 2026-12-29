//! Commands of bots (plugin ABI 6).
//!
//! A plugin with a bot in `[plugins.bots]` offers its commands to clients,
//! which complete and check them. Without one, the same things work as
//! `!commands`, and the server itself speaks.

use std::cell::RefCell;

use ferrixd_plugin::{self as fx, Json, json};

use crate::{Text, fold};

/// The new function of ABI 6. The SDK has it from 1.3 on; until that is
/// published, it is declared here.
#[cfg(target_arch = "wasm32")]
mod raw {
    #[link(wasm_import_module = "ferrix")]
    unsafe extern "C" {
        pub fn bot_commands(ptr: *const u8, len: i32) -> i32;
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod raw {
    /// For unit tests: there is no server.
    pub unsafe fn bot_commands(_ptr: *const u8, _len: i32) -> i32 {
        0
    }
}

// ----------------------------------------------------- describing commands

/// A description in two languages (`language`). Not one of the texts that
/// can be replaced.
#[derive(Clone, Copy)]
pub struct Words {
    pub en: &'static str,
    pub de: &'static str,
}

impl Words {
    fn get(self) -> &'static str {
        let Self { en, de } = self;
        Text { key: "", en, de }.in_language(&fx::config_or("language", "en"))
    }
}

/// Where a command can be called.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// In a channel: for all to see, or between the caller and the bot.
    Channel,
    /// Only between the caller and the bot, about a channel.
    Quiet,
    /// Everywhere, also in a conversation with the bot.
    Anywhere,
    /// Only between the caller and the bot, about a channel or not.
    Alone,
}

/// Who can call a command. The server checks it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Anybody,
    Account,
    Operator,
}

pub struct Opt {
    pub name: &'static str,
    /// `string`, `int`, `bool`, `user` or `channel`
    pub kind: &'static str,
    pub required: bool,
    pub about: Words,
}

pub struct Command {
    pub name: &'static str,
    pub about: Words,
    pub place: Place,
    pub who: Who,
    pub options: &'static [Opt],
}

impl Command {
    fn to_json(&self) -> Json {
        let contexts: &[&str] = match self.place {
            Place::Channel => &["public", "private"],
            Place::Quiet => &["private"],
            Place::Anywhere => &["public", "private", "pm"],
            Place::Alone => &["private", "pm"],
        };
        let options = self.options.iter().map(|o| {
            json::object([
                ("name", o.name.into()),
                ("type", o.kind.into()),
                ("required", o.required.into()),
                ("description", o.about.get().into()),
            ])
        });
        let requires = match self.who {
            Who::Anybody => json::object([]),
            Who::Account => json::object([("account", true.into())]),
            Who::Operator => json::object([("min-channel-rank", "op".into())]),
        };
        json::object([
            ("name", self.name.into()),
            ("description", self.about.get().into()),
            (
                "contexts",
                Json::Array(contexts.iter().map(|c| (*c).into()).collect()),
            ),
            ("options", Json::Array(options.collect())),
            ("requires", requires),
        ])
    }
}

/// The list as the server takes it.
#[must_use]
pub fn list(commands: &[Command]) -> String {
    let commands = commands.iter().map(Command::to_json).collect();
    json::object([("commands", Json::Array(commands))]).to_json()
}

/// Tell the server the commands. The server logs what is wrong with them.
pub fn describe(commands: &[Command]) {
    let json = list(commands);
    // SAFETY: the pointer and the length are those of `json`, which lives
    // longer than the call, and the server only reads.
    unsafe { raw::bot_commands(json.as_ptr(), json.len() as i32) };
}

/// The hooks that every plugin with commands needs.
#[macro_export]
macro_rules! bot_plugin {
    ($commands:expr) => {
        $crate::fx_sdk::hook!(ferrix_on_load, |_ev| $crate::bot::describe($commands));
        $crate::fx_sdk::hook!(ferrix_on_bot_status, |ev| $crate::bot::status(ev));
    };
}

// ---------------------------------------------------------------- calls

/// A call of a command, checked by the server.
pub struct Call<'a> {
    pub source: &'a str,
    pub account: Option<&'a str>,
    /// `None` in a conversation with the bot.
    pub channel: Option<&'a str>,
    /// Whether everybody in the channel sees it.
    pub public: bool,
    pub command: &'a str,
    options: &'a Json,
    msgid: Option<&'a str>,
}

impl<'a> Call<'a> {
    #[must_use]
    pub fn read(event: &'a Json) -> Self {
        Self {
            source: event.str("source"),
            account: event.opt_str("account"),
            channel: event.opt_str("channel"),
            public: event.str("context") == "public",
            command: event.str("command"),
            options: event.get("options"),
            msgid: event.opt_str("msgid"),
        }
    }

    /// An option with text, a nick or a channel; empty if it was left out.
    #[must_use]
    pub fn text(&self, option: &str) -> &'a str {
        self.options.str(option).trim()
    }

    #[must_use]
    pub fn number(&self, option: &str) -> Option<i64> {
        self.options.get(option).as_i64()
    }

    #[must_use]
    pub fn flag(&self, option: &str) -> bool {
        self.options.get(option).as_bool() == Some(true)
    }

    /// The key and the name of the caller, like [`crate::identity`].
    #[must_use]
    pub fn identity(&self) -> (String, String) {
        crate::identity_of(self.source, self.account.map(str::to_owned))
    }

    /// Answer where the call came from: to all, or to the caller alone.
    pub fn answer(&self, text: &str) -> bool {
        let json = self.answer_json(text);
        // SAFETY: as in `describe`.
        unsafe { fx::raw::bot_say(json.as_ptr(), json.len() as i32) == 0 }
    }

    fn answer_json(&self, text: &str) -> String {
        let mut target = self.source;
        let mut context = None;
        match self.channel {
            Some(channel) if self.public => target = channel,
            other => context = other,
        }
        let mut fields = vec![
            ("target".to_owned(), target.into()),
            ("text".to_owned(), text.into()),
        ];
        if let Some(msgid) = self.msgid {
            fields.push(("reply_to".to_owned(), msgid.into()));
        }
        if let Some(channel) = context {
            fields.push(("channel_context".to_owned(), channel.into()));
        }
        Json::Object(fields.into_iter().collect()).to_json()
    }
}

// ---------------------------------------------------------------- speaking

thread_local! {
    /// The nick of the bot while it is there.
    static NICK: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Take note of `ferrix_on_bot_status`.
pub fn status(event: &Json) {
    let there = event.get("connected").as_bool() == Some(true);
    let nick = event.str("nick");
    NICK.set((there && !nick.is_empty()).then(|| nick.to_owned()));
}

/// The nick of the bot, if there is one and it is connected.
#[must_use]
pub fn nick() -> Option<String> {
    NICK.with_borrow(Clone::clone)
}

/// Say something in a channel or to a nick: as the bot if it is there, else
/// as the server (`send_message`).
pub fn say(target: &str, text: &str) -> bool {
    let there = nick().is_some_and(|bot| {
        !target.starts_with(['#', '&'])
            || fx::channel_members(target)
                .is_some_and(|members| members.iter().any(|m| fold(m) == fold(&bot)))
    });
    (there && fx::bot_send(target, text)) || fx::send_message(target, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: Words = Words {
        en: "Say hello",
        de: "Sag hallo",
    };

    #[test]
    fn the_list_has_what_the_server_wants() {
        let commands = [Command {
            name: "hello",
            about: HELLO,
            place: Place::Quiet,
            who: Who::Operator,
            options: &[Opt {
                name: "nick",
                kind: "user",
                required: true,
                about: HELLO,
            }],
        }];
        let list = Json::parse(&list(&commands)).unwrap();
        let hello = list.get("commands").at(0);
        assert_eq!(hello.str("name"), "hello");
        assert_eq!(hello.str("description"), "Say hello");
        assert_eq!(hello.get("contexts").strings(), ["private"]);
        assert_eq!(hello.get("requires").str("min-channel-rank"), "op");
        assert_eq!(hello.get("options").at(0).str("type"), "user");
    }

    #[test]
    fn answers_go_where_the_call_came_from() {
        let answer = |context: &str, channel: Json| {
            let event = json::object([
                ("source", "ada".into()),
                ("context", context.into()),
                ("channel", channel),
                ("msgid", "m1".into()),
            ]);
            Json::parse(&Call::read(&event).answer_json("hi")).unwrap()
        };
        let public = answer("public", "#x".into());
        assert_eq!((public.str("target"), public.str("reply_to")), ("#x", "m1"));
        assert!(public.get("channel_context").is_null());
        let private = answer("private", "#x".into());
        assert_eq!(private.str("target"), "ada");
        assert_eq!(private.str("channel_context"), "#x");
        let pm = answer("pm", Json::Null);
        assert_eq!(pm.str("target"), "ada");
        assert!(pm.get("channel_context").is_null());
    }
}
