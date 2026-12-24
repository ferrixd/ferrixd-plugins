//! **60-chanbot**: holds channels open and gives operator status.
//!
//! ferrixd removes an empty channel, and a registered one comes back, with its
//! topic and modes, at the next `JOIN`. So that the standard channels are
//! always there, in `/LIST`, with their topic, open to everybody, the bot of
//! this plugin (`[plugins.bots."60-chanbot"]`) stays in them. The server lets
//! it join all channels of its configuration at the start; this plugin checks
//! regularly and brings it back if it was kicked or left.
//!
//! Beyond that:
//!   • **Operators by account:** whoever joins one of the `channels` with an
//!     account in `op_accounts` gets `+o`, one tick later, because the hook runs
//!     before the actual `JOIN`. The founder of a registered channel gets it
//!     from ferrixd and needs no entry.
//!   • **Invite exceptions:** `invex` sets `+I` masks as soon as a channel
//!     exists. Before ferrixd 1.16 these lists were lost at every restart.
//!     Format: `"#ops ~a:account *!*@bot.example; #other mask"`.
//!   • **Protection** (`protect`, by default the `channels`): topic, operator
//!     status and modes of these channels belong to the `trusted_accounts`, IRC
//!     operators and bots. Others cannot change the topic and never get `+o`,
//!     not even from a trusted person, and an operator who is not trusted can
//!     set only `b`, `e`, `I`, `v` and `m`. Only operators may `RENAME`, for
//!     which there is no hook, so nobody else can do that either. Whoever joins
//!     an *empty* protected channel would create it and be its operator: that
//!     `JOIN` is refused and the bot creates the channel; a second try some
//!     seconds later works.
//!
//! Settings: `nick` (as in `[plugins.bots]`), `channels`, `op_accounts`,
//! `invex`, `check_secs` (60), `protect`, `trusted_accounts`, `language`,
//! `text_*`. Grants: `bot`, `mode`. Needs `[plugins] tick_secs` above 0.

use std::cell::RefCell;
use std::collections::HashSet;

use ferrixd_plugin::{self as fx, Json, Verdict};
use plugin_common::{Text, account_of, config_list, config_num, fold, is_privileged};

const TOPIC: Text = Text {
    key: "topic",
    en: "Only the staff can change the topic of this channel.",
    de: "Das Topic der Standardkanäle pflegen die Betreiber.",
};
const MODES: Text = Text {
    key: "modes",
    en: "Only the staff can change the modes and operators of this channel.",
    de: "Kanalmodi und Ops der Standardkanäle verwalten die Betreiber.",
};
const OPS: Text = Text {
    key: "ops",
    en: "Only accounts of the staff can be operators of this channel.",
    de: "Op gibt es in den Standardkanälen nur für Betreiber-Konten.",
};
const WAIT: Text = Text {
    key: "wait",
    en: "The channel is being set up. Please join again in a few seconds.",
    de: "Der Kanal wird gerade bereitgestellt – bitte in ein paar Sekunden erneut betreten.",
};

/// The server takes no more actions per call.
const ACTIONS_PER_CALL: usize = 4;
const MAX_PENDING: usize = 64;

