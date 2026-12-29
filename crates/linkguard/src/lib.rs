//! **20-linkguard**: links only from people with an account.
//!
//! Spam bots almost always come without an account and with a link. This
//! plugin blocks channel messages with links from people *without* one.
//! Domains in `allow_domains`, with their subdomains, are open to everybody.
//! Operators and bots are exempt, and so are users of other servers, because
//! this server knows too little about them.
//!
//! Domains in `block_domains`, with their subdomains, are closed to everybody,
//! also with an account; operators and bots can still name them. Topics are
//! checked like messages, and private messages too if the server shows them to
//! plugins (`[plugins] expose_private_messages`).
//!
//! A link is what common clients make clickable, and its host is read the way
//! browsers do it: `https://a.example\@b.example/` leads to `a.example`.
//!
//! Settings: `allow_domains`, `block_domains`, `channels` (empty: all),
//! `bare_domains`, `language`, `text_*`. Grants: none, it only blocks.

use ferrixd_plugin::{self as fx, Verdict};
use plugin_common::{account_of, config_list, in_channels, is_privileged, parse_hex, texts};

texts! {
    BLOCKED "blocked" "Please log in to an account to post links: /REGISTER <account> * <password>, then log in with SASL (in the web client: create an account)." "Links bitte nur mit Konto: /REGISTER <konto> * <passwort>, dann per SASL anmelden (im Web-Client: Konto anlegen)."
    DOMAIN "domain" "Links to {domain} are not welcome here." "Links zu {domain} sind hier nicht erwünscht."
}

/// Which addresses without `https://` count (`bare_domains`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bare {
    /// Only those that begin with `www.` or a known short link.
    No,
    /// Also `evil.example/path` (the default).
    Path,
    /// Also `evil.example` alone. Sentences without a space after the full
    /// stop look like that, too.
    All,
}

impl Bare {
    fn load() -> Self {
        match fx::config_or("bare_domains", "path").trim() {
            "no" => Self::No,
            "all" => Self::All,
            _ => Self::Path,
        }
    }
}

/// Endings of file names that are no top-level domain.
const FILES: &[&str] = &[
    "txt", "js", "ts", "html", "htm", "css", "json", "toml", "yml", "yaml", "xml", "pdf", "png",
    "jpg", "jpeg", "gif", "svg", "webp", "exe", "dll", "php", "log", "conf", "cfg", "ini", "c",
    "h", "cpp", "hpp", "java", "class", "tar", "gz", "bz2", "xz", "lock", "wasm", "db", "bak",
];
/// Endings that are both.
const FILES_OR_DOMAINS: &[&str] = &["md", "rs", "py", "sh", "pl", "so", "zip", "ps"];
/// Short links that clients recognise without `https://`.
const SHORT: &[&str] = &["discord.gg/", "t.me/"];

/// The text as people see it: without formatting codes and invisible
/// characters.
fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            '\x03' => rest = skip_colours(rest, 2, |c| c.is_ascii_digit()),
            '\x04' => rest = skip_colours(rest, 6, |c| c.is_ascii_hexdigit()),
            // Bold, reset, monospace, reverse, italic, strikethrough, underline.
            '\x02' | '\x0f' | '\x11' | '\x16' | '\x1d' | '\x1e' | '\x1f' => {}
            // Soft hyphen, zero-width characters, directions, byte order mark.
            '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' => {}
            '\u{2060}'..='\u{2069}' | '\u{feff}' => {}
            c => out.push(c),
        }
    }
    out.to_lowercase()
}

/// Skip `4` or `4,12` after a colour code.
fn skip_colours(text: &str, max: usize, digit: impl Fn(char) -> bool) -> &str {
    let number = |text: &str| text.chars().take(max).take_while(|c| digit(*c)).count();
    let rest = &text[number(text)..];
    match rest.strip_prefix(',') {
        Some(second) if rest.len() < text.len() && number(second) > 0 => &second[number(second)..],
        _ => rest,
    }
}

