//! JSON with few instructions. A call of a hook may take five million of them,
//! and what a homeserver sends can be long. The SDK makes a tree of all of it
//! and looks at every character by itself, which takes about ten times as many.
//! Here, one goes through the text once and keeps only what is needed.

use std::borrow::Cow;

/// The number of bytes before the first that `special` wants.
fn run(text: &str, special: impl Fn(u8) -> bool) -> usize {
    text.bytes().position(special).unwrap_or(text.len())
}

/// Copy `text`, but let `change` write something else for the bytes that
/// `special` wants. These have to be ASCII.
pub fn replaced(
    text: &str,
    special: impl Fn(u8) -> bool,
    change: impl Fn(&mut String, u8),
) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    loop {
        let plain = run(rest, &special);
        out.push_str(&rest[..plain]);
        let Some(byte) = rest.as_bytes().get(plain) else {
            return out;
        };
        change(&mut out, *byte);
        rest = &rest[plain + 1..];
    }
}

/// `text` as a JSON string, with the quotes.
pub fn quote(text: &str) -> String {
    let special = |b: u8| b < 0x20 || b == b'"' || b == b'\\';
    let inner = replaced(text, special, |out, byte| match byte {
        b'"' => out.push_str("\\\""),
        b'\\' => out.push_str("\\\\"),
        b'\n' => out.push_str("\\n"),
        _ => out.push_str(&format!("\\u{byte:04x}")),
    });
    format!("\"{inner}\"")
}

/// Each takes many instructions, so more of them are an error.
const MAX_ESCAPES: usize = 3000;

/// Goes through a JSON text. Each method takes one value; one of another type
/// counts as empty. After an error, nothing more comes.
pub struct Reader<'a> {
    rest: &'a str,
    failed: bool,
    escapes: usize,
}

