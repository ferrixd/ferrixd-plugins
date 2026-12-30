use super::*;
use ferrixd_plugin::{Json, json};

const NOW: i64 = 1_000_000_000;

fn answer(status: i64, body: &str) -> Answer {
    let event = json::object([("status", status.into()), ("body", body.into())]);
    Answer::read(&event.to_json()).1
}

fn failure(error: &str) -> Answer {
    Answer::none(error)
}

/// Ask what is to be asked now, and answer it.
fn step(bridge: &mut Bridge, now: i64, job: Job, with: &Answer) -> Request {
    let request = bridge.next(now).unwrap();
    assert_eq!(request.job, job);
    bridge.asked(7, job, now);
    bridge.answered(7, with, now);
    bridge.show_unread();
    request
}

/// The room has no such state.
fn plain() -> Answer {
    answer(404, r#"{"errcode":"M_NOT_FOUND"}"#)
}

/// A bridge that has entered `!a:x` and `!b:x`.
fn connected() -> Bridge {
    let mut bridge = Bridge {
        links: read_links("#a=#a:x, #B=!b:x", &mut Vec::new()),
        max_lines: 3,
        ..Bridge::default()
    };
    let me = answer(200, r#"{"user_id":"@bot:x"}"#);
    assert_eq!(
        step(&mut bridge, NOW, Job::WhoAmI, &me).path,
        "account/whoami"
    );
    let entered = answer(200, r#"{"room_id":"!a:x"}"#);
    let request = step(&mut bridge, NOW, Job::Join(0), &entered);
    assert_eq!(request.path, "join/%23a%3Ax");
    let entered = answer(200, r#"{"room_id":"!b:x"}"#);
    step(&mut bridge, NOW, Job::Join(1), &entered);
    let request = step(&mut bridge, NOW, Job::Look(0), &plain());
    assert_eq!(request.path, "rooms/%21a%3Ax/state/m.room.encryption");
    step(&mut bridge, NOW, Job::Look(1), &plain());
    bridge
}

/// One that has also read once.
fn reading() -> Bridge {
    let mut bridge = connected();
    let first = answer(200, r#"{"next_batch":"s1","rooms":{}}"#);
    let request = step(&mut bridge, NOW, Job::Sync, &first);
    assert!(!request.path.contains("since"), "{}", request.path);
    bridge
}

fn hear(bridge: &mut Bridge, channel: &str, nick: &str, bot: bool, text: &str) {
    assert!(bridge.heard(channel, || Line::read(nick, bot, text)));
}

fn news(room: &str, events: &str) -> Answer {
    let ada = r#"{"type":"m.room.member","state_key":"@ada:x","content":{"displayname":"Ada L."}}"#;
    answer(
        200,
        &format!(
            r#"{{"next_batch":"s2","rooms":{{"join":{{"{room}":{{"state":{{"events":[{ada}]}},"timeline":{{"events":[{events}]}}}}}}}}}}"#
        ),
    )
}

fn message(sender: &str, sent: i64, body: &str) -> String {
    format!(
        r#"{{"type":"m.room.message","sender":"{sender}","origin_server_ts":{sent},"content":{{"msgtype":"m.text","body":"{body}"}}}}"#
    )
}

#[test]
fn answers_of_ferrixd_are_read() {
    let body = json::object([
        ("error", "a \"b\"".into()),
        ("errcode", "M_X".into()),
        ("id", 3.into()),
    ]);
    let event = json::object([
        ("body", body.to_json().into()),
        ("headers", json::object([("retry-after", "7".into())])),
        ("id", 12.into()),
        ("status", 429.into()),
    ]);
    let (id, answer) = Answer::read(&event.to_json());
    assert_eq!((id, answer.status, answer.wait), (12, 429, 7000));
    assert_eq!(answer.error, "429 M_X a \"b\"");
    let (id, answer) = Answer::read(r#"{"error":"timed out","id":3}"#);
    assert_eq!((id, answer.status), (3, 0));
    assert_eq!(answer.error, "timed out");
    for body in ["x".repeat(MAX_ANSWER), "\n".repeat(9000)] {
        let event = json::object([("body", body.into()), ("id", 4.into())]);
        let (id, answer) = Answer::read(&event.to_json());
        assert_eq!((id, answer.error.as_str()), (4, TOO_LARGE));
    }
    // Too many escapes in the JSON of the homeserver.
    for (count, error) in [
        (MAX_TEXT_ESCAPES, "200  "),
        (MAX_TEXT_ESCAPES + 1, TOO_LARGE),
    ] {
        let event = message("@ada:x", 0, &r"\n".repeat(count));
        let answer = news("!a:x", &event);
        assert_eq!(answer.error, error);
    }
}

#[test]
fn the_setting_is_read() {
    let mut news = Vec::new();
    let links = read_links(
        "#Lobby = #lobby:x, #a=!AbC:x,, #b, #c=nonsense, #a=!other:x, #d=!AbC:x",
        &mut news,
    );
    let pairs: Vec<_> = links
        .iter()
        .map(|l| (l.channel.as_str(), l.room.as_str()))
        .collect();
    assert_eq!(pairs, [("#lobby", "#lobby:x"), ("#a", "!AbC:x")]);
    assert_eq!(news.len(), 4);
}

#[test]
fn paths_are_quoted() {
    assert_eq!(quoted("!a/ü:x-1"), "%21a%2F%C3%BC%3Ax-1");
}

#[test]
fn messages_go_to_the_room_one_after_the_other() {
    let mut bridge = reading();
    hear(&mut bridge, "#A", "ada", false, "one");
    let first = bridge.next(NOW).unwrap();
    assert_eq!((first.job, first.method), (Job::Send(0), "PUT"));
    assert!(
        first
            .path
            .starts_with("rooms/%21a%3Ax/send/m.room.message/ferrixd-")
    );
    bridge.asked(1, Job::Send(0), NOW);

    // While it is on its way, others wait, and go together.
    hear(&mut bridge, "#a", "ada", false, "two");
    hear(&mut bridge, "#a", "bob", false, "three");
    hear(&mut bridge, "#a", "karma", true, "four");
    assert_ne!(bridge.next(NOW).map(|r| r.job), Some(Job::Send(0)));
    bridge.answered(1, &answer(200, "{}"), NOW);
    let body = |request: Request| Json::parse(&request.body).unwrap().str("body").to_owned();
    let second = step(&mut bridge, NOW, Job::Send(0), &answer(200, "{}"));
    assert_ne!(first.path, second.path);
    assert_eq!(body(second), "<ada> two\n<bob> three");
    let third = step(&mut bridge, NOW, Job::Send(0), &answer(200, "{}"));
    assert_eq!(body(third), "<karma> four");
    assert!(!bridge.heard("#other", || panic!("not ours")));
}

#[test]
fn what_fails_is_sent_again_with_the_same_number() {
    let mut bridge = reading();
    hear(&mut bridge, "#a", "ada", false, "hi");
    let slower = answer(
        429,
        r#"{"errcode":"M_LIMIT_EXCEEDED","retry_after_ms":9000}"#,
    );
    let first = step(&mut bridge, NOW, Job::Send(0), &slower);
    assert_ne!(bridge.next(NOW + 8999).map(|r| r.job), Some(Job::Send(0)));
    let second = step(&mut bridge, NOW + 9000, Job::Send(0), &failure("timed out"));
    assert_eq!(first, second);

    // What the room will never take is dropped.
    step(&mut bridge, NOW + 20_000, Job::Send(0), &answer(413, "{}"));
    assert_ne!(bridge.next(NOW + 20_000).map(|r| r.job), Some(Job::Send(0)));

    assert!(!bridge.describe("#a").contains("interrupted"));
}

#[test]
fn a_room_where_one_may_not_write_is_still_read() {
    let mut bridge = reading();
    hear(&mut bridge, "#a", "ada", false, "hi");
    step(&mut bridge, NOW, Job::Send(0), &answer(403, "{}"));
    hear(&mut bridge, "#a", "ada", false, "still here");
    assert!(bridge.describe("#a").contains("interrupted"));

    // Still in it, as the homeserver says.
    let entered = answer(200, r#"{"room_id":"!a:x"}"#);
    step(&mut bridge, NOW, Job::Join(0), &entered);
    let now = NOW + 1000;
    let hi = news("!a:x", &message("@ada:x", now, "hi"));
    let request = step(&mut bridge, now, Job::Sync, &hi);
    assert!(request.path.contains("%21a%3Ax"));
    assert_eq!(bridge.next_lines().unwrap().1, "<Ada L.> hi");

    let later = NOW + LONG_WAIT;
    step(&mut bridge, later, Job::Send(0), &answer(200, "{}"));
    assert!(!bridge.describe("#a").contains("interrupted"));

    // Or not: then it is entered again later.
    hear(&mut bridge, "#a", "ada", false, "hi");
    step(&mut bridge, later, Job::Send(0), &answer(403, "{}"));
    step(&mut bridge, later, Job::Join(0), &answer(403, "{}"));
    assert_eq!(bridge.next(later).map(|r| r.job), Some(Job::Sync));
    let again = bridge.next(later + LONG_WAIT).map(|r| r.job);
    assert_eq!(again, Some(Job::Join(0)));
}

#[test]
fn encrypted_rooms_are_refused() {
    let mut bridge = reading();
    hear(&mut bridge, "#b", "ada", false, "secret");
    bridge.links[1].is_plain = false;
    let megolm = answer(200, r#"{"algorithm":"m.megolm.v1.aes-sha2"}"#);
    step(&mut bridge, NOW, Job::Look(1), &megolm);
    assert!(bridge.links[1].id.is_none());
    let request = bridge.next(NOW + 1000).unwrap();
    assert_eq!(request.job, Job::Sync);
    assert!(!request.path.contains("%21b%3Ax"));

    // Somebody turns it on, or claims so: nothing goes there until it is clear.
    let now = NOW + 1000;
    for kind in ["m.room.encryption", "m.room.encrypted"] {
        let event = message("@bot:x", now, "?").replace("m.room.message", kind);
        bridge.last_sync = 0;
        step(&mut bridge, now, Job::Sync, &news("!a:x", &event));
        hear(&mut bridge, "#a", "ada", false, "hi");
        step(&mut bridge, now, Job::Look(0), &plain());
        step(&mut bridge, now, Job::Send(0), &answer(200, "{}"));
    }
}

#[test]
fn lines_wait_until_a_room_is_known_to_be_plain() {
    let lines = |encryption: &Answer| {
        let mut bridge = reading();
        bridge.put(1, "other".to_owned());
        let now = NOW + 1000;
        let events = [
            message("@bob:x", now, "?").replace("m.room.message", "m.room.encryption"),
            message("@ada:x", now, "hi"),
        ];
        let answer = news("!a:x", &events.join(","));
        step(&mut bridge, now, Job::Sync, &answer);
        bridge.put(1, "more".to_owned());
        let (channel, text, at) = bridge.next_lines().unwrap();
        assert_eq!((channel, text.as_str()), ("#b", "other"));
        bridge.lines.drain(at);
        let (_, text, at) = bridge.next_lines().unwrap();
        assert_eq!((text.as_str(), at.clone()), ("more", 1..2));
        bridge.lines.drain(at);
        assert!(bridge.next_lines().is_none());
        step(&mut bridge, now, Job::Look(0), encryption);
        bridge.next_lines().map(|(_, text, _)| text)
    };
    assert_eq!(lines(&plain()).as_deref(), Some("<Ada L.> hi"));
    assert_eq!(lines(&answer(200, "{}")), None);
    assert_eq!(lines(&answer(403, "{}")), None);
}

#[test]
fn another_room_behind_the_same_name_is_looked_at() {
    let mut bridge = reading();
    hear(&mut bridge, "#a", "ada", false, "hi");
    step(&mut bridge, NOW, Job::Send(0), &answer(403, "{}"));
    // Asked about the room before, and still without an answer.
    bridge.asked(20, Job::Look(0), NOW);
    let entered = answer(200, r#"{"room_id":"!new:x"}"#);
    step(&mut bridge, NOW, Job::Join(0), &entered);
    bridge.answered(20, &plain(), NOW);
    assert!(bridge.links[0].ready().is_none());
    let request = step(&mut bridge, NOW, Job::Look(0), &plain());
    assert!(request.path.contains("%21new%3Ax"), "{}", request.path);
    assert_eq!(bridge.links[0].ready(), Some("!new:x"));
}

#[test]
fn one_room_with_trouble_does_not_stop_the_others() {
    let failed = answer(502, "{}");
    for job in [Job::Join(0), Job::Look(0)] {
        let mut bridge = reading();
        bridge.links[0].is_plain = false;
        if job == Job::Join(0) {
            bridge.links[0].id = None;
        }
        let mut now = NOW + 1000;
        for wait in [2000, 4000, 8000] {
            step(&mut bridge, now, job, &failed);
            let quiet = news("!b:x", "");
            let request = step(&mut bridge, now, Job::Sync, &quiet);
            assert!(request.path.contains("%21b%3Ax"));
            assert!(!request.path.contains("%21a%3Ax"));
            assert_eq!(bridge.next(now + wait - 1).map(|r| r.job), Some(Job::Sync));
            now += wait;
        }
        // Nor while its answer is still to come.
        assert_eq!(bridge.next(now).map(|r| r.job), Some(job));
        bridge.asked(21, job, now);
        assert_eq!(bridge.next(now).map(|r| r.job), Some(Job::Sync));
        let told = |text: &&(fx::Level, String)| text.1.contains("502");
        assert_eq!(bridge.news.iter().filter(told).count(), 1);
    }
}

/// One whose first room could not be looked at while the second was read up
/// to `s2`.
fn behind() -> Bridge {
    let mut bridge = reading();
    bridge.links[0].is_plain = false;
    step(&mut bridge, NOW, Job::Look(0), &answer(502, "{}"));
    let now = NOW + 1000;
    step(&mut bridge, now, Job::Sync, &news("!b:x", ""));
    // Again after an answer, but while the others are read.
    bridge.asked(30, Job::Sync, now);
    step(&mut bridge, NOW + 2000, Job::Look(0), &plain());
    assert!(bridge.next(NOW + 2000).is_none());
    bridge.answered(30, &answer(200, r#"{"next_batch":"s3"}"#), now);
    bridge
}

#[test]
fn what_came_while_a_room_was_left_out_is_read_later() {
    let mut bridge = behind();
    let now = NOW + 2000;
    // The latest comes first.
    let events = [message("@ada:x", now, "two"), message("@bob:x", now, "one")];
    let ada = r#"{"type":"m.room.member","state_key":"@ada:x","content":{"displayname":"Ada"}}"#;
    let chunk = format!(r#"{{"chunk":[{}],"state":[{ada}]}}"#, events.join(","));
    step(&mut bridge, now, Job::CatchUp(0), &answer(502, "{}"));
    assert!(bridge.describe("#a").contains("interrupted"));
    // That does not stop the others, so there is more to ask for.
    let other = answer(200, r#"{"next_batch":"s4"}"#);
    let request = step(&mut bridge, now, Job::Sync, &other);
    assert!(!request.path.contains("%21a%3Ax"), "{}", request.path);
    let now = now + 2000;
    let request = step(&mut bridge, now, Job::CatchUp(0), &answer(200, &chunk));
    assert!(request.path.starts_with("rooms/%21a%3Ax/messages?dir=b&"));
    assert!(request.path.contains("&from=s3&to=s1&"), "{}", request.path);
    assert_eq!(bridge.next_lines().unwrap().1, "<bob> one\n<Ada> two");
    // The others were read further in between.
    let nothing = answer(200, r#"{"chunk":[]}"#);
    let request = step(&mut bridge, now, Job::CatchUp(0), &nothing);
    assert!(request.path.contains("&from=s4&to=s3&"), "{}", request.path);
    assert!(!bridge.describe("#a").contains("interrupted"));
    // From now on, together with the others.
    let request = bridge.next(now).unwrap();
    assert_eq!(request.job, Job::Sync);
    assert!(request.path.contains("%21a%3Ax") && request.path.contains("since=s4"));
}

#[test]
fn what_cannot_be_read_later_is_told() {
    let now = NOW + 2000;
    let many = vec![message("@ada:x", now, "hi"); PER_ANSWER].join(",");
    for (answer, lines) in [
        (failure(TOO_LARGE), 1),
        (failure(NO_ANSWER), 1),
        (answer(403, "{}"), 1),
        (
            answer(200, &format!(r#"{{"chunk":[{many}],"end":"e"}}"#)),
            1 + PER_ANSWER,
        ),
        (answer(200, &format!(r#"{{"chunk":[{many}]}}"#)), PER_ANSWER),
        (answer(200, r#"{"chunk":[]}"#), 0),
    ] {
        let mut bridge = behind();
        step(&mut bridge, now, Job::CatchUp(0), &answer);
        assert_eq!(bridge.lines.len(), lines);
        let first = bridge.lines.front().map(|(_, line)| line.as_str());
        let missing = "(Some messages from Matrix are missing here.)";
        assert_eq!(first == Some(missing), lines % PER_ANSWER == 1);
        assert_eq!(bridge.next(now).map(|r| r.job), Some(Job::Sync));
    }
}

#[test]
fn an_answer_can_hold_less_than_there_is() {
    let now = NOW + 2000;
    let page = |text: &str, end: &str| {
        let event = message("@ada:x", now, text);
        answer(200, &format!(r#"{{"chunk":[{event}],"end":"{end}"}}"#))
    };
    let mut bridge = behind();
    let first = step(&mut bridge, now, Job::CatchUp(0), &page("three", "e1"));
    assert!(first.path.contains("&limit=20&from=s3&to=s1&"));
    assert!(bridge.lines.is_empty(), "the older ones come first");
    // A failure in between does not lose what is there.
    step(&mut bridge, now, Job::CatchUp(0), &answer(502, "{}"));
    let now = now + 2000;
    let second = step(&mut bridge, now, Job::CatchUp(0), &page("two", "e2"));
    assert!(second.path.contains("&limit=19&from=e1&to=s1&"));
    let last = answer(200, r#"{"chunk":[]}"#);
    step(&mut bridge, now, Job::CatchUp(0), &last);
    let lines = bridge.next_lines().unwrap().1;
    assert_eq!(lines, "<Ada L.> two\n<Ada L.> three");

    // Older ones than are shown are not asked for.
    let mut bridge = behind();
    let old = message("@ada:x", now - MAX_AGE - 1, "old");
    let old = answer(200, &format!(r#"{{"chunk":[{old}],"end":"e1"}}"#));
    step(&mut bridge, now, Job::CatchUp(0), &old);
    assert!(bridge.lines.is_empty());
    assert_eq!(bridge.next(now).map(|r| r.job), Some(Job::Sync));

    // And it does not go on for ever.
    let mut bridge = behind();
    for i in 0..MAX_ANSWERS {
        let empty = answer(200, &format!(r#"{{"chunk":[],"end":"e{i}"}}"#));
        step(&mut bridge, now, Job::CatchUp(0), &empty);
    }
    let missing = "(Some messages from Matrix are missing here.)";
    assert_eq!(bridge.next_lines().unwrap().1, missing);
    assert_eq!(bridge.next(now).map(|r| r.job), Some(Job::Sync));
}

#[test]
fn a_room_belongs_to_one_channel() {
    let mut bridge = reading();
    bridge.links[1].id = None;
    let same = answer(200, r#"{"room_id":"!a:x"}"#);
    step(&mut bridge, NOW, Job::Join(1), &same);
    assert!(bridge.links[1].ready().is_none());
    assert_eq!(bridge.links[0].ready(), Some("!a:x"));
    let request = bridge.next(NOW + 1000).map(|r| r.job);
    assert_eq!(request, Some(Job::Sync));
    // The first one may ask again.
    bridge.links[0].in_doubt = true;
    step(&mut bridge, NOW, Job::Join(0), &same);
    assert_eq!(bridge.links[0].ready(), Some("!a:x"));
}

#[test]
fn a_message_that_has_to_wait_does_not_stop_other_rooms() {
    let mut bridge = reading();
    hear(&mut bridge, "#a", "ada", false, "first");
    let failed = step(&mut bridge, NOW, Job::Send(0), &answer(502, "{}"));
    bridge.links[0].is_plain = false;
    step(&mut bridge, NOW, Job::Look(0), &answer(502, "{}"));
    hear(&mut bridge, "#b", "ada", false, "second");
    let now = NOW + 2000;
    let other = step(&mut bridge, now, Job::Send(1), &answer(200, "{}"));
    assert!(other.path.contains("%21b%3Ax"));
    step(&mut bridge, now, Job::Look(0), &plain());
    let again = step(&mut bridge, now, Job::Send(0), &answer(200, "{}"));
    assert_eq!(failed, again);
    assert_ne!(bridge.next(now).map(|r| r.job), Some(Job::Send(0)));
}

#[test]
fn many_long_messages_are_shown_bit_by_bit() {
    let mut bridge = reading();
    let long = message("@ada:x", NOW, &"word ".repeat(400));
    let events = vec![long; 10].join(",");
    bridge.asked(8, Job::Sync, NOW);
    bridge.answered(8, &news("!a:x", &events), NOW);
    let now = NOW + 1000;
    for left in [6, 2, 0] {
        assert!(bridge.next(now).is_none(), "nothing more until then");
        bridge.show_unread();
        assert_eq!(bridge.unread.len(), left);
    }
    assert_eq!(bridge.lines.len(), 10 * bridge.max_lines);
    assert_eq!(bridge.next(now).map(|r| r.job), Some(Job::Sync));
}

#[test]
fn a_gap_is_told() {
    let mut bridge = reading();
    let mut read = |sent| {
        let mut answer = news("!a:x", &message("@ada:x", sent, "hi"));
        answer.body.joined[0].limited = true;
        bridge.lines.clear();
        bridge.last_sync = 0;
        step(&mut bridge, NOW, Job::Sync, &answer);
        bridge.lines.front().map(|(_, line)| line.clone())
    };
    let missing = "(Some messages from Matrix are missing here.)";
    assert_eq!(read(NOW).as_deref(), Some(missing));
    // Those before it are not wanted anyway.
    assert_eq!(read(NOW - MAX_AGE - 1), None);
}

#[test]
fn messages_come_to_the_channel() {
    let mut bridge = reading();
    bridge.ignore = vec!["@spam:x".to_owned()];
    let now = NOW + 1000;
    assert!(
        bridge.next(now - 1).is_none(),
        "not more than once a second"
    );
    let events = [
        message("@ada:x", now, r"one\ntwo"),
        message("@bot:x", now, "our own"),
        message("@Spam:x", now, "ignored"),
        message("@bob:x", now - MAX_AGE - 1, "long ago"),
        message("@bob:x", now, "hi"),
    ];
    let request = step(
        &mut bridge,
        now,
        Job::Sync,
        &news("!b:x", &events.join(",")),
    );
    assert!(request.path.contains("&timeout=25000&since=s1"));
    let (channel, text, lines) = bridge.next_lines().unwrap();
    assert_eq!((channel, lines), ("#b", 0..3));
    assert_eq!(text, "<Ada L.> one\n<Ada L.> two\n<bob> hi");
    assert_eq!(bridge.since, "s2");

    // A room that is none of ours.
    bridge.lines.clear();
    let foreign = news("!c:x", &message("@ada:x", now, "hi"));
    step(&mut bridge, now + 1000, Job::Sync, &foreign);
    assert!(bridge.next_lines().is_none());
}

#[test]
fn pictures_and_edits_are_told() {
    let mut bridge = reading();
    let mut show = |file: Option<&str>, edited, text: &str| {
        let said = Said {
            action: false,
            edited,
            file: file.map(str::to_owned),
            text: text.to_owned(),
        };
        bridge.show(0, "ada", &said);
        bridge.lines.pop_back().unwrap().1
    };
    assert_eq!(show(Some("1.jpg"), false, ""), "<ada> [file: 1.jpg]");
    assert_eq!(show(Some("1.jpg"), false, "Cat"), "<ada> [file: 1.jpg] Cat");
    assert_eq!(show(None, true, "new"), "<ada> new (edited)");
}

#[test]
fn what_cannot_be_read_is_skipped() {
    let mut bridge = reading();
    let (mut now, large) = (NOW, failure("HTTP response too large"));
    for limit in [20, 4, 1] {
        now += 1000;
        let request = step(&mut bridge, now, Job::Sync, &large);
        let limit = quoted(&format!(r#""limit":{limit}}}"#));
        assert!(request.path.contains(&limit), "{}", request.path);
    }
    now += LONG_WAIT;
    let request = step(&mut bridge, now, Job::Sync, &news("!a:x", ""));
    assert!(!request.path.contains("since"));
    assert_eq!((bridge.since.as_str(), bridge.tries), ("s2", 0));

    // Any other failure does not lose the place.
    for _ in 0..5 {
        now += LONG_WAIT;
        let request = step(&mut bridge, now, Job::Sync, &failure("connection refused"));
        assert!(request.path.contains("since=s2"));
    }
}

#[test]
fn a_new_token_is_asked_for_who_it_is() {
    let mut bridge = reading();
    let now = NOW + 1000;
    step(&mut bridge, now, Job::Sync, &answer(401, "{}"));
    assert!(bridge.next(now + LONG_WAIT - 1).is_none());
    assert_eq!(
        bridge.next(now + LONG_WAIT).map(|r| r.job),
        Some(Job::WhoAmI)
    );
}

#[test]
fn a_room_that_is_closed_does_not_stop_the_others() {
    let mut bridge = connected();
    bridge.links[0].id = None;
    step(&mut bridge, NOW, Job::Join(0), &answer(403, "{}"));
    let request = bridge.next(NOW).unwrap();
    assert_eq!(request.job, Job::Sync);
    assert!(request.path.contains("%21b%3Ax") && !request.path.contains("%21a%3Ax"));

    // Thrown out of the other one.
    let left = answer(200, r#"{"next_batch":"s2","rooms":{"leave":{"!b:x":{}}}}"#);
    step(&mut bridge, NOW, Job::Sync, &left);
    assert!(bridge.links.iter().all(|l| l.id.is_none()));
    assert!(bridge.next(NOW + 1000).is_none());
}

#[test]
fn answers_can_get_lost() {
    let mut bridge = reading();
    let now = NOW + 1000;
    assert_eq!(bridge.next(now).map(|r| r.job), Some(Job::Sync));
    bridge.asked(3, Job::Sync, now);
    bridge.tidy(now + LOST);
    assert!(bridge.is_open(Job::Sync));
    bridge.tidy(now + LOST + 1);
    assert!(!bridge.is_open(Job::Sync));
    bridge.answered(3, &news("!a:x", &message("@ada:x", now, "late")), now);
    assert!(bridge.lines.is_empty() && bridge.unread.is_empty());
}

#[test]
fn only_so_much_waits() {
    let mut bridge = reading();
    for i in 0..=MAX_WAITING {
        hear(&mut bridge, "#a", "ada", false, &i.to_string());
    }
    let waiting = &bridge.links[0].waiting;
    assert_eq!(
        (waiting.len(), waiting[0].text.as_str()),
        (MAX_WAITING, "1")
    );
    let said = Said {
        action: false,
        edited: false,
        file: None,
        text: "hi".to_owned(),
    };
    for _ in 0..=MAX_LINES_WAITING {
        bridge.show(0, "ada", &said);
    }
    assert_eq!(bridge.lines.len(), MAX_LINES_WAITING);
    assert_eq!(bridge.next_lines().unwrap().2, 0..LINES_PER_SAY);
}

#[test]
fn people_can_ask_for_the_room() {
    let mut bridge = reading();
    assert_eq!(
        bridge.describe("#A"),
        "#a is connected with the Matrix room #a:x."
    );
    assert!(bridge.describe("#other").contains("not connected"));
    step(&mut bridge, NOW + 1000, Job::Sync, &failure("away"));
    assert!(bridge.describe("#a").contains("interrupted"));
}
