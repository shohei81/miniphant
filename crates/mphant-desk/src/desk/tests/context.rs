//! How full an agent's context is, and the command that shortens it.

use super::compose::{info, input, question};
use super::*;
use crate::{AgentField, ContextShown, ContextUse};

/// Of 200k tokens, with what the agent's own screen says of it.
fn used(percent: u32) -> App {
    let mut app = App::talk();
    let mut state = info(input(26, 28, false));
    state.agent = Some(AgentField {
        about: vec!["auto mode on".into(), "5%".into()],
        rest: vec!["auto mode on".into()],
        ..AgentField::default()
    });
    app.terminal(&mac("1"), state);
    app.context(Some(ContextUse {
        tokens: u64::from(percent) * 2000,
        window: Some(200_000),
        percent: Some(percent),
        compact: Some("/compact".into()),
    }));
    app
}

impl App {
    fn context(&mut self, context: Option<ContextUse>) {
        self.session(&mac("1"), |info| {
            info.context.clone_from(&context);
            true
        });
    }

    fn context_shown(&self) -> ContextShown {
        self.composer().context.expect("it says how full it is")
    }
}

#[test]
fn from_eighty_percent_on_it_offers_to_make_the_context_shorter() {
    let app = used(79);
    let shown = app.context_shown();
    assert_eq!(shown.figure, "79 %");
    assert_eq!(shown.detail, "158k of 200k tokens");
    assert_eq!(shown.warning, None);
    assert_eq!(app.composer().about, ["auto mode on"], "said once");

    let mut app = used(80);
    let shown = app.context_shown();
    assert_eq!(shown.figure, "80 %");
    assert_eq!(
        shown.warning.as_deref(),
        Some("Context 80 % full · /compact")
    );
    app.desk.set_japanese(true);
    let shown = app.context_shown();
    assert_eq!(shown.detail, "200k 中 160k トークン");
    assert_eq!(
        shown.warning.as_deref(),
        Some("コンテキスト 80 % · /compact")
    );

    // The next answer after the command has a shorter one before it; until
    // then nothing tells.
    app.context(None);
    assert_eq!(app.composer().context, None);
    assert_eq!(app.composer().about, ["auto mode on", "5%"]);
}

#[test]
fn the_command_that_shortens_it_is_written_for_the_user_to_send() {
    let window = |app: &App| Click::Compact {
        window: app.focus(),
    };
    let mut by_click = used(85);
    let click = window(&by_click);
    assert_eq!(by_click.clicks(click), [], "nothing is sent");
    let mut by_key = used(85);
    assert_eq!(by_key.keys("<Space>az"), []);
    for app in [&mut by_click, &mut by_key] {
        assert_eq!(app.field(), "/compact");
        assert!(app.composer().insert);
        assert!(app.composer().offers.is_none());
        // Once more changes nothing.
        app.runs("agent.compact");
        assert_eq!((app.field(), app.message()), ("/compact".into(), "".into()));
        assert_eq!(
            app.keys("<CR>"),
            [Effect::Send {
                session: mac("1"),
                text: "/compact".into()
            }]
        );
    }
}

#[test]
fn what_is_written_is_not_written_over() {
    let mut app = used(85);
    app.keys("i");
    app.writes("and the tests?");
    app.runs("agent.compact");
    assert_eq!(app.field(), "and the tests?");
    assert_eq!(app.message(), "Send or clear your message first");

    // Nor is what is said to a question of the agent's.
    let mut app = used(85);
    app.terminal(&mac("1"), info(input(20, 28, true)));
    app.desk.set_question(&mac("1"), Some(question("q1")));
    app.runs("agent.compact");
    assert_eq!(app.message(), "Answer the agent's question first");
}

#[test]
fn without_a_window_the_tokens_stand_alone() {
    let mut app = used(85);
    app.context(Some(ContextUse {
        tokens: 184_000,
        compact: Some("/compress".into()),
        ..ContextUse::default()
    }));
    let shown = app.context_shown();
    assert_eq!(shown.figure, "184k");
    assert_eq!(shown.detail, "184k tokens");
    assert_eq!(shown.warning, None);
    assert_eq!(
        app.composer().about,
        ["auto mode on", "5%"],
        "the agent's screen knows more"
    );
    app.runs("agent.compact");
    assert_eq!(app.field(), "/compress");
}

#[test]
fn a_hub_that_tells_nothing_leaves_the_words_of_the_agent() {
    let mut app = used(85);
    app.context(None);
    assert_eq!(app.composer().about, ["auto mode on", "5%"]);
    app.runs("agent.compact");
    assert_eq!(app.field(), "");
    assert_eq!(
        app.message(),
        "Nothing tells how to shorten this agent's context"
    );
}
