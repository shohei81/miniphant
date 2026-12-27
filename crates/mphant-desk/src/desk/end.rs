//! Ending sessions, and what becomes of the working trees their hub made for
//! them.

use super::compose::half_a_page;
use super::{CONFIRM, Desk, Over, label};
use crate::clock::Instant;
use crate::key::{Code, Key};
use crate::keymap::Scope;
use crate::picker::{Picker, short};
use crate::{
    AskCard, CardChoice, ChoiceKind, Effect, SessionInfo, SessionRef, Sheet, SheetAction, Status,
    Target, TextLine, icon,
};

/// Sessions are to end, and the user says so once more, or whether their
/// working trees go too.
#[derive(Debug)]
pub(super) struct Ending {
    sessions: Vec<SessionRef>,
    /// The answer chosen. At first the one that ends nothing.
    chosen: Choice,
    /// The list it was chosen in, which comes back.
    list: Option<Box<Picker>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Keeps,
    Removes,
    GoesOn,
}

impl Choice {
    /// As they are numbered.
    fn all(has_trees: bool) -> &'static [Self] {
        if has_trees {
            &[Self::Keeps, Self::Removes, Self::GoesOn]
        } else {
            &[Self::Keeps, Self::GoesOn]
        }
    }
}

/// How sessions are to end.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct End {
    /// Also while they work, without a question.
    pub force: bool,
    /// Their working trees go as well.
    pub tree: bool,
}

/// A session the user ended here, until its machine lists it no more.
#[derive(Debug, Clone, Copy)]
pub(super) struct Closing {
    /// Its working tree goes with it.
    pub removes: bool,
    /// Those of one command have the same number, and open again together.
    pub batch: u32,
}

impl Desk {
    /// Ends the session here, or in a list as many as there are meant.
    pub(super) fn end_here(&mut self, count: Option<u32>, how: End, out: &mut Vec<Effect>) {
        let sessions = if self.sidebar.focused || self.in_overview() {
            self.meant_in_list(count.unwrap_or(1) as usize)
        } else {
            self.session_here().into_iter().collect()
        };
        if sessions.is_empty() {
            return self.offer_session();
        }
        self.end_all(sessions, how, out);
    }

    /// The other sessions of this machine that are at rest.
    pub(super) fn end_others(&mut self) {
        let Some(here) = self.some_session() else {
            return;
        };
        let rests = |info: &SessionInfo| {
            matches!(info.status, Status::Idle | Status::Done) && info.subagents == 0
        };
        let others = self.sessions();
        let others = others.map(|(machine, info)| (SessionRef::of(machine, info), info));
        let others = others.filter(|(session, info)| {
            session.machine == here.machine && *session != here && rests(info)
        });
        let others: Vec<SessionRef> = others.map(|(session, _)| session).collect();
        if others.is_empty() {
            let text = self.tr("No others at rest", "ほかに休止中のセッションなし");
            return self.say(text, false);
        }
        if !self.machine_problem(&here) {
            self.ask_ending(others);
        }
    }

