//! What is asked and told about the user's own devices.

use std::time::Duration;

use super::*;
use crate::clock::Instant;
use crate::desk::connect::PAUSE;
use crate::{
    AskCard, CircleAct, CircleConfirm, CircleDevice, CircleMachine, DeviceKind, JoinRequest,
    Joining, Offer, Scroll,
};

fn device(name: &str, this: bool) -> CircleDevice {
    CircleDevice {
        id: format!("id {name}"),
        name: name.into(),
        kind: DeviceKind::Phone,
        this,
        since: None,
        machine: None,
    }
}

/// This device, an iPhone and an iPad, which all have `mac`.
fn circle() -> Circle {
    Circle {
        devices: vec![
            device("laptop", true),
            device("iPhone", false),
            device("iPad", false),
        ],
        machines: vec![CircleMachine {
            machine_id: "f1".into(),
            name: "mac".into(),
        }],
        offers: Vec::new(),
    }
}

/// The same, and `lab` can be given to them.
fn offering(first: bool) -> Circle {
    Circle {
        offers: vec![Offer {
            machine_id: "f2".into(),
            first,
        }],
        ..circle()
    }
}

fn knows(app: &mut App, circle: Circle) {
    let response = app.desk.set_circle(circle);
    app.take(response);
}

fn card(app: &App) -> AskCard {
    app.shown().asks.expect("something is asked")
}

fn answers(card: &AskCard) -> Vec<&str> {
    card.choices.iter().map(|choice| &*choice.label).collect()
}

/// The user has looked at the card for a while, and typed nothing.
fn pauses(app: &mut App) {
    app.desk.last_key = Instant::now().checked_sub(Duration::from_secs(1));
    app.desk.mistyped = None;
    if let Some(crate::desk::circle::Seen { since, .. }) = &mut app.desk.card {
        *since = Instant::now().checked_sub(PAUSE).unwrap();
    }
}

/// `lab` was just added, and can be given to the others.
fn added(first: bool) -> App {
    let mut app = App::on(mac("1"), Typing::Insert);
    knows(&mut app, circle());
    app.runs("machine.add");
    let paste = Effect::Paste { ask: 1, link: None };
    assert_eq!(app.keys("<CR>"), [paste]);
    app.desk.machine_added(1, "f2", "lab", false);
    assert_eq!(
        app.shown().asks,
        None,
        "its hub has not said that it can be"
    );
    knows(&mut app, offering(first));
    app
}

fn share() -> Effect {
    Effect::Share {
        machine_id: "f2".into(),
    }
}

fn keep() -> Effect {
    Effect::KeepHere {
        machine_id: "f2".into(),
    }
}

#[test]
fn a_machine_just_added_is_offered_to_the_others_once() {
    let mut app = added(false);
    let asked = card(&app);
    assert_eq!(asked.title, "Give lab to your other devices too?");
    assert_eq!(asked.text.as_deref(), Some("iPhone, iPad"));
    assert_eq!(answers(&asked), ["Give", "Only here"]);
    assert_eq!(app.keys("<CR>"), [], "the key that added it is held");
    app.got();
    pauses(&mut app);
    assert_eq!(app.keys("<CR>"), [share()]);
    assert_eq!(app.shown().asks, None);
    // The hub takes a moment, and says so in between.
    knows(&mut app, offering(false));
    assert_eq!(app.shown().asks, None);
    assert_eq!(app.got(), "");

    for keys in ["2", "n", "<Esc>", "j<CR>"] {
        let mut app = added(false);
        pauses(&mut app);
        assert_eq!(app.keys(keys), [keep()], "{keys}");
    }
}

#[test]
fn nobody_is_asked_about_a_machine_they_did_not_just_add() {
    let mut app = App::new();
    knows(&mut app, offering(false));
    assert_eq!(app.shown().asks, None);
    // Another device was faster.
    let mut app = added(false);
    knows(&mut app, circle());
    assert_eq!(app.shown().asks, None);
}

#[test]
fn the_first_time_the_user_says_whose_devices_these_are() {
    let mut app = added(true);
    let asked = card(&app);
    assert_eq!(asked.title, "Are these your devices?");
    let text = "They open the sessions of lab then: iPhone, iPad";
    assert_eq!(asked.text.as_deref(), Some(text));
    pauses(&mut app);
    assert_eq!(app.keys("<CR>"), [], "Enter chooses neither");
    assert_eq!(app.keys("1"), [share()]);
}

fn joining() -> Joining {
    let names = |names: &[&str]| names.iter().map(|name| (*name).into()).collect();
    Joining {
        number: 7,
        machine_id: "f2".into(),
        from: "MacBook Air".into(),
        devices: names(&["iPhone"]),
        machines: names(&["lab", "mini"]),
        our_devices: Vec::new(),
        our_machines: names(&["home"]),
    }
}

