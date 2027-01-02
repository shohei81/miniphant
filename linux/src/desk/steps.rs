//! A step an agent took, as a row of a timeline, with what went into it and
//! what came out below when it is open.

use std::cell::Cell;
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use mphant_desk::{Step, StepDetail, StepKind, steps};

use super::icon::{self, Icon};
use super::{Counts, label, set_class, theme};
use crate::l10n::{japanese, tr};
use crate::{markdown, widgets};

pub struct StepRow {
    /// With its part of the line that all of them stand on.
    pub root: gtk::Box,
    line: gtk::Box,
    icon: Icon,
    spinner: Icon,
    title: gtk::Label,
    target: gtk::Label,
    counts: Counts,
    took: gtk::Label,
    /// Leads to the subagents it started.
    lead: gtk::Button,
    detail: gtk::Box,
    step: Step,
    /// The number of `step`, for a click.
    seq: Rc<Cell<u64>>,
    open: Drawn,
    /// Opens a page that its output names.
    linked: Rc<dyn Fn(&str)>,
}

/// What a row is drawn with below it.
#[derive(Debug, Clone, PartialEq)]
enum Drawn {
    Nothing,
    /// It is being read.
    Coming,
    /// With all of its lines, when true.
    Detail(StepDetail, bool),
}

impl StepRow {
    /// `pressed` gets the number of the step when it is clicked, `followed`
    /// when the subagents it started are wanted, `linked` the address of a page in
    /// what it says.
    pub fn new(
        pressed: impl Fn(u64) + 'static,
        followed: impl Fn(u64) + 'static,
        linked: impl Fn(&str) + 'static,
        step: &Step,
    ) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("desk-steps");
        root.set_accessible_role(gtk::AccessibleRole::ListItem);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.add_css_class("desk-step");
        let icon = Icon::new(mphant_desk::icon::step(step.kind), icon::SMALL);
        line.append(&icon);
        let spinner = Icon::spinner();
        line.append(&spinner);
        let title = label(&["desk-step-title"], pango::EllipsizeMode::End);
        line.append(&title);
        let target = label(&["desk-step-target"], pango::EllipsizeMode::End);
        target.set_single_line_mode(true);
        target.set_hexpand(true);
        line.append(&target);
        let counts = Counts::new();
        line.append(&counts.root);
        let took = label(&["desk-step-took"], pango::EllipsizeMode::None);
        line.append(&took);
        let lead = icon::button("bot", 14, "");
        for class in ["icon", "small"] {
            lead.add_css_class(class);
        }
        lead.set_focusable(false);
        lead.set_valign(gtk::Align::Center);
        line.append(&lead);
        root.append(&line);
        let detail = gtk::Box::new(gtk::Orientation::Vertical, 8);
        detail.add_css_class("desk-step-detail");
        detail.set_visible(false);
        root.append(&detail);

