//! Where one was, and the way back there. Every window keeps the places it
//! showed, as Vim's jump list does with `jumpoptions=stack`: going somewhere
//! new drops what was ahead. A command that leads to another window is a place
//! in its list, too.

use serde::{Deserialize, Serialize};

use super::run::Where;
use super::{Content, Desk, Land, Pane, Place};
use crate::{Effect, Position, SessionRef, Target, View, WindowId};

/// How many places a window keeps, as many as in Vim.
const KEPT: usize = 100;

/// What a window showed, and where its cursor was.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Spot {
    pub content: Content,
    /// What a file of a message is called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<InText>,
    /// In a conversation.
    #[serde(default)]
    talk: Place,
    /// Its messages had the keyboard.
    #[serde(default)]
    reading: bool,
}

/// Where the cursor of a text was.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct InText {
    pub cursor: Position,
    pub top: u32,
    /// What its line opened: it may stand elsewhere by the time one is back.
    pub on: Option<Target>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Jump {
    Here(Box<Spot>),
    /// One came from there.
    Window(WindowId),
}

/// The places a window showed before, and those one went back from, each with
/// the nearest last.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Jumps {
    back: Vec<Jump>,
    ahead: Vec<Jump>,
    /// The session that was here before the one that is.
    pub before: Option<SessionRef>,
}

impl Jumps {
    /// Of a text that stood over this session, as older versions kept it.
    pub fn over(session: SessionRef) -> Self {
        let mut jumps = Self::default();
        jumps.keep(Jump::Here(Spot::of(Content::Session(session)).into()));
        jumps
    }

    fn keep(&mut self, jump: Jump) {
        self.turn_off();
        self.back.push(jump);
        if self.back.len() > KEPT {
            self.back.remove(0);
        }
    }

    /// One goes on from here somewhere else.
    pub fn turn_off(&mut self) {
        self.ahead.clear();
    }

    /// The nearest first.
    fn spots(&self) -> impl Iterator<Item = &Spot> {
        self.back.iter().rev().filter_map(Jump::spot)
    }

    /// The place shown before this one in the same window.
    pub fn last(&self) -> Option<&Content> {
        self.spots().next().map(|spot| &spot.content)
    }

    pub fn renumber(&mut self, window: WindowId, new: WindowId) {
        for jump in self.back.iter_mut().chain(&mut self.ahead) {
            if *jump == Jump::Window(window) {
                *jump = Jump::Window(new);
            }
        }
    }

    pub fn rename(&mut self, session: &SessionRef, new: &SessionRef) {
        let jumps = self.back.iter_mut().chain(&mut self.ahead);
        for jump in jumps {
            if let Jump::Here(spot) = jump {
                spot.content.rename(session, new);
            }
        }
        if self.before.as_ref() == Some(session) {
            self.before = Some(new.clone());
        }
    }

    pub fn retain(&mut self, stays: impl Fn(&SessionRef) -> bool) {
        let stays = |jump: &Jump| {
            let session = jump.spot().and_then(|spot| spot.content.session());
            session.is_none_or(&stays)
        };
        self.back.retain(stays);
        self.ahead.retain(stays);
    }
}

impl Jump {
    fn spot(&self) -> Option<&Spot> {
        match self {
            Self::Here(spot) => Some(spot),
            Self::Window(_) => None,
        }
    }
}

impl Spot {
    pub fn of(content: Content) -> Self {
        Self {
            content,
            ..Self::default()
        }
    }

    pub fn land(self) -> Option<Land> {
        self.text.map(Land::Back)
    }
}

impl Pane {
    pub fn spot(&self) -> Spot {
        let text = match (&self.content, &self.text, &self.land) {
            (Content::Text(_), Some(text), _) => text.cursor().map(|cursor| InText {
                cursor,
                top: text.top(),
                on: text.line().and_then(|line| line.target.clone()),
            }),
            // It has not come yet.
            (Content::Text(_), None, Some(land)) => Some(match land {
                Land::Back(place) => place.clone(),
                Land::Line(line) => InText {
                    cursor: Position {
                        line: *line,
                        column: 0,
                    },
                    top: *line,
                    on: None,
                },
                Land::On(target) => InText {
                    on: Some(target.clone()),
                    ..InText::default()
                },
            }),
            _ => None,
        };
        Spot {
            content: self.content.clone(),
            name: self.name.clone(),
            text,
            talk: self.place(),
            reading: self.reading,
        }
    }

