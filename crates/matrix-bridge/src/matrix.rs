//! From Matrix to IRC: a message event, as lines for a channel.

use plugin_common::shorten;

use ferrixd_plugin::json::Reader;

use crate::MAX_TEXT_ESCAPES;

/// The server cuts what its bot says after so many bytes.
const LINE: usize = 400;
const MAX_NAME: usize = 32;
/// More characters of one message are not looked at.
const MAX_TEXT: usize = 2000;

/// What comes from a homeserver, whatever was asked: the fields we need.
#[derive(Default)]
pub struct Body {
    pub errcode: String,
    pub error: String,
    pub retry_after_ms: i64,
    pub user_id: String,
    pub room_id: String,
    pub next_batch: String,
    pub joined: Vec<Room>,
    /// Rooms in which the account is no longer.
    pub left: Vec<String>,
    /// What was asked of one room only, the latest first, and who wrote it.
    pub chunk: Vec<Event>,
    pub state: Vec<Event>,
    /// Where to go on, if there can be more in front of `chunk`.
    pub end: String,
}

/// The news of a room.
#[derive(Default)]
pub struct Room {
    pub id: String,
    pub state: Vec<Event>,
    /// Whether there were more before those in `timeline`.
    pub limited: bool,
    pub timeline: Vec<Event>,
}

#[derive(Clone, Default)]
pub struct Event {
    pub kind: String,
    pub sender: String,
    pub state_key: String,
    pub sent: i64,
    pub content: Content,
}

#[derive(Clone, Default)]
pub struct Content {
    pub displayname: String,
    msgtype: String,
    body: String,
    filename: String,
    /// In place of the rest, if this is an edit.
    new: Option<Box<Content>>,
    is_edit: bool,
    is_reply: bool,
}

impl Body {
    /// `None` if it is no JSON.
    pub fn read(text: &str) -> Option<Self> {
        let mut body = Self::default();
        let mut reader = Reader::new(text).max_escapes(MAX_TEXT_ESCAPES);
        reader.object(|key, r| match key {
            "errcode" => body.errcode = r.string().into_owned(),
            "error" => body.error = r.string().into_owned(),
            "retry_after_ms" => body.retry_after_ms = r.integer(),
            "user_id" => body.user_id = r.string().into_owned(),
            "room_id" => body.room_id = r.string().into_owned(),
            "next_batch" => body.next_batch = r.string().into_owned(),
            "chunk" => r.array(|r| body.chunk.push(Event::read(r))),
            "state" => r.array(|r| body.state.push(Event::read(r))),
            "end" => body.end = r.string().into_owned(),
            "rooms" => r.object(|key, r| match key {
                "join" => r.object(|id, r| body.joined.push(Room::read(id, r))),
                "leave" => r.object(|id, r| {
                    body.left.push(id.to_owned());
                    r.skip();
                }),
                _ => r.skip(),
            }),
            _ => r.skip(),
        });
        reader.finish().then_some(body)
    }
}

impl Room {
    fn read(id: &str, r: &mut Reader) -> Self {
        let mut room = Self {
            id: id.to_owned(),
            ..Self::default()
        };
        r.object(|key, r| match key {
            "state" => r.object(|key, r| match key {
                "events" => r.array(|r| room.state.push(Event::read(r))),
                _ => r.skip(),
            }),
            "timeline" => r.object(|key, r| match key {
                "events" => r.array(|r| room.timeline.push(Event::read(r))),
                "limited" => room.limited = r.boolean(),
                _ => r.skip(),
            }),
            _ => r.skip(),
        });
        room
    }
}

impl Event {
    fn read(r: &mut Reader) -> Self {
        let mut event = Self::default();
        r.object(|key, r| match key {
            "type" => event.kind = r.string().into_owned(),
            "sender" => event.sender = r.string().into_owned(),
            "state_key" => event.state_key = r.string().into_owned(),
            "origin_server_ts" => event.sent = r.integer(),
            "content" => event.content = Content::read(r, true),
            _ => r.skip(),
        });
        event
    }
}

impl Content {
    /// About how long it is.
    pub fn size(&self) -> usize {
        self.body.len() + self.new.as_ref().map_or(0, |new| new.body.len())
    }

    fn read(r: &mut Reader, outer: bool) -> Self {
        let mut content = Self::default();
        r.object(|key, r| match key {
            "displayname" => content.displayname = r.string().into_owned(),
            "msgtype" => content.msgtype = r.string().into_owned(),
            "body" => content.body = r.string().into_owned(),
            "filename" => content.filename = r.string().into_owned(),
            "m.new_content" if outer => content.new = Some(Box::new(Self::read(r, false))),
            "m.relates_to" => r.object(|key, r| match key {
                "rel_type" => content.is_edit = r.string().into_owned() == "m.replace",
                "m.in_reply_to" => {
                    content.is_reply = true;
                    r.skip();
                }
                _ => r.skip(),
            }),
            _ => r.skip(),
        });
        content
    }
}