/// The host of what follows `https://`, as a browser reads it.
fn host_of(rest: &str) -> String {
    let ends = |c: char| c.is_whitespace() || c.is_control() || "/\\?#<>\"".contains(c);
    let authority = rest.split(ends).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = match host.strip_prefix('[') {
        Some(ipv6) => ipv6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    host.trim_end_matches(|c: char| c.is_ascii_punctuation())
        .to_owned()
}

/// `%61` → `a`
fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let code = bytes.get(at + 1..at + 3).filter(|_| byte == b'%');
        let code = code.and_then(|digits| u8::try_from(parse_hex(digits)?).ok());
        out.push(code.unwrap_or(byte));
        at += if code.is_some() { 3 } else { 1 };
    }
    out
}

/// The name that a browser looks up: `%61ds.example`, `ａｄｓ.example` and
/// `ads。example` are all `ads.example`, and other letters become `xn--…`. What
/// is no name for a browser stays as it is.
fn lookup_name(host: &str) -> String {
    // The usual ones need no tables.
    let plain = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-._".contains(&c);
    if host.bytes().all(plain) && !host.contains("xn--") {
        return host.to_owned();
    }
    let decoded = percent_decode(host);
    let name = idna::domain_to_ascii_cow(&decoded, idna::AsciiDenyList::URL);
    name.map_or_else(
        |_| host.to_owned(),
        |name| name.trim_end_matches('.').to_owned(),
    )
}

/// Everything with a scheme, wherever it stands in a word: where the `:` is,
/// and the host.
fn scheme_hosts(text: &str) -> Vec<(usize, String)> {
    let slash = |c: char| c == '/' || c == '\\';
    text.match_indices(':')
        .filter_map(|(at, _)| {
            let before = &text[..at];
            let letters = before
                .chars()
                .rev()
                .take_while(char::is_ascii_alphabetic)
                .count();
            let rest = &text[at + 1..];
            let slashes = rest.chars().take_while(|c| slash(*c)).count();
            (letters >= 2 && slashes >= 2).then(|| (at, host_of(&rest[slashes..])))
        })
        .filter(|(_, host)| !host.is_empty())
        .collect()
}

/// Whether `host` can be a domain, by its ending. With a path, `x.rs` is one.
fn is_domain(host: &str, path: bool) -> bool {
    let label = |l: &str| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-');
    let Some((name, ending)) = host.rsplit_once('.') else {
        return false;
    };
    let domain = ending.starts_with("xn--") || ending.chars().all(char::is_alphabetic);
    let file = FILES.contains(&ending) || (!path && FILES_OR_DOMAINS.contains(&ending));
    name.split('.').all(label) && ending.chars().count() >= 2 && domain && !file
}

/// The host at the beginning of `text` if it is an address without a scheme.
fn bare_host(text: &str, bare: Bare) -> Option<String> {
    let end = text.find(['/', '\\', '?', '#', ':']).unwrap_or(text.len());
    let host = text[..end].trim_end_matches(|c: char| c.is_ascii_punctuation());
    let mut after = &text[end..];
    if let Some(port) = after.strip_prefix(':') {
        after = port.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    let path = after.starts_with(['/', '\\', '?']);
    if host.strip_prefix("www.").is_some_and(|h| h.contains('.')) {
        // Clients put `http://` in front, and `www.a.b:x@host` leads to `host`.
        return Some(host_of(text));
    }
    let link = SHORT.iter().any(|s| text.starts_with(s))
        || (bare != Bare::No && (path || bare == Bare::All) && is_domain(host, path));
    link.then(|| host.to_owned())
}

/// The hosts of addresses without a scheme.
fn bare_hosts(text: &str, bare: Bare) -> Vec<String> {
    let between = |c: char| c.is_whitespace() || c.is_control() || "()<>[]{}\"'`,;|*".contains(c);
    text.split(between)
        .flat_map(|word| {
            // `see:evil.example/x` and `url=evil.example/x`, too, but not what
            // is part of an address with a scheme.
            let url = scheme_hosts(word).first().map_or(word.len(), |(at, _)| *at);
            let starts = word.match_indices([':', '=']).map(|(at, _)| at + 1);
            let starts = starts.take_while(move |at| *at <= url);
            std::iter::once(0).chain(starts).map(move |at| &word[at..])
        })
        .filter_map(|word| bare_host(word, bare))
        .collect()
}

/// Every host that the message links to.
fn link_hosts(text: &str, bare: Bare) -> Vec<String> {
    let text = visible(text);
    let with_scheme = scheme_hosts(&text).into_iter().map(|(_, host)| host);
    let hosts = with_scheme.chain(bare_hosts(&text, bare));
    hosts.map(|host| lookup_name(&host)).collect()
}

fn allowed(host: &str, allow: &[String]) -> bool {
    allow.iter().any(|domain| {
        host.strip_suffix(domain.as_str())
            .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
    })
}

/// What is wrong with the hosts a text links to.
#[derive(Debug, PartialEq, Eq)]
enum Problem<'a> {
    /// Closed to everybody.
    Closed(&'a str),
    /// Only for people with an account.
    NeedsAccount,
}

fn problem<'a>(hosts: &'a [String], allow: &[String], block: &[String]) -> Option<Problem<'a>> {
    if let Some(host) = hosts.iter().find(|h| allowed(h, block)) {
        return Some(Problem::Closed(host));
    }
    let open = hosts.iter().all(|host| allowed(host, allow));
    (!open).then_some(Problem::NeedsAccount)
}

