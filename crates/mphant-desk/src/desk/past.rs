//! Sessions that are no more: those that ended, to open them again, and the
//! conversations the harnesses kept.

use std::cmp::Reverse;

use serde::{Deserialize, Serialize};

use super::compose::{Draft, SavedDraft};
use super::run::{New, Where};
use super::{Desk, Over, label};
use crate::picker::{Go, Kind, Picker, Row, Run, age, now, short};
use crate::{
    Conversation, Effect, Harness, HarnessState, Machine, PickerRow, SessionInfo, SessionRef,
    WindowId, fuzzy, icon,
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
    pub draft: Option<SavedDraft>,
}

impl Ended {
    fn of(session: SessionRef, info: &SessionInfo) -> Self {
        Self {
            session,
            cwd: info.cwd.clone(),
            run: info.agent.clone().map(|harness| Run {
                harness,
                model: info.model.clone(),
                effort: info.effort.clone(),
            }),
            conversation: info.conversation.clone(),
            draft: None,
        }
    }
}

impl Desk {
    /// The agents with a window or a draft, and those not heard of since the
    /// app was opened: they may end while it is closed.
    pub(super) fn known(&self) -> Vec<Ended> {
        let shown = self.panes.values().filter_map(|pane| {
            let content = pane.content.session();
            content.or(pane.under.as_ref())
        });
        let mut all: Vec<&SessionRef> = shown.chain(self.drafts.keys()).collect();
        all.sort_unstable_by_key(|session| (&session.machine, &session.session));
        all.dedup();
        let now = all.into_iter().filter_map(|session| {
            let info = self.info(session).filter(|info| info.agent.is_some())?;
            Some(Ended::of(session.clone(), info))
        });
        let mut known: Vec<Ended> = now.collect();
        for one in &self.known {
            if known.iter().all(|now| now.session != one.session) {
                known.push(one.clone());
            }
        }
        known
    }