    /// Ends sessions. Asks once more about one that works, and what becomes of
    /// working trees.
    pub(super) fn end_all(
        &mut self,
        mut sessions: Vec<SessionRef>,
        how: End,
        out: &mut Vec<Effect>,
    ) {
        let asked = self.confirm.take().map(|(asked, _)| asked);
        let came = self.came_up.take().filter(|at| at.elapsed() < CONFIRM);
        // Pressed twice: it is on its way.
        sessions.retain(|session| !self.closing.contains_key(session));
        if self.ends_later(&sessions, how)
            || sessions.iter().any(|session| self.machine_problem(session))
        {
            return;
        }
        let has_tree = sessions.iter().any(|session| self.may_remove_tree(session));
        let works = |session: &SessionRef| {
            let info = self.info(session);
            info.is_some_and(|info| info.status == Status::Working)
        };
        let many = sessions.len() > 1;
        if !how.force && (has_tree && !how.tree || many && sessions.iter().any(works)) {
            return self.ask_ending(sessions);
        }
        if let [session] = &sessions[..]
            && !how.force
            && asked.as_ref() != Some(session)
        {
            // What was meant for one that has gone is not for the next.
            let is_other = came.is_some() || asked.is_some();
            let name = self.info(session).map(label).unwrap_or_default();
            let name = self.with_machine(session, &name);
            let text = if works(session) {
                self.tr(
                    "{} is still working. The same again ends it, or :bd!",
                    "{}は作業中です。もう一度押すか :bd! で終了します",
                )
            } else if is_other {
                self.tr(
                    "{} is what is here now. The same again ends it",
                    "ここにあるのは{}です。もう一度押すと終了します",
                )
            } else {
                ""
            };
            if !text.is_empty() {
                let text = text.replace("{}", &name);
                self.confirm = Some((session.clone(), Instant::now()));
                return self.say(&text, false);
            }
        }
        self.close(sessions, how.tree, out);
    }

    fn close(&mut self, sessions: Vec<SessionRef>, removes: bool, out: &mut Vec<Effect>) {
        self.batch += 1;
        let batch = self.batch;
        for session in sessions {
            let removes = removes && self.may_remove_tree(&session);
            self.closing
                .insert(session.clone(), Closing { removes, batch });
            out.push(if removes {
                Effect::CloseAndRemove(session)
            } else {
                Effect::Close(session)
            });
        }
        self.go_past_ending();
    }

    /// Its hub made its working tree. That of a shell stays with the session
    /// the shell belongs to.
    fn may_remove_tree(&self, session: &SessionRef) -> bool {
        let mut shells = self.shells.iter();
        self.info(session).is_some_and(|info| info.worktree)
            && !shells.any(|(parent, shell)| shell == session && self.info(parent).is_some())
    }

    /// An [`Effect::Close`] or [`Effect::CloseAndRemove`] was refused: the
    /// session goes on.
    pub fn not_ended(&mut self, session: &SessionRef, problem: &str) {
        self.closing.remove(session);
        self.undoes = false;
        self.say(problem, true);
    }

    /// The sessions of a list that are selected, or so many from the cursor on.
    fn meant_in_list(&self, count: usize) -> Vec<SessionRef> {
        if self.sidebar.focused {
            let selected = self.selected_in_sidebar();
            if !selected.is_empty() {
                return selected;
            }
            let listed = self.listed_refs().into_iter();
            let from_here = listed.skip_while(|one| Some(one) != self.sidebar.cursor.as_ref());
            return from_here.take(count).collect();
        }
        let Some(text) = &self.pane().text else {
            return Vec::new();
        };
        let session = |line: &TextLine| match &line.target {
            Some(Target::Session { session }) => Some(session.clone()),
            _ => None,
        };
        if text.selection().is_some() {
            let (_, lines) = text.lines_here();
            return lines.iter().filter_map(session).collect();
        }
        // Between two groups stand headings; on one there is nothing to end.
        let lines = text.lines_below();
        if lines.first().is_none_or(|line| line.target.is_none()) {
            return Vec::new();
        }
        lines.iter().filter_map(session).take(count).collect()
    }

    /// The cursor of the list it is in goes on to the next session that stays,
    /// else to the one before.
    fn go_past_ending(&mut self) {
        if self.sidebar.focused {
            self.sidebar.anchor = None;
            let listed = self.listed_refs();
            let here = |one: &SessionRef| Some(one) == self.sidebar.cursor.as_ref();
            let at = listed.iter().position(here).unwrap_or(0);
            let stays = |one: &&SessionRef| !self.closing.contains_key(one);
            let next = listed[at..].iter().find(stays);
            let next = next.or_else(|| listed[..at].iter().rfind(stays));
            if let Some(next) = next {
                self.sidebar.cursor = Some(next.clone());
            }
        } else if self.in_overview() {
            let closing = std::mem::take(&mut self.closing);
            if let Some(text) = &mut self.pane_mut().text {
                text.unselect();
                text.go_past(|line| match &line.target {
                    Some(Target::Session { session }) => !closing.contains_key(session),
                    _ => false,
                });
            }
            self.closing = closing;
        }
    }

