//! Letting devices in and adding machines.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::*;
use crate::desk::connect::PAUSE;
use crate::{
    Connect, ConnectAnswer, ConnectState, DeviceKind, InviteSheet, InviteState,
    InvitedState::{self, Added, Coming, Missed},
    JoinAnswer, JoinRequest, Nearby, Sheet, SheetAction, SshHost,
};

fn sheet(app: &App) -> InviteSheet {
    let Some(Sheet::Invite(sheet)) = app.shown().sheet else {
        panic!("the sheet is open");
    };
    sheet
}

fn invite(ask: u32, control: bool) -> Effect {
    Effect::Invite {
        ask,
        machine: "m1".into(),
        control,
    }
}

fn close(ticket: u64) -> Effect {
    Effect::CloseInvite {
        machine: "m1".into(),
        ticket,
    }
}

fn invited(app: &mut App, ask: u32, ticket: u64) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let until = now.as_secs() + 600;
    let link = format!("mphant://pair/{ticket}");
    let response = app.desk.invited(ask, "m1", ticket, &link, until);
    app.take(response);
}

fn added(app: &mut App, name: &str, ticket: Option<u64>) {
    let response = app.desk.device_added("m1", name, DeviceKind::Phone, ticket);
    app.take(response);
}

/// The sheet with a code to scan, asked for as 1 with the ticket 10.
fn with_code() -> App {
    let mut app = App::on(lab("7"), Typing::Normal);
    // The code leads to this computer, wherever the user works.
    assert_eq!(app.keys("<Space>md"), [invite(1, true)]);
    assert_eq!(sheet(&app).state, InviteState::Preparing);
    invited(&mut app, 1, 10);
    app
}

fn own((name, state): (&str, InvitedState)) -> (String, InvitedState) {
    (name.into(), state)
}

/// What the device that was added has.
fn got(app: &App) -> Vec<(String, InvitedState)> {
    let InviteState::Connected { machines, .. } = sheet(app).state else {
        panic!("a device is connected");
    };
    let machines = machines.into_iter();
    machines
        .map(|machine| (machine.name, machine.state))
        .collect()
}

fn asks_to_give(app: &App) -> bool {
    matches!(sheet(app).state, InviteState::Connected { asks: true, .. })
}

/// The user has looked at who came for a while.
fn sees(app: &mut App) {
    let Some(Over::Invite(invite)) = &mut app.desk.over else {
        panic!("the sheet is open");
    };
    invite.quiet_since = Instant::now().checked_sub(PAUSE).unwrap();
}

fn introduce(control: bool) -> Effect {
    Effect::Introduce {
        machine: "m1".into(),
        ticket: 10,
        control,
        machines: vec!["m2".into()],
    }
}

#[test]
fn a_phone_scans_the_code_and_is_given_all_machines() {
    let mut app = with_code();
    assert_eq!(sheet(&app).machine, "mac");
    assert_eq!(app.keys("c"), [Effect::Copy("mphant://pair/10".into())]);
    added(&mut app, "iPhone", Some(10));
    assert_eq!(app.effects, [], "the user has not seen who came");
    assert_eq!(got(&app), [("mac", Added)].map(own));
    assert!(asks_to_give(&app));
    assert_eq!(sheet(&app).others, ["lab"]);
    sees(&mut app);
    assert_eq!(app.keys("<CR>"), [introduce(true)]);
    assert!(!asks_to_give(&app));
    assert_eq!(got(&app), [("mac", Added), ("lab", Coming)].map(own));
    app.keys("<CR>");
    assert!(app.shown().sheet.is_some(), "the key is held");
    app.desk.introduced("m1", 10, &["m2".into()]);
    assert_eq!(got(&app), [("mac", Added), ("lab", Added)].map(own));
    sees(&mut app);
    assert_eq!(app.keys("<CR>"), [], "the code is used up");
    assert_eq!(app.shown().sheet, None);
    assert_eq!(app.got(), "");
}

