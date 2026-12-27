//! The agents that an agent started: their list, and the way to them.

use std::time::Duration;

use super::*;
use crate::{AgentField, Block, Step, StepKind, Subagent, SubagentStatus};

fn one(id: &str, title: &str, status: SubagentStatus, parent: Option<&str>) -> Subagent {
    Subagent {
        id: id.into(),
        title: title.into(),
        role: None,
        status,
        step: None,
        started_at: Some(1000),
        ended_at: (status != SubagentStatus::Working).then_some(1090),
        parent: parent.map(Into::into),
        chat: true,
    }
}

/// `a` at work with `b` below it, which is done.
fn two() -> Vec<Subagent> {
    vec![
        one("a", "Find the cause", SubagentStatus::Working, None),
        one("b", "Read the log", SubagentStatus::Done, Some("a")),
    ]
}

impl App {
    /// So many work for session `1`.
    fn work_for_it(&mut self, count: u32) -> &[Effect] {
        self.session(&mac("1"), |info| {
            info.subagents = count;
            true
        });
        &self.effects
    }

    fn crew(&mut self, all: Vec<Subagent>) {
        let response = self.desk.set_subagents(&mac("1"), Some(all));
        self.take(response);
    }

    /// The lines of the list, `*` at the one with the cursor.
    fn listed(&self) -> Vec<String> {
        let lines = self.desk.lines(self.focus(), 0, 100).into_iter();
        let at = self.at().0 as usize;
        lines
            .enumerate()
            .map(|(number, line)| line.text + if number == at { "*" } else { "" })
            .collect()
    }

    /// The first word of each line, further in where it stands further in.
    fn tree(&self) -> Vec<String> {
        let lines = self.desk.lines(self.focus(), 0, 100).into_iter();
        let name = |line: crate::Line| {
            let end = line.text.trim_start().find("  ").unwrap();
            let indent = line.text.len() - line.text.trim_start().len();
            line.text[..indent + end].to_string()
        };
        lines.map(name).collect()
    }

    /// The conversation of session `1` has one step, which started these.
    fn step_starts(&mut self, subagents: &[&str]) {
        let step = Step {
            seq: 3,
            kind: StepKind::Agent,
            title: "Task".into(),
            subagents: subagents.iter().map(|id| (*id).into()).collect(),
            ..Step::default()
        };
        let block = Block {
            seq: 3,
            steps: vec![step],
            ..Block::default()
        };
        self.desk.set_blocks(&mac("1"), 0, vec![block]);
    }
}

fn asks() -> [Effect; 1] {
    [Effect::AskSubagents(mac("1"))]
}

/// The list of [`two`], opened over the conversation of session `1`.
fn listing() -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("agent.chat");
    app.work_for_it(1);
    assert_eq!(app.runs("agent.subagents"), asks());
    app.crew(two());
    app
}

#[test]
fn those_at_work_come_first_each_below_the_one_that_started_it() {
    use SubagentStatus::{Done, Failed, Unknown, Working};
    let mut app = listing();
    app.crew(vec![
        one("1", "old", Done, None),
        one("2", "stray", Failed, Some("gone")),
        one("3", "rests", Done, None),
        one("4", "below", Unknown, Some("3")),
        one("5", "deeper", Working, Some("4")),
        one("6", "works", Working, None),
        one("7", "beside", Done, Some("3")),
    ]);
    let tree = app.tree();
    let expected = [
        "rests",
        "  below",
        "    deeper",
        "  beside",
        "works",
        "old",
        "stray",
    ];
    assert_eq!(tree, expected);
}

