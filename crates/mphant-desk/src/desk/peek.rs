//! What stands under the cursor: the link there, and what there is to know of
//! it.

use super::run::Where;
use super::{Content, Desk, Land, label};
use crate::motion::{Lines, slice};
use crate::picker::short;
use crate::{Effect, SessionRef, Target, View};

impl Desk {
    /// `gx`: the link under the cursor of a text or the next on its line; in a
    /// message the first, or with a number that one.
    pub(super) fn open_link_here(&mut self, count: Option<u32>, out: &mut Vec<Effect>) {
        let found = if self.reads_text() {
            let text = self.pane().text.as_ref();
            text.and_then(|text| {
                let cursor = text.cursor()?;
                let line = Lines::text(text, cursor.line);
                let at = slice(line, 0, cursor.column).len();
                link(line, Some(at)).map(str::to_string)
            })
        } else {
            let said = self.said_here().unwrap_or_default();
            let mut rest = &*said;
            let mut found = None;
            for _ in 0..count.unwrap_or(1) {
                found = link(rest, None);
                let Some(one) = found else { break };
                let after = rest.find(one).unwrap_or_default() + one.len();
                rest = &rest[after..];
            }
            found.map(str::to_string)
        };
        match found {
            Some(link) => out.push(Effect::OpenLink(link)),
            None => {
                let text = self.tr("There is no link here", "ここにリンクはありません");
                self.say(text, false);
            }
        }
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
                None => self.say_nothing_here(),
            },
        }
    }

    fn say_nothing_here(&mut self) {
        let text = self.tr(
            "There is nothing to tell of this",
            "ここに表示できる情報はありません",
        );
        self.say(text, false);
    }

    /// In one line: number, agent, name, model, effort, branch, folder, how full
    /// its context is.
    fn tell_facts(&mut self, session: &SessionRef) {
        let Some(info) = self.info(session) else {
            return self.say_nothing_here();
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
            Some(format!("{}  {}", info.id, label(info))),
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

/// The first web address in a text or, with a place in it, the one there.
fn link(text: &str, at: Option<usize>) -> Option<&str> {
    let starts = text.match_indices("http").filter(|(start, _)| {
        let rest = &text[*start..];
        rest.starts_with("http://") || rest.starts_with("https://")
    });
    let mut links = starts.map(|(start, _)| {
        let rest = &text[start..];
        let ends = |c: char| c.is_whitespace() || "<>\"`|「」（）、。".contains(c);
        let whole = &rest[..rest.find(ends).unwrap_or(rest.len())];
        // Of Markdown and of a sentence, not of the address.
        let mut link = whole;
        loop {
            let shorter = link.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', ']']);
            let opened = shorter.matches('(').count();
            let shorter = match shorter.strip_suffix(')') {
                Some(before) if shorter.matches(')').count() > opened => before,
                _ => shorter,
            };
            if shorter == link {
                break;
            }
            link = shorter;
        }
        (start, link)
    });
    match at {
        None => links.next().map(|(_, link)| link),
        Some(at) => {
            let all: Vec<_> = links.collect();
            let here = all
                .iter()
                .find(|(start, link)| (*start..start + link.len()).contains(&at));
            here.or(all.iter().find(|(start, _)| *start > at))
                .map(|(_, link)| *link)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::link;

    #[test]
    fn a_link_ends_where_the_sentence_goes_on() {
        for (text, found) in [
            ("see https://a.dev/x.", "https://a.dev/x"),
            ("[docs](https://a.dev/x_(y)) and", "https://a.dev/x_(y)"),
            ("（https://a.dev/日本）", "https://a.dev/日本"),
            ("**http://a.dev**", "http://a.dev"),
        ] {
            assert_eq!(link(text, None), Some(found));
        }
        assert_eq!(link("no https here", None), None);
        let two = "https://a.dev https://b.dev";
        assert_eq!(link(two, Some(3)), Some("https://a.dev"));
        assert_eq!(link(two, Some(13)), Some("https://b.dev"));
        assert_eq!(link(two, Some(20)), Some("https://b.dev"));
    }
}