    /// Something new comes here: this place is one to go back to. An empty
    /// window is none while it has just been split, nor when it only says why
    /// there is nothing.
    pub fn leave(&mut self) {
        let is_none = self.content == Content::Empty
            && (self.split || self.starting.is_some() || self.problem.is_some());
        if is_none {
            self.jumps.turn_off();
        } else {
            let spot = self.spot();
            self.jumps.keep(Jump::Here(spot.into()));
        }
    }

    /// The empty place a start began from is here again.
    pub fn stay(&mut self) {
        let is_empty = |jump: &mut Jump| *jump == Jump::Here(Box::default());
        self.jumps.back.pop_if(is_empty);
    }

    pub fn came_from(&mut self, window: WindowId) {
        self.jumps.keep(Jump::Window(window));
    }
}

/// Where `q` leads.
enum Up {
    /// To a place in the window's list, by its index.
    Place(usize),
    /// To this session, which was not in the window.
    Session(Content),
    /// The window closes, and the keyboard goes to this one.
    Close(Option<WindowId>),
}

impl Desk {
    /// Shows something else in a window, with a way back to what it shows now.
    /// Returns its number from now on.
    pub(super) fn go_in(&mut self, window: WindowId, content: Content) -> WindowId {
        if let Some(pane) = self.panes.get_mut(&window)
            && pane.content != content
        {
            pane.leave();
        }
        self.show(window, content)
    }

    /// A command leads to another window: the way back is there.
    pub(super) fn jump_to(&mut self, window: WindowId) {
        let from = self.layout.focus();
        if from != window {
            self.pane_mut().jumps.turn_off();
            if let Some(pane) = self.panes.get_mut(&window) {
                pane.came_from(from);
            }
        }
        self.focus(window);
    }

    /// The hub of its machine has it no more.
    pub(super) fn is_gone(&self, session: &SessionRef) -> bool {
        match self.machine(&session.machine) {
            Some(machine) => {
                machine.connected
                    && !self.fresh.contains(session)
                    && machine
                        .sessions
                        .iter()
                        .all(|info| info.id != session.main())
            }
            None => !self.machines.is_empty(),
        }
    }

    /// A place in words, for lists of them.
    fn told_spot(&self, spot: &Spot) -> String {
        let address;
        let what = match &spot.content {
            Content::Empty => return self.tr("empty", "空").into(),
            Content::Session(_) => "",
            Content::Text(view) => match view {
                View::File { path, .. } | View::Files { path, .. } => path,
                View::Diff { .. } => self.tr("changes", "変更"),
                View::Execution { .. } => self.tr("steps", "実行内容"),
                View::Subagents { .. } | View::Subagent { .. } => {
                    self.tr("subagents", "サブエージェント")
                }
                View::Overview => self.tr("overview", "一覧"),
                View::Diagnosis { .. } => self.tr("diagnostics", "診断"),
                View::Page { at, .. } => {
                    address = at.shown();
                    &address
                }
                _ => self.tr("keys", "キー"),
            },
        };
        let session = spot.content.session();
        let name = session.map(|of| match self.info(of) {
            Some(info) => format!("{}  {}", self.number_of(of), super::label(info)),
            None => self.number_of(of),
        });
        let line = spot.text.as_ref().map(|text| text.cursor.line + 1);
        let line = line.map_or_else(String::new, |line| format!(":{line}"));
        let parts = [name.unwrap_or_default(), format!("{what}{line}")];
        let parts = parts.into_iter().filter(|part| !part.is_empty());
        parts.collect::<Vec<_>>().join("  ")
    }

