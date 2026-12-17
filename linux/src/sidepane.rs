//! A session's right pane: its terminal, its working folder and what
//! changed there, under one row of tabs. The pane is opened from the
//! session's header, dragged wider or narrower, and kept per session with
//! its tab.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;
use mphant_protocol::{Command, DiffTurn, FileBody, FileDiff, FileEntry, FileKind, ServerMessage};
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::model::SessionRef;
use crate::widgets;

/// The first protocol whose hubs show a session's files and changes.
const FILES_SINCE: u32 = 14;

/// How often the changes on show are asked again.
const REFRESH: Duration = Duration::from_secs(5);

/// What a session's right pane shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaneTab {
    #[default]
    Terminal,
    Files,
    Diff,
}

impl PaneTab {
    const ALL: [PaneTab; 3] = [PaneTab::Terminal, PaneTab::Files, PaneTab::Diff];

    fn label(self) -> &'static str {
        match self {
            PaneTab::Terminal => "Terminal",
            PaneTab::Files => "Files",
            PaneTab::Diff => "Diff",
        }
    }

    /// The tabs a session's pane offers. The terminal only beside the
    /// session's conversation: without one, the session shows its terminal
    /// itself.
    pub fn offered(chat: bool) -> &'static [PaneTab] {
        if chat { &Self::ALL } else { &Self::ALL[1..] }
    }
}

/// A session's right pane as the user left it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SidePane {
    #[serde(default)]
    pub open: bool,
    #[serde(default)]
    pub tab: PaneTab,
    /// The share of the session's width, as [`width`] reads it.
    #[serde(default = "default_share")]
    pub share: f64,
}

fn default_share() -> f64 {
    0.45
}

impl Default for SidePane {
    fn default() -> Self {
        Self {
            open: false,
            tab: PaneTab::default(),
            share: default_share(),
        }
    }
}

impl SidePane {
    /// The tab shown: the chosen one, unless the session does not offer it.
    pub fn shown(&self, chat: bool) -> PaneTab {
        if PaneTab::offered(chat).contains(&self.tab) {
            self.tab
        } else {
            PaneTab::Files
        }
    }
}

const PANE_MIN: f64 = 300.0;
const PANE_MAX_SHARE: f64 = 0.7;
const CENTRE_MIN: f64 = 400.0;

/// The pane in a session `total` wide at `share` of it: at least 300, at
/// most 70 % of the width, and never leaving the centre under 400 unless
/// the width cannot hold 300 beside it.
pub fn width(share: f64, total: i32) -> i32 {
    let total = f64::from(total);
    let most = (total * PANE_MAX_SHARE)
        .min(total - CENTRE_MIN)
        .max(PANE_MIN.min(total));
    (total * share).max(PANE_MIN).min(most).max(0.0).round() as i32
}

/// The pane's widgets. The terminal tab holds whatever the session page
/// puts in `terminal`.
pub struct SidePaneView {
    pub root: gtk::Box,
    pub terminal: gtk::Box,
    pub fill: gtk::Button,
    pub close: gtk::Button,
    tabs: Vec<(PaneTab, gtk::Button)>,
    stack: gtk::Stack,
    files: Rc<Files>,
    diff: Rc<Diff>,
}