        let click = gtk::GestureClick::new();
        let seq = Rc::new(Cell::new(step.seq));
        let clicked = seq.clone();
        click.connect_released(move |gesture, _, _, _| {
            // Not also a click on the block around it.
            gesture.set_state(gtk::EventSequenceState::Claimed);
            pressed(clicked.get());
        });
        line.add_controller(click);
        let clicked = seq.clone();
        lead.connect_clicked(move |_| followed(clicked.get()));
        let row = Self {
            root,
            line,
            icon,
            spinner,
            title,
            target,
            counts,
            took,
            lead,
            detail,
            step: step.clone(),
            seq,
            open: Drawn::Nothing,
            linked: Rc::new(linked),
        };
        row.draw();
        row
    }

    pub fn show(&mut self, step: &Step) {
        if self.step != *step {
            self.step = step.clone();
            self.seq.set(step.seq);
            self.draw();
        }
    }

    fn draw(&self) {
        let step = &self.step;
        self.icon.set(mphant_desk::icon::step(step.kind));
        self.icon.set_visible(!step.running);
        self.spinner.set_visible(step.running);
        self.title.set_text(&step.title);
        self.target.set_text(step.target.as_deref().unwrap_or(""));
        self.counts.show(step.added, step.removed);
        let took = match step.took_ms {
            Some(ms) if !self.counts.root.is_visible() => steps::duration(ms, japanese()),
            _ => String::new(),
        };
        super::set_or_hide(&self.took, &took);
        self.lead.set_visible(!step.subagents.is_empty());
        let words = match step.subagents.len() {
            0 | 1 => tr(
                "Open the subagent's conversation",
                "サブエージェントの会話を開く",
            ),
            _ => tr("Show the subagents", "サブエージェントを表示"),
        };
        icon::set_button(&self.lead, "bot", words);
        set_class(&self.line, "failed", step.failed);
        self.root
            .update_property(&[gtk::accessible::Property::Label(&spoken(step))]);
    }

    /// `cursor`: the keyboard is on it. `below` is what stands under it while it
    /// is open, none of that while it is read: the lines that matter, or all
    /// of them when that is true.
    pub fn mark(&mut self, cursor: bool, below: Option<(Option<&StepDetail>, bool)>) {
        widgets::choose(&self.line, &self.root, cursor);
        let is_open = below.is_some();
        let (detail, is_whole) = below.unwrap_or_default();
        let same = match (&self.open, detail) {
            (Drawn::Nothing, _) => !is_open,
            (Drawn::Coming, None) => is_open,
            (Drawn::Detail(old, whole), Some(new)) => old == new && *whole == is_whole,
            _ => false,
        };
        if same {
            return;
        }
        while let Some(child) = self.detail.first_child() {
            self.detail.remove(&child);
        }
        self.detail.set_visible(is_open);
        self.root
            .update_state(&[gtk::accessible::State::Expanded(Some(is_open))]);
        self.open = match detail {
            Some(detail) => {
                self.fill(detail, is_whole);
                Drawn::Detail(detail.clone(), is_whole)
            }
            None if is_open => {
                let spinner = Icon::spinner();
                spinner.set_halign(gtk::Align::Start);
                self.detail.append(&spinner);
                Drawn::Coming
            }
            None => Drawn::Nothing,
        };
    }

    fn fill(&self, detail: &StepDetail, is_whole: bool) {
        let Below {
            input,
            output,
            note,
            goes_on,
        } = below(self.step.kind, detail, is_whole);
        if !input.is_empty() {
            let block = code();
            block.set_text(&input);
            if self.step.kind == StepKind::Edit {
                paint_patch(&block);
                theme::watch(&block, paint_patch);
            }
            self.detail.append(&block);
        }
        if !output.is_empty() {
            let block = code();
            let linked = self.linked.clone();
            markdown::write_code(&block, output, move |link| linked(link));
            self.detail.append(&block);
        }
        if note.is_empty() {
            return;
        }
        let more = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        more.add_css_class("desk-step-more");
        let text = label(&[], pango::EllipsizeMode::End);
        text.set_text(&note);
        text.set_hexpand(true);
        more.append(&text);
        if goes_on {
            more.append(&super::keys("↩"));
        }
        self.detail.append(&more);
    }
}

/// A step in words: what it does and on what, and how it stands.
pub fn spoken(step: &Step) -> String {
    let state = if step.running {
        tr("working", "作業中")
    } else if step.failed {
        tr("failed", "失敗")
    } else {
        ""
    };
    let parts = [&step.title, step.target.as_deref().unwrap_or(""), state];
    let parts = parts.into_iter().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(", ")
}

/// What stands below a step that is open.
struct Below<'a> {
    input: String,
    output: &'a str,
    /// What is not shown of it.
    note: String,
    /// A key shows that.
    goes_on: bool,
}