fn asks_to_join(join: Joining) -> App {
    let mut app = App::on(mac("1"), Typing::Insert);
    let response = app.desk.asks_to_join(join);
    app.take(response);
    app
}

#[test]
fn joining_names_everybody_and_waits_for_an_answer_of_its_own() {
    let mut app = asks_to_join(joining());
    let asked = card(&app);
    assert_eq!(asked.title, "Join your devices with those of MacBook Air?");
    assert_eq!(
        asked.text.as_deref(),
        Some(
            "iPhone and MacBook Air then open the sessions of home, and you those of lab and mini."
        )
    );
    assert_eq!(answers(&asked), ["Join", "Only lab"]);
    assert_eq!(asked.chosen, None);
    pauses(&mut app);
    assert_eq!(app.keys("<CR>x<Space>"), [], "Enter chooses neither");
    pauses(&mut app);
    assert_eq!(app.keys("j<CR>"), [Effect::Join { number: 7 }]);
    assert_eq!(app.got(), "", "the agent gets none of the keys");
    let mut app = asks_to_join(joining());
    pauses(&mut app);
    assert_eq!(app.keys("<Esc>"), [Effect::DeclineJoin { number: 7 }]);
}

#[test]
fn a_device_without_machines_is_told_what_it_gets() {
    let app = asks_to_join(Joining {
        devices: Vec::new(),
        our_machines: Vec::new(),
        ..joining()
    });
    assert_eq!(
        card(&app).text.as_deref(),
        Some(
            "You then open the sessions of lab and mini, and MacBook Air opens those of the machines you add."
        )
    );
}

#[test]
fn joining_in_japanese() {
    let mut app = asks_to_join(joining());
    app.desk.set_japanese(true);
    let asked = card(&app);
    assert_eq!(asked.title, "MacBook Airのデバイスと一緒に使いますか？");
    assert_eq!(
        asked.text.as_deref(),
        Some(
            "iPhoneとMacBook Airからhomeのセッションを開けるようになり、このデバイスからはlabとminiを開けるようになります。"
        )
    );
    assert_eq!(answers(&asked), ["一緒に使う", "labだけ"]);
}

#[test]
fn text_is_no_answer() {
    let mut app = added(false);
    app.keys("yes<Space>1");
    assert_eq!(app.got(), "1: yes<Space>1");
    assert!(app.shown().asks.is_some());
    let click = Click::Answer { index: 0 };
    assert_eq!(app.clicks(click.clone()), [], "it has only just come up");
    pauses(&mut app);
    assert_eq!(app.clicks(click.clone()), [share()]);
    assert_eq!(app.clicks(click), []);
}

#[test]
fn a_question_waits_for_what_is_open_and_for_a_request() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>ff");
    let response = app.desk.asks_to_join(joining());
    app.take(response);
    assert_eq!(app.shown().asks, None);
    app.keys("<Esc>");
    assert!(app.shown().asks.is_some());
    assert_eq!(app.keys("1"), [], "that was for the picker");
    let request = JoinRequest {
        id: 5,
        name: "studio".into(),
        kind: DeviceKind::Computer,
        number: "048192".into(),
        both: false,
        joins: false,
    };
    app.desk.set_join_request("m1", Some(request));
    assert_eq!(app.shown().asks, None);
    pauses(&mut app);
    assert!(matches!(app.keys("n"), [Effect::AnswerAsk { id: 5, .. }]));
    assert_eq!(app.keys("n"), [], "the second key was for the first card");
    pauses(&mut app);
    assert_eq!(app.keys("1"), [Effect::Join { number: 7 }]);
}

#[test]
fn a_key_in_the_settings_is_for_the_card_only_after_a_pause() {
    let mut app = added(false);
    let give = Key::from('y');
    assert_eq!(app.desk.card_key(give), None);
    pauses(&mut app);
    let response = app.desk.card_key(give).expect("it is for the card");
    assert_eq!(response.effects, [share()]);
    assert_eq!(app.desk.card_key(give), None, "there is none any more");
}

#[test]
fn a_long_list_of_devices_is_read_before_it_is_answered() {
    let mut app = added(false);
    pauses(&mut app);
    let scroll = |by| Effect::ScrollCard {
        window: None,
        by: Scroll::HalfPages(by),
    };
    assert_eq!(app.keys("<C-d>"), [scroll(1)]);
    assert_eq!(app.keys("<C-u>"), [scroll(-1)]);
    assert_eq!(app.keys("1"), [share()]);
}

