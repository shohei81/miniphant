//! Finding a conversation by what was said in it.

use super::*;
use crate::{Conversation, FoundConversation, FoundConversations};

fn kept(agent: &str, id: &str, title: &str) -> Conversation {
    Conversation {
        agent: agent.into(),
        id: id.into(),
        title: title.into(),
        cwd: "/Users/me/repo/site".into(),
        used_at: 100,
        session: None,
    }
}

fn said(conversation: Conversation, by_user: bool, text: &str) -> FoundConversation {
    FoundConversation {
        conversation,
        text: text.into(),
        by_user,
    }
}

fn found(found: Vec<FoundConversation>) -> Option<FoundConversations> {
    Some(FoundConversations {
        found,
        truncated: false,
    })
}

/// `mac` kept two conversations, `lab` none.
fn past(command: &str) -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    let all = vec![
        kept("claude", "c1", "Fix the popup"),
        kept("codex", "c2", "Write the docs"),
    ];
    app.desk.set_conversations("m1", all);
    app.desk.set_conversations("m2", Vec::new());
    app.runs(command);
    app
}

fn grouped(app: &App) -> Vec<(String, String)> {
    let rows = app.picker().rows.into_iter();
    rows.map(|row| (row.group, row.text)).collect()
}

fn row(group: &str, text: &str) -> (String, String) {
    (group.into(), text.into())
}

/// Which search it is, and of which machines.
fn asked(app: &App) -> (u32, Vec<String>) {
    let mut asks = Vec::new();
    let mut machines = Vec::new();
    for effect in &app.effects {
        let Effect::FindConversations { ask, machine, .. } = effect else {
            panic!("something else was asked for: {effect:?}");
        };
        asks.push(*ask);
        machines.push(machine.clone());
    }
    assert!(asks.windows(2).all(|two| two[0] == two[1]));
    (*asks.first().expect("nothing was asked for"), machines)
}

const SAID: &str = "In what was said";

#[test]
fn the_hubs_are_asked_a_moment_after_the_last_of_three_letters() {
    let mut app = past("session.resume");
    app.types("po");
    assert_eq!((app.wait_ms, app.picker().busy), (None, false));
    app.types("pop");
    assert_eq!(app.effects, [], "titles are there at once");
    assert_eq!(app.rows(), ["Fix the popup"]);
    assert!(app.picker().busy, "nothing is not found yet");
    let wait = app.wait_ms.unwrap();
    assert!((200..=300).contains(&wait), "{wait}");
    let query = "pop".to_string();
    let find = |ask, machine: &str| Effect::FindConversations {
        ask,
        machine: machine.into(),
        query: query.clone(),
    };
    app.waits();
    let (ask, _) = asked(&app);
    assert_eq!(app.effects, [find(ask, "m1"), find(ask, "m2")]);
    assert_eq!(app.wait_ms, None, "once");
    // Three characters of Japanese are enough as well, a space is none.
    app.types("ab ");
    assert_eq!(app.wait_ms, None);
    app.types("議事録");
    assert!(app.wait_ms.is_some());
}

#[test]
fn what_was_said_stands_below_what_is_listed() {
    let mut app = past("session.resume");
    app.types("popup");
    app.waits();
    let (ask, _) = asked(&app);
    let answer = found(vec![
        // The list has it already, by its title.
        said(kept("claude", "c1", "Fix the popup"), true, "The popup"),
        said(
            kept("codex", "c2", "Write the docs"),
            false,
            "- As far as I can see now the Popup closes by itself",
        ),
        said(kept("claude", "c9", "Tidy up"), true, "why a popup?"),
    ]);
    app.desk.set_found_conversations(ask, "m1", answer);
    assert_eq!(
        grouped(&app),
        [
            row("", "Fix the popup"),
            row(SAID, "…now the Popup closes by itself"),
            row(SAID, "why a popup?"),
        ]
    );
    let rows = app.picker().rows;
    let marked = |row: &PickerRow| -> String {
        let letters: Vec<char> = row.text.chars().collect();
        let marked = row.matched.iter().map(|at| letters[*at as usize]);
        marked.collect()
    };
    assert_eq!(
        (marked(&rows[1]), marked(&rows[2])),
        ("Popup".into(), "popup".into())
    );
    assert!(rows[1].detail.starts_with("Codex · Write the docs · "));
    assert!(rows[2].detail.starts_with("You · Tidy up · "));
    assert!(app.picker().busy, "the other machine has not answered");
    app.desk
        .set_found_conversations(ask, "m2", found(Vec::new()));
    assert!(!app.picker().busy);

    app.keys("<C-j><C-j><CR>");
    assert!(matches!(
        &app.effects[..],
        [Effect::Start { resume: Some(id), .. }] if id == "c9"
    ));
}