#[test]
fn a_row_says_how_it_stands_and_what_it_does() {
    let mut app = listing();
    let mut all = two();
    all[0].role = Some("explorer".into());
    all[0].step = Some(Step {
        title: "Bash".into(),
        target: Some("cargo test".into()),
        ..Step::default()
    });
    all.push(one("c", "", SubagentStatus::Unknown, None));
    all[2].role = Some("reviewer".into());
    all[2].started_at = None;
    all.push(one("d", "", SubagentStatus::Failed, None));
    app.crew(all);
    let expected = [
        "Find the cause  working  explorer  Bash cargo test*",
        "  Read the log  done",
        "reviewer        ended",
        "Subagent        failed",
    ];
    assert_eq!(app.listed(), expected);
    let lines = app.desk.lines(app.focus(), 0, 9);
    let took: Vec<&str> = lines.iter().map(|line| &*line.detail).collect();
    assert_eq!(took[1..], ["1 min 30 s", "", "1 min 30 s"]);
    let icons: Vec<_> = lines.iter().map(|line| line.icon.as_deref()).collect();
    let expected = ["activity", "check", "circle-minus", "circle-x"].map(Some);
    assert_eq!(icons, expected);

    // In a narrow window what it does leaves first, then what kind it is.
    app.desk.set_area(420.0, 601.0, 10.0, 20.0);
    app.work_for_it(1);
    let narrow = app.listed().join("\n");
    assert!(!narrow.contains("cargo test"), "{narrow}");
    assert!(narrow.contains("working"), "{narrow}");
    app.desk.set_area(260.0, 601.0, 10.0, 20.0);
    app.work_for_it(1);
    assert_eq!(app.listed()[0], "Find the cause*");
    assert_eq!(app.desk.lines(app.focus(), 0, 1)[0].detail, "");
}

#[test]
fn the_list_is_asked_for_while_somebody_works_and_it_is_on_show() {
    let mut app = listing();
    let wait = app.wait_ms.expect("it is asked for again");
    assert!((1000..=2000).contains(&wait), "{wait}");
    std::thread::sleep(Duration::from_millis(u64::from(wait) + 10));
    assert_eq!(app.waits(), asks());
    assert_eq!(app.wait_ms, None, "the answer is on its way");
    app.crew(two());

    assert_eq!(app.work_for_it(2), asks(), "there is one more");
    app.crew(two());
    assert_eq!(app.work_for_it(0), asks(), "how it ended");
    app.crew(two());
    assert_eq!(app.wait_ms, None, "nobody works");

    app.runs("tab.new");
    assert_eq!(app.work_for_it(3), [], "out of sight");
    assert_eq!(app.runs("tab.previous"), asks());
}

#[test]
fn a_list_that_cannot_be_read_says_so_and_one_that_was_read_stays() {
    let mut app = App::on(mac("1"), Typing::Normal);
    assert_eq!(app.runs("agent.subagents"), asks());
    let none = app.desk.set_subagents(&mac("1"), None);
    app.take(none);
    assert_eq!(app.listed(), ["The subagents could not be read*"]);
    app.crew(Vec::new());
    assert_eq!(app.listed(), ["This session has started no subagents*"]);
    app.crew(two());
    let none = app.desk.set_subagents(&mac("1"), None);
    app.take(none);
    assert_eq!(app.tree(), ["Find the cause", "  Read the log"]);
}

#[test]
fn the_cursor_stays_on_its_subagent_while_rows_move() {
    let mut app = listing();
    app.keys("j");
    let mut all = two();
    all.insert(0, one("n", "New", SubagentStatus::Working, None));
    app.crew(all);
    assert_eq!(app.tree(), ["New", "Find the cause", "  Read the log"]);
    assert_eq!(app.at().0, 2);
}

#[test]
fn enter_opens_a_conversation_and_q_leads_back() {
    let mut app = listing();
    app.keys("j<CR>");
    assert_eq!(app.views(), ["subagent b*"]);
    assert_eq!(app.shown().status.detail, "Read the log  mac");
    // To its own subagent, by a step of its conversation.
    let step = Step {
        seq: 9,
        kind: StepKind::Agent,
        subagents: vec!["a".into()],
        ..Step::default()
    };
    let block = Block {
        seq: 9,
        steps: vec![step],
        ..Block::default()
    };
    app.desk.set_blocks(&mac("1").subagent("b"), 0, vec![block]);
    app.keys("gd");
    assert_eq!(app.views(), ["subagent a*"]);
    app.keys("q");
    assert_eq!(app.views(), ["subagent b*"]);
    app.keys("q");
    assert_eq!(app.views(), ["subagents*"]);
    assert_eq!(app.at().0, 1, "where one was");
    app.keys("q");
    assert_eq!(app.views(), ["1 chat*"]);
}

