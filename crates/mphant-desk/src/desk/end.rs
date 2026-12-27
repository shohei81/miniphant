//! Ending a session, and what becomes of the working tree its hub made for it.

use std::time::Instant;

use super::{Desk, Over, label};
use crate::key::{Code, Key};
use crate::picker::{Picker, short};
use crate::{
    AskCard, CardChoice, ChoiceKind, Effect, SessionRef, Sheet, SheetAction, Status, icon,
};

/// A session is to end, and the user says whether its working tree goes too.
#[derive(Debug)]
pub(super) struct Ending {
    session: SessionRef,
    /// That is the answer chosen.
    removes: bool,
    /// The list it was chosen in, which comes back.
    list: Option<Box<Picker>>,
}

impl Desk {
    /// Ends a session. Asks once more while it works, or what becomes of its
    /// working tree.
    pub(super) fn end(&mut self, session: SessionRef, out: &mut Vec<Effect>) {
        if self.machine_problem(&session) {
            return;
        }
        let asked = self
            .confirm
            .take()
            .is_some_and(|(asked, _)| asked == session);
        if self.may_remove_tree(&session) {
            let list = match self.over.take() {
                Some(Over::Picker(list)) => Some(list),
                _ => None,
            };
            self.over = Some(Over::End(Ending {
                session,
                removes: false,
                list,
            }));
            return;
        }
        let info = self.info(&session);
        let works = info
            .filter(|info| info.status == Status::Working)
            .map(label);
        if let Some(name) = works
            && !asked
        {
            let text = if self.japanese {
                format!("{name}は作業中です。もう一度押すと終了します")
            } else {
                format!("{name} is still working. The same again ends it")
            };
            self.say(&text, false);
            self.confirm = Some((session, Instant::now()));
            return;
        }
        self.close(session, false, out);
    }

    fn close(&mut self, session: SessionRef, removes: bool, out: &mut Vec<Effect>) {
        self.closing.insert(session.clone(), removes);
        out.push(if removes {
            Effect::CloseAndRemove(session)
        } else {
            Effect::Close(session)
        });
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
        self.say(problem, true);
    }

    // ── The question ───────────────────────────────────────────────────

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
        let typed = key.text();
        let down = [Code::Down.into(), Key::ctrl('n'), Key::ctrl('j')];
        let up = [Code::Up.into(), Key::ctrl('p'), Key::ctrl('k')];
        let moves = if typed == Some('j') || down.contains(&key) {
            Some(true)
        } else if typed == Some('k') || up.contains(&key) {
            Some(false)
        } else {
            None
        };
        ending.removes = moves.unwrap_or(ending.removes);
        let action = match typed {
            Some('1') => Some(SheetAction::Keep),
            Some('2') => Some(SheetAction::Remove),
            Some('q') => Some(SheetAction::Close),
            _ if key.is(Code::Esc) || key == Key::ctrl('c') => Some(SheetAction::Close),
            _ if key.is(Code::Enter) && ending.removes => Some(SheetAction::Remove),
            _ if key.is(Code::Enter) => Some(SheetAction::Keep),
            _ => None,
        };
        self.over = Some(Over::End(ending));
        if let Some(action) = action {
            self.answer_ending(action, out);
        } else if moves.is_none() {
            self.mistyped = Some(Instant::now());
        }
        true
    }

    pub(super) fn answer_ending(&mut self, action: SheetAction, out: &mut Vec<Effect>) {
        let Some(session) = self.leave_ending() else {
            return;
        };
        let removes = action == SheetAction::Remove;
        if (removes || action == SheetAction::Keep) && !self.machine_problem(&session) {
            self.close(session, removes, out);
        }
    }

    /// Closes the question. Which session it was about.
    fn leave_ending(&mut self) -> Option<SessionRef> {
        match self.over.take() {
            Some(Over::End(ending)) => {
                self.over = ending.list.map(Over::Picker);
                self.refresh_picker();
                Some(ending.session)
            }
            over => {
                self.over = over;
                None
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

    /// Nothing is left to ask about a session that has ended by itself.
    pub(super) fn settle_ending(&mut self) {
        if let Some(Over::End(ending)) = &self.over
            && self.info(&ending.session).is_none()
        {
            self.leave_ending();
        }
    }

    pub(super) fn ending_shown(&self) -> Option<Sheet> {
        let Some(Over::End(ending)) = &self.over else {
            return None;
        };
        let info = self.info(&ending.session)?;
        let home = self.home(&ending.session.machine);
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
        let works = info.status == Status::Working;
        let works = works.then(|| self.tr("It is still working.", "まだ作業中です。").into());
        Some(Sheet::End(AskCard {
            title: self
                .tr("End {}?", "{}を終了しますか？")
                .replace("{}", &label(info)),
            icon: icon::agent(info.agent.as_deref()),
            text: works,
            choices: vec![
                answer(
                    self.tr(
                        "End and keep its working tree",
                        "終了してワークツリーを残す",
                    ),
                    info.cwd.as_deref().map(|cwd| short(cwd, home)),
                    ChoiceKind::Pick,
                ),
                answer(
                    self.tr("End and remove it", "終了してワークツリーも削除"),
                    Some(branch.into()),
                    ChoiceKind::Deny,
                ),
            ],
            chosen: Some(ending.removes.into()),
        }))
    }
}