#[test]
fn nothing_is_given_before_the_user_saw_who_came() {
    let mut app = with_code();
    let give = Click::Sheet {
        action: SheetAction::Give,
    };
    sees(&mut app);
    assert_eq!(app.clicks(give.clone()), [], "nobody has come");
    added(&mut app, "iPhone", Some(10));
    assert_eq!(app.keys("<CR>"), []);
    assert_eq!(app.clicks(give.clone()), []);
    assert!(asks_to_give(&app));
    sees(&mut app);
    assert_eq!(app.clicks(give.clone()), [introduce(true)]);
    assert_eq!(app.clicks(give), [], "once is enough");
}

#[test]
fn the_other_machines_stay_behind() {
    for keys in ["<Esc>", "n"] {
        let mut app = with_code();
        added(&mut app, "iPhone", Some(10));
        sees(&mut app);
        assert_eq!(app.keys(keys), []);
        assert!(!asks_to_give(&app));
        assert_eq!(got(&app), [("mac", Added)].map(own));
        assert_eq!(app.keys("<CR>"), []);
        assert_eq!(app.shown().sheet, None);
    }
    // Closing the sheet gives nothing either.
    let mut app = with_code();
    added(&mut app, "iPhone", Some(10));
    sees(&mut app);
    assert_eq!(app.clicks(Click::Away), []);
    // With one machine there is nothing to give.
    let mut app = with_code();
    app.machines(machines()[..1].to_vec());
    added(&mut app, "iPhone", Some(10));
    assert!(!asks_to_give(&app));
}

#[test]
fn whoever_comes_second_with_the_code_is_shown_like_the_first() {
    let mut app = with_code();
    added(&mut app, "iPhone", Some(10));
    sees(&mut app);
    added(&mut app, "Pixel", Some(10));
    let InviteState::Connected { name, .. } = sheet(&app).state else {
        panic!("a device is connected");
    };
    assert_eq!(name, "Pixel");
    assert_eq!(app.keys("<CR>"), [], "the key was meant for the iPhone");
    sees(&mut app);
    assert_eq!(app.keys("<CR>"), [introduce(true)]);
    added(&mut app, "Pixel", Some(10));
    assert!(asks_to_give(&app), "it came again, without the machines");
    app.keys("q");
    added(&mut app, "Pixel", Some(10));
    assert_eq!(app.message(), "Pixel is connected");
}

#[test]
fn a_machine_that_cannot_be_reached_is_missed() {
    let mut app = with_code();
    added(&mut app, "iPhone", Some(10));
    let mut machines = machines();
    machines[1].connected = false;
    app.machines(machines);
    assert_eq!(sheet(&app).others, ["lab"]);
    sees(&mut app);
    assert_eq!(app.keys("<CR>"), []);
    assert_eq!(got(&app), [("mac", Added), ("lab", Missed)].map(own));
    // It went away while it was asked.
    let mut app = with_code();
    added(&mut app, "iPhone", Some(10));
    sees(&mut app);
    app.keys("<CR>");
    app.desk.introduced("m1", 10, &[]);
    assert_eq!(got(&app), [("mac", Added), ("lab", Missed)].map(own));
}

#[test]
fn a_device_that_only_watches_gets_a_code_of_its_own() {
    let mut app = with_code();
    let click = Click::Sheet {
        action: SheetAction::Control,
    };
    assert_eq!(app.clicks(click), [close(10), invite(2, false)]);
    // An answer to the first question comes too late.
    invited(&mut app, 1, 11);
    assert_eq!(app.effects, [close(11)]);
    invited(&mut app, 2, 12);
    assert!(!sheet(&app).control);
    added(&mut app, "iPhone", Some(12));
    sees(&mut app);
    let effects = app.keys("<CR>");
    assert!(matches!(
        effects,
        [Effect::Introduce { control: false, .. }]
    ));
}

#[test]
fn a_device_that_came_without_this_code_leaves_the_sheet_as_it_is() {
    let mut app = with_code();
    added(&mut app, "iPad", None);
    assert!(matches!(sheet(&app).state, InviteState::Waiting { .. }));
    assert_eq!(app.message(), "iPad is connected");
}