    /// The marks and their places, for `:marks`.
    pub(super) fn told_marks(&self) -> Vec<(String, String)> {
        let marks = self.places.iter();
        let mut marks: Vec<_> = marks
            .map(|(name, spot)| (name.to_string(), self.told_spot(spot)))
            .collect();
        marks.sort();
        marks
    }

    /// The places of this window, each with how far `<C-o>` or `<C-i>` leads
    /// there, for `:jumps`.
    pub(super) fn told_jumps(&self) -> Vec<(String, String)> {
        let pane = self.pane();
        let told = |jump: &Jump| match jump {
            Jump::Here(spot) => self.told_spot(spot),
            Jump::Window(window) => {
                let spot = self.panes.get(window).map(Pane::spot);
                let place = spot.map_or_else(String::new, |spot| self.told_spot(&spot));
                format!("{place}  {}", self.tr("(its window)", "（そのウィンドウ）"))
            }
        };
        let back = pane.jumps.back.iter().rev().enumerate().rev();
        let back = back.map(|(at, jump)| (format!("{}<C-o>", at + 1), told(jump)));
        let here = (">".to_string(), self.told_spot(&pane.spot()));
        let ahead = pane.jumps.ahead.iter().rev().enumerate();
        let ahead = ahead.map(|(at, jump)| (format!("{}<C-i>", at + 1), told(jump)));
        back.chain([here]).chain(ahead).collect()
    }

    fn is_there(&self, spot: &Spot) -> bool {
        spot.content.session().is_none_or(|of| !self.is_gone(of))
    }

    /// The window of this tab, other than this one, that shows the session
    /// itself: it cannot stand in two.
    fn beside(&self, window: WindowId, content: &Content) -> Option<WindowId> {
        if !matches!(content, Content::Session(_)) {
            return None;
        }
        let tab = self.layout.tab_of(window)?;
        let mut windows = self.layout.windows_of(tab).into_iter();
        windows.find(|other| *other != window && self.panes[other].content == *content)
    }

    /// `<C-o>` and `<C-i>`.
    pub(super) fn walk(&mut self, forward: bool, times: u32, out: &mut Vec<Effect>) {
        self.sidebar.focused = false;
        for step in 0..times {
            if self.step(forward, out) {
                continue;
            }
            if step == 0 {
                let text = if forward {
                    self.tr("This is the last place", "ここが最後の場所です")
                } else {
                    self.tr("This is the first place", "ここが最初の場所です")
                };
                self.say(text, false);
            }
            return;
        }
    }

    fn step(&mut self, forward: bool, out: &mut Vec<Effect>) -> bool {
        let window = self.layout.focus();
        loop {
            let pane = self.pane_mut();
            let list = if forward {
                &mut pane.jumps.ahead
            } else {
                &mut pane.jumps.back
            };
            let Some(jump) = list.pop() else {
                return false;
            };
            let to = match jump {
                Jump::Window(to) => to,
                Jump::Here(spot)
                    if !self.is_there(&spot) || spot.content == self.pane().content =>
                {
                    continue;
                }
                Jump::Here(spot) => {
                    if let Some(other) = self.beside(window, &spot.content) {
                        self.give_up(other, out);
                    }
                    let pane = self.pane_mut();
                    // What only says why there is nothing is no place.
                    if pane.problem.is_none() && pane.starting.is_none() {
                        let here = Jump::Here(pane.spot().into());
                        pane.jumps.other(forward).push(here);
                    }
                    self.restore(window, *spot, out);
                    return true;
                }
            };
            if let Some(pane) = self.panes.get_mut(&to)
                && to != window
            {
                pane.jumps.other(forward).push(Jump::Window(window));
                self.focus(to);
                return true;
            }
        }
    }

    /// The session of a window goes to another one: here comes what was here
    /// before, or the window closes when there was nothing.
    pub(super) fn give_up(&mut self, window: WindowId, out: &mut Vec<Effect>) {
        if !self.step_back(window, out) {
            self.close_window(window);
        }
    }

