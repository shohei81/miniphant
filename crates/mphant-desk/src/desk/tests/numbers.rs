//! Every session has a number of its own, whichever machine it is on.

use super::*;

/// Each of the two has a session its hub calls 1; that of `lab` is called
/// `api`, as is one of `mac`.
fn twice() -> Vec<Machine> {
    let mut machines = machines();
    let lab = &mut machines[1].sessions[0];
    (lab.id, lab.name) = ("1".into(), "api".into());
    machines[0].sessions[2].name = "api".into();
    machines
}

fn listed(app: &App) -> Vec<(String, SessionRef)> {
    let rows = app.shown().sidebar.listed.into_iter();
    rows.map(|row| (row.number, row.session)).collect()
}

fn numbers(app: &App) -> Vec<String> {
    let listed = listed(app).into_iter();
    listed.map(|(number, _)| number).collect()
}

fn with_two() -> App {
    let mut app = App::from(Desk::new(None));
    app.desk = Desk::new(None);
    app.desk.set_area(1001.0, 601.0, 10.0, 20.0);
    app.desk.configure("[agents]\nview = \"terminal\"\n");
    app.machines(twice());
    app.desk.open(mac("1"));
    app.says(&mac("1"), Typing::Normal);
    app
}

fn line(app: &mut App, line: &str) {
    app.runs("line.open");
    app.types(line);
    app.keys("<CR>");
}

#[test]
fn no_two_sessions_have_the_same_number() {
    let mut app = with_two();
    assert_eq!(numbers(&app), ["1", "2", "3", "4"]);
    let there = listed(&app)[3].1.clone();
    assert_eq!(there, lab("1"));
    line(&mut app, "b 4");
    assert_eq!(app.desk.pane().content.session(), Some(&there));
    let shown = app.shown();
    assert_eq!(shown.status.number.as_deref(), Some("4"));
    // From the other machine 1 is the same one as before.
    line(&mut app, "b 1");
    assert_eq!(app.desk.pane().content.session(), Some(&mac("1")));
    app.runs("session.find");
    let mut rows: Vec<_> = app
        .picker()
        .rows
        .into_iter()
        .map(|row| row.number)
        .collect();
    rows.sort();
    assert_eq!(rows, ["1", "2", "3", "4"].map(|one| Some(one.to_string())));
    app.keys("<Esc>");
    // Two of the same name are told apart.
    app.runs("tab.new");
    app.runs("line.open");
    app.types("b api");
    let offered = app.rows();
    assert!(
        offered.iter().any(|row| row.starts_with("4  codex  api")),
        "{offered:?}"
    );
    app.types("bd! 4");
    assert_eq!(app.keys("<CR>"), [Effect::Close(lab("1"))]);
}

#[test]
fn a_count_goes_to_the_session_of_that_number() {
    let mut app = with_two();
    app.keys("i<Esc>");
    app.runs("diff.show");
    app.keys("4<C-^>");
    assert_eq!(app.desk.pane().content.session(), Some(&lab("1")));
    app.runs("diff.show");
    app.keys("2<Space>bb");
    assert_eq!(app.desk.pane().content.session(), Some(&mac("2")));
    app.desk.open(mac("1"));
    app.runs("diff.show");
    app.keys("9<Space>bb");
    assert_eq!(app.message(), ":ls lists the sessions with their numbers");
}

#[test]
fn a_number_stays_with_its_session() {
    let mut app = with_two();
    // One that comes gets the lowest there is.
    app.lists("9");
    assert_eq!(numbers(&app), ["1", "2", "3", "5", "4"]);
    // A shell that ended by itself does not come back.
    app.session(&mac("2"), |_| false);
    assert_eq!(numbers(&app), ["1", "3", "5", "4"]);
    app.lists("12");
    assert_eq!(numbers(&app), ["1", "3", "5", "2", "4"]);
    // An agent may.
    app.session(&mac("3"), |_| false);
    app.lists("14");
    assert_eq!(numbers(&app), ["1", "5", "2", "6", "4"]);
    let all = listed(&app);

    // Without a connection, and while its machine is switched off here.
    let there = app.desk.machines.clone();
    let mut away = there.clone();
    away[1].connected = false;
    away[1].sessions.clear();
    app.machines(away);
    app.lists("15");
    app.machines(there[..1].to_vec());
    app.machines(there.clone());
    assert_eq!(listed(&app), all);

    // Over a start of the app, also when the other machine is there first.
    let saved = app.desk.save();
    let mut desk = Desk::new(Some(&saved));
    desk.set_machines(there[1..].to_vec());
    app.desk = desk;
    app.machines(there);
    assert_eq!(listed(&app), all);
}

#[test]
fn whoever_knows_the_numbers_of_a_hub_keeps_them() {
    let mut app = with_two();
    let mut saved: serde_json::Value = serde_json::from_str(&app.desk.save()).unwrap();
    saved.as_object_mut().unwrap().remove("numbers");
    app.desk = Desk::new(Some(&saved.to_string()));
    let mut machines = twice();
    machines[0].sessions[1].id = "12".into();
    app.machines(machines.clone());
    assert_eq!(numbers(&app), ["1", "12", "3", "2"]);
    // Whatever starts from now on has the lowest.
    let another = SessionInfo {
        id: "13".into(),
        ..machines[0].sessions[0].clone()
    };
    machines[0].sessions.push(another);
    app.machines(machines);
    assert_eq!(numbers(&app), ["1", "12", "3", "4", "2"]);
}

#[test]
fn a_message_names_a_session_by_its_number_and_the_hub_gets_its_own() {
    let mut app = App::writing();
    app.lists("9");
    app.writes("Review @session:4");
    app.keys("<Tab>");
    assert_eq!(app.field(), "Review @session:4 ");
    app.writes(", not @session:77");
    let sent = app.keys("<CR>").to_vec();
    let hubs = "Review @session:9 , not @session:77";
    assert_eq!(
        sent,
        [Effect::Send {
            session: mac("1"),
            text: hubs.into()
        }]
    );
    assert_eq!(
        app.desk.numbered(&mac("1"), hubs),
        "Review @session:4 , not @session:77"
    );
    assert_eq!(app.desk.numbered(&lab("7"), hubs), hubs);
}
