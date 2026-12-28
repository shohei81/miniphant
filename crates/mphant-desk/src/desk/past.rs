//! Sessions that are no more: those that ended, to open them again, and the
//! conversations the harnesses kept.

use std::cmp::Reverse;
use std::collections::VecDeque;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

use super::compose::{Draft, SavedDraft};
use super::end::End;
use super::keys::FIND_PAUSE;
use super::run::{New, Where};
use super::{Content, Desk, Over, Pane, label};
use crate::layout::Berth;
use crate::picker::{Go, Kind, Picker, Row, Run, Said, age, now, short};
use crate::reader::Search;
use crate::{
    Conversation, Effect, FoundConversations, Harness, HarnessState, Machine, NewWorktree,
    PickerRow, SessionInfo, SessionRef, WindowId, fuzzy, icon,
};

/// How many sessions that ended are remembered.
const ENDED: usize = 25;
/// How many conversations a list has at most: whoever wants another one types
/// what it is about.
const LISTED: usize = 200;
/// The hubs that search in what was said, by their protocol.
const SEARCHES: u32 = 21;
/// Those that make a working tree again that went with its session.
const MAKES_AGAIN: u32 = 22;
/// How many letters are worth that, and the pause in typing after which it is
/// done: a hub may read for two seconds.
const LETTERS: usize = 3;
const SAID_PAUSE: Duration = Duration::from_millis(300);
/// How much of a line stands before what was found in it.
const BEFORE: usize = 12;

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
    /// Those that one command ended have the same; 0 of older versions.
    #[serde(default)]
    batch: u32,
    /// Its working tree went with it.
    #[serde(default)]
    tree: bool,
    /// Whether the user wanted it as a conversation.
    #[serde(default)]
    chat: Option<bool>,
    /// The window it was in, and where that stood once it has closed.
    #[serde(default)]
    window: Option<WindowId>,
    #[serde(default)]
    berth: Option<Berth>,
}

impl Ended {
    pub fn session(&self) -> &SessionRef {
        &self.session
    }

    pub fn is(&self, session: &SessionRef) -> bool {
        self.session == *session
    }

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
            batch: 0,
            tree: false,
            chat: None,
            window: None,
            berth: None,
        }
    }

    pub fn last_batch(ended: &VecDeque<Self>) -> u32 {
        let batches = ended.iter().map(|ended| ended.batch);
        batches.max().unwrap_or_default()
    }

    pub fn renumber(&mut self, window: WindowId, new: WindowId) {
        if self.window == Some(window) {
            self.window = Some(new);
        }
        if let Some(berth) = &mut self.berth {
            berth.renumber(window, new);
        }
    }

    /// Its window closes.
    pub fn leaves(&mut self, window: WindowId, berth: Option<&Berth>) {
        if self.window == Some(window) {
            self.window = None;
            self.berth = berth.cloned();
        }
    }
}