#[test]
fn a_code_that_is_not_used_is_taken_back() {
    for keys in ["q", "<Esc>", "<C-c>"] {
        let mut app = with_code();
        assert_eq!(app.keys(keys), [close(10)]);
        assert_eq!(app.shown().sheet, None);
    }
    let mut app = with_code();
    assert_eq!(app.clicks(Click::Away), [close(10)]);
    let mut app = with_code();
    assert_eq!(app.keys("r"), [close(10), Effect::Settings]);
    // Closed before the code was there.
    let mut app = App::new();
    app.keys("<Space>md<Esc>");
    invited(&mut app, 1, 10);
    assert_eq!(app.effects, [close(10)]);
}

#[test]
fn a_code_goes_out_of_date() {
    let mut app = with_code();
    assert!(app.wait_ms.is_some_and(|ms| ms > 590_000));
    assert_eq!(app.waits(), []);
    assert_eq!(sheet(&app).state, InviteState::OutOfDate);
    assert_eq!(app.wait_ms, None);
    assert_eq!(app.keys("<CR>"), [invite(2, true)]);
    app.desk.invite_failed(2, "The hub is too old");
    let problem = "The hub is too old".into();
    assert_eq!(sheet(&app).state, InviteState::Failed { problem });
}

#[test]
fn the_sidebar_offers_a_phone_until_there_is_one() {
    let mut app = App::new();
    let row = |app: &App| app.shown().sidebar.add_phone;
    let has = |app: &mut App, phones: [Option<bool>; 2]| {
        let mut machines = machines();
        for (machine, has_phone) in machines.iter_mut().zip(phones) {
            machine.has_phone = has_phone;
        }
        app.machines(machines);
    };
    assert!(!row(&app), "nobody knows yet");
    has(&mut app, [Some(false), None]);
    assert!(row(&app));
    has(&mut app, [Some(false), Some(true)]);
    assert!(!row(&app));
}

/// The picker with a machine nearby and two hosts.
fn adding() -> App {
    let mut app = App::new();
    assert_eq!(app.keys("<Space>ma"), [Effect::FindMachines]);
    assert!(app.picker().looking.is_some());
    app.desk.set_nearby(vec![Nearby {
        peer: "k1".into(),
        name: "studio".into(),
        version: "0.4.0".into(),
    }]);
    let host = |name: &str| SshHost {
        name: name.into(),
        detail: format!("me@{name}.example"),
    };
    app.desk.set_ssh_hosts(vec![host("build-01"), host("web")]);
    app
}

fn state(app: &App) -> Option<ConnectState> {
    app.picker().connect.map(|connect| connect.state)
}

#[test]
fn machines_come_and_go_in_the_picker() {
    let mut app = adding();
    let rows = |app: &App| -> Vec<String> {
        let rows = app.picker().rows.into_iter();
        rows.map(|row| format!("{}/{}", row.group, row.text))
            .collect()
    };
    let all = [
        "Nearby/studio",
        "From ~/.ssh/config/build-01",
        "From ~/.ssh/config/web",
        "Elsewhere/Paste a link",
    ];
    assert_eq!(app.picker().looking, None);
    assert_eq!(rows(&app), all);
    app.keys("<C-n>");
    app.desk.set_nearby(Vec::new());
    assert_eq!(app.picker().chosen, 0, "build-01 stays chosen");
    app.types("me@box");
    assert_eq!(rows(&app), ["Elsewhere/me@box"]);
    let add = |ask, host: &str| Effect::SshAdd {
        ask,
        host: host.into(),
    };
    assert_eq!(app.keys("<CR>"), [add(1, "me@box")]);
}

fn connecting(app: &mut App, ask: u32, state: ConnectState) {
    let response = app.desk.connecting(ask, state);
    app.take(response);
}

fn needs_terminal() -> ConnectState {
    ConnectState::NeedsTerminal {
        line: "Permission denied (password).".into(),
    }
}

fn not_installed() -> ConnectState {
    ConnectState::NotInstalled {
        line: "curl … | sh".into(),
    }
}