    /// Keeps what ended since the machines were as `before`: every agent, also
    /// one that left its shell behind, and the shells the user ended here.
    pub(super) fn remember_ended(&mut self, before: &[Machine]) {
        let mut ended = Vec::new();
        for machine in self.machines.iter().filter(|machine| machine.connected) {
            let old = before.iter().find(|old| old.id == machine.id);
            for old in old.into_iter().flat_map(|old| &old.sessions) {
                let session = SessionRef::of(machine, old);
                let now = machine.sessions.iter().find(|now| now.id == old.id);
                let by_user = now.is_none() && self.closing.contains_key(&session);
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
            let ended = agents.unwrap_or_else(|| Ended::of(session.clone(), old));
            // Without its folder there is nothing to open again.
            if !by_user || self.closing.get(&session) != Some(&true) {
                self.push_ended(ended);
            }
            if by_user {
                said = Some((session, label(old)));
            }
        }
        for known in std::mem::take(&mut self.known) {
            let machine = self.machine(&known.session.machine);
            if machine.is_none_or(|machine| !machine.connected) {
                self.known.push(known);
            } else if self
                .info(&known.session)
                .is_none_or(|info| info.agent.is_none())
            {
                self.push_ended(known);
            }
        }
        self.drop_open();
        self.ended.truncate(ENDED);
        if let Some((session, name)) = said {
            let keys = self.keys_of("session.reopen");
            let keys = keys.filter(|_| self.may_reopen(&session));
            let text = match (keys, self.japanese) {
                (Some(keys), false) => format!("{name} has ended. {keys} opens it again"),
                (Some(keys), true) => format!("{name}を終了しました。{keys} で開き直せます"),
                (None, false) => format!("{name} has ended"),
                (None, true) => format!("{name}を終了しました"),
            };
            self.say(&text, false);
        }
    }

    /// With what is written to the agent now.
    fn push_ended(&mut self, mut ended: Ended) {
        let draft = self.drafts.get(&ended.session);
        let draft = draft.filter(|_| ended.run.is_some());
        ended.draft = draft.and_then(Draft::saved).or(ended.draft);
        self.ended.push_front(ended);
    }

    /// What a session has open again, by whatever way, is not to be opened once
    /// more. What was not sent goes there.
    fn drop_open(&mut self) {
        let mut at = 0;
        while let Some(ended) = self.ended.get(at) {
            let machine = self.machine(&ended.session.machine);
            let run = ended.run.as_ref().zip(ended.conversation.as_deref());
            let open = machine
                .zip(run)
                .and_then(|(machine, (run, id))| open_in(machine, &run.harness, id));
            let Some(info) = open else {
                at += 1;
                continue;
            };
            let session = SessionRef {
                machine: ended.session.machine.clone(),
                session: info.id.clone(),
            };
            let draft = self.ended.remove(at).and_then(|ended| ended.draft);
            if let Some(draft) = draft
                && self.drafts.get(&session).is_none_or(Draft::is_empty)
            {
                self.drafts.insert(session, draft.into());
            }
        }
    }

    pub(super) fn may_reopen(&self, session: &SessionRef) -> bool {
        self.ended.iter().any(|ended| ended.session == *session)
    }

    /// Opens what ended in this window again, else what ended last, in an empty
    /// window or a tab of its own.
    pub(super) fn reopen(&mut self, out: &mut Vec<Effect>) {
        let may_start = |ended: &Ended| {
            let mut machines = self.start_machines();
            machines.any(|machine| machine.id == ended.session.machine)
        };
        let was = self.pane().was.as_ref().filter(|_| !self.sidebar.focused);
        let mut here = self.ended.iter();
        let here = here.position(|ended| Some(&ended.session) == was && may_start(ended));
        let Some(at) = here.or_else(|| self.ended.iter().position(may_start)) else {
            let text = self.tr("Nothing has ended here", "終了したセッションはありません");
            return self.say(text, false);
        };
        let place = if self.is_free() {
            Where::Here
        } else {
            Where::Tab
        };
        if let Some(window) = self.window_for(place)
            && let Some(ended) = self.ended.remove(at)
        {
            self.open_again(window, ended, out);
        }
    }

    fn open_again(&mut self, window: WindowId, ended: Ended, out: &mut Vec<Effect>) {
        let machine = ended.session.machine.clone();
        let resume = ended.conversation.clone();
        let run = ended.run.clone().map(|run| {
            let harness = self.harness_of(&machine, &run.harness);
            match harness {
                Some(harness) => harness.offered(run, resume.is_some()),
                // It has not said what can be asked for.
                None => Run {
                    harness: run.harness,
                    ..Run::default()
                },
            }
        });
        // It leaves the shell the agent may have left behind.
        let info = self.info(&ended.session);
        let is_left = info.is_none_or(|info| info.agent.is_none());
        let left = is_left.then(|| self.drafts.remove(&ended.session));
        let draft = left.flatten().filter(|draft| !draft.is_empty());
        let draft = draft.or_else(|| ended.draft.clone().map(Into::into));
        let cwd = ended.cwd.clone();
        let new = New {
            cwd: cwd.unwrap_or_else(|| self.home(&machine).into()),
            machine,
            draft: draft.filter(|_| run.is_some()),
            run,
            resume,
            parent: None,
            ended: Some(ended),
            worktree: None,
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
                let info = open_in(machine, &one.agent, &one.id);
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
        let Conversation { agent, id, cwd, .. } = conversation;
        let open = self.machine(&machine);
        if let Some(info) = open.and_then(|open| open_in(open, &agent, &id)) {
            let session = info.id.clone();
            return self.go_to_session(SessionRef { machine, session }, place);
        }
        let harness = self.harness_of(&machine, &agent);
        if let Some(harness) = harness.filter(|one| one.state != HarnessState::Ready) {
            let harness = harness.clone();
            return self.set_up(picker, machine, harness, out);
        }
        let Some(window) = self.window_for(place) else {
            return;
        };
        let mut ended = self.ended.iter();
        let ended = ended.position(|ended| {
            let run = ended.run.as_ref();
            ended.session.machine == machine
                && ended.conversation.as_ref() == Some(&id)
                && run.is_some_and(|run| run.harness == agent)
        });
        if let Some(ended) = ended.and_then(|at| self.ended.remove(at)) {
            return self.open_again(window, ended, out);
        }
        let new = New {
            machine,
            cwd,
            run: Some(Run {
                harness: agent,
                ..Run::default()
            }),
            resume: Some(id),
            ..New::default()
        };
        self.start(window, new, out);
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

/// The session that has a conversation of an agent open.
fn open_in<'a>(machine: &'a Machine, agent: &str, id: &str) -> Option<&'a SessionInfo> {
    machine.sessions.iter().find(|info| {
        info.agent.as_deref() == Some(agent) && info.conversation.as_deref() == Some(id)
    })
}
