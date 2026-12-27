//! Messages that wait for their machine, and those on their way into the
//! conversation.

use super::*;
use crate::{Block, Outgoing, Unsent};

impl App {
    /// Writes a message to session `1` and sends it, as an app does.
    fn sends(&mut self, text: &str, key: u64) {
        self.writes(text);
        let sent = Effect::Send {
            session: mac("1"),
            text: text.into(),
        };
        assert_eq!(self.keys("<CR>"), [sent]);
        self.desk.sent(&mac("1"), key);
    }

    /// What the connection says of the prompts to session `1`.
    fn prompts(&mut self, prompts: &[(u64, bool)]) {
        let response = self.desk.set_prompts(&mac("1"), prompts);
        self.take(response);
    }

    fn returns(&mut self, keys: &[u64], why: Unsent) {
        let response = self.desk.returned(&mac("1"), keys, Some(why));
        self.take(response);
    }

    fn connects(&mut self, connected: bool) {
        let mut machines = self.desk.machines.clone();
        machines[0].connected = connected;
        self.machines(machines);
    }

    fn outgoing(&self) -> Vec<Outgoing> {
        self.window().outgoing
    }

    /// What stands at the end of the conversation, `*` when it waits for the
    /// machine.
    fn ends_with(&self) -> Vec<String> {
        let all = self.outgoing().into_iter();
        all.map(|one| format!("{}{}", one.text, if one.waits { "*" } else { "" }))
            .collect()
    }

    /// The conversation of session `1`: who said something, and what.
    fn says_all(&mut self, said: &[(u64, bool, &str)]) {
        let blocks = said.iter().map(|(seq, user, text)| Block {
            seq: *seq,
            user: *user,
            text: (*text).into(),
            ..Block::default()
        });
        let known = self.desk.blocks.get(&mac("1")).map_or(0, Vec::len) as u32;
        let blocks = blocks.collect();
        let response = self.desk.set_blocks(&mac("1"), known, blocks);
        self.take(response);
    }

    fn restarts(&self) -> Self {
        Self::from(Desk::new(Some(&self.desk.save())))
    }
}

/// Session `1` as a conversation with the field in Insert mode, its machine
/// away.
fn away() -> App {
    let mut app = App::writing();
    app.says_all(&[(4, true, "Fix it"), (5, false, "Done")]);
    app.connects(false);
    app
}

#[test]
fn what_is_sent_without_a_connection_waits_and_goes_out_once_it_is_back() {
    let mut app = away();
    app.sends("one", 11);
    app.prompts(&[(11, false)]);
    app.sends("two", 12);
    app.prompts(&[(11, false), (12, false)]);
    assert_eq!(app.ends_with(), ["one*", "two*"]);
    assert_eq!(app.message(), "", "nothing is wrong");

    app.connects(true);
    app.prompts(&[(11, true), (12, false)]);
    assert_eq!(app.ends_with(), ["one", "two"], "they are on their way");
    app.prompts(&[(12, true)]);
    app.says_all(&[(6, true, "one")]);
    assert_eq!(app.ends_with(), ["two"]);
    app.prompts(&[]);
    assert_eq!(
        app.ends_with(),
        ["two"],
        "the agent has yet to write it down"
    );
    app.waits();
    assert_eq!(app.ends_with(), [""; 0]);
    assert_eq!(app.field(), "");
}

#[test]
fn a_connection_that_breaks_keeps_what_went_out_in_sight() {
    let mut app = App::writing();
    app.says_all(&[(4, true, "Fix it")]);
    app.sends("one", 11);
    app.prompts(&[(11, true)]);
    app.connects(false);
    assert_eq!(app.ends_with(), ["one"], "it cannot be taken back");
    // Nobody knows whether the agent has it, and it counts from elsewhere.
    app.connects(true);
    app.says_all(&[(2, false, "Working on it")]);
    app.prompts(&[(11, true)]);
    assert_eq!(app.ends_with(), ["one"]);
    app.returns(&[11], Unsent::Unknown);
    app.prompts(&[]);
    assert_eq!(app.ends_with(), [""; 0]);
    assert_eq!(app.field(), "one");
    assert!(app.message().contains("Look whether the agent has it"));
}