/// The user has looked at the panel for a while.
fn reads(app: &mut App) {
    let adding = app.desk.adding.as_mut().expect("a machine is being added");
    adding.quiet_since = Instant::now().checked_sub(PAUSE).unwrap();
}

fn digits(allowed: bool, confirmed: bool) -> ConnectState {
    ConnectState::Digits {
        number: "048192".into(),
        allowed,
        both: false,
        confirmed,
    }
}

/// The other side has allowed it, and wants to get in here too.
fn wants_both() -> ConnectState {
    ConnectState::Digits {
        number: "048192".into(),
        allowed: true,
        both: true,
        confirmed: false,
    }
}

fn accept(both: bool) -> Effect {
    Effect::AcceptAsk { ask: 1, both }
}

fn go(answer: ConnectAnswer) -> Click {
    Click::Connect { answer }
}

#[test]
fn both_ways_is_a_choice_of_its_own() {
    let asked = |state| {
        let mut app = adding();
        app.keys("<CR>");
        connecting(&mut app, 1, state);
        app
    };
    let mut app = asked(wants_both());
    assert_eq!(app.keys("b"), [], "it has only just come up");
    reads(&mut app);
    assert_eq!(app.keys("<CR>"), [accept(false)], "Enter is one way");
    reads(&mut app);
    assert_eq!(app.keys("b"), [], "it is agreed already");
    let mut app = asked(wants_both());
    reads(&mut app);
    assert_eq!(app.keys("b"), [accept(true)]);
    let mut app = asked(wants_both());
    assert_eq!(app.clicks(go(ConnectAnswer::GoBothWays)), []);
    reads(&mut app);
    assert_eq!(app.clicks(go(ConnectAnswer::GoBothWays)), [accept(true)]);
    // Where it does not ask for that, there is no such answer.
    let mut app = asked(digits(true, false));
    reads(&mut app);
    assert_eq!(app.keys("b"), []);
    reads(&mut app);
    assert_eq!(app.clicks(go(ConnectAnswer::GoBothWays)), []);
    // Stopping is always possible.
    let stopped = [Effect::CancelAdd { ask: 1 }];
    let mut app = asked(wants_both());
    assert_eq!(app.clicks(go(ConnectAnswer::Stop)), stopped);
}

#[test]
fn both_sides_agree_on_the_digits() {
    let mut app = adding();
    let ask = Effect::Ask {
        ask: 1,
        peer: "k1".into(),
    };
    assert_eq!(app.keys("<CR>"), [ask]);
    assert_eq!(state(&app), Some(ConnectState::Connecting));
    app.keys("<CR>");
    connecting(&mut app, 1, digits(false, false));
    let shown = Connect {
        name: "studio".into(),
        chosen: 0,
        icon: "monitor".into(),
        state: ConnectState::Digits {
            number: "048 192".into(),
            allowed: false,
            both: false,
            confirmed: false,
        },
    };
    assert_eq!(app.picker().connect, Some(shown));
    app.keys("x");
    assert_eq!(app.got(), "", "there is no field to type in");
    connecting(&mut app, 1, digits(true, false));
    assert_eq!(app.effects, [], "the user has not compared them");
    reads(&mut app);
    assert_eq!(app.keys("<CR>"), [accept(false)]);
    app.desk.machine_added(1, "studio", true);
    assert_eq!(app.shown().picker, None);
    assert_eq!(
        app.message(),
        "studio is added. It may also type in the sessions of this computer."
    );
}

#[test]
fn only_an_enter_of_its_own_confirms_the_digits() {
    let mut app = adding();
    app.keys("<CR>");
    connecting(&mut app, 1, digits(false, false));
    reads(&mut app);
    assert_eq!(app.keys("<CR>"), []);
    reads(&mut app);
    assert_eq!(
        app.clicks(go(ConnectAnswer::Go)),
        [],
        "there is nothing to confirm yet"
    );
    connecting(&mut app, 1, digits(true, false));
    assert_eq!(app.effects, []);
    // Where the other button was a moment ago.
    assert_eq!(app.clicks(go(ConnectAnswer::Go)), []);
    // The key is held.
    assert_eq!(app.keys("<CR><CR><CR>"), []);
    reads(&mut app);
    assert_eq!(app.keys("<CR>"), [accept(false)]);
    reads(&mut app);
    assert_eq!(app.keys("<CR>"), [], "once is enough");
    assert_eq!(app.keys("<Esc>"), [Effect::CancelAdd { ask: 1 }]);
}