/// What somebody wrote in a room.
#[derive(Debug, PartialEq, Eq)]
pub struct Said {
    /// `/me`
    pub action: bool,
    pub edited: bool,
    /// The name of a picture or another file.
    pub file: Option<String>,
    /// Empty if there is only a file.
    pub text: String,
}

impl Said {
    /// `None` if there is nothing to show.
    pub fn read(event: &Event) -> Option<Self> {
        let outer = &event.content;
        let content = match &outer.new {
            Some(new) if outer.is_edit => new,
            _ => outer,
        };
        let body = if outer.is_reply {
            without_quote(&content.body)
        } else {
            &content.body
        };
        let kind = if event.kind == "m.sticker" {
            "m.image"
        } else {
            &content.msgtype
        };
        let (file, text) = match kind {
            "m.image" | "m.file" | "m.audio" | "m.video" => match content.filename.as_str() {
                "" => (Some(body), ""),
                name if name == body => (Some(body), ""),
                name => (Some(name), body),
            },
            // A request to verify somebody's client is not for the channel.
            "m.key.verification.request" | "" => return None,
            _ => (None, body),
        };
        let file = file.map(|name| clean(&shorten(name, 100)));
        let text = shorten(text.trim(), MAX_TEXT);
        (file.is_some() || !text.is_empty()).then_some(Self {
            action: kind == "m.emote",
            edited: outer.is_edit,
            file,
            text,
        })
    }
}

/// Without the quote that older clients put in front of an answer.
fn without_quote(body: &str) -> &str {
    let mut rest = body;
    while let Some(line) = rest.strip_prefix('>') {
        rest = line.split_once('\n').map_or("", |(_, rest)| rest);
    }
    if rest.len() < body.len() {
        rest.trim_start_matches('\n')
    } else {
        body
    }
}

/// Without control characters, so no formatting codes or CTCP either.
pub fn clean(text: &str) -> String {
    // What is between them is copied as a whole: one character after the other
    // takes many times as many instructions.
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut start = 0;
    for (i, byte) in bytes.iter().enumerate() {
        let len = match byte {
            0..0x20 | 0x7f => 1,
            // U+0080 to U+009F
            0xc2 if bytes.get(i + 1).is_some_and(|next| *next < 0xa0) => 2,
            _ => continue,
        };
        if start < i {
            out.push_str(&text[start..i]);
        }
        if *byte == b'\t' {
            out.push(' ');
        }
        start = i + len;
    }
    out.push_str(&text[start..]);
    out
}

/// A name that fits between `<` and `>`. Anybody can call themselves anything:
/// no characters that end the name early, turn the text around or are not to be
/// seen.
pub fn name(display: &str, user: &str) -> String {
    let safe = |name: &str| {
        let mut safe = String::with_capacity(name.len().min(200));
        for c in name.chars().take(200) {
            match c {
                '\t' => safe.push(' '),
                ' '..='~' if c != '<' && c != '>' => safe.push(c),
                '\0'..='\u{9f}' => {}
                _ if is_hidden(c) => {}
                _ => safe.push(c),
            }
        }
        shorten(safe.trim(), MAX_NAME)
    };
    let local = user.trim_start_matches('@').split(':').next();
    [display, local.unwrap_or_default()]
        .into_iter()
        .map(safe)
        .find(|name| !name.is_empty())
        .unwrap_or_else(|| "?".to_owned())
}

