//! From IRC to Matrix: what somebody writes in a channel, as a message event.

use std::fmt::Write as _;

use ferrixd_plugin::json::quote;

/// What ferrixd shows plugins of an end-to-end encrypted message.
const ENCRYPTED: &str = "[Encrypted message: this client cannot show it]";

/// One line of the channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub nick: String,
    /// `/me`
    pub action: bool,
    /// From a bot: other bots do not answer an `m.notice`.
    pub bot: bool,
    /// With formatting codes.
    pub text: String,
}

impl Line {
    /// `None` if there is nothing to pass on.
    pub fn read(nick: &str, bot: bool, text: &str) -> Option<Self> {
        let (action, text) = match text.strip_prefix('\x01') {
            None => (false, text),
            Some(ctcp) => (true, ctcp.trim_end_matches('\x01').strip_prefix("ACTION ")?),
        };
        if text == ENCRYPTED || plain(text).trim().is_empty() {
            return None;
        }
        Some(Self {
            nick: nick.to_owned(),
            action,
            bot,
            text: text.to_owned(),
        })
    }
}

/// `@room` calls everybody if the account of the bridge may do that. People
/// on IRC may not.
fn calm(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('@') {
        let (before, after) = rest.split_at(at + 1);
        out.push_str(before);
        if after
            .get(..4)
            .is_some_and(|w| w.eq_ignore_ascii_case("room"))
        {
            out.push('\u{200b}');
        }
        rest = after;
    }
    out + rest
}

/// The content of a message event for some lines, all from bots or all from
/// people, as JSON.
pub fn event(lines: &[Line]) -> String {
    let (mut body, mut rich) = (String::new(), String::new());
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            body.push('\n');
            rich.push_str("<br>");
        }
        let text = calm(&plain(&line.text));
        let (nick, html) = (escaped(&line.nick), html(&line.text));
        let _ = if line.action {
            write!(body, "* {} {text}", line.nick).and(write!(rich, "* <b>{nick}</b> {html}"))
        } else {
            write!(body, "<{}> {text}", line.nick).and(write!(rich, "<b>{nick}</b>: {html}"))
        };
    }
    let kind = if lines.iter().all(|line| line.bot) {
        "m.notice"
    } else {
        "m.text"
    };
    format!(
        r#"{{"msgtype":"{kind}","body":{},"format":"org.matrix.custom.html","formatted_body":{}}}"#,
        quote(&body),
        quote(&rich)
    )
}

/// The codes that are tags in HTML; the others (colours, reverse) are dropped.
const TAGS: [(char, &str); 5] = [
    ('\x02', "b"),
    ('\x1d', "i"),
    ('\x1f', "u"),
    ('\x1e', "del"),
    ('\x11', "code"),
];

/// The text in pieces, each with the tags that are on (bits, as in [`TAGS`]).
fn pieces(text: &str, mut piece: impl FnMut(&str, u8)) {
    let (mut on, mut rest) = (0u8, text);
    while let Some(at) = rest.bytes().position(|b| b < 0x20 || b == 0x7f) {
        let (before, code) = rest.split_at(at);
        piece(before, on);
        let mut chars = code.chars();
        let code = chars.next().unwrap_or_default();
        rest = chars.as_str();
        match code {
            '\x0f' => on = 0,
            '\x03' => rest = after_colours(rest, 2, |c| c.is_ascii_digit()),
            '\x04' => rest = after_colours(rest, 6, |c| c.is_ascii_hexdigit()),
            '\t' => piece(" ", on),
            _ => {
                if let Some(bit) = TAGS.iter().position(|(tag, _)| *tag == code) {
                    on ^= 1 << bit;
                }
            }
        }
    }
    piece(rest, on);
}

/// What follows the numbers of a colour code: `4`, `04,12`.
fn after_colours(text: &str, digits: usize, is_digit: fn(char) -> bool) -> &str {
    let skip = |text: &str| {
        text.chars()
            .take(digits)
            .take_while(|c| is_digit(*c))
            .count()
    };
    let front = skip(text);
    let rest = &text[front..];
    match rest.strip_prefix(',') {
        Some(back) if front > 0 && skip(back) > 0 => &back[skip(back)..],
        _ => rest,
    }
}

/// Without formatting and control characters.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    pieces(text, |piece, _| out.push_str(piece));
    out
}

fn html(text: &str) -> String {
    let (mut out, mut open) = (String::with_capacity(text.len()), 0u8);
    let tags = |set: u8| (0..TAGS.len()).filter(move |bit| set & (1 << bit) != 0);
    let mut change = |out: &mut String, to: u8| {
        if open != to {
            for bit in tags(open).rev() {
                let _ = write!(out, "</{}>", TAGS[bit].1);
            }
            for bit in tags(to) {
                let _ = write!(out, "<{}>", TAGS[bit].1);
            }
            open = to;
        }
    };
    pieces(text, |piece, on| {
        if !piece.is_empty() {
            change(&mut out, on);
            out.push_str(&escaped(piece));
        }
    });
    change(&mut out, 0);
    out
}

fn escaped(text: &str) -> String {
    // In runs: looking at every character by itself takes ten times as many of
    // the instructions that a call may have.
    let special = |b: u8| matches!(b, b'&' | b'<' | b'>' | b'"');
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(at) = rest.bytes().position(special) {
        out.push_str(&rest[..at]);
        out.push_str(match rest.as_bytes()[at] {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            _ => "&quot;",
        });
        rest = &rest[at + 1..];
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrixd_plugin::Json;

    fn read(lines: &[Line]) -> Json {
        Json::parse(&event(lines)).unwrap()
    }

    fn line(nick: &str, text: &str) -> Line {
        Line::read(nick, false, text).unwrap()
    }

    #[test]
    fn formatting_becomes_html() {
        let text = "\x02bold \x1dboth\x02 slanted\x0f <b> \x0304,12red\x03, \x11x\x11\x04ff0000y";
        assert_eq!(plain(text), "bold both slanted <b> red, xy");
        assert_eq!(
            html(text),
            "<b>bold </b><b><i>both</i></b><i> slanted</i> &lt;b&gt; red, <code>x</code>y"
        );
        assert_eq!(plain("\x031,x \x033"), ",x ");
        assert_eq!(plain("\x03é\x04"), "é");
    }

    #[test]
    fn lines_become_one_event() {
        let event = read(&[
            line("ada", "a < b"),
            line("[bob]", "\x01ACTION waves\x01"),
            line("eve", "@\x02Room help"),
        ]);
        assert_eq!(event.str("msgtype"), "m.text");
        assert_eq!(
            event.str("body"),
            "<ada> a < b\n* [bob] waves\n<eve> @\u{200b}Room help"
        );
        assert_eq!(
            event.str("formatted_body"),
            "<b>ada</b>: a &lt; b<br>* <b>[bob]</b> waves<br><b>eve</b>: @<b>Room help</b>"
        );
    }

    #[test]
    fn bots_send_notices() {
        let said = Line::read("karma", true, "bob has +1 karma").unwrap();
        assert_eq!(read(&[said]).str("msgtype"), "m.notice");
    }

    #[test]
    fn some_messages_stay_here() {
        for text in [ENCRYPTED, "\x01VERSION\x01", "\x01ACTION\x01", " \x02 ", ""] {
            assert_eq!(Line::read("ada", false, text), None, "{text:?}");
        }
    }
}