#[test]
fn giving_up_goes_back_to_the_list() {
    let mut app = adding();
    app.keys("<CR>");
    assert_eq!(app.keys("<Esc>"), [Effect::CancelAdd { ask: 1 }]);
    assert_eq!(state(&app), None);
    connecting(&mut app, 1, needs_terminal());
    assert_eq!(state(&app), None, "that one was given up");
    app.keys("<CR>");
    assert_eq!(app.clicks(Click::Away), [Effect::CancelAdd { ask: 2 }]);
    assert_eq!(app.shown().picker, None);
}

#[test]
fn the_list_stays_while_a_machine_is_reached() {
    let mut app = adding();
    app.keys("<C-n><CR>");
    app.desk.set_nearby(Vec::new());
    app.keys("<C-n>x");
    let picker = app.picker();
    let row = &picker.rows[picker.chosen as usize];
    assert_eq!((&*row.text, &*row.detail), ("build-01", "Connecting…"));
    // Another one instead.
    let effects = app.clicks(Click::Pick { index: 2 });
    let web = Effect::SshAdd {
        ask: 2,
        host: "web".into(),
    };
    assert_eq!(effects, [Effect::CancelAdd { ask: 1 }, web]);
    app.keys("<Esc>");
    assert_eq!(app.rows(), ["build-01", "web", "Paste a link"]);
}

#[test]
fn the_system_may_keep_the_app_from_the_network() {
    let mut app = adding();
    app.keys("<C-n><CR>");
    connecting(&mut app, 1, ConnectState::NetworkAsked);
    reads(&mut app);
    assert_eq!(app.keys("<CR>"), [], "the system has the question");
    connecting(&mut app, 1, ConnectState::NetworkDenied);
    assert_eq!(app.keys("<CR>"), [], "it has only just come up");
    reads(&mut app);
    assert_eq!(app.keys("<CR>"), [Effect::NetworkSettings]);
    assert_eq!(state(&app), Some(ConnectState::NetworkDenied));
    // The user allows it there.
    connecting(&mut app, 1, ConnectState::Connecting);
    app.desk.machine_added(1, "build-01", false);
    assert_eq!(app.shown().picker, None);
    // What waits for the system is given up like any other.
    for (ask, state) in [
        (2, ConnectState::NetworkAsked),
        (3, ConnectState::NetworkDenied),
    ] {
        app.keys("<Space>ma<CR>");
        connecting(&mut app, ask, state);
        assert_eq!(app.keys("<Esc>"), [Effect::CancelAdd { ask }]);
        app.keys("<Esc>");
    }
}

#[test]
fn not_now_installs_nothing() {
    for keys in ["2", "<Down><CR>", "j<CR>", "<Esc>"] {
        let mut app = adding();
        app.keys("<C-n><CR>");
        connecting(&mut app, 1, not_installed());
        reads(&mut app);
        assert_eq!(app.keys(keys), []);
        assert_eq!(app.views(), ["empty*"]);
        assert_eq!(state(&app), None);
    }
}

#[test]
fn a_link_is_typed_or_pasted() {
    let mut app = adding();
    app.types("mphant://pair/abc");
    let paste = |ask, link: Option<&str>| Effect::Paste {
        ask,
        link: link.map(Into::into),
    };
    assert_eq!(app.keys("<CR>"), [paste(1, Some("mphant://pair/abc"))]);
    let problem = "This link was used already".to_string();
    connecting(&mut app, 1, ConnectState::Failed { problem });
    reads(&mut app);
    assert_eq!(app.keys("<CR>"), [paste(2, Some("mphant://pair/abc"))]);
    app.keys("<Esc>");
    app.types("");
    assert_eq!(app.keys("<C-p><CR>"), [paste(3, None)]);
}