fn check(nick: &str, text: &str) -> Verdict {
    let hosts = link_hosts(text, Bare::load());
    if hosts.is_empty() {
        return Verdict::Allow;
    }
    let domains = |key| -> Vec<String> {
        let list = config_list(key);
        list.iter().map(|domain| lookup_name(domain)).collect()
    };
    let (allow, block) = (domains("allow_domains"), domains("block_domains"));
    let Some(problem) = problem(&hosts, &allow, &block) else {
        return Verdict::Allow;
    };
    let info = fx::user_info(nick);
    let Some(info) = info.filter(|i| !is_privileged(i)) else {
        return Verdict::Allow;
    };
    fx::set_reason(&match problem {
        Problem::Closed(host) => DOMAIN.fill(&[("domain", host)]),
        Problem::NeedsAccount if account_of(&info).is_some() => return Verdict::Allow,
        Problem::NeedsAccount => BLOCKED.get(),
    });
    Verdict::Block
}

fx::hook!(ferrix_on_message_v2, |ev| {
    if !in_channels(ev.str("target")) {
        return Verdict::Allow;
    }
    check(ev.str("source"), ev.str("text"))
});

fx::hook!(ferrix_on_private_message, |ev| check(
    ev.str("source"),
    ev.str("text")
));

fx::hook!(ferrix_on_topic, |ev| {
    if !in_channels(ev.str("channel")) {
        return Verdict::Allow;
    }
    check(ev.str("nick"), ev.str("topic"))
});

#[cfg(test)]
mod tests {
    use super::*;

    fn blocked(text: &str, bare: Bare) -> bool {
        let allow = ["ok.example".to_owned()];
        link_hosts(text, bare).iter().any(|h| !allowed(h, &allow))
    }

    #[test]
    fn links_are_found_wherever_they_stand() {
        for text in [
            "https://evil.example/x",
            "see:https://evil.example/x",
            "foo(https://evil.example)",
            "\x02https://evil.example/x\x02",
            "ht\x02tps://evil.example",
            "\x0304,12https://evil.example",
            "\x04ff0000https://evil.example",
            "https://ev\u{200b}il.example",
            "https://evil.example\\@ok.example/",
            "https://ok.example@evil.example/",
            "https://ok.example:x@evil.example",
            "https:///evil.example",
            "https:\\\\evil.example",
            "https://ok.example.evil.example",
            "https://ok.example,evil.example",
            "https://[2001:db8::1]/",
            "https://ok.example https://evil.example",
            "HTTPS://EVIL.EXAMPLE",
            "irc://evil.example/spam",
            "(www.evil.example)",
            "join discord.gg/abc",
            "evil.example/x",
            "see:evil.example/x",
            "evil.example:8080/x",
            "evil.example\\x",
            "evil.xn--p1ai/x",
            "url=evil.example/x",
            "url=evil.example/x?u=https://ok.example/",
            "https://ok.example/,evil.example/x",
            "www.ok.example:x@evil.example/",
        ] {
            assert!(blocked(text, Bare::Path), "{text:?}");
        }
    }