impl SidePaneView {
    pub fn new(app: &Rc<App>, session: &SessionRef) -> Rc<Self> {
        let root = widgets::vbox(0);
        root.add_css_class("side-pane");
        let strip = widgets::hbox(8);
        strip.add_css_class("strip");
        strip.set_margin_start(12);
        strip.set_margin_end(12);
        let tab_row = widgets::hbox(2);
        let tabs: Vec<(PaneTab, gtk::Button)> = PaneTab::ALL
            .iter()
            .map(|tab| {
                let button = gtk::Button::with_label(tab.label());
                button.add_css_class("tab");
                button.set_valign(gtk::Align::Center);
                tab_row.append(&button);
                (*tab, button)
            })
            .collect();
        strip.append(&tab_row);
        strip.append(&widgets::spacer());
        let fill = widgets::icon_button("view-fullscreen-symbolic", "Fill the window");
        let close = widgets::icon_button("window-close-symbolic", "Close pane");
        strip.append(&fill);
        strip.append(&close);
        strip.append(&gtk::WindowControls::new(gtk::PackType::End));
        let handle = gtk::WindowHandle::new();
        handle.set_child(Some(&strip));
        root.append(&handle);
        root.append(&rule());
        let stack = gtk::Stack::new();
        stack.set_vexpand(true);
        stack.set_hexpand(true);
        let terminal = widgets::vbox(0);
        terminal.set_vexpand(true);
        stack.add_named(&terminal, Some("terminal"));
        let files = Files::new(app, session);
        stack.add_named(&files.root, Some("files"));
        let diff = Diff::new(app, session);
        stack.add_named(&diff.root, Some("diff"));
        let old = widgets::empty_note(
            "Update Miniphant on this machine to see its files here",
            None,
        );
        stack.add_named(&old, Some("old"));
        root.append(&stack);
        let view = Rc::new(Self {
            root,
            terminal,
            fill,
            close,
            tabs,
            stack,
            files,
            diff,
        });
        for (tab, button) in &view.tabs {
            let (weak, session, tab) = (Rc::downgrade(app), session.clone(), *tab);
            button.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.update_side_pane(&session, |pane| pane.tab = tab);
                }
            });
        }
        view
    }

    /// Shows the tab `pane` says, of those a session with or without a
    /// conversation offers, on a hub of protocol `protocol`.
    pub fn show(&self, app: &Rc<App>, pane: &SidePane, chat: bool, protocol: u32) {
        let shown = pane.shown(chat);
        for (tab, button) in &self.tabs {
            button.set_visible(PaneTab::offered(chat).contains(tab));
            let selected = *tab == shown;
            if selected {
                button.add_css_class("selected");
            } else {
                button.remove_css_class("selected");
            }
            button.update_state(&[gtk::accessible::State::Selected(Some(selected))]);
        }
        let name = match shown {
            PaneTab::Terminal => "terminal",
            _ if protocol < FILES_SINCE => "old",
            PaneTab::Files => "files",
            PaneTab::Diff => "diff",
        };
        if self.stack.visible_child_name().as_deref() != Some(name) {
            self.stack.set_visible_child_name(name);
            match name {
                "files" => self.files.load(app),
                "diff" => self.diff.load(app),
                _ => {}
            }
        }
    }
}

fn rule() -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    line.add_css_class("rule");
    line
}

fn size_text(bytes: u64) -> String {
    glib::format_size(bytes).to_string()
}

/// `+N −N`, green and red: only inside the diff view.
fn counts(added: u32, removed: u32) -> gtk::Box {
    let row = widgets::hbox(4);
    row.append(&widgets::label(&format!("+{added}"), &["diff-added"]));
    row.append(&widgets::label(&format!("−{removed}"), &["diff-removed"]));
    row
}

// MARK: - Files

/// The session's working folder as a list, the path as a breadcrumb above
/// it; a file opens in place in a monospace preview.
struct Files {
    root: gtk::Box,
    session: SessionRef,
    crumbs: gtk::Box,
    body: gtk::Box,
    /// The folders opened, from the working folder down.
    trail: RefCell<Vec<String>>,
    /// The file on show, by name in the last folder of `trail`.
    opened: RefCell<Option<String>>,
    /// Counts the loads, so a late answer to an older one is dropped.
    asked: Cell<u64>,
}

impl Files {
    fn new(_app: &Rc<App>, session: &SessionRef) -> Rc<Self> {
        let root = widgets::vbox(0);
        let crumbs = widgets::hbox(4);
        crumbs.set_margin_start(16);
        crumbs.set_margin_end(16);
        crumbs.set_margin_top(8);
        crumbs.set_margin_bottom(8);
        root.append(&crumbs);
        root.append(&rule());
        let body = widgets::vbox(0);
        body.set_vexpand(true);
        root.append(&body);
        Rc::new(Self {
            root,
            session: session.clone(),
            crumbs,
            body,
            trail: RefCell::default(),
            opened: RefCell::default(),
            asked: Cell::new(0),
        })
    }