#[derive(Default)]
struct State {
    /// Channel and nick of those who get `+o` at the next tick.
    pending_ops: Vec<(String, String)>,
    /// Channels whose `+I` masks were set since the server started.
    invex_done: HashSet<String>,
    /// Ticks since the last check (`None`: there was none).
    since_check: Option<i64>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// `"#ops a b; #x c"` → `[("#ops", ["a","b"]), ("#x", ["c"])]`.
fn parse_invex(raw: &str) -> Vec<(String, Vec<String>)> {
    raw.split(';')
        .filter_map(|entry| {
            let mut words = entry.split_whitespace();
            let channel = words.next()?;
            if !channel.starts_with(['#', '&']) {
                return None;
            }
            let masks: Vec<String> = words.take(8).map(str::to_owned).collect();
            (!masks.is_empty()).then(|| (fold(channel), masks))
        })
        .collect()
}

fn is_member(channel: &str, nick: &str) -> Option<bool> {
    let members = fx::channel_members(channel)?;
    let nick = fold(nick);
    Some(members.iter().any(|m| fold(m) == nick))
}

fn protected(channel: &str) -> bool {
    let mut list = config_list("protect");
    if list.is_empty() {
        list = config_list("channels");
    }
    list.contains(&fold(channel))
}

/// The staff: an account in `trusted_accounts`, an IRC operator or a bot.
fn trusted_info(info: Option<&Json>) -> bool {
    let Some(info) = info else { return false };
    if is_privileged(info) {
        return true;
    }
    account_of(info).is_some_and(|a| config_list("trusted_accounts").contains(&fold(&a)))
}

fn trusted(nick: &str) -> bool {
    trusted_info(fx::user_info(nick).as_ref())
}

/// Whom a mode change gives `+o` (`"+ov-b a b c"` → `["a"]`), whether it
/// takes `o` from somebody, and whether it has others than `b e I v m o`.
#[derive(Debug, Default, PartialEq, Eq)]
struct ModeChange {
    op_targets: Vec<String>,
    remove_o: bool,
    others: bool,
}

fn parse_modes(raw: &str) -> ModeChange {
    let mut words = raw.split_whitespace();
    let flags = words.next().unwrap_or("");
    let mut args = words;
    let mut out = ModeChange::default();
    let mut adding = true;
    for c in flags.chars() {
        match c {
            '+' => adding = true,
            '-' => adding = false,
            'o' => {
                let target = args.next().unwrap_or("");
                if adding {
                    out.op_targets.push(target.to_owned());
                } else {
                    out.remove_o = true;
                }
            }
            'v' | 'b' | 'e' | 'I' => {
                args.next();
            }
            'm' => {}
            'k' => {
                args.next();
                out.others = true;
            }
            'l' => {
                if adding {
                    args.next();
                }
                out.others = true;
            }
            _ => out.others = true,
        }
    }
    out
}

fx::hook!(ferrix_on_topic, |ev| {
    if !protected(ev.str("channel")) || trusted(ev.str("nick")) {
        return Verdict::Allow;
    }
    fx::set_reason(&TOPIC.get());
    Verdict::Block
});

fx::hook!(ferrix_on_mode, |ev| {
    if !protected(ev.str("channel")) {
        return Verdict::Allow;
    }
    let change = parse_modes(ev.str("modes"));
    if (change.others || change.remove_o) && !trusted(ev.str("nick")) {
        fx::set_reason(&MODES.get());
        return Verdict::Block;
    }
    if change.op_targets.iter().any(|t| !trusted(t)) {
        fx::set_reason(&OPS.get());
        return Verdict::Block;
    }
    Verdict::Allow
});

fx::hook!(ferrix_on_join, |ev| {
    let (nick, channel) = (ev.str("nick"), ev.str("channel"));
    let info = fx::user_info(nick);

    // Whoever creates a protected channel is its operator. Be that the bot.
    if protected(channel)
        && !trusted_info(info.as_ref())
        && fx::channel_members(channel).is_none_or(|m| m.is_empty())
    {
        fx::bot_join(channel);
        fx::set_reason(&WAIT.get());
        let line = format!("chanbot: {nick} has to wait until the bot has created {channel}");
        fx::log_at(fx::Level::Warn, &line);
        return Verdict::Block;
    }

    let account = info.as_ref().and_then(account_of);
    let op = config_list("channels").contains(&fold(channel))
        && account.is_some_and(|a| config_list("op_accounts").contains(&fold(&a)));
    if op {
        STATE.with_borrow_mut(|state| {
            let item = (channel.to_owned(), nick.to_owned());
            if state.pending_ops.len() < MAX_PENDING && !state.pending_ops.contains(&item) {
                state.pending_ops.push(item);
            }
        });
    }
    Verdict::Allow
});

/// Give `+o` to those who are in the channel by now.
fn give_ops(budget: &mut usize) {
    let due: Vec<(String, String)> = STATE.with_borrow_mut(|state| {
        let n = state.pending_ops.len().min(*budget);
        state.pending_ops.drain(..n).collect()
    });
    for (channel, nick) in due {
        if is_member(&channel, &nick) == Some(true) && fx::set_mode(&channel, &format!("+o {nick}"))
        {
            *budget -= 1;
            fx::log(&format!("chanbot: +o {nick} in {channel}"));
        }
    }
}

/// Set the `+I` masks of channels that exist, once since the server started.
/// `false` if some are left for the next tick.
fn set_exceptions(budget: &mut usize) -> bool {
    for (channel, masks) in parse_invex(&fx::config_or("invex", "")) {
        let done = STATE.with_borrow(|state| state.invex_done.contains(&channel));
        if done || fx::channel_info(&channel).is_none() {
            continue;
        }
        if *budget == 0 {
            return false;
        }
        let flags = format!("+{}", "I".repeat(masks.len()));
        if fx::set_mode(&channel, &format!("{flags} {}", masks.join(" "))) {
            *budget -= 1;
            fx::log(&format!("chanbot: {flags} in {channel}"));
            STATE.with_borrow_mut(|state| state.invex_done.insert(channel));
        }
    }
    true
}

/// Bring the bot back to every channel it is missing in. `false` if some are
/// left for the next tick.
fn bring_bot(budget: &mut usize) -> bool {
    let bot = fx::config_or("nick", "");
    if bot.is_empty() {
        return true;
    }
    for channel in config_list("channels") {
        if is_member(&channel, &bot) == Some(true) {
            continue;
        }
        if *budget == 0 {
            return false;
        }
        if fx::bot_join(&channel) {
            *budget -= 1;
            fx::log(&format!("chanbot: the bot joins {channel}"));
        }
    }
    true
}

fx::hook!(ferrix_on_timer, |_ev| {
    let mut budget = ACTIONS_PER_CALL;
    give_ops(&mut budget);

    // The rest every `check_secs` ticks; `tick_secs` is usually 1.
    let every = config_num("check_secs", 60).clamp(5, 3600);
    let due = STATE.with_borrow_mut(|state| {
        let ticks = state.since_check.map_or(every, |t| t + 1);
        state.since_check = Some(if ticks >= every { 0 } else { ticks });
        ticks >= every
    });
    if due {
        let masks_set = set_exceptions(&mut budget);
        let bot_there = bring_bot(&mut budget);
        if !(masks_set && bot_there) {
            STATE.with_borrow_mut(|state| state.since_check = Some(every));
        }
    }
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_parsing() {
        assert_eq!(
            parse_modes("+ov-b ada bob *!*@x"),
            ModeChange {
                op_targets: vec!["ada".into()],
                remove_o: false,
                others: false
            }
        );
        assert!(parse_modes("-t").others);
        assert!(parse_modes("+l 5").others);
        assert!(parse_modes("-o ada").remove_o);
        assert_eq!(parse_modes("+bm *!*@y"), ModeChange::default());
        assert_eq!(
            parse_modes("+vo ada bob").op_targets,
            vec!["bob".to_owned()]
        );
    }

    #[test]
    fn invex_parsing() {
        assert_eq!(
            parse_invex("#Ops ~a:ada *!*@bot.x; ; no-channel a; #empty"),
            vec![(
                "#ops".to_owned(),
                vec!["~a:ada".to_owned(), "*!*@bot.x".to_owned()]
            )]
        );
        assert_eq!(parse_invex("#a 1 2 3 4 5 6 7 8 9")[0].1.len(), 8);
    }
}
