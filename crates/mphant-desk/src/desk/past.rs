//! Sessions that are no more: those that ended, to open them again, and the
//! conversations the harnesses kept.

use std::cmp::Reverse;

use serde::{Deserialize, Serialize};

use super::compose::{Draft, SavedDraft};
use super::run::{New, Where};
use super::{Content, Desk, Over, label};
use crate::picker::{Go, Kind, Picker, Row, Run, age, now, short};
use crate::{
    Conversation, Effect, Harness, HarnessState, Machine, PickerRow, SessionRef, fuzzy, icon,
};

/// How many sessions that ended are remembered.
const ENDED: usize = 25;
/// How many conversations a list has at most: whoever wants another one types
/// what it is about.
const LISTED: usize = 200;

/// A session that ended, with what it takes to open it again.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Ended {
    session: SessionRef,
    cwd: Option<String>,
    /// None for a shell.
    run: Option<Run>,
    /// A [`Conversation::id`] of that harness.
    conversation: Option<String>,
    /// What was written to the agent and not sent.
    draft: Option<SavedDraft>,
}

impl Desk {
    /// Keeps what ended since the machines were as `before`: every agent, also
    /// one that left its shell behind, and the shells the user ended here.
    pub(super) fn remember_ended(&mut self, before: &[Machine]) {
        let mut ended = Vec::new();
        for machine in self.machines.iter().filter(|machine| machine.connected) {
            let old = before.iter().find(|old| old.id == machine.id);
            for old in old.into_iter().flat_map(|old| &old.sessions) {
                let session = SessionRef {
                    machine: machine.id.clone(),
                    session: old.id.clone(),
                };
                let now = machine.sessions.iter().find(|now| now.id == old.id);
                let by_user = now.is_none() && self.closing.contains(&session);
                let is_over = match old.agent {
                    Some(_) => now.is_none_or(|now| now.agent.is_none()),
                    None => by_user,
                };
                if is_over {
                    ended.push((session, old, by_user));
                }
            }
        }
        let mut said = None;
        for (session, old, by_user) in ended {
            let known = self.ended.iter().position(|known| known.session == session);
            // The shell an agent left behind says nothing the agent did not.
            let agents = known
                .and_then(|at| self.ended.remove(at))
                .filter(|known| old.agent.is_none() && known.run.is_some());
            self.ended.push_front(agents.unwrap_or_else(|| Ended {
                cwd: old.cwd.clone(),
                run: old.agent.clone().map(|harness| Run {
                    harness,
                    model: old.model.clone(),
                    effort: old.effort.clone(),
                }),
                conversation: old.conversation.clone(),
                draft: self.drafts.get(&session).and_then(Draft::saved),
                session,
            }));
            if by_user {
                said = Some(label(old));
            }
        }
        self.ended.truncate(ENDED);
        if let Some(name) = said {
            let text = match (self.keys_of("session.reopen"), self.japanese) {
                (Some(keys), false) => format!("{name} has ended. {keys} opens it again"),
                (Some(keys), true) => format!("{name}を終了しました。{keys} で開き直せます"),
                (None, false) => format!("{name} has ended"),
                (None, true) => format!("{name}を終了しました"),
            };
            self.say(&text, false);
        }
    }

    pub(super) fn may_reopen(&self, session: &SessionRef) -> bool {
        self.ended.iter().any(|ended| ended.session == *session)
    }

    /// Opens what ended last again, in an empty window or a tab of its own.
    pub(super) fn reopen(&mut self, out: &mut Vec<Effect>) {
        let may_start = |ended: &Ended| {
            let mut machines = self.start_machines();
            machines.any(|machine| machine.id == ended.session.machine)
        };
        let Some(at) = self.ended.iter().position(may_start) else {
            let text = self.tr("Nothing has ended here", "終了したセッションはありません");
            return self.say(text, false);
        };
        let pane = self.pane();
        let is_free = pane.content == Content::Empty && !pane.starting;
        let place = if is_free { Where::Here } else { Where::Tab };
        let Some(window) = self.window_for(place) else {
            return;
        };
        let Some(ended) = self.ended.remove(at) else {
            return;
        };
        self.spare = ended.draft.map(Into::into).or(self.spare.take());
        let machine = ended.session.machine;
        let cwd = ended.cwd.unwrap_or_else(|| self.home(&machine).into());
        let new = New {
            machine,
            cwd,
            run: ended.run,
            resume: ended.conversation,
            parent: None,
        };
        self.start(window, new, out);
    }