    fn path(&self) -> String {
        let mut parts = self.trail.borrow().clone();
        parts.extend(self.opened.borrow().clone());
        parts.join("/")
    }

    fn load(self: &Rc<Self>, app: &Rc<App>) {
        self.breadcrumb(app);
        widgets::clear(&self.body);
        let opened = self.opened.borrow().is_some();
        let loading = widgets::loading_line(if opened {
            "Reading the file"
        } else {
            "Reading the folder"
        });
        loading.set_margin_start(16);
        loading.set_margin_top(12);
        self.body.append(&loading);
        let asked = self.asked.get() + 1;
        self.asked.set(asked);
        let (session, path) = (self.session.session.clone(), self.path());
        let command = if opened {
            Command::ReadFile { session, path }
        } else {
            Command::Files { session, path }
        };
        let back = Rc::downgrade(self);
        app.call(&self.session.machine, command, move |app, answer| {
            let Some(files) = back.upgrade().filter(|f| f.asked.get() == asked) else {
                return;
            };
            widgets::clear(&files.body);
            match answer {
                Ok(ServerMessage::Files {
                    entries, truncated, ..
                }) => files.list(app, &entries, truncated),
                Ok(ServerMessage::FileText { size, body, .. }) => files.preview(size, body),
                Ok(_) => {}
                Err(why) => {
                    let line = widgets::error_line(&why);
                    line.set_margin_start(16);
                    line.set_margin_top(12);
                    files.body.append(&line);
                }
            }
        });
    }

    fn breadcrumb(self: &Rc<Self>, app: &Rc<App>) {
        widgets::clear(&self.crumbs);
        let root_name = {
            let state = app.state.borrow();
            state
                .machine(&self.session.machine)
                .and_then(|m| m.session(&self.session.session))
                .and_then(|s| s.cwd.as_deref())
                .and_then(|cwd| cwd.rsplit('/').find(|p| !p.is_empty()))
                .unwrap_or("Folder")
                .to_owned()
        };
        let mut steps = vec![root_name];
        steps.extend(self.trail.borrow().iter().cloned());
        steps.extend(self.opened.borrow().clone());
        let last = steps.len() - 1;
        for (index, name) in steps.into_iter().enumerate() {
            if index > 0 {
                self.crumbs.append(&widgets::label("/", &["tertiary"]));
            }
            let step = gtk::Button::with_label(&name);
            step.add_css_class("crumb");
            if index == last {
                step.add_css_class("current");
                step.set_sensitive(false);
            }
            let (back, weak) = (Rc::downgrade(self), Rc::downgrade(app));
            step.connect_clicked(move |_| {
                if let (Some(files), Some(app)) = (back.upgrade(), weak.upgrade()) {
                    files.opened.replace(None);
                    files.trail.borrow_mut().truncate(index);
                    files.load(&app);
                }
            });
            self.crumbs.append(&step);
        }
    }

    fn list(self: &Rc<Self>, app: &Rc<App>, entries: &[FileEntry], truncated: bool) {
        if entries.is_empty() {
            self.body
                .append(&widgets::empty_note("This folder is empty", None));
            return;
        }
        let list = widgets::vbox(0);
        list.set_margin_start(8);
        list.set_margin_end(8);
        list.set_margin_top(8);
        for entry in entries {
            let row = widgets::hbox(8);
            let name = widgets::label(&entry.name, &["body"]);
            name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            name.set_hexpand(true);
            name.set_xalign(0.0);
            row.append(&name);
            match entry.kind {
                FileKind::Folder => {
                    let chevron = gtk::Image::from_icon_name("go-next-symbolic");
                    chevron.add_css_class("tertiary");
                    row.append(&chevron);
                }
                FileKind::File => row.append(&widgets::label(
                    &size_text(entry.size.unwrap_or(0)),
                    &["detail", "tertiary"],
                )),
                _ => name.add_css_class("tertiary"),
            }
            let button = gtk::Button::new();
            button.add_css_class("file-row");
            button.set_child(Some(&row));
            button.set_sensitive(matches!(entry.kind, FileKind::Folder | FileKind::File));
            let (back, weak, entry) = (Rc::downgrade(self), Rc::downgrade(app), entry.clone());
            button.connect_clicked(move |_| {
                if let (Some(files), Some(app)) = (back.upgrade(), weak.upgrade()) {
                    if entry.kind == FileKind::Folder {
                        files.trail.borrow_mut().push(entry.name.clone());
                    } else {
                        files.opened.replace(Some(entry.name.clone()));
                    }
                    files.load(&app);
                }
            });
            list.append(&button);
        }
        if truncated {
            let more = widgets::label("More files than can be listed here", &["detail"]);
            more.set_margin_start(12);
            more.set_margin_top(8);
            list.append(&more);
        }
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_vexpand(true);
        scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroller.set_child(Some(&list));
        self.body.append(&scroller);
    }