    // ── The question ───────────────────────────────────────────────────

    pub(super) fn ask_ending(&mut self, sessions: Vec<SessionRef>) {
        let list = match self.over.take() {
            Some(Over::Picker(list)) => Some(list),
            _ => None,
        };
        self.over = Some(Over::End(Ending {
            sessions,
            chosen: Choice::GoesOn,
            list,
        }));
    }

    fn has_trees(&self, ending: &Ending) -> bool {
        let mut sessions = ending.sessions.iter();
        sessions.any(|session| self.may_remove_tree(session))
    }

    /// False for a key of the app's own menu.
    pub(super) fn ending_key(
        &mut self,
        mut ending: Ending,
        key: Key,
        out: &mut Vec<Effect>,
    ) -> bool {
        if key.cmd {
            self.over = Some(Over::End(ending));
            return false;
        }
        if self.is_mistyped() {
            self.over = Some(Over::End(ending));
            return true;
        }
        let all = Choice::all(self.has_trees(&ending));
        let among = [
            "card.next",
            "card.previous",
            "card.half_down",
            "card.half_up",
            "card.answer",
            "card.leave",
        ];
        let command = self.keymap.means(Scope::Card, key, &among);
        match command {
            Some(command @ ("card.next" | "card.previous")) => {
                let at = all.iter().position(|one| *one == ending.chosen);
                let by = if command == "card.next" {
                    1
                } else {
                    all.len() - 1
                };
                ending.chosen = all[(at.unwrap_or(0) + by) % all.len()];
            }
            Some(command @ ("card.half_down" | "card.half_up")) => {
                out.push(half_a_page(None, command));
            }
            _ => {}
        }
        let answer = match (self.answer_of(key), command) {
            (Some(at), _) if (at as usize) < all.len() => Some(all[at as usize]),
            (_, Some("card.leave")) => Some(Choice::GoesOn),
            (_, Some("card.answer")) => Some(ending.chosen),
            _ if key.is(Code::Char('q')) => Some(Choice::GoesOn),
            _ => None,
        };
        self.over = Some(Over::End(ending));
        if let Some(answer) = answer {
            self.answer_ending(answer, out);
        } else if command.is_none() {
            self.mistyped = Some(Instant::now());
        }
        true
    }

    /// A button of the question.
    pub(super) fn click_ending(&mut self, action: SheetAction, out: &mut Vec<Effect>) {
        let Some(Over::End(ending)) = &self.over else {
            return;
        };
        let answer = match action {
            SheetAction::Answer { index } => {
                let all = Choice::all(self.has_trees(ending));
                all.get(index as usize).copied()
            }
            SheetAction::Close => Some(Choice::GoesOn),
            _ => None,
        };
        if let Some(answer) = answer {
            self.answer_ending(answer, out);
        }
    }

    fn answer_ending(&mut self, answer: Choice, out: &mut Vec<Effect>) {
        let sessions = self.leave_ending();
        let removes = answer == Choice::Removes;
        if answer != Choice::GoesOn && !sessions.iter().any(|session| self.machine_problem(session))
        {
            self.close(sessions, removes, out);
        }
    }

    /// Closes the question. Which sessions it was about.
    fn leave_ending(&mut self) -> Vec<SessionRef> {
        match self.over.take() {
            Some(Over::End(ending)) => {
                self.over = ending.list.map(Over::Picker);
                self.refresh_picker();
                ending.sessions
            }
            over => {
                self.over = over;
                Vec::new()
            }
        }
    }

    /// The list that is open, also while a question stands over it.
    pub(super) fn open_list(&mut self) -> Option<&mut Picker> {
        match &mut self.over {
            Some(Over::Picker(picker)) => Some(picker),
            Some(Over::End(ending)) => ending.list.as_deref_mut(),
            _ => None,
        }
    }