#[test]
fn being_removed_is_told_with_what_to_do() {
    let mut app = App::on(mac("1"), Typing::Insert);
    let response = app.desk.removed(Some("MacBook Air"));
    app.take(response);
    let response = app.desk.shut_out("f2", Some("iPhone"));
    app.take(response);
    let told = card(&app);
    assert_eq!(told.title, "This device was removed by MacBook Air");
    assert_eq!(answers(&told), ["Add a machine", "Not now"]);
    pauses(&mut app);
    assert_eq!(app.keys("<CR>"), [Effect::FindMachines]);
    app.keys("<Esc>");
    let told = card(&app);
    assert_eq!(told.title, "Add lab again?");
    let text = told.text.expect("it says what to do");
    assert_eq!(
        text,
        "First run mphd distrust on lab. iPhone removed this computer there."
    );
    pauses(&mut app);
    app.keys("<Esc>");
    assert_eq!(app.shown().asks, None);
    // The hub on this computer can be told here.
    let response = app.desk.shut_out("f1", None);
    app.take(response);
    pauses(&mut app);
    assert_eq!(app.keys("<CR>"), [], "Enter chooses neither");
    assert_eq!(app.keys("1"), [Effect::StartOver]);
}

#[test]
fn what_came_together_is_told_together() {
    let mut app = App::new();
    let air = Some("MacBook Air");
    app.desk.came("studio", air);
    assert_eq!(app.message(), "studio was added by MacBook Air");
    app.desk.came("mini", air);
    assert_eq!(app.message(), "studio and mini were added by MacBook Air");
    app.desk.came("home", Some("iPhone"));
    assert_eq!(app.message(), "home was added by iPhone");
    app.keys("j");
    app.desk.came("lab", Some("iPhone"));
    assert_eq!(app.message(), "lab was added by iPhone", "home was read");
    app.desk.gone(&["lab".into(), "home".into()]);
    assert_eq!(app.message(), "lab and home were taken off this device");
}

fn acts(app: &App, machine: Option<&str>, device: Option<&str>) -> Vec<CircleAct> {
    let rows = app.desk.circle_rows(machine, device).into_iter();
    rows.map(|row| row.act).collect()
}

fn confirm(app: &App, act: &CircleAct) -> CircleConfirm {
    let asked = app.desk.circle_confirm(act, Vec::new());
    asked.expect("it ends something")
}

#[test]
fn the_settings_offer_what_can_be_done() {
    let mut app = App::new();
    let (lab, mac) = (Some("f2"), Some("f1"));
    let phone = "id iPhone";
    // Without other devices there is nothing to do.
    assert_eq!(acts(&app, mac, None), []);
    assert_eq!(acts(&app, None, None), []);
    knows(&mut app, offering(false));
    let share = CircleAct::Share {
        machine_id: "f2".into(),
    };
    assert_eq!(acts(&app, lab, None), std::slice::from_ref(&share));
    assert_eq!(app.desk.circle_confirm(&share, Vec::new()), None);
    let take = CircleAct::RemoveMachine {
        machine_id: "f1".into(),
    };
    let remove = CircleAct::RemoveDevice { id: phone.into() };
    assert_eq!(acts(&app, mac, Some(phone)), [take.clone(), remove]);
    assert_eq!(
        confirm(&app, &take).title,
        "Remove “mac” from all your devices?"
    );
    assert_eq!(acts(&app, None, Some("id laptop")), [], "it leaves instead");
    assert_eq!(acts(&app, None, None), [CircleAct::Leave]);
}

#[test]
fn removing_a_device_shows_whom_it_let_in_and_its_machine() {
    let mut app = App::new();
    let mut known = circle();
    known.devices[1].machine = Some("f1".into());
    knows(&mut app, known);
    let remove = |name: &str| CircleAct::RemoveDevice {
        id: format!("id {name}"),
    };
    let let_in = vec![CircleDevice {
        since: Some(9),
        ..device("Pixel", false)
    }];
    let asked = app.desk.circle_confirm(&remove("iPhone"), let_in);
    let asked = asked.expect("it is asked");
    assert_eq!(asked.title, "Remove “iPhone” from everywhere?");
    assert_eq!(asked.let_in_title, "It let these in. Keep those you know:");
    assert_eq!(
        (&*asked.let_in[0].id, asked.let_in[0].since),
        ("id Pixel", Some(9))
    );
    assert_eq!(asked.its_machine.as_deref(), Some("Its machine, too"));
    let asked = confirm(&app, &remove("iPad"));
    assert_eq!((&*asked.let_in_title, asked.its_machine), ("", None));
    // It was removed on another device meanwhile.
    assert_eq!(app.desk.circle_confirm(&remove("Pixel"), Vec::new()), None);
}