    /// Shows a place as it was left.
    pub(super) fn restore(&mut self, window: WindowId, spot: Spot, out: &mut Vec<Effect>) {
        let window = self.show(window, spot.content.clone());
        let Some(pane) = self.panes.get_mut(&window) else {
            return;
        };
        pane.name = spot.name.clone();
        pane.reading = spot.reading;
        pane.go_back_to(spot.talk.clone());
        if let Some(seq) = pane.step.or(pane.block) {
            out.push(Effect::Reveal { window, seq });
        }
        pane.land = spot.land();
        if let Content::Text(view) = &pane.content
            && pane.content.is_loaded()
        {
            let view = view.clone();
            out.push(Effect::Load { window, view });
        }
    }

    /// The last place of this window that can be shown, by its index in the
    /// list.
    fn below(&self, window: WindowId) -> Option<usize> {
        let pane = &self.panes[&window];
        pane.jumps.back.iter().rposition(|jump| {
            jump.spot().is_some_and(|spot| {
                spot.content != pane.content
                    && self.is_there(spot)
                    && self.beside(window, &spot.content).is_none()
            })
        })
    }

    /// Goes back to the last place of this window that shows something. False
    /// when it had none.
    pub(super) fn step_back(&mut self, window: WindowId, out: &mut Vec<Effect>) -> bool {
        let at = self.below(window).filter(|at| {
            let spot = self.panes[&window].jumps.back[*at].spot();
            spot.is_some_and(|spot| spot.content != Content::Empty)
        });
        if let Some(at) = at {
            self.step_to(window, at, out);
        }
        at.is_some()
    }

    fn step_to(&mut self, window: WindowId, at: usize, out: &mut Vec<Effect>) {
        let pane = self.panes.get_mut(&window);
        let spot = pane.and_then(|pane| pane.jumps.back.drain(at..).next());
        if let Some(Jump::Here(spot)) = spot {
            self.restore(window, *spot, out);
        }
    }

    /// Where `q` leads from a text: up to what it belongs to. A file, a page,
    /// or what one subagent does, belongs to the text or the conversation it was opened
    /// from, all else of a session to its conversation. What is about no session
    /// leads to the place before.
    fn above(&self, window: WindowId) -> Up {
        let pane = &self.panes[&window];
        let Some(session) = pane.content.session().filter(|of| !self.is_gone(of)) else {
            return self.below(window).map_or(Up::Close(None), Up::Place);
        };
        let is_part = matches!(
            pane.content,
            Content::Text(View::File { .. } | View::Subagent { .. } | View::Page { .. })
        );
        let own = Content::Session(session.clone());
        let is_above = |content: &Content| {
            *content == own
                || is_part && *content != pane.content && content.session() == Some(session)
        };
        for (at, jump) in pane.jumps.back.iter().enumerate().rev() {
            match jump {
                Jump::Here(spot) => {
                    if is_above(&spot.content) && self.beside(window, &spot.content).is_none() {
                        return Up::Place(at);
                    }
                }
                // The window was opened from there.
                Jump::Window(from) => {
                    let pane = self.panes.get(from).filter(|_| at == 0);
                    if pane.is_some_and(|pane| pane.content.session() == Some(session)) {
                        return Up::Close(Some(*from));
                    }
                }
            }
        }
        match self.beside(window, &own) {
            Some(beside) => Up::Close(Some(beside)),
            None => Up::Session(own),
        }
    }

    /// `q`: up from what one went to, or its window closes. The only one of all
    /// has the session the user was in last.
    pub(super) fn close_text(&mut self, out: &mut Vec<Effect>) {
        let window = self.layout.focus();
        let here = Jump::Here(self.pane().spot().into());
        match self.above(window) {
            Up::Place(at) => {
                let jumps = &mut self.pane_mut().jumps;
                let between = &jumps.back[at + 1..];
                if between.iter().any(|jump| jump.spot().is_some()) {
                    // The way back goes on leading through what lies between.
                    let up = jumps.back[at].spot().cloned();
                    jumps.keep(here);
                    if let Some(up) = up {
                        self.restore(window, up, out);
                    }
                    return;
                }
                self.step_to(window, at, out);
            }
            Up::Session(session) => {
                self.go_in(window, session);
                return;
            }
            Up::Close(to) if self.panes.len() > 1 => {
                let to = to.or_else(|| self.came_from(window));
                self.close_window(window);
                if let Some(to) = to {
                    self.focus(to);
                }
                return;
            }
            Up::Close(_) => {
                let mut recent = self.recent.iter();
                let last = recent.find(|session| !self.is_gone(session));
                let last = last.map_or(Content::Empty, |last| Content::Session(last.clone()));
                self.show(window, last);
            }
        }
        self.pane_mut().jumps.ahead.push(here);
    }