    // ── The conversations the harnesses kept ───────────────────────────

    /// Asks for them, each time a list with them opens.
    pub(super) fn ask_conversations(&self, out: &mut Vec<Effect>) {
        out.extend(self.start_machines().map(|machine| {
            let machine = machine.id.clone();
            Effect::ListConversations { machine }
        }));
    }

    /// Some machine has not said yet what there is.
    pub(super) fn lacks_conversations(&self) -> bool {
        self.start_machines()
            .any(|machine| !self.conversations.contains_key(&machine.id))
    }

    /// The one used last first. Beside the sessions, those one of them has
    /// open are left out.
    pub(super) fn conversation_rows(&self, query: &str, beside_sessions: bool) -> Vec<Row> {
        let now = now();
        let has_more_machines = self.start_machines().nth(1).is_some();
        let mut found = Vec::new();
        for machine in self.start_machines() {
            let home = self.home(&machine.id);
            let kept = self.conversations.get(&machine.id);
            for one in kept.into_iter().flatten() {
                let info = one.session.as_ref().and_then(|session| {
                    let mut sessions = machine.sessions.iter();
                    sessions.find(|info| info.id == *session)
                });
                if beside_sessions && info.is_some() {
                    continue;
                }
                // Also by its folder and its agent.
                let folder = short(&one.cwd, home);
                let by_title = fuzzy::find(query, &one.title);
                let by_place = fuzzy::find(query, &format!("{} {folder}", one.agent));
                let score = by_title.iter().chain(&by_place).map(|found| found.score);
                let Some(score) = score.max() else { continue };
                let order = (Reverse(score), Reverse(one.used_at));
                let matched = by_title.map(|found| found.at).unwrap_or_default();
                found.push((order, machine, one, info, folder, matched));
            }
        }
        found.sort_by_key(|(order, ..)| *order);
        found.truncate(LISTED);
        let group = self.tr("Earlier", "以前の会話");
        found
            .into_iter()
            .map(|(_, machine, one, info, folder, matched)| {
                let mut detail = format!("{folder} · {}", age(now, one.used_at, self.japanese));
                if has_more_machines {
                    detail = format!("{detail}  {}", machine.name);
                }
                Row {
                    shown: PickerRow {
                        group: if beside_sessions { group } else { "" }.into(),
                        text: one.title.clone(),
                        detail,
                        matched,
                        status: info.map(|info| info.status),
                        icon: Some(icon::agent(Some(&one.agent))),
                        ..PickerRow::default()
                    },
                    go: Go::Conversation(machine.id.clone(), one.clone()),
                }
            })
            .collect()
    }

    /// Goes on with a conversation: in the session that has it open, else in a
    /// new one. A harness that cannot be used is set up instead.
    pub(super) fn resume(
        &mut self,
        picker: Box<Picker>,
        machine: String,
        conversation: Conversation,
        place: Where,
        out: &mut Vec<Effect>,
    ) {
        let Conversation {
            agent,
            id,
            cwd,
            session,
            ..
        } = conversation;
        let session = session.map(|session| SessionRef {
            machine: machine.clone(),
            session,
        });
        if let Some(session) = session.filter(|session| self.info(session).is_some()) {
            return self.go_to_session(session, place);
        }
        let harness = self.harness_of(&machine, &agent);
        if let Some(harness) = harness.filter(|one| one.state != HarnessState::Ready) {
            let harness = harness.clone();
            return self.set_up(picker, machine, harness, out);
        }
        if let Some(window) = self.window_for(place) {
            let new = New {
                machine,
                cwd,
                run: Some(Run {
                    harness: agent,
                    ..Run::default()
                }),
                resume: Some(id),
                parent: None,
            };
            self.start(window, new, out);
        }
    }

    pub(super) fn harness_of(&self, machine: &str, name: &str) -> Option<&Harness> {
        let mut harnesses = self.start_options.get(machine)?.harnesses.iter();
        harnesses.find(|harness| harness.name == name)
    }

    /// `<C-d>` on a row of the picker: ends that session, and the list stays.
    pub(super) fn end_chosen(&mut self, out: &mut Vec<Effect>) {
        let Some(Over::Picker(picker)) = &self.over else {
            return;
        };
        if let Kind::Sessions = picker.kind
            && let Some(Go::Session(session)) = picker.rows.get(picker.chosen).map(|row| &row.go)
        {
            self.end(session.clone(), out);
        }
    }
}
