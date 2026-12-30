//! What stands under the cursor: the link there, and what there is to know of
//! it.

use super::run::Where;
use super::{Content, Desk, Land, label};
use crate::links;
use crate::motion::{Lines, slice};
use crate::picker::short;
use crate::{Effect, SessionRef, Target, View};

impl Desk {
    /// `gx`: the link under the cursor of a text or the next on its line; in a
    /// message the first, or with a number that one. One to a page of the session's
    /// machine opens here. From a page itself the browser gets it.
    pub(super) fn open_link_here(&mut self, count: Option<u32>, out: &mut Vec<Effect>) {
        if self.in_page() {
            return self.browse(out);
        }
        let found = if self.reads_text() {
            self.link_at_cursor(true)
        } else {
            let said = self.said_here().unwrap_or_default();
            let links = links::named(&said);
            let number = count.unwrap_or(1).max(1) as usize;
            links.get(number - 1).map(|link| (*link).to_string())
        };
        match found {
            Some(link) => self.follow_link(&link, Where::Here, out),
            None => {
                let text = self.tr("No link here", "ここにリンクはありません");
                self.say(text, false);
            }
        }
    }

    /// The link the cursor of a text is on, or `else_next` the next address on its
    /// line.
    pub(super) fn link_at_cursor(&self, else_next: bool) -> Option<String> {
        let text = self.pane().text.as_ref()?;
        let cursor = text.cursor()?;
        let line = Lines::text(text, cursor.line);
        let at = slice(line, 0, cursor.column).len();
        let all = links::all(line);
        let here = all.iter().find(|link| link.contains(&at));
        let next = || {
            let mut web = all
                .iter()
                .filter(|link| !links::is_file(&line[(*link).clone()]));
            web.find(|link| link.start > at)
        };
        let found = here.or_else(|| next().filter(|_| else_next))?;
        Some(line[found.clone()].into())
    }

    /// `K`: a step's input and output, what changed in a file, or the facts of a
    /// session.
    pub(super) fn peek(&mut self, out: &mut Vec<Effect>) {
        if self.sidebar.focused || self.in_overview() {
            if let Some(session) = self.session_here() {
                self.tell_facts(&session);
            }
            return;
        }
        if !self.reads_text() {
            return self.fold(Some(false), out);
        }
        let pane = self.pane();
        let target = pane
            .text
            .as_ref()
            .and_then(|text| text.line()?.target.clone());
        let file = match (&pane.content, target) {
            (Content::Text(View::Files { session, .. }), Some(Target::File { path, .. })) => {
                Some((session.clone(), path))
            }
            (Content::Text(View::File { session, path }), _) => {
                Some((session.clone(), path.clone()))
            }
            _ => None,
        };
        match file {
            Some((session, path)) => {
                let land = Land::On(Target::File { path, line: None });
                let view = View::Diff {
                    session,
                    turn: None,
                };
                self.open_view(view, Some(land), Where::Here, out);
            }
            None => match self.session_here() {
                Some(session) => self.tell_facts(&session),
                None => self.offer_session(),
            },
        }
    }

    /// In one line: number, agent, name, model, effort, branch, folder, how full
    /// its context is.
    fn tell_facts(&mut self, session: &SessionRef) {
        let Some(info) = self.info(session) else {
            return self.offer_session();
        };
        let home = self.home(&session.machine);
        let machine = self.machine(&session.machine).map(|one| one.name.clone());
        let model = info.model.as_deref().map(|id| {
            let harness = info
                .agent
                .as_deref()
                .and_then(|agent| self.harness_of(&session.machine, agent));
            let title = harness.and_then(|harness| Some(harness.model(id)?.title.clone()));
            title.unwrap_or_else(|| id.into())
        });
        let facts = [
            Some(format!("{}  {}", self.number_of(session), label(info))),
            info.title.clone().filter(|title| *title != info.name),
            model,
            info.effort.as_deref().map(crate::effort_title),
            info.branch.clone(),
            info.cwd.as_deref().map(|cwd| short(cwd, home)),
            info.context.as_ref().map(crate::ContextUse::figure),
            machine.filter(|_| self.machines.len() > 1),
        ];
        let facts: Vec<String> = facts.into_iter().flatten().collect();
        self.say(&facts.join(" · "), false);
    }
}