    /// Nothing is left to ask about sessions that have ended by themselves.
    pub(super) fn settle_ending(&mut self) {
        let Some(Over::End(mut ending)) = self.over.take_if(|over| matches!(over, Over::End(_)))
        else {
            return;
        };
        ending
            .sessions
            .retain(|session| self.info(session).is_some());
        let is_over = ending.sessions.is_empty();
        self.over = Some(Over::End(ending));
        if is_over {
            self.leave_ending();
        }
    }

    pub(super) fn ending_shown(&self) -> Option<Sheet> {
        let Some(Over::End(ending)) = &self.over else {
            return None;
        };
        let sessions = ending.sessions.iter();
        let (names, infos): (Vec<String>, Vec<&SessionInfo>) = sessions
            .filter_map(|session| {
                let info = self.info(session)?;
                Some((self.with_machine(session, &label(info)), info))
            })
            .unzip();
        let first = *infos.first()?;
        let home = self.home(&ending.sessions[0].machine);
        let answer = |label: &str, detail: Option<String>, kind| CardChoice {
            label: label.into(),
            detail,
            kind,
            writes: false,
        };
        let branch = self.tr(
            "Its branch stays when it has commits of its own",
            "独自のコミットがあるブランチは残ります",
        );
        let work = infos.iter();
        let work = work.filter(|info| info.status == Status::Working).count();
        let is_one = infos.len() == 1;
        let works = match (work, is_one, self.japanese) {
            (0, ..) => None,
            (_, true, false) => Some("It is working.".into()),
            (_, true, true) => Some("作業中です。".into()),
            (1, _, false) => Some("One of them is working.".into()),
            (_, _, false) => Some(format!("{work} of them are working.")),
            (_, _, true) => Some(format!("うち{work}件は作業中です。")),
        };
        let has_trees = self.has_trees(ending);
        let (title, names) = if is_one {
            let title = self.tr("End {}?", "{}を終了しますか？");
            (title.replace("{}", &names[0]), None)
        } else {
            let title = self.tr("End {} sessions?", "{}件のセッションを終了しますか？");
            let title = title.replace("{}", &infos.len().to_string());
            (title, Some(names.join("\n")))
        };
        let text: Vec<String> = names.into_iter().chain(works).collect();
        let keep = match (has_trees, is_one) {
            (false, true) => self.tr("End it", "終了する"),
            (false, false) => self.tr("End them", "すべて終了する"),
            (true, true) => self.tr(
                "End and keep its working tree",
                "終了してワークツリーを残す",
            ),
            (true, false) => self.tr(
                "End and keep the working trees",
                "終了してワークツリーを残す",
            ),
        };
        let folder = first.cwd.as_deref().filter(|_| is_one && has_trees);
        let mut choices = vec![answer(
            keep,
            folder.map(|cwd| short(cwd, home)),
            ChoiceKind::Pick,
        )];
        if has_trees {
            let remove = if is_one {
                self.tr("End and remove it", "終了してワークツリーも削除")
            } else {
                self.tr("End and remove them", "終了してワークツリーも削除")
            };
            choices.push(answer(remove, Some(branch.into()), ChoiceKind::Deny));
        }
        let goes_on = match (is_one, self.japanese) {
            (true, false) => "Let it go on",
            (false, false) => "Let them go on",
            (_, true) => "終了しない",
        };
        choices.push(answer(goes_on, None, ChoiceKind::Pick));
        let mut all = Choice::all(has_trees).iter();
        let chosen = all.position(|one| *one == ending.chosen);
        Some(Sheet::End(AskCard {
            title,
            icon: icon::agent(first.agent.as_deref()),
            text: (!text.is_empty()).then(|| text.join("\n")),
            choices,
            chosen: chosen.map(|at| at as u32),
            scroll_keys: self.scroll_keys(),
        }))
    }
}