impl<'a> Reader<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            rest: text,
            failed: false,
            escapes: 0,
        }
    }

    /// Whether everything so far was right.
    pub fn is_ok(&self) -> bool {
        !self.failed
    }

    fn fail(&mut self) {
        (self.failed, self.rest) = (true, "");
    }

    /// The next byte that is no space; 0 at the end.
    fn peek(&mut self) -> u8 {
        loop {
            match self.rest.as_bytes().first() {
                Some(b' ' | b'\t' | b'\n' | b'\r') => self.rest = &self.rest[1..],
                other => return other.copied().unwrap_or(0),
            }
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        let there = self.peek() == byte && !self.rest.is_empty();
        if there {
            self.rest = &self.rest[1..];
        }
        there
    }

    /// The rest of a string, behind its first quote.
    fn string_after_quote(&mut self) -> Cow<'a, str> {
        let text = self.rest;
        let special = |b: u8| b == b'"' || b == b'\\';
        let end = run(text, special);
        if text.as_bytes().get(end) == Some(&b'"') {
            self.rest = &text[end + 1..];
            return Cow::Borrowed(&text[..end]);
        }
        let mut out = String::with_capacity(text.len().min(4096));
        // From `start` on, nothing is copied yet; from `at` on, nothing seen.
        let (mut start, mut at) = (0, 0);
        loop {
            at += run(&text[at..], special);
            out.push_str(&text[start..at]);
            let mut next = text.as_bytes()[at..].iter();
            match (next.next(), next.next()) {
                (Some(b'"'), _) => {
                    self.rest = &text[at + 1..];
                    return Cow::Owned(out);
                }
                // It stands for itself: copied with what follows.
                (_, Some(b'"' | b'\\')) => (start, at) = (at + 1, at + 2),
                (_, Some(b'n')) => {
                    out.push('\n');
                    (start, at) = (at + 2, at + 2);
                }
                (_, Some(code)) if code.is_ascii() => {
                    self.rest = &text[at + 2..];
                    self.rare(&mut out, *code);
                    if self.failed {
                        return Cow::Borrowed("");
                    }
                    at = text.len() - self.rest.len();
                    start = at;
                }
                _ => {
                    self.fail();
                    return Cow::Borrowed("");
                }
            }
            self.escapes += 1;
            if self.escapes > MAX_ESCAPES {
                self.fail();
                return Cow::Borrowed("");
            }
        }
    }

    #[inline(never)]
    fn rare(&mut self, out: &mut String, code: u8) {
        let c = match code {
            b't' => Some('\t'),
            b'r' => Some('\r'),
            b'b' => Some('\u{8}'),
            b'f' => Some('\u{c}'),
            b'/' => Some('/'),
            b'u' => self.unicode(),
            _ => None,
        };
        match c {
            Some(c) => out.push(c),
            None => self.fail(),
        }
    }

    fn unicode(&mut self) -> Option<char> {
        let first = self.hex()?;
        let low = (0xd800..0xdc00).contains(&first).then(|| {
            self.rest = self.rest.strip_prefix("\\u")?;
            self.hex().filter(|low| (0xdc00..0xe000).contains(low))
        });
        let code = match low {
            Some(low) => 0x10000 + ((first - 0xd800) << 10) + (low? - 0xdc00),
            None => first,
        };
        Some(char::from_u32(code).unwrap_or('\u{fffd}'))
    }

    fn hex(&mut self) -> Option<u32> {
        let digits = self.rest.get(..4)?;
        self.rest = &self.rest[4..];
        u32::from_str_radix(digits, 16).ok()
    }

    pub fn string(&mut self) -> String {
        if self.eat(b'"') {
            self.string_after_quote().into_owned()
        } else {
            self.skip();
            String::new()
        }
    }

    pub fn number(&mut self) -> i64 {
        if !matches!(self.peek(), b'-' | b'0'..=b'9') {
            self.skip();
            return 0;
        }
        let digits = run(self.rest, |b| !matches!(b, b'-' | b'0'..=b'9'));
        let number = self.rest[..digits].parse().unwrap_or(0);
        self.skip();
        number
    }

    pub fn is_true(&mut self) -> bool {
        self.peek();
        let yes = self.rest.starts_with("true");
        self.skip();
        yes
    }

    /// Go past a value of any kind.
    pub fn skip(&mut self) {
        let mut depth = 0u32;
        loop {
            match self.peek() {
                b'"' => {
                    self.rest = &self.rest[1..];
                    self.skip_string();
                }
                b'{' | b'[' => {
                    depth += 1;
                    self.rest = &self.rest[1..];
                }
                b'}' | b']' if depth > 0 => {
                    depth -= 1;
                    self.rest = &self.rest[1..];
                }
                b',' | b':' if depth > 0 => {
                    self.rest = &self.rest[1..];
                    continue;
                }
                b'-' | b'0'..=b'9' | b'a'..=b'z' => {
                    let end = |b: u8| !(b.is_ascii_alphanumeric() || b"+-.".contains(&b));
                    self.rest = &self.rest[run(self.rest, end)..];
                }
                _ => {
                    self.fail();
                    return;
                }
            }
            if depth == 0 {
                return;
            }
        }
    }

    fn skip_string(&mut self) {
        loop {
            let plain = run(self.rest, |b| b == b'"' || b == b'\\');
            let rest = &self.rest[plain..];
            if let Some(rest) = rest.strip_prefix('"') {
                self.rest = rest;
                return;
            }
            // What is behind a backslash can be a quote.
            match rest.get(2..) {
                Some(rest) => self.rest = rest,
                None => return self.fail(),
            }
        }
    }

    /// Call `field` with each key. It has to take the value.
    pub fn object(&mut self, mut field: impl FnMut(&str, &mut Self)) {
        if !self.eat(b'{') {
            return self.skip();
        }
        if self.eat(b'}') {
            return;
        }
        loop {
            if !self.eat(b'"') {
                return self.fail();
            }
            let key = self.string_after_quote();
            if !self.eat(b':') {
                return self.fail();
            }
            field(&key, self);
            if self.eat(b'}') {
                return;
            }
            if !self.eat(b',') {
                return self.fail();
            }
        }
    }

    /// Call `item` for each value. It has to take it.
    pub fn array(&mut self, mut item: impl FnMut(&mut Self)) {
        if !self.eat(b'[') {
            return self.skip();
        }
        if self.eat(b']') {
            return;
        }
        loop {
            item(self);
            if self.eat(b']') {
                return;
            }
            if !self.eat(b',') {
                return self.fail();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrixd_plugin::{Json, json};

    #[test]
    fn strings_are_the_same_as_those_of_the_sdk() {
        for text in ["", "a", "\"ü\\\n\r\t\x01\x08\x0cé\"", "\\u0041", "😀/"] {
            assert_eq!(Json::parse(&quote(text)), Some(text.into()));
            assert_eq!(Reader::new(&json::quote(text)).string(), text);
        }
        assert_eq!(
            Reader::new(r#""\ud83d\ude00\u00e9\/""#).string(),
            "\u{1f600}é/"
        );
    }

    #[test]
    fn values_are_taken_or_skipped() {
        let text = r#" { "a" : [1, -2.5e+3, "x", {"b": null}], "s\u0061": "\"}",
            "n": -12, "f": 1.5, "t": true, "o": {}, "l": [], "yes": true, "no": "true", "e": "end" } "#;
        let mut found = Vec::new();
        let mut reader = Reader::new(text);
        reader.object(|key, r| match key {
            "n" | "t" | "f" => found.push(format!("{key}={}", r.number())),
            "sa" | "e" | "o" => found.push(format!("{key}={}", r.string())),
            "l" => r.array(|r| r.skip()),
            "yes" | "no" => found.push(format!("{key}={}", r.is_true())),
            _ => r.skip(),
        });
        assert!(reader.is_ok());
        assert_eq!(
            found,
            [
                "sa=\"}", "n=-12", "f=1", "t=0", "o=", "yes=true", "no=false", "e=end"
            ]
        );
    }

    #[test]
    fn strings_with_too_many_escapes_are_refused() {
        let text = |n| format!("\"{}\"", "\\n".repeat(n));
        let long = text(MAX_ESCAPES);
        let mut reader = Reader::new(&long);
        assert_eq!(reader.string().len(), MAX_ESCAPES);
        assert!(reader.is_ok());
        let longer = text(MAX_ESCAPES + 1);
        let mut reader = Reader::new(&longer);
        assert_eq!((reader.string().as_str(), reader.is_ok()), ("", false));
    }

    #[test]
    fn broken_texts_end() {
        for text in [
            "",
            "{",
            "{\"a",
            "{\"a\\",
            "{\"a\\ü\":1}",
            "{\"a\\x\":1}",
            "{\"a\":",
            "{\"a\":}",
            "{\"a\":1",
            "{\"a\":1,}",
            "{a:1}",
            "{\"a\":[1",
            "{\"a\":[1}",
            "{\"a\\ud83d\":1}",
            "{\"a\\u00\":1}",
            "{\"a\":\"\\",
            "{\"a\":\"\\ü",
            "]",
        ] {
            let mut reader = Reader::new(text);
            reader.object(|_, r| r.skip());
            let mut other = Reader::new(text);
            other.object(|_, r| r.array(|r| drop(r.string())));
            // `[1}` is passed over by `skip`, which does not look that closely.
            assert!(!reader.is_ok() || !other.is_ok(), "{text}");
        }
    }
}