fn below(kind: StepKind, detail: &StepDetail, is_whole: bool) -> Below<'_> {
    let most = if is_whole {
        usize::MAX
    } else {
        steps::STEP_LINES as usize
    };
    let (input, after) = first_lines(detail.input.trim_end(), most);
    let output = detail.output.as_deref().map(str::trim_end);
    let (text, before) = last_lines(output.unwrap_or(""), most);
    let note = if before > 0 {
        tr(
            format!("{before} more lines above"),
            format!("この上に、あと{before}行"),
        )
    } else if after > 0 {
        tr(format!("{after} more lines"), format!("あと{after}行"))
    } else if detail.cut {
        tr("The last part of the output", "出力の最後の部分").to_owned()
    } else if output == Some("") && kind == StepKind::Run {
        tr("No output", "出力なし").to_owned()
    } else {
        String::new()
    };
    Below {
        input: if kind == StepKind::Run && !input.is_empty() {
            format!("$ {input}")
        } else {
            input.to_owned()
        },
        output: text,
        note,
        goes_on: before > 0 || after > 0,
    }
}

/// The same, read out.
pub fn spoken_below(kind: StepKind, detail: &StepDetail, is_whole: bool) -> String {
    let below = below(kind, detail, is_whole);
    let parts = [&below.input, below.output, &below.note];
    let parts = parts.into_iter().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join("\n")
}

fn code() -> gtk::Label {
    let block = label(&["desk-step-code"], pango::EllipsizeMode::None);
    crate::widgets::wrap(&block);
    block.set_selectable(true);
    block.set_focusable(false);
    block
}

/// The first lines of a text, at most `most`, and how many follow.
fn first_lines(text: &str, most: usize) -> (&str, usize) {
    match text.match_indices('\n').nth(most - 1) {
        Some((end, _)) => (&text[..end], text[end + 1..].lines().count()),
        None => (text, 0),
    }
}

/// The last lines of a text, at most `most`, and how many came before them.
fn last_lines(text: &str, most: usize) -> (&str, usize) {
    match text.rmatch_indices('\n').nth(most - 1) {
        Some((end, _)) => (&text[end + 1..], text[..end].lines().count()),
        None => (text, 0),
    }
}

/// Lines that came and went in their colours, the heads of hunks quietly.
fn paint_patch(block: &gtk::Label) {
    let now = theme::now();
    let attributes = crate::widgets::unhyphenated();
    let mut at = 0;
    for line in block.text().split_inclusive('\n') {
        let colour = match line.as_bytes().first() {
            _ if line.starts_with("+++") || line.starts_with("---") => Some(&now.tertiary),
            Some(b'+') => Some(&now.added),
            Some(b'-') => Some(&now.removed),
            Some(b'@') => Some(&now.tertiary),
            _ => None,
        };
        if let Some(colour) = colour {
            let [red, green, blue] =
                [colour.red(), colour.green(), colour.blue()].map(|part| (part * 65535.0) as u16);
            let mut paint = pango::AttrColor::new_foreground(red, green, blue);
            paint.set_start_index(at);
            paint.set_end_index(at + line.len() as u32);
            attributes.insert(paint);
        }
        at += line.len() as u32;
    }
    block.set_attributes(Some(&attributes));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_cut_to_the_lines_that_matter() {
        let text = "1\n2\n3\n4\n5";
        assert_eq!(first_lines(text, 2), ("1\n2", 3));
        assert_eq!(last_lines(text, 2), ("4\n5", 3));
        assert_eq!(first_lines(text, 5), (text, 0));
        assert_eq!(last_lines(text, 5), (text, 0));
        assert_eq!(last_lines("", usize::MAX), ("", 0));
    }

    #[gtk::test]
    fn a_click_is_on_the_step_the_row_shows_now() {
        let pressed: Rc<Cell<u64>> = Rc::default();
        let told = pressed.clone();
        let step = |seq| Step {
            seq,
            kind: StepKind::Run,
            title: format!("Step {seq}"),
            ..Step::default()
        };
        let mut row = StepRow::new(move |seq| told.set(seq), |_| (), |_| (), &step(1));
        let controllers = row.line.observe_controllers();
        let click = controllers.item(0).and_downcast::<gtk::GestureClick>();
        let click = click.expect("a row is clicked");
        click.emit_by_name::<()>("released", &[&1, &0.0, &0.0]);
        assert_eq!(pressed.get(), 1);
        row.show(&step(2));
        click.emit_by_name::<()>("released", &[&1, &0.0, &0.0]);
        assert_eq!(pressed.get(), 2);
    }
}