    fn preview(&self, size: u64, body: FileBody) {
        match body {
            FileBody::Text { text } => {
                let view = gtk::TextView::new();
                view.set_editable(false);
                view.set_cursor_visible(false);
                view.set_monospace(true);
                view.add_css_class("mono");
                view.add_css_class("preview");
                view.set_left_margin(16);
                view.set_top_margin(12);
                view.set_bottom_margin(12);
                view.buffer().set_text(&text);
                let scroller = gtk::ScrolledWindow::new();
                scroller.set_vexpand(true);
                scroller.set_child(Some(&view));
                self.body.append(&scroller);
            }
            FileBody::TooLarge => self.body.append(&widgets::empty_note(
                &format!("This file is too large to show here ({})", size_text(size)),
                None,
            )),
            _ => self
                .body
                .append(&widgets::empty_note("This file is not text", None)),
        }
    }
}

// MARK: - Diff

/// What changed in the session's folder: a select of the working tree or
/// one of the turns the hub saw, the total counts, then each file's
/// unified diff under a header that folds it.
struct Diff {
    root: gtk::Box,
    session: SessionRef,
    select: gtk::DropDown,
    total: gtk::Box,
    body: gtk::Box,
    /// The turn shown; none for the working tree against `HEAD`.
    turn: Cell<Option<u32>>,
    /// The select's choices as shown, and what each stands for.
    choices: RefCell<(Vec<String>, Vec<Option<u32>>)>,
    files: RefCell<Option<Result<Vec<FileDiff>, String>>>,
    folded: RefCell<HashSet<String>>,
    /// Set while the select is changed from here, not by the user.
    choosing: Cell<bool>,
    asked: Cell<u64>,
}