#[test]
fn one_without_a_conversation_says_so() {
    let mut app = listing();
    let mut all = two();
    all[0].chat = false;
    app.crew(all);
    app.keys("<CR>");
    assert_eq!(app.views(), ["subagents*"]);
    assert_eq!(app.message(), "This agent writes down no conversation");
}

#[test]
fn a_step_leads_to_the_one_it_started_or_to_the_list() {
    let mut app = listing();
    app.keys("q");
    app.step_starts(&["b"]);
    let window = app.focus();
    app.clicks(Click::Follow { window, seq: 3 });
    assert_eq!(app.views(), ["subagent b*"]);
    app.keys("q");
    assert_eq!(app.views(), ["1 chat*"]);

    app.step_starts(&["b", "a"]);
    app.keys("<C-w>kgd");
    assert_eq!(app.views(), ["subagents*"]);
    assert_eq!(app.at().0, 1, "on the first of them");
    app.keys("q<C-w>k<C-v>");
    assert_eq!(app.views(), ["1 chat", "subagents*"]);
}

#[test]
fn a_subagent_ends_while_its_conversation_is_on_show() {
    let mut app = listing();
    app.keys("<CR>");
    assert_eq!(app.views(), ["subagent a*"]);
    assert!(app.window().works);
    assert!(app.window().composer.is_none(), "it is only read");
    assert_eq!(app.work_for_it(0), asks());
    let mut all = two();
    all[0].status = SubagentStatus::Done;
    app.crew(all);
    assert_eq!(app.views(), ["subagent a*"]);
    assert!(!app.window().works);
    assert_eq!(app.wait_ms, None);

    // It goes with its session.
    app.session(&mac("1"), |_| false);
    assert_eq!(app.views(), ["empty*"]);
}

#[test]
fn a_hub_that_knows_of_none_is_not_asked() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let mut machines = app.desk.machines.clone();
    machines[0].protocol = 20;
    app.machines(machines);
    assert_eq!(app.runs("agent.subagents"), []);
    assert_eq!(app.views(), ["1*"]);
    let old = "Miniphant on mac is too old to tell of subagents";
    assert_eq!(app.message(), old);
}

#[test]
fn an_agent_that_waits_for_its_subagents_rests() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("agent.chat");
    app.status_of(&mac("1"), Status::Working);
    app.work_for_it(2);
    let agent = |activity: Option<&str>| TerminalInfo {
        typing: Typing::Plain,
        agent: Some(AgentField {
            activity: activity.map(Into::into),
            ..AgentField::default()
        }),
        ..TerminalInfo::default()
    };
    let at_work = app.desk.set_terminal(&mac("1"), agent(Some("Thinking")));
    app.take(at_work);
    assert!(app.window().works);
    assert_eq!(app.runs("agent.stop"), [Effect::Stop(mac("1"))]);

    let rests = app.desk.set_terminal(&mac("1"), agent(None));
    app.take(rests);
    let window = app.window();
    assert_eq!(window.subagents.as_deref(), Some("2 subagents at work"));
    assert!(!window.works);
    assert!(!window.composer.unwrap().working, "nothing to stop");
    assert_eq!(app.runs("agent.stop"), []);
    assert_eq!(app.message(), "The agent rests, and its subagents go on");
    assert_eq!(app.shown().sidebar.listed[0].subagents, 2);

    let window = app.focus();
    assert_eq!(app.clicks(Click::Subagents { window }), asks());
    assert_eq!(app.views(), ["subagents*"]);

    app.keys("q");
    app.desk.set_japanese(true);
    let words = app.window().subagents;
    assert_eq!(words.as_deref(), Some("サブエージェント 2 件が作業中"));
    app.work_for_it(0);
    assert_eq!(app.window().subagents, None);
}