#[test]
fn a_link_from_outside_waits_for_the_user() {
    let link = "mphant://pair/abc";
    let paste = Effect::Paste {
        ask: 1,
        link: Some(link.into()),
    };
    let mut app = App::on(mac("1"), Typing::Insert);
    app.keys("rm<Space>x");
    let response = app.desk.offer_link(link);
    app.take(response);
    assert_eq!(app.effects, [Effect::FindMachines]);
    // The rest of what the user was typing.
    assert_eq!(app.keys(".txt<CR>"), []);
    assert_eq!(app.got(), "1: rm<Space>x", "nor does it change the link");
    assert_eq!(app.clicks(Click::Pick { index: 0 }), []);
    assert_eq!(app.picker().query, link);
    let Some(Over::Picker(picker)) = &mut app.desk.over else {
        panic!("the picker is open");
    };
    picker.came_at = Instant::now().checked_sub(PAUSE);
    assert_eq!(app.keys("<CR>"), [paste]);
    // It is refused at any time.
    let response = app.desk.offer_link(link);
    app.take(response);
    app.keys("<Esc>");
    assert_eq!(app.shown().picker, None);
}

#[test]
fn a_password_is_typed_in_a_terminal() {
    let mut app = adding();
    app.keys("<C-n><CR>");
    connecting(&mut app, 1, needs_terminal());
    reads(&mut app);
    let window = app.focus();
    let run = Effect::RunInTerminal {
        ask: 1,
        window,
        machine: "m1".into(),
        host: "build-01".into(),
        install: false,
    };
    assert_eq!(app.keys("<CR>"), [run]);
    assert_eq!(app.shown().picker, None);
    assert_eq!(app.views(), ["starting*"]);
    // The user goes on elsewhere meanwhile.
    app.keys("<Space>ma");
    assert_eq!(state(&app), None);
    app.desk.machine_added(1, "build-01", false);
    assert_eq!(app.message(), "build-01 is added");
    assert!(app.shown().picker.is_some());
}

#[test]
fn miniphant_is_installed_only_when_the_user_says_so() {
    let mut app = adding();
    app.desk.open(mac("1"));
    app.says(&mac("1"), Typing::Normal);
    app.keys("<Space>ma<C-n><CR>");
    connecting(&mut app, 1, not_installed());
    reads(&mut app);
    let effects = app.clicks(go(ConnectAnswer::Go));
    assert!(matches!(
        effects,
        [Effect::RunInTerminal { install: true, .. }]
    ));
    assert_eq!(app.views(), ["1", "starting*"]);
    let problem = "The disk is full".to_string();
    connecting(&mut app, 1, ConnectState::Failed { problem });
    assert_eq!(app.message(), "The disk is full");
}

#[test]
fn without_a_hub_here_there_is_no_terminal() {
    let mut app = adding();
    let mut machines = machines();
    machines.remove(0);
    app.machines(machines);
    app.keys("<C-n><CR>");
    connecting(&mut app, 1, needs_terminal());
    reads(&mut app);
    assert_eq!(app.keys("<CR>"), []);
    assert!(matches!(
        state(&app),
        Some(ConnectState::Failed { problem }) if problem.contains("ssh build-01")
    ));
}

fn asks_on(app: &mut App, machine: &str, id: u64, name: &str) {
    let request = JoinRequest {
        id,
        name: name.into(),
        kind: DeviceKind::Computer,
        number: "048192".into(),
        both: machine == "m1",
    };
    app.desk.set_join_request(machine, Some(request));
}

fn asks(app: &mut App, id: u64, name: &str) {
    asks_on(app, "m1", id, name);
}

/// The user has looked at the card for a while.
fn pauses(app: &mut App) {
    app.desk.last_key = Instant::now().checked_sub(Duration::from_secs(1));
}