#[test]
fn a_sent_message_shows_until_the_conversation_has_it() {
    let mut app = App::writing();
    app.says_all(&[(4, true, "Fix it"), (5, false, "Done")]);
    app.sends("one", 11);
    app.sends("two", 12);
    app.status_of(&mac("1"), Status::Working);
    assert_eq!(app.ends_with(), ["one", "two"]);
    app.prompts(&[(11, true), (12, false)]);
    app.prompts(&[(12, true)]);
    app.prompts(&[]);
    app.says_all(&[(6, false, "Before that…")]);
    assert_eq!(app.ends_with(), ["one", "two"]);
    // Agents may write a message otherwise than it was sent.
    app.says_all(&[(7, true, "One")]);
    assert_eq!(app.ends_with(), ["two"]);
    while app.wait_ms.is_some() {
        app.waits();
    }
    assert_eq!(app.ends_with(), ["two"], "it comes to it");
    app.says_all(&[(9, true, "Two")]);
    assert_eq!(app.ends_with(), [""; 0]);
    app.says_all(&[(10, true, "from a phone")]);
    app.sends("three", 13);
    app.prompts(&[(13, true)]);
    assert_eq!(app.ends_with(), ["three"]);

    // One the agent took nowhere goes once it is at rest.
    app.prompts(&[]);
    while app.wait_ms.is_some() {
        app.waits();
    }
    assert_eq!(app.ends_with(), ["three"]);
    app.status_of(&mac("1"), Status::Idle);
    assert_eq!(app.ends_with(), [""; 0]);
}

#[test]
fn a_command_shows_only_while_it_waits() {
    let mut app = App::writing();
    app.sends("/compact", 11);
    assert_eq!(app.ends_with(), [""; 0], "no conversation has it");
    app.prompts(&[(11, true)]);
    app.prompts(&[]);
    app.connects(false);
    app.sends("/clear", 12);
    app.prompts(&[(12, false)]);
    assert_eq!(app.ends_with(), ["/clear*"]);
    app.connects(true);
    app.prompts(&[(12, true)]);
    assert_eq!(app.ends_with(), [""; 0]);
}

#[test]
fn what_is_refused_is_in_the_composer_again_with_all_behind_it() {
    let mut app = App::writing();
    app.desk.attached(app.draft(), "a.png", "/tmp/up/a.png", 7);
    app.writes("one");
    app.keys("<CR>");
    app.desk.sent(&mac("1"), 11);
    app.sends("two", 12);
    app.prompts(&[(11, true), (12, false)]);
    let shown = &app.outgoing()[0];
    assert_eq!((&*shown.text, &*shown.files[0].name), ("one", "a.png"));
    app.writes("three");
    app.desk.attached(app.draft(), "b.png", "/tmp/up/b.png", 7);
    let reason = "It asks something first.".into();
    app.returns(&[11, 12], Unsent::Refused { reason });
    app.prompts(&[]);
    let files = ["/tmp/up/a.png", "/tmp/up/b.png"].map(String::from);
    assert_eq!(
        app.written(),
        ("one\n\ntwo\n\nthree".into(), files.to_vec())
    );
    assert_eq!(
        app.message(),
        "It asks something first. ␣ap opens its screen"
    );
    assert_eq!(app.ends_with(), [""; 0]);
    app.keys("<C-c><Up>");
    assert_eq!(app.field(), "", "neither was sent");

    // The app has no connection to give it to.
    app.writes("four");
    app.keys("<CR>");
    app.returns(&[], Unsent::Late);
    assert_eq!(app.field(), "four");
    assert_eq!(app.message(), "Send it now? It waited here for an hour.");
}