    pub(super) fn came_from(&self, window: WindowId) -> Option<WindowId> {
        let back = self.panes[&window].jumps.back.iter().rev();
        let mut windows = back.filter_map(|jump| match jump {
            Jump::Window(from) => Some(*from),
            Jump::Here(_) => None,
        });
        windows.find(|from| self.panes.contains_key(from))
    }

    /// What `q` leads to from a window with something one went to.
    pub(super) fn way_back(&self, window: WindowId) -> Option<Content> {
        let pane = &self.panes[&window];
        if !matches!(pane.content, Content::Text(_)) {
            return None;
        }
        let to = match self.above(window) {
            Up::Place(at) => return Some(pane.jumps.back[at].spot()?.content.clone()),
            Up::Session(session) => return Some(session),
            Up::Close(to) => to.or_else(|| self.came_from(window)),
        };
        let to = to.filter(|to| *to != window)?;
        Some(self.panes[&to].content.clone())
    }

    /// `q` closes the window, and leads to one on show beside it.
    pub(super) fn stands_beside(&self, window: WindowId) -> bool {
        matches!(self.above(window), Up::Close(Some(_)))
    }

    /// The session a text stands over, whose terminal goes on below it.
    pub(super) fn under<'a>(&'a self, pane: &'a Pane) -> Option<&'a SessionRef> {
        if !matches!(pane.content, Content::Text(_)) {
            return None;
        }
        pane.jumps.spots().find_map(|spot| match &spot.content {
            Content::Session(session) if !self.is_gone(session) => Some(session),
            _ => None,
        })
    }

    /// The session whose terminal is here, or goes on below the text: only once
    /// in a tab, and where it is to be seen if it is.
    pub(super) fn terminal_of(&self, window: WindowId) -> Option<&SessionRef> {
        let pane = &self.panes[&window];
        if let Content::Session(session) = &pane.content {
            return Some(session);
        }
        let session = self.under(pane)?;
        let windows = self.layout.windows_of(self.layout.tab_of(window)?);
        let at = windows.iter().position(|other| *other == window)?;
        let is_elsewhere = windows.iter().enumerate().any(|(other, id)| {
            let pane = &self.panes[id];
            match &pane.content {
                Content::Session(shown) => shown == session,
                _ => other < at && self.under(pane) == Some(session),
            }
        });
        (!is_elsewhere).then_some(session)
    }

    /// The session that was in this window before the one that is, else the one
    /// the user was in last.
    pub(super) fn session_before(&self) -> Option<SessionRef> {
        self.sessions_before(self.layout.focus()).next().cloned()
    }

    fn sessions_before(&self, window: WindowId) -> impl Iterator<Item = &SessionRef> {
        let pane = &self.panes[&window];
        let here = pane.content.session();
        let before = pane.jumps.before.iter().chain(&self.recent);
        before.filter(move |of| Some(*of) != here && self.info(of).is_some())
    }

    /// What likely comes into a window that was just split off: the session that
    /// was in the one beside it before, if it is not on show here.
    pub(super) fn meant_for_split(&self) -> Option<&SessionRef> {
        let from = self.came_from(self.layout.focus())?;
        let mut before = self.sessions_before(from);
        before.find(|session| {
            let window = self.layout.focus();
            self.beside(window, &Content::Session((*session).clone()))
                .is_none()
        })
    }

    pub(super) fn no_alternate(&mut self) {
        let text = self.tr(
            "{keys} opens another session",
            "{keys} でほかのセッションを開けます",
        );
        self.propose("session.find", text);
    }