fn answer(id: u64, answer: JoinAnswer) -> Effect {
    Effect::AnswerAsk {
        machine: "m1".into(),
        id,
        answer,
    }
}

#[test]
fn a_machine_is_let_in_by_a_key() {
    for (key, meant) in [
        ("y", JoinAnswer::Allow),
        ("b", JoinAnswer::AllowBoth),
        ("n", JoinAnswer::Refuse),
        ("1", JoinAnswer::Allow),
        ("2", JoinAnswer::AllowBoth),
        ("3", JoinAnswer::Refuse),
    ] {
        let mut app = App::on(mac("1"), Typing::Insert);
        asks(&mut app, 5, "studio");
        let card = app.shown().request.expect("the card is there");
        assert_eq!((&*card.name, &*card.machine), ("studio", "mac"));
        assert_eq!(card.number, "048 192");
        pauses(&mut app);
        assert_eq!(app.keys("x<CR>"), [], "only the three keys answer");
        assert_eq!(app.keys(key), [answer(5, meant)]);
        assert_eq!(app.shown().request, None);
        assert_eq!(app.got(), "", "the agent gets none of them");
    }
}

#[test]
fn text_lets_nobody_in() {
    let mut app = App::on(mac("1"), Typing::Insert);
    pauses(&mut app);
    asks(&mut app, 5, "studio");
    app.keys("yes<Space>by<Space>now");
    assert_eq!(app.got(), "1: yes<Space>by<Space>now");
    // An input method writes without keys.
    let mut app = App::on(mac("1"), Typing::Normal);
    asks(&mut app, 5, "studio");
    app.keys("<Space>ff");
    pauses(&mut app);
    app.types("会話");
    app.keys("y");
    assert!(app.shown().request.is_some());
}

#[test]
fn the_card_goes_before_a_picker_and_the_sheet() {
    let mut app = with_code();
    asks(&mut app, 5, "studio");
    pauses(&mut app);
    assert_eq!(app.keys("n"), [answer(5, JoinAnswer::Refuse)]);
    assert!(app.shown().sheet.is_some());
}

#[test]
fn each_request_is_answered_for_itself() {
    let mut app = App::on(mac("1"), Typing::Normal);
    asks(&mut app, 5, "studio");
    asks_on(&mut app, "m2", 6, "attic");
    assert_eq!(app.shown().request.unwrap().more, 1);
    pauses(&mut app);
    // The second key was meant for the first card, too.
    app.keys("yy");
    let card = app.shown().request.unwrap();
    assert_eq!((&*card.name, card.more), ("attic", 0));
    pauses(&mut app);
    assert_eq!(app.keys("b3"), [], "it lets nobody in itself");
    app.desk.set_join_request("m2", None);
    assert_eq!(app.shown().request, None);
    asks(&mut app, 7, "studio");
    app.machines(Vec::new());
    assert_eq!(app.shown().request, None, "its hub is gone");
}

#[test]
fn a_click_answers_only_the_card_it_was_made_on() {
    let mut app = App::on(mac("1"), Typing::Normal);
    asks(&mut app, 5, "studio");
    let card = app.shown().request.unwrap();
    let click = Click::Request {
        hub: card.hub,
        id: card.id,
        answer: JoinAnswer::Allow,
    };
    let seen = |app: &mut App| app.desk.joining_since = Instant::now().checked_sub(PAUSE);
    assert_eq!(app.clicks(click.clone()), [], "it has only just come up");
    // Another one of the same name takes its place under the pointer.
    app.desk.set_join_request("m1", None);
    asks(&mut app, 6, "studio");
    seen(&mut app);
    assert_eq!(app.clicks(click.clone()), []);
    // The number of another hub is another request.
    app.desk.set_join_request("m1", None);
    asks_on(&mut app, "m2", 5, "studio");
    seen(&mut app);
    assert_eq!(app.clicks(click.clone()), []);
    app.desk.set_join_request("m2", None);
    asks(&mut app, 5, "studio");
    seen(&mut app);
    assert_eq!(app.clicks(click), [answer(5, JoinAnswer::Allow)]);
}