#[test]
fn an_answer_to_an_older_question_is_dropped() {
    let mut app = past("session.resume");
    app.types("popup");
    app.waits();
    let (old, _) = asked(&app);
    let answer = || found(vec![said(kept("claude", "c9", "Tidy up"), true, "popup")]);
    app.desk.set_found_conversations(old, "m1", answer());
    assert_eq!(app.rows().len(), 2);
    // Another key: what was found is for other words.
    app.types("popups");
    assert_eq!(app.rows(), [""; 0]);
    app.desk.set_found_conversations(old, "m2", answer());
    assert_eq!(app.rows(), [""; 0]);
    app.waits();
    let (new, _) = asked(&app);
    app.desk.set_found_conversations(old, "m1", None);
    assert!(app.picker().busy && app.picker().footnote.is_empty());
    app.desk.set_found_conversations(new, "m1", answer());
    assert_eq!(app.rows(), ["popup"]);

    // Nor does it come into a list that was opened since.
    app.keys("<Esc>");
    app.runs("session.resume");
    app.desk.set_found_conversations(new, "m2", answer());
    assert_eq!(app.rows(), ["Fix the popup", "Write the docs"]);
}

#[test]
fn the_cursor_stays_while_machines_answer_one_after_another() {
    let mut app = past("session.resume");
    app.types("site");
    app.keys("<C-j>");
    app.waits();
    let (ask, _) = asked(&app);
    let one = |id: &str, used_at| {
        let conversation = Conversation {
            used_at,
            ..kept("claude", id, "Tidy up")
        };
        said(conversation, true, &format!("the site {id}"))
    };
    app.desk
        .set_found_conversations(ask, "m2", found(vec![one("a", 5)]));
    assert_eq!(app.picker().chosen, 1);
    app.keys("<C-j>");
    // It was used later, and yet nothing on show moves.
    app.desk
        .set_found_conversations(ask, "m1", found(vec![one("b", 900)]));
    let picker = app.picker();
    assert_eq!(app.rows()[2..], ["the site a", "the site b"]);
    assert_eq!(picker.chosen, 2);
    assert!(picker.rows[2].detail.ends_with("  lab"));
    assert!(picker.rows[3].detail.ends_with("  mac"));
}

#[test]
fn only_machines_that_can_are_asked() {
    let ask_of = |change: &dyn Fn(&mut Vec<Machine>)| {
        let mut app = past("session.resume");
        let mut machines = machines();
        change(&mut machines);
        app.machines(machines);
        app.types("popup");
        app
    };
    let mut app = ask_of(&|machines| machines[1].connected = false);
    app.waits();
    assert_eq!(asked(&app).1, ["m1"]);
    let mut app = ask_of(&|machines| machines[0].protocol = 20);
    app.waits();
    assert_eq!(asked(&app).1, ["m2"]);
    let app = ask_of(&|machines| {
        machines[0].protocol = 20;
        machines[1].control = false;
    });
    assert_eq!((app.wait_ms, app.picker().busy), (None, false));
    assert_eq!(app.picker().placeholder, "Title, folder or agent");
}

#[test]
fn what_may_be_missing_is_said() {
    let mut app = past("session.resume");
    app.types("nothing like it");
    app.waits();
    let (ask, _) = asked(&app);
    let answer = Some(FoundConversations {
        found: Vec::new(),
        truncated: true,
    });
    app.desk.set_found_conversations(ask, "m1", answer);
    assert_eq!(app.picker().footnote, "", "it is still looked for");
    app.desk
        .set_found_conversations(ask, "m2", found(Vec::new()));
    assert_eq!(app.picker().footnote, "Type more to narrow it down");
    app.types("nothing like it at all");
    assert_eq!(app.picker().footnote, "");
    // One went away meanwhile.
    app.waits();
    let (ask, _) = asked(&app);
    app.desk
        .set_found_conversations(ask, "m1", found(Vec::new()));
    app.desk.set_found_conversations(ask, "m2", None);
    assert_eq!(app.picker().footnote, "Type more to narrow it down");
}

#[test]
fn the_list_of_sessions_has_it_below_the_others() {
    let mut app = past("session.find");
    app.session(&mac("1"), |info| {
        info.conversation = Some("c5".into());
        true
    });
    app.session(&mac("3"), |info| {
        (info.conversation, info.worktree) = (Some("c3".into()), true);
        true
    });
    app.types("site");
    app.waits();
    let (ask, _) = asked(&app);
    // A question about the session under the cursor; the answer comes
    // meanwhile.
    app.keys("<C-x>");
    assert!(app.shown().sheet.is_some());
    let answer = found(vec![
        // Session `3` is in the list, session `1` is not.
        said(kept("claude", "c3", "Tidy up"), true, "the site"),
        said(kept("omp", "c5", "Look around"), true, "this site"),
    ]);
    app.desk.set_found_conversations(ask, "m1", answer);
    app.desk
        .set_found_conversations(ask, "m2", found(Vec::new()));
    app.keys("<Esc>");
    assert_eq!(
        grouped(&app),
        [
            row("Open", "claude  site"),
            row("Earlier", "Fix the popup"),
            row("Earlier", "Write the docs"),
            row(SAID, "this site"),
        ]
    );
    app.keys("<C-k><CR>");
    assert_eq!(app.views(), ["1*"]);
}