impl Diff {
    fn new(app: &Rc<App>, session: &SessionRef) -> Rc<Self> {
        let root = widgets::vbox(0);
        let bar = widgets::hbox(8);
        bar.add_css_class("diff-bar");
        bar.set_margin_start(16);
        bar.set_margin_end(16);
        let select = widgets::select(&["Working tree".to_owned()], 0);
        bar.append(&select);
        bar.append(&widgets::spacer());
        let total = widgets::hbox(0);
        bar.append(&total);
        root.append(&bar);
        root.append(&rule());
        let body = widgets::vbox(0);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_vexpand(true);
        scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroller.set_child(Some(&body));
        root.append(&scroller);
        let diff = Rc::new(Self {
            root,
            session: session.clone(),
            select,
            total,
            body,
            turn: Cell::new(None),
            choices: RefCell::new((vec!["Working tree".to_owned()], vec![None])),
            files: RefCell::default(),
            folded: RefCell::default(),
            choosing: Cell::new(false),
            asked: Cell::new(0),
        });
        let (back, weak) = (Rc::downgrade(&diff), Rc::downgrade(app));
        diff.select.connect_selected_notify(move |select| {
            let (Some(diff), Some(app)) = (back.upgrade(), weak.upgrade()) else {
                return;
            };
            if diff.choosing.get() {
                return;
            }
            let chosen = diff
                .choices
                .borrow()
                .1
                .get(select.selected() as usize)
                .copied()
                .flatten();
            diff.turn.set(chosen);
            diff.files.replace(None);
            diff.load(&app);
        });
        // Asked again while on show.
        let (back, weak) = (Rc::downgrade(&diff), Rc::downgrade(app));
        glib::timeout_add_local(REFRESH, move || {
            let (Some(diff), Some(app)) = (back.upgrade(), weak.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            if diff.root.is_mapped() {
                diff.load(&app);
            }
            glib::ControlFlow::Continue
        });
        diff
    }

    fn load(self: &Rc<Self>, app: &Rc<App>) {
        if self.files.borrow().is_none() {
            widgets::clear(&self.body);
            let loading = widgets::loading_line("Reading the changes");
            loading.set_margin_start(16);
            loading.set_margin_top(12);
            self.body.append(&loading);
        }
        let asked = self.asked.get() + 1;
        self.asked.set(asked);
        let command = Command::Diff {
            session: self.session.session.clone(),
            turn: self.turn.get(),
        };
        let back = Rc::downgrade(self);
        app.call(&self.session.machine, command, move |app, answer| {
            let Some(diff) = back.upgrade().filter(|d| d.asked.get() == asked) else {
                return;
            };
            let files = match answer {
                Ok(ServerMessage::Diff { files, turns, .. }) => {
                    diff.choices_from(&turns, files.len());
                    Ok(files)
                }
                Ok(_) => return,
                Err(why) => Err(why),
            };
            if diff.files.borrow().as_ref() != Some(&files) {
                diff.files.replace(Some(files));
                diff.render(app);
            }
        });
    }

    /// The select's choices: the working tree, then the turns, newest first.
    fn choices_from(&self, turns: &[DiffTurn], shown: usize) {
        let plural = |n: usize| {
            if n == 1 {
                "1 file".to_owned()
            } else {
                format!("{n} files")
            }
        };
        let working = match self.turn.get() {
            None => format!("Working tree · {}", plural(shown)),
            Some(_) => "Working tree".to_owned(),
        };
        let mut titles = vec![working];
        let mut values = vec![None];
        for turn in turns.iter().rev() {
            let files = turn
                .files
                .map_or_else(|| "working".to_owned(), |n| plural(n as usize));
            titles.push(format!("Turn {} · {files}", turn.number));
            values.push(Some(turn.number));
        }
        if self.choices.borrow().0 == titles {
            return;
        }
        let at = values
            .iter()
            .position(|v| *v == self.turn.get())
            .unwrap_or(0);
        self.choosing.set(true);
        let strings: Vec<&str> = titles.iter().map(String::as_str).collect();
        self.select.set_model(Some(&gtk::StringList::new(&strings)));
        self.select.set_selected(at as u32);
        self.choosing.set(false);
        self.choices.replace((titles, values));
    }

    fn render(self: &Rc<Self>, app: &Rc<App>) {
        widgets::clear(&self.body);
        widgets::clear(&self.total);
        let files = self.files.borrow();
        let files = match files.as_ref() {
            Some(Ok(files)) => files,
            Some(Err(why)) => {
                let line = widgets::error_line(why);
                line.set_margin_start(16);
                line.set_margin_top(12);
                self.body.append(&line);
                return;
            }
            None => return,
        };
        if files.is_empty() {
            let note = if self.turn.get().is_some() {
                "This turn changed nothing"
            } else {
                "No changes"
            };
            self.body.append(&widgets::empty_note(note, None));
            return;
        }
        self.total.append(&counts(
            files.iter().map(|f| f.added).sum(),
            files.iter().map(|f| f.removed).sum(),
        ));
        for (index, file) in files.iter().enumerate() {
            if index > 0 {
                self.body.append(&rule());
            }
            let folded = self.folded.borrow().contains(&file.path);
            self.body.append(&self.header(app, file, folded));
            if !folded {
                self.body.append(&hunks(file));
            }
        }
    }

    /// A file's header, 40 tall: its path, its counts and the fold chevron.
    fn header(self: &Rc<Self>, app: &Rc<App>, file: &FileDiff, folded: bool) -> gtk::Button {
        let row = widgets::hbox(8);
        let title = match &file.old_path {
            Some(old) => format!("{old} → {}", file.path),
            None => file.path.clone(),
        };
        let path = widgets::label(&title, &["file-path"]);
        path.set_ellipsize(gtk::pango::EllipsizeMode::Start);
        path.set_hexpand(true);
        path.set_xalign(0.0);
        row.append(&path);
        row.append(&counts(file.added, file.removed));
        let chevron = gtk::Image::from_icon_name(if folded {
            "go-next-symbolic"
        } else {
            "go-down-symbolic"
        });
        chevron.add_css_class("tertiary");
        row.append(&chevron);
        let button = gtk::Button::new();
        button.add_css_class("file-header");
        button.set_child(Some(&row));
        let (back, weak, path) = (Rc::downgrade(self), Rc::downgrade(app), file.path.clone());
        button.connect_clicked(move |_| {
            if let (Some(diff), Some(app)) = (back.upgrade(), weak.upgrade()) {
                {
                    let mut folded = diff.folded.borrow_mut();
                    if !folded.remove(&path) {
                        folded.insert(path.clone());
                    }
                }
                diff.render(&app);
            }
        });
        button
    }
}

/// A file's hunks: the hunk header on a fill, then each line with its old
/// and new numbers, its mark and its code, cut with an ellipsis.
fn hunks(file: &FileDiff) -> gtk::Box {
    let body = widgets::vbox(0);
    if file.binary || file.too_large {
        let note = widgets::label(
            if file.binary {
                "A binary file"
            } else {
                "Too many changes to show here"
            },
            &["detail"],
        );
        note.set_xalign(0.0);
        note.set_margin_start(16);
        note.set_margin_bottom(8);
        body.append(&note);
        return body;
    }
    for hunk in &file.hunks {
        body.append(&line("hunk", "", "", "", &hunk.header()));
        for numbered in hunk.numbered() {
            let (class, mark) = match numbered.mark {
                '+' => ("add", "+"),
                '-' => ("del", "−"),
                _ => ("kept", ""),
            };
            let number = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
            body.append(&line(
                class,
                &number(numbered.old),
                &number(numbered.new),
                mark,
                numbered.text,
            ));
        }
    }
    body
}

fn line(class: &str, old: &str, new: &str, mark: &str, text: &str) -> gtk::Box {
    let row = widgets::hbox(0);
    row.add_css_class("diff-line");
    row.add_css_class(class);
    for number in [old, new] {
        let label = widgets::label(number, &["mono", "diff-num"]);
        label.set_width_chars(5);
        label.set_xalign(1.0);
        row.append(&label);
    }
    let mark = widgets::label(mark, &["mono", "diff-mark"]);
    mark.set_width_chars(3);
    mark.set_xalign(0.5);
    row.append(&mark);
    let code = widgets::label(text, &["mono", "diff-code"]);
    code.set_ellipsize(gtk::pango::EllipsizeMode::End);
    code.set_hexpand(true);
    code.set_xalign(0.0);
    row.append(&code);
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pane_keeps_within_its_bounds_and_leaves_the_centre() {
        assert_eq!(width(0.45, 1200), 540);
        assert_eq!(width(0.1, 1200), 300);
        assert_eq!(width(0.9, 2000), 1400);
        assert_eq!(width(0.9, 1000), 600);
        assert_eq!(width(0.45, 600), 300);
    }

    #[test]
    fn the_terminal_is_offered_only_beside_a_conversation() {
        let mut pane = SidePane::default();
        assert_eq!(pane.shown(true), PaneTab::Terminal);
        assert_eq!(pane.shown(false), PaneTab::Files);
        pane.tab = PaneTab::Diff;
        assert_eq!(pane.shown(false), PaneTab::Diff);
        // Kept as the app saves it, and read back from older saves.
        let saved: SidePane = serde_json::from_str(r#"{"open":true}"#).unwrap();
        assert_eq!(saved.share, 0.45);
        assert_eq!(saved.tab, PaneTab::Terminal);
    }
}