    /// The session of this number, else the one that was here before. Says so
    /// when there is none.
    pub(super) fn alternate_or(&mut self, number: Option<u32>) -> Option<SessionRef> {
        let Some(number) = number else {
            let before = self.session_before();
            if before.is_none() {
                self.no_alternate();
            }
            return before;
        };
        let session = self.session_numbered(number);
        session.map_err(|problem| self.say(&problem, true)).ok()
    }

    /// `<C-^>`: to the session that was here before, at the place it was left.
    pub(super) fn alternate(&mut self, out: &mut Vec<Effect>) {
        self.sidebar.focused = false;
        let Some(session) = self.session_before() else {
            return self.no_alternate();
        };
        let window = self.layout.focus();
        let jumps = &self.pane().jumps;
        let is_its = |spot: &&Spot| spot.content.session() == Some(&session);
        let spot = jumps.spots().find(is_its).cloned();
        match spot {
            Some(spot) if self.shows(&session).is_none() => {
                self.pane_mut().leave();
                self.restore(window, spot, out);
            }
            _ => self.go_to_session(session, Where::Here, out),
        }
    }

    /// The window that shows the session itself, in this tab if one there does.
    pub(super) fn shows(&self, session: &SessionRef) -> Option<WindowId> {
        self.windows_from_here().find(
            |window| matches!(&self.panes[window].content, Content::Session(shown) if shown == session),
        )
    }

    /// The windows of this tab, then those of the others.
    pub(super) fn windows_from_here(&self) -> impl Iterator<Item = WindowId> {
        let current = self.layout.current();
        let tabs = (0..self.layout.tab_count()).filter(move |tab| *tab != current);
        std::iter::once(current)
            .chain(tabs)
            .flat_map(|tab| self.layout.windows_of(tab))
    }

    // ── Marks ──────────────────────────────────────────────────────────

    /// `m` and a letter: names the place here.
    pub(super) fn set_mark(&mut self, name: char) {
        let pane = self.pane();
        if self.sidebar.focused || pane.content.session().is_none() || !name.is_alphabetic() {
            let text = self.tr(
                "Marks are letters, for places in a session or a text",
                "印は、セッションやテキストの中の場所に英字で付けます",
            );
            return self.say(text, false);
        }
        self.places.insert(name, pane.spot());
        let text = self.tr("Marked. '{} goes here", "印を付けました。'{} で戻れます");
        self.say(&text.replace("{}", &name.to_string()), false);
    }

    /// `'` and its letter: goes there again.
    pub(super) fn go_to_mark(&mut self, name: char, out: &mut Vec<Effect>) {
        let spot = self.places.get(&name).filter(|spot| self.is_there(spot));
        let Some(spot) = spot.cloned() else {
            let text = self.tr(
                "m{} marks a place, and '{} leads back to it",
                "m{} で場所に印を付けると、'{} で戻れます",
            );
            return self.say(&text.replace("{}", &name.to_string()), false);
        };
        let mut windows = self.windows_from_here();
        match windows.find(|window| self.panes[window].content == spot.content) {
            Some(window) => {
                drop(windows);
                self.jump_to(window);
                self.restore(window, spot, out);
            }
            None => {
                drop(windows);
                self.sidebar.focused = false;
                self.pane_mut().leave();
                self.restore(self.layout.focus(), spot, out);
            }
        }
    }
}

impl Jumps {
    /// Where the place goes that is left by a step in this direction.
    fn other(&mut self, forward: bool) -> &mut Vec<Jump> {
        if forward {
            &mut self.back
        } else {
            &mut self.ahead
        }
    }
}

impl Content {
    /// The session is known by another number now.
    pub(super) fn rename(&mut self, session: &SessionRef, new: &SessionRef) {
        if let Self::Session(of)
        | Self::Text(
            View::Files { session: of, .. }
            | View::File { session: of, .. }
            | View::Diff { session: of, .. }
            | View::Execution { session: of }
            | View::Subagents { session: of }
            | View::Subagent { session: of, .. }
            | View::Page { session: of, .. },
        ) = self
            && of == session
        {
            *of = new.clone();
        }
    }
}