impl Desk {
    /// The agents with a window or a draft, and those not heard of since the
    /// app was opened: they may end while it is closed.
    pub(super) fn known(&self) -> Vec<Ended> {
        let shown = self
            .panes
            .values()
            .filter_map(|pane| pane.content.session().or_else(|| self.under(pane)));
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
        let mut said = Vec::new();
        for (session, old, by_user) in ended {
            let known = self.ended.iter().position(|known| known.session == session);
            // The shell an agent left behind says nothing the agent did not.
            let agents = known
                .and_then(|at| self.ended.remove(at))
                .filter(|known| old.agent.is_none() && known.run.is_some());
            let mut ended = agents.unwrap_or_else(|| Ended::of(session.clone(), old));
            let closing = self.closing.get(&session).copied();
            ended.batch = closing.map_or_else(
                || {
                    self.batch += 1;
                    self.batch
                },
                |closing| closing.batch,
            );
            ended.tree = by_user && closing.is_some_and(|closing| closing.removes);
            let machine = self.machine(&session.machine);
            let protocol = machine.map_or(0, |machine| machine.protocol);
            if !ended.tree || protocol >= MAKES_AGAIN {
                self.push_ended(ended);
            }
            if by_user {
                let name = self.with_other_machine(&session, &label(old));
                said.push((session, name));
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
        let text = match &said[..] {
            [] => return,
            [(session, name)] => {
                let mut ended = self.ended.iter();
                let ended = ended.find(|ended| ended.is(session));
                match self.closing.get(session) {
                    Some(closing) if closing.removes && ended.is_none() => self
                        .tr(
                            "{} has ended, and its working tree is removed",
                            "{}を終了し、ワークツリーも削除しました",
                        )
                        .replace("{}", name),
                    _ => self.has_ended(name, ended),
                }
            }
            all => {
                let keys = self.keys_said("session.reopen");
                let some = all.iter().any(|(session, _)| self.may_reopen(session));
                let text = match keys.filter(|_| some) {
                    Some(keys) if self.japanese => {
                        format!("{{}}件のセッションを終了しました。{keys} で開き直せます")
                    }
                    Some(keys) => format!("{{}} sessions have ended. {keys} opens them again"),
                    None if self.japanese => "{}件のセッションを終了しました".into(),
                    None => "{} sessions have ended".into(),
                };
                text.replace("{}", &all.len().to_string())
            }
        };
        self.say(&text, false);
        // The way back is in it.
        if let Some((message, _)) = self.message.as_mut()
            && !message.keys.is_empty()
        {
            message.command = "session.reopen".into();
        }
    }

    /// Says that a session has ended, how it comes back, and what of it begins
    /// anew.
    pub(super) fn has_ended(&self, name: &str, ended: Option<&Ended>) -> String {
        let keys = self.keys_said("session.reopen");
        let Some((ended, keys)) = ended.zip(keys) else {
            return self
                .tr("{} has ended", "{}は終了しました")
                .replace("{}", name);
        };
        // What comes back, and then what does not.
        let mut text = if ended.run.is_none() && ended.tree {
            self.tr(
                "{} has ended. {keys} opens a new one with its working tree",
                "{}は終了しました。{keys} でワークツリーごと新しく開きます",
            )
        } else if ended.run.is_none() {
            self.tr(
                "{} has ended. {keys} opens a new one in its folder",
                "{}は終了しました。{keys} で同じフォルダに新しく開きます",
            )
        } else if ended.tree {
            self.tr(
                "{} has ended. {keys} opens it again with its working tree",
                "{}は終了しました。{keys} でワークツリーごと開き直せます",
            )
        } else {
            self.tr(
                "{} has ended. {keys} opens it again",
                "{}は終了しました。{keys} で開き直せます",
            )
        }
        .to_string();
        if ended.run.is_some() && ended.conversation.is_none() {
            text.push_str(self.tr(", with a new conversation", "（会話は新しく始まります）"));
        }
        text.replace("{}", name).replace("{keys}", &keys)
    }

    /// With what is written to the agent now.
    fn push_ended(&mut self, mut ended: Ended) {
        let is_agent = ended.run.is_some();
        let draft = is_agent.then(|| self.kept(&ended.session)).flatten();
        ended.draft = draft.or(ended.draft);
        ended.chat = self.chats.get(&ended.session).copied().or(ended.chat);
        ended.window = self.window_of(&ended.session);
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

    /// What the user ended last is not over yet.
    pub(super) fn is_ending(&self) -> bool {
        let last = self.closing.values().map(|closing| closing.batch).max();
        last > self.ended.front().map(|ended| ended.batch)
    }

    /// The window that shows a session, or something of it.
    fn window_of(&self, session: &SessionRef) -> Option<WindowId> {
        let is_its = |window: &WindowId| self.panes[window].content.session() == Some(session);
        let own = self.shows(session);
        own.or_else(|| self.windows_from_here().find(is_its))
    }

    /// Opens again what ended in this window, else what ended last, with all
    /// that one command ended: each where it stood. One that stood nowhere comes
    /// here, or from a list only into the list.
    pub(super) fn reopen(&mut self, out: &mut Vec<Effect>) {
        // What is still ending is what the user means.
        self.undoes = self.is_ending();
        if self.undoes {
            return;
        }
        if self.undoes_import() {
            return self.undo_import(out);
        }
        let may_start = |ended: &Ended| self.is_ready(&ended.session.machine);
        // One whose machine is away is waited for, not another one opened.
        let is_there = |ended: &Ended| {
            let machine = self.machine(&ended.session.machine);
            machine.is_some_and(|machine| machine.control)
        };
        let in_list = self.sidebar.focused || self.in_overview();
        let was = self.pane().was.as_ref().filter(|_| !self.sidebar.focused);
        let mut here = self.ended.iter();
        let here = here.position(|ended| Some(&ended.session) == was && is_there(ended));
        let Some(at) = here.or_else(|| self.ended.iter().position(is_there)) else {
            let text = self.tr(
                "{keys} lists earlier conversations",
                "{keys} で以前の会話を開けます",
            );
            return self.propose("session.resume", text);
        };
        let first = &self.ended[at];
        let machine = first.session.machine.clone();
        let is_ready = self.is_ready(&machine);
        let is_meant = |ended: &&Ended| {
            let goes_along = if is_ready {
                may_start(ended)
            } else {
                ended.session.machine == machine
            };
            ended.session == first.session
                || first.batch > 0 && ended.batch == first.batch && goes_along
        };
        let meant = self.ended.iter().filter(is_meant);
        let meant: Vec<_> = meant.map(|ended| ended.session.clone()).collect();
        if is_ready {
            self.open_all_again(&meant, in_list, out);
        } else {
            self.reopens_later(&machine, meant);
        }
    }

    /// Opens again those of them that nobody has opened yet, the first last.
    pub(super) fn open_all_again(
        &mut self,
        sessions: &[SessionRef],
        in_list: bool,
        out: &mut Vec<Effect>,
    ) {
        for session in sessions.iter().rev() {
            let at = self.ended.iter().position(|ended| ended.is(session));
            let Some(ended) = at.and_then(|at| self.ended.remove(at)) else {
                continue;
            };
            let works_in = self.works_in;
            let window = match self.stand(&ended).filter(|at| Some(*at) != works_in) {
                Some(window) => {
                    if !in_list {
                        self.jump_to(window);
                    }
                    window
                }
                None if in_list => self.layout.number(),
                None => match self.window_for(Where::Here) {
                    Some(window) => window,
                    None => continue,
                },
            };
            self.open_again(window, ended, out);
        }
    }

    /// Opens again what did not when the connection was lost. The hub may have
    /// it already.
    pub(super) fn reopen_in(
        &mut self,
        session: &SessionRef,
        window: WindowId,
        out: &mut Vec<Effect>,
    ) {
        let at = self.ended.iter().position(|ended| ended.is(session));
        let ended = at.and_then(|at| self.ended.remove(at));
        if !self.panes.contains_key(&window) {
            self.ended.extend(ended);
        } else if self.info(session).is_some() {
            self.show(window, Content::Session(session.clone()));
        } else if let Some(ended) = ended {
            self.open_again(window, ended, out);
        }
    }

    /// The window a session was in, opened anew where it stood when it has
    /// closed.
    fn stand(&mut self, ended: &Ended) -> Option<WindowId> {
        if let Some(window) = ended.window.filter(|id| self.panes.contains_key(id)) {
            return Some(window);
        }
        let window = self.layout.reopen(ended.berth.as_ref()?);
        let pane = Pane {
            split: true,
            ..Pane::default()
        };
        self.panes.insert(window, pane);
        Some(window)
    }

    /// What ended goes on as this session: whatever led to it leads there.
    pub(super) fn is_again(&mut self, ended: &Ended, new: &SessionRef) {
        if let Some(chat) = ended.chat {
            self.chats.entry(new.clone()).or_insert(chat);
        }
        if self.sidebar.focused && self.sidebar.cursor.is_some() {
            self.sidebar.cursor = Some(new.clone());
        }
        // The agent may have left its shell behind, which is another one now.
        if !self.is_gone(&ended.session) {
            return;
        }
        for pane in self.panes.values_mut() {
            pane.jumps.rename(&ended.session, new);
        }
        for spot in self.places.values_mut() {
            spot.content.rename(&ended.session, new);
        }
        self.numbers.rename(&ended.session, new);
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
            worktree: ended.tree.then(|| NewWorktree {
                again: true,
                ..NewWorktree::default()
            }),
            ended: Some(ended),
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
        let has_more_machines = self.machines.len() > 1;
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

    // ── What was said in them ──────────────────────────────────────────

    /// The machines that can search for what was said.
    pub(super) fn searchers(&self) -> impl Iterator<Item = &Machine> {
        self.start_machines()
            .filter(|machine| machine.protocol >= SEARCHES)
    }

    pub(super) fn may_find_said(&self, query: &str) -> bool {
        query.trim().chars().count() >= LETTERS && self.searchers().next().is_some()
    }

    /// The pause in typing after which is searched for what the list open now
    /// needs.
    pub(super) fn find_pause(&self) -> Duration {
        match &self.over {
            Some(Over::Picker(picker)) if matches!(picker.kind, Kind::Sessions | Kind::Past) => {
                SAID_PAUSE
            }
            _ => FIND_PAUSE,
        }
    }

    /// Asks each machine for what was said in its conversations.
    pub(super) fn find_said(&mut self, out: &mut Vec<Effect>) {
        self.asks += 1;
        let ask = self.asks;
        let machines: Vec<String> = self.searchers().map(|one| one.id.clone()).collect();
        let Some(picker) = self.open_list() else {
            return;
        };
        out.extend(machines.iter().map(|machine| Effect::FindConversations {
            ask,
            machine: machine.clone(),
            query: picker.query.clone(),
        }));
        picker.said.asked = machines;
        self.refresh_picker();
    }

    /// Answers [`Effect::FindConversations`], with none when it failed.
    pub fn set_found_conversations(
        &mut self,
        ask: u32,
        machine: &str,
        found: Option<FoundConversations>,
    ) {
        if ask != self.asks {
            return;
        }
        let Some(picker) = self.open_list() else {
            return;
        };
        let said = &mut picker.said;
        said.asked.retain(|asked| asked != machine);
        match found {
            Some(answer) => {
                said.truncated |= answer.truncated;
                let found = answer.found.into_iter();
                said.found.extend(found.map(|one| (machine.into(), one)));
            }
            None => said.truncated = true,
        }
        self.refresh_picker();
    }

    /// What was found and is not among the rows `listed` already.
    pub(super) fn said_rows(&self, said: &Said, query: &str, listed: &[Row]) -> Vec<Row> {
        let now = now();
        let search = Search::new(query.into(), false, false);
        let has_more_machines = self.machines.len() > 1;
        let group = self.tr("In what was said", "会話の中");
        let rows = said.found.iter().filter_map(|(id, found)| {
            let machine = self.start_machines().find(|machine| machine.id == *id)?;
            let one = &found.conversation;
            let info = open_in(machine, &one.agent, &one.id);
            let is_listed = |row: &Row| match &row.go {
                Go::Conversation(machine, kept) => {
                    machine == id && kept.agent == one.agent && kept.id == one.id
                }
                Go::Session(session) => {
                    session.machine == *id && info.is_some_and(|info| info.id == session.session)
                }
                _ => false,
            };
            if listed.iter().any(is_listed) {
                return None;
            }
            let who = if found.by_user {
                self.tr("You", "あなた").into()
            } else {
                self.harness_title(id, &one.agent)
            };
            let used = age(now, one.used_at, self.japanese);
            let mut detail = format!("{who} · {} · {used}", one.title);
            if has_more_machines {
                detail = format!("{detail}  {}", machine.name);
            }
            let text = around(found.text.trim(), &search);
            let matched = search.in_line(&text).flat_map(|(from, to)| from..to);
            Some(Row {
                shown: PickerRow {
                    group: group.into(),
                    matched: matched.collect(),
                    prose: true,
                    text,
                    detail,
                    status: info.map(|info| info.status),
                    icon: Some(icon::agent(Some(&one.agent))),
                    ..PickerRow::default()
                },
                go: Go::Conversation(id.clone(), one.clone()),
            })
        });
        rows.collect()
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
            return self.go_to_session(SessionRef { machine, session }, place, out);
        }
        if !self.is_ready(&machine) {
            self.over = Some(Over::Picker(picker));
            return self.want(&machine);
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
            self.end_all(vec![session.clone()], End::default(), out);
        }
    }
}

/// A line from the word on that stands shortly before the first match, so that
/// this is seen where the line is cut.
fn around(line: &str, search: &Search) -> String {
    let first = search.in_line(line).next();
    let first = first.map_or(0, |(from, _)| from as usize);
    if first <= BEFORE {
        return line.into();
    }
    let before = line.grapheme_indices(true).take(first);
    let mut before = before.skip(first - BEFORE).peekable();
    let start = before.peek().map_or(0, |(at, _)| *at);
    let space = before.find(|(_, c)| c.trim().is_empty());
    let start = space.map_or(start, |(at, c)| at + c.len());
    format!("…{}", &line[start..])
}

/// The session that has a conversation of an agent open.
fn open_in<'a>(machine: &'a Machine, agent: &str, id: &str) -> Option<&'a SessionInfo> {
    machine.sessions.iter().find(|info| {
        info.agent.as_deref() == Some(agent) && info.conversation.as_deref() == Some(id)
    })
}
