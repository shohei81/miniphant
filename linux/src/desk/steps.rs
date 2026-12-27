//! What an agent did, as a timeline: one row a step, with what went into it
//! and what came out below the ones that are open.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use mphant_desk::{Step, StepDetail, StepKind, steps};

use super::icon::{self, Icon};
use super::{Counts, label, set_class, theme};
use crate::l10n::{japanese, tr};

/// Told of a click on a step: on its row, and on its way to the subagents it
/// started.
type Pressed = Rc<dyn Fn(u64)>;

pub struct Timeline {
    pub root: gtk::Box,
    rows: RefCell<Vec<Row>>,
    pressed: Pressed,
    followed: Pressed,
}

struct Row {
    root: gtk::Box,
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
    open: Below,
}

/// What stands below a row.
#[derive(Debug, Clone, PartialEq)]
enum Below {
    Nothing,
    /// It is being read.
    Coming,
    /// With all of its lines, when true.
    Detail(StepDetail, bool),
}

impl Timeline {
    /// `pressed` gets the number of a step that was clicked, `followed` that of
    /// one whose subagents are wanted.
    pub fn new(pressed: impl Fn(u64) + 'static, followed: impl Fn(u64) + 'static) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("desk-steps");
        root.set_accessible_role(gtk::AccessibleRole::List);
        Self {
            root,
            rows: RefCell::default(),
            pressed: Rc::new(pressed),
            followed: Rc::new(followed),
        }
    }

    pub fn show(&self, steps: &[Step]) {
        let mut rows = self.rows.borrow_mut();
        while rows.len() > steps.len()
            && let Some(gone) = rows.pop()
        {
            self.root.remove(&gone.root);
        }
        for (at, step) in steps.iter().enumerate() {
            if at == rows.len() {
                let row = Row::new(self.pressed.clone(), self.followed.clone(), step);
                self.root.append(&row.root);
                rows.push(row);
            }
            rows[at].show(step);
        }
    }

    /// `cursor` is the step the keyboard is on. Below those in `opened`
    /// stands what `detail` answers, none while it is read: the lines that
    /// matter, or all for those in `whole`. Answers whether something else
    /// stands below the cursor's step now.
    pub fn mark<'a>(
        &self,
        cursor: Option<u64>,
        opened: &[u64],
        whole: &[u64],
        detail: &dyn Fn(u64) -> Option<&'a StepDetail>,
    ) -> bool {
        let mut changed = false;
        for row in self.rows.borrow_mut().iter_mut() {
            let seq = row.step.seq;
            set_class(&row.line, "cursor", cursor == Some(seq));
            let is_open = opened.contains(&seq);
            let detail = detail(seq).filter(|_| is_open);
            let is_other = row.set_open(is_open, whole.contains(&seq), detail);
            changed |= is_other && cursor == Some(seq);
        }
        changed
    }

    /// The rows by the numbers of their steps.
    pub fn rows(&self) -> Vec<(u64, gtk::Widget)> {
        let rows = self.rows.borrow();
        let row = |row: &Row| (row.step.seq, row.root.clone().upcast());
        rows.iter().map(row).collect()
    }
}

impl Row {
    fn new(pressed: Pressed, followed: Pressed, step: &Step) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("desk-step-row");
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
            open: Below::Nothing,
        };
        row.draw();
        row
    }

    fn show(&mut self, step: &Step) {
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
        let state = if step.running {
            tr("working", "作業中")
        } else if step.failed {
            tr("failed", "失敗")
        } else {
            ""
        };
        let says = [step.title.as_str(), self.target.text().as_str(), state]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        self.root
            .update_property(&[gtk::accessible::Property::Label(&says)]);
    }

    /// Answers whether that was a change.
    fn set_open(&mut self, is_open: bool, is_whole: bool, detail: Option<&StepDetail>) -> bool {
        let same = match (&self.open, detail) {
            (Below::Nothing, _) => !is_open,
            (Below::Coming, None) => is_open,
            (Below::Detail(old, whole), Some(new)) => old == new && *whole == is_whole,
            _ => false,
        };
        if same {
            return false;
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
                Below::Detail(detail.clone(), is_whole)
            }
            None if is_open => {
                let spinner = Icon::spinner();
                spinner.set_halign(gtk::Align::Start);
                self.detail.append(&spinner);
                Below::Coming
            }
            None => Below::Nothing,
        };
        true
    }

    fn fill(&self, detail: &StepDetail, is_whole: bool) {
        let most = if is_whole {
            usize::MAX
        } else {
            steps::STEP_LINES as usize
        };
        let (input, after) = first_lines(detail.input.trim_end(), most);
        if !input.is_empty() {
            let block = code(&match self.step.kind {
                StepKind::Run => format!("$ {input}"),
                _ => input.to_owned(),
            });
            if self.step.kind == StepKind::Edit {
                paint_patch(&block);
                theme::watch(&block, paint_patch);
            }
            self.detail.append(&block);
        }
        let output = detail.output.as_deref().map(str::trim_end);
        let (text, before) = last_lines(output.unwrap_or(""), most);
        if !text.is_empty() {
            self.detail.append(&code(text));
        }
        let says = if before > 0 {
            tr(
                format!("{before} more lines above"),
                format!("この上に、あと{before}行"),
            )
        } else if after > 0 {
            tr(format!("{after} more lines"), format!("あと{after}行"))
        } else if detail.cut {
            tr(
                "Only the end of the output was kept",
                "出力の終わりだけを保存しています",
            )
            .to_owned()
        } else if output == Some("") && self.step.kind == StepKind::Run {
            tr("No output", "出力はありません").to_owned()
        } else {
            return;
        };
        let more = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        more.add_css_class("desk-step-more");
        let text = label(&[], pango::EllipsizeMode::End);
        text.set_text(&says);
        text.set_hexpand(true);
        more.append(&text);
        if before > 0 || after > 0 {
            more.append(&super::keys("↩"));
        }
        self.detail.append(&more);
    }
}

fn code(text: &str) -> gtk::Label {
    let block = label(&["desk-step-code"], pango::EllipsizeMode::None);
    block.set_text(text);
    block.set_wrap(true);
    block.set_wrap_mode(pango::WrapMode::WordChar);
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
    let attributes = pango::AttrList::new();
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
        let pressed: Rc<RefCell<Vec<u64>>> = Rc::default();
        let told = pressed.clone();
        let timeline = Timeline::new(move |seq| told.borrow_mut().push(seq), |_| ());
        let step = |seq| Step {
            seq,
            kind: StepKind::Run,
            title: format!("Step {seq}"),
            ..Step::default()
        };
        let click_all = || {
            for row in timeline.rows.borrow().iter() {
                let controllers = row.line.observe_controllers();
                let click = controllers.item(0).and_downcast::<gtk::GestureClick>();
                let click = click.expect("a row is clicked");
                click.emit_by_name::<()>("released", &[&1, &0.0, &0.0]);
            }
            pressed.take()
        };
        timeline.show(&[step(1), step(3)]);
        assert_eq!(click_all(), [1, 3]);
        // One that was late stands between them.
        timeline.show(&[step(1), step(2), step(3)]);
        assert_eq!(click_all(), [1, 2, 3]);
    }
}