/// Characters that show nothing, or change the direction of the text.
fn is_hidden(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

/// The lines for the channel. Each begins with the name, also where a long one
/// goes on: else a message could look as if it were several people. At most
/// `max`; `more` tells how many are left out.
pub fn lines(
    name: &str,
    action: bool,
    text: &str,
    max: usize,
    more: impl Fn(usize) -> String,
) -> Vec<String> {
    let start = if action {
        format!("* {name} ")
    } else {
        format!("<{name}> ")
    };
    let (mut out, mut count) = (Vec::new(), 0);
    let mut left = text;
    while !left.is_empty() {
        if count > max {
            // Only to know about how many there are.
            count += 1 + left.bytes().filter(|b| *b == b'\n').count();
            break;
        }
        let (line, after) = left.split_once('\n').unwrap_or((left, ""));
        left = after;
        let line = clean(line);
        let mut rest = line.trim_end();
        while !rest.trim().is_empty() {
            let (part, after) = split(rest, LINE - start.len());
            count += 1;
            if count <= max {
                out.push(format!("{start}{part}"));
            }
            rest = after;
        }
    }
    if count > max {
        out.truncate(max - 1);
        out.push(format!("{start}{}", more(count + 1 - max)));
    }
    out
}

/// The first part, of up to `max` bytes, and the rest: between two words if
/// there is a space in the second half.
fn split(text: &str, max: usize) -> (&str, &str) {
    if text.len() <= max {
        return (text, "");
    }
    let end = (0..=max)
        .rev()
        .find(|i| text.is_char_boundary(*i))
        .unwrap_or(0);
    let at = text[..end].rfind(' ').filter(|at| *at > max / 2);
    let (part, rest) = text.split_at(at.unwrap_or(end));
    (part, rest.trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(content: &str) -> Option<Said> {
        let event = format!(r#"{{"type":"m.room.message","content":{content}}}"#);
        Said::read(&Event::read(&mut Reader::new(&event)))
    }

    fn text(content: &str) -> String {
        said(content).unwrap().text
    }

    #[test]
    fn messages_are_read() {
        assert_eq!(text(r#"{"msgtype":"m.text","body":" hi "}"#), "hi");
        assert!(
            said(r#"{"msgtype":"m.emote","body":"waves"}"#)
                .unwrap()
                .action
        );
        // A redacted message has no content left.
        for nothing in ["{}", r#"{"msgtype":"m.text","body":"  "}"#, r#"{"body":7}"#] {
            assert_eq!(said(nothing), None, "{nothing}");
        }
    }

    #[test]
    fn edits_and_replies_come_without_the_old_text() {
        let edit = said(
            r#"{"msgtype":"m.text","body":"* new","m.new_content":{"msgtype":"m.text","body":"new"},
                "m.relates_to":{"rel_type":"m.replace","event_id":"$1"}}"#,
        )
        .unwrap();
        assert_eq!((edit.edited, edit.text.as_str()), (true, "new"));
        let reply = |body: &str| {
            text(&format!(
                r#"{{"msgtype":"m.text","body":"{body}","m.relates_to":{{"m.in_reply_to":{{"event_id":"$1"}}}}}}"#
            ))
        };
        assert_eq!(reply(r"> <@a:x> old\n> older\n\nyes"), "yes");
        assert_eq!(reply("yes"), "yes");
        // Somebody who quotes by hand means it.
        assert_eq!(
            text(r#"{"msgtype":"m.text","body":"> old\nyes"}"#),
            "> old\nyes"
        );
    }

    #[test]
    fn files_are_named() {
        let cat = said(r#"{"msgtype":"m.image","body":"c\u0002at.jpg"}"#).unwrap();
        assert_eq!(
            (cat.file.as_deref(), cat.text.as_str()),
            (Some("cat.jpg"), "")
        );
        let cat = said(r#"{"msgtype":"m.image","body":"My cat","filename":"1.jpg"}"#).unwrap();
        assert_eq!(
            (cat.file.as_deref(), cat.text.as_str()),
            (Some("1.jpg"), "My cat")
        );
    }

    #[test]
    fn control_characters_are_left_out() {
        assert_eq!(clean("plain ü €"), "plain ü €");
        assert_eq!(
            clean("\u{2}a\tb\u{7f}\u{80}\u{9f}c\u{a0}\u{fc}\u{1}"),
            "a bc\u{a0}\u{fc}"
        );
        assert_eq!(clean("\u{3}\u{85}"), "");
    }

    #[test]
    fn names_cannot_pretend() {
        assert_eq!(name("Ada L.", "@ada:x"), "Ada L.");
        assert_eq!(name("bob> hi <eve\n\u{202e}\x02", "@e:x"), "bob hi eve");
        for nothing in ["", " \u{200b}<>"] {
            assert_eq!(name(nothing, "@ada:x"), "ada");
        }
        for hidden in ["\u{ad}", "\u{61c}", "\u{180e}", "\u{3164}"] {
            assert_eq!(name(hidden, "@ada:x"), "ada");
            assert_eq!(name(&format!("b{hidden}ob"), "@x:x"), "bob");
        }
        // Old user IDs may hold anything.
        assert_eq!(name("", "@eve><bob:x"), "evebob");
        assert_eq!(name("", "@<>:x"), "?");
        assert_eq!(name(&"ü".repeat(99), "@a:x").chars().count(), 32);
    }

    #[test]
    fn every_line_has_the_name() {
        let more = |n| format!("… {n} more");
        let all = |text: &str| lines("ada", false, text, 3, more);
        assert_eq!(all("one\r\n\n<bob> two"), ["<ada> one", "<ada> <bob> two"]);
        assert_eq!(
            all("1\n2\n3\n4\n5"),
            ["<ada> 1", "<ada> 2", "<ada> … 3 more"]
        );
        assert_eq!(lines("ada", true, "waves", 3, more), ["* ada waves"]);
        let long = all(&"wörd ".repeat(120));
        assert_eq!(long.len(), 2);
        for line in long {
            assert!(line.starts_with("<ada> wörd") && line.ends_with("wörd") && line.len() <= LINE);
        }
        assert_eq!(all(&"ü".repeat(300)).concat().matches('ü').count(), 300);
    }
}
