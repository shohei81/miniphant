//! What may be wrong with a machine, as a text that is asked for again and again
//! while it is on show. The apps have it from their client core
//! ([`View::Diagnosis`]).

use std::time::{Duration, Instant};

use super::read::wrapped;
use super::run::Where;
use super::{Content, Desk, Pane};
use crate::reader::Reader;
use crate::{Effect, LineKind, Response, Text, TextLine, View, WindowId};

/// How often it is asked for: the hub is pinged for it each time.
const EVERY: Duration = Duration::from_secs(5);

fn machine_of(pane: &Pane) -> Option<&str> {
    match &pane.content {
        Content::Text(View::Diagnosis { machine }) => Some(machine),
        _ => None,
    }
}

impl Desk {
    /// Shows what may be wrong with a machine, for a button of the settings;
    /// `machine.doctor` does so for the one the user works on.
    pub fn diagnose(&mut self, machine: &str) -> Response {
        let mut out = Vec::new();
        self.interrupt(&mut out);
        self.show_diagnosis(machine.into(), &mut out);
        self.respond(true, out)
    }

    pub(super) fn diagnose_here(&mut self, out: &mut Vec<Effect>) {
        let near = || self.session_near().map(|session| session.machine);
        let here = machine_of(self.pane()).map(str::to_string);
        let here = here.filter(|_| !self.sidebar.focused).or_else(near);
        let here = here.or_else(|| {
            let mut machines = self.machines.iter();
            let own = machines.find(|machine| machine.here);
            own.or(self.machines.first()).map(|m| m.id.clone())
        });
        match here {
            Some(machine) => self.show_diagnosis(machine, out),
            None => {
                let text = self.tr("There is no machine yet", "マシンはまだありません");
                self.say(text, false);
            }
        }
    }

    /// Goes to the window of this tab that has it, or opens one beside this.
    fn show_diagnosis(&mut self, machine: String, out: &mut Vec<Effect>) {
        let windows = self.layout.windows_of(self.layout.current());
        let shows = |window: &&WindowId| machine_of(&self.panes[*window]) == Some(&machine);
        if let Some(open) = windows.iter().find(shows) {
            return self.jump_to(*open);
        }
        let place = if self.pane().content == Content::Empty {
            Where::Here
        } else {
            Where::Right
        };
        self.open_view(View::Diagnosis { machine }, None, place, out);
    }

    // ── When it is asked for ───────────────────────────────────────────

    /// The windows on show that have one which may change now.
    fn diagnoses(&self) -> Vec<WindowId> {
        if self.panes.values().all(|pane| machine_of(pane).is_none()) {
            return Vec::new();
        }
        let (windows, _) = self.layout.shown();
        let windows = windows.into_iter().map(|(window, _)| window);
        windows
            .filter(|window| {
                let machine = machine_of(&self.panes[window]);
                machine.is_some_and(|id| self.machine(id).is_some()) && self.may_rewrite(*window)
            })
            .collect()
    }

    pub(super) fn diagnosis_until(&self) -> Option<Instant> {
        let windows = self.diagnoses().into_iter();
        let until = |window| self.panes[&window].asked.map(|asked| asked + EVERY);
        windows
            .map(|window| until(window).unwrap_or_else(Instant::now))
            .min()
    }

    /// The next call that ends asks for it, however short the time since.
    pub(super) fn renew_diagnosis(&mut self) {
        for window in self.diagnoses() {
            if let Some(pane) = self.panes.get_mut(&window) {
                pane.asked = None;
            }
        }
    }

    pub(super) fn ask_diagnosis(&mut self, out: &mut Vec<Effect>) {
        for window in self.diagnoses() {
            let Some(pane) = self.panes.get_mut(&window) else {
                continue;
            };
            let is_asked = |effect: &Effect| matches!(effect, Effect::Load { window: of, .. } if *of == window);
            let is_due = pane.asked.is_none_or(|asked| asked.elapsed() >= EVERY);
            if let Content::Text(view) = &pane.content
                && is_due
                && !out.iter().any(is_asked)
            {
                let view = view.clone();
                out.push(Effect::Load { window, view });
            }
            if out.iter().any(is_asked) {
                pane.asked = Some(Instant::now());
            }
        }
    }

    // ── The text ───────────────────────────────────────────────────────

    /// It came. Under a selection, or while a search in it is typed, it stays
    /// as it was.
    pub(super) fn diagnosed(&mut self, window: WindowId, text: Text) {
        let may_rewrite = self.may_rewrite(window);
        let Some(pane) = self.panes.get_mut(&window) else {
            return;
        };
        pane.problem = None;
        if pane.text.is_none() || may_rewrite {
            pane.told = text.lines.into_iter().map(|line| line.text).collect();
            pane.cells = None;
            self.fit_diagnosis();
        }
    }

    /// Writes it anew where it, or the width of its window, is another one.
    pub(super) fn fit_diagnosis(&mut self) {
        let is_told =
            |(_, pane): &(&WindowId, &Pane)| machine_of(pane).is_some() && !pane.told.is_empty();
        let windows = self.panes.iter().filter(is_told);
        let windows: Vec<WindowId> = windows.map(|(window, _)| *window).collect();
        for window in windows {
            let (cells, rows) = (self.cells(window), self.rows(window));
            let may_rewrite = self.may_rewrite(window);
            let Some(pane) = self.panes.get_mut(&window) else {
                continue;
            };
            if pane.cells == Some(cells) || pane.text.is_some() && !may_rewrite {
                continue;
            }
            pane.cells = Some(cells);
            let lines = fitted(&pane.told, cells);
            match &mut pane.text {
                Some(reader) => reader.rewrite(lines),
                none => {
                    let mut reader = Reader::new(Text { lines, line: 0 }, rows);
                    if let Some(land) = pane.land.take() {
                        land.put(&mut reader, rows);
                    }
                    *none = Some(reader);
                }
            }
        }
    }
}

/// What stands over indented lines is a heading: `]]` goes from one to the
/// next. The sentences are wrapped, the facts stay on a line each.
fn fitted(told: &[String], cells: usize) -> Vec<TextLine> {
    let mut lines = Vec::new();
    for (at, text) in told.iter().enumerate() {
        let is_fact = |text: &String| text.starts_with(' ');
        let line = |text: &str, kind| TextLine {
            text: text.into(),
            kind,
            ..TextLine::default()
        };
        if is_fact(text) {
            lines.push(line(text, LineKind::Plain));
        } else if told.get(at + 1).is_some_and(is_fact) {
            lines.push(line(text, LineKind::Heading));
        } else {
            let parts = wrapped(text, cells).into_iter();
            lines.extend(parts.map(|part| line(part, LineKind::Plain)));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_are_wrapped_and_what_has_facts_below_it_is_a_heading() {
        let told = ["All of it.", "", "Hub", "  runs: for a day", "", "Bye."].map(str::to_string);
        let lines = fitted(&told, 6);
        let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        let fitted = ["All of", "it.", "", "Hub", "  runs: for a day", "", "Bye."];
        assert_eq!(texts, fitted);
        let headings = lines.iter().filter(|line| line.kind == LineKind::Heading);
        assert_eq!(headings.map(|line| &line.text).collect::<Vec<_>>(), ["Hub"]);
    }
}