#[test]
fn a_message_that_waits_is_taken_back_by_key_and_by_mouse() {
    let mut app = away();
    app.runs("agent.take_back");
    assert_eq!(app.message(), "All is sent");
    for (text, key) in [("one", 11), ("two", 12), ("three", 13)] {
        app.sends(text, key);
    }
    app.prompts(&[(11, false), (12, false), (13, false)]);
    app.writes("four");
    let asks = |key| Effect::TakeBack {
        session: mac("1"),
        key,
    };
    assert_eq!(app.keys("<Esc><C-w>k<Space>ae"), [asks(13)]);
    assert_eq!(app.window().part, Part::Composer, "one goes on writing");
    app.prompts(&[(11, false), (12, false)]);
    assert_eq!(app.field(), "three\n\nfour");
    assert_eq!(app.ends_with(), ["one*", "two*"]);
    let (window, key) = (app.focus(), 11);
    assert_eq!(app.clicks(Click::TakeBack { window, key }), [asks(11)]);
    // It has gone out meanwhile.
    app.connects(true);
    app.prompts(&[(11, true), (12, false)]);
    app.prompts(&[(12, true)]);
    assert_eq!(app.field(), "three\n\nfour");
    assert_eq!(app.ends_with(), ["one", "two"]);
    app.runs("agent.take_back");
    assert_eq!(app.effects, [], "the other one has, too");
}

#[test]
fn a_message_is_taken_back_before_the_app_has_heard_that_it_waits() {
    let mut app = away();
    app.sends("one", 11);
    assert_eq!(app.ends_with(), ["one*"]);
    let (window, key) = (app.focus(), 11);
    let asks = Effect::TakeBack {
        session: mac("1"),
        key,
    };
    assert_eq!(app.clicks(Click::TakeBack { window, key }), [asks]);
    app.prompts(&[(11, false)]);
    app.prompts(&[]);
    assert_eq!(app.field(), "one");
    assert_eq!(app.outgoing(), []);
}

#[test]
fn what_waits_is_in_the_composer_after_the_app_was_closed() {
    let mut app = away();
    app.sends("one", 11);
    app.sends("two", 12);
    app.prompts(&[(11, false), (12, false)]);
    app.writes("three");
    let mut again = app.restarts();
    assert_eq!(again.field(), "one\n\ntwo\n\nthree");
    assert_eq!(again.ends_with(), [""; 0]);
    assert_eq!(again.message(), "");
    again.prompts(&[]);
    assert_eq!(again.field(), "one\n\ntwo\n\nthree", "once");

    // The first may have reached the agent.
    app.prompts(&[(11, true), (12, false)]);
    let again = app.restarts();
    assert_eq!(again.field(), "one\n\ntwo\n\nthree");
    assert!(again.message().contains("Look whether the agent has it"));
    app.prompts(&[(12, true)]);
    app.prompts(&[]);
    assert_eq!(app.restarts().field(), "three", "both were sent");
}

#[test]
fn what_waits_for_a_machine_that_is_switched_off_is_there_when_it_is_back() {
    let mut app = away();
    app.sends("one", 11);
    app.prompts(&[(11, false)]);
    app.desk.parted("m1");
    assert_eq!(app.field(), "one", "it is connected another way");
    app.keys("<CR>");
    app.desk.sent(&mac("1"), 12);
    app.prompts(&[(12, false)]);
    let all = app.desk.machines.clone();
    app.machines(all[1..].to_vec());
    app.machines(all);
    app.connects(true);
    app.desk.chats.insert(mac("1"), true);
    app.desk.open(mac("1"));
    assert_eq!(app.field(), "one");
}

#[test]
fn what_waits_for_a_session_that_ended_goes_to_the_one_opened_again() {
    let mut app = away();
    app.sends("one", 11);
    app.prompts(&[(11, false)]);
    let mut machines = machines();
    machines[0].sessions.remove(0);
    app.machines(machines);
    let reason = "there is no such session".into();
    app.returns(&[11], Unsent::Refused { reason });
    app.runs("session.reopen");
    assert_eq!(app.field(), "one");
}