    #[test]
    fn other_text_passes() {
        for text in [
            "file.txt or 1.2.3 or 10.0.0.0/8",
            "src/main.rs and and/or and node.js/express",
            "c++ is great, 1.5 is a number, mailto:x",
            "at 12:30 // or : / : //",
            "e.g./i.e. a...b/c",
            "write to somebody@evil.example/x",
            "https://ok.example/evil.example/x",
            "https://ok.example/search?q=evil.example/x&r=a:evil.example/y",
            "www.ok.example/x www.ok.example:8080",
            "https://irc.ok.example:8443/x (ok.example/y)",
            "<https://ok.example>, https://ok.example.",
            "www. is not an address",
        ] {
            let hosts = link_hosts(text, Bare::Path);
            assert!(!blocked(text, Bare::Path), "{text:?}: {hosts:?}");
        }
    }

    #[test]
    fn bare_domains_are_a_setting() {
        assert!(!blocked("evil.example/x", Bare::No));
        assert!(!blocked("evil.example", Bare::Path));
        assert!(blocked("look at evil.example!", Bare::All));
        for text in ["evil.rs/x", "evil.zip/x", "evil.example/x"] {
            assert!(blocked(text, Bare::Path), "{text:?}");
            assert!(blocked(text, Bare::All), "{text:?}");
        }
        for text in ["file.txt", "main.rs", "README.md", "1.2.3", "3.5 e.g. x"] {
            assert!(!blocked(text, Bare::All), "{text:?}");
        }
    }

    #[test]
    fn closed_domains_come_first() {
        let list =
            |domains: &[&str]| -> Vec<String> { domains.iter().map(|d| (*d).to_owned()).collect() };
        let (allow, block) = (list(&["ok.example"]), list(&["bad.ok.example"]));
        for (hosts, expected) in [
            (&["ok.example"][..], None),
            (&[], None),
            (&["other.example"], Some(Problem::NeedsAccount)),
            (
                &["other.example", "x.bad.ok.example"],
                Some(Problem::Closed("x.bad.ok.example")),
            ),
        ] {
            let hosts = list(hosts);
            assert_eq!(problem(&hosts, &allow, &block), expected, "{hosts:?}");
        }
    }

    #[test]
    fn hosts_are_read_as_browsers_do() {
        for (text, host) in [
            ("https://ads.example/x", "ads.example"),
            ("https://%61ds.example/x", "ads.example"),
            ("https://%41DS%2eexample%2E/x", "ads.example"),
            ("https://ａｄｓ.example", "ads.example"),
            ("https://%EF%BD%81ds.example", "ads.example"),
            ("https://ads。example", "ads.example"),
            ("https://𝐚𝐝𝐬.example", "ads.example"),
            ("https://a%C2%ADds.example", "ads.example"),
            ("https://bücher.example", "xn--bcher-kva.example"),
            ("https://xn--bcher-kva.example", "xn--bcher-kva.example"),
            ("https://my_host.example", "my_host.example"),
            // No names for browsers, either.
            (
                "https://ok.example%2f.evil.example",
                "ok.example%2f.evil.example",
            ),
            ("https://100%.example", "100%.example"),
            ("https://%ff.example", "%ff.example"),
            ("https://[2001:db8::1]/", "2001:db8::1"),
        ] {
            assert_eq!(link_hosts(text, Bare::Path), [host], "{text}");
        }
    }

    #[test]
    fn the_allow_list_matches_whole_labels() {
        let allow = ["ok.example".to_owned()];
        assert!(allowed("ok.example", &allow));
        assert!(allowed("irc.ok.example", &allow));
        assert!(!allowed("notok.example", &allow));
        assert!(!allowed("ok.example.evil.org", &allow));
    }
}
