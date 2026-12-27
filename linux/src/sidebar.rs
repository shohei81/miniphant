//! The sidebar: every session, by machine, with a mark for what it is doing.
//! Which are listed and where the cursor is, the desk says.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use mphant_desk::{CommandInfo, SessionRef, Status};
use mphant_protocol::EngineUsage;

use crate::app::App;
use crate::desk::icon::{self, Icon};
use crate::desk::{self, set_class};
use crate::l10n::tr;
use crate::model::{self, ConnState, Machine};
use crate::notify::Target;
use crate::widgets::{self, MenuItem, Pill};

pub const DEFAULT: i32 = 280;
pub const LEAST: i32 = 264;

/// A sidebar width the user dragged to, kept within its bounds.
pub fn width(dragged: i32) -> i32 {
    dragged.clamp(LEAST, 420)
}

/// The sidebar's icon, by the side it stands on.
pub fn side_icon(right: bool) -> &'static str {
    if right { "panel-right" } else { "panel-left" }
}

/// A row that runs a command, with the keys that do the same.
struct CommandRow {
    button: gtk::Button,
    keys: gtk::Box,
    shown: RefCell<String>,
    command: &'static str,
}

impl CommandRow {
    fn new(app: &Rc<App>, icon: &str, title: &str, command: &'static str) -> Self {
        let button = gtk::Button::new();
        button.add_css_class("row");
        let content = widgets::hbox(8);
        content.append(&slot(&Icon::new(icon, icon::SMALL)));
        let name = widgets::label(title, &["name"]);
        name.set_hexpand(true);
        content.append(&name);
        let keys = desk::keys("");
        content.append(&keys);
        button.set_child(Some(&content));
        widgets::name(&button, title);
        runs(app, &button, command);
        Self {
            button,
            keys,
            shown: RefCell::default(),
            command,
        }
    }
}

/// The place of a row's icon, in which names stand under each other.
fn slot(icon: &Icon) -> gtk::Box {
    let slot = widgets::hbox(0);
    slot.set_size_request(20, -1);
    icon.set_hexpand(true);
    slot.set_hexpand(false);
    slot.append(icon);
    slot
}

/// What a line of the list says.
#[derive(Debug, Clone, PartialEq)]
enum Item {
    Header {
        machine: String,
        title: String,
        detail: String,
        local: bool,
        /// Its hub is not there.
        away: bool,
    },
    Note {
        text: String,
        failed: bool,
    },
    Connecting,
    /// Its login is gone.
    ConnectAgain(String),
    AddAgain,
    Session(Box<Session>),
}

impl Item {
    /// Whether the widget that draws this one can draw `now`.
    fn goes_on_as(&self, now: &Self) -> bool {
        match (self, now) {
            (Self::Session(old), Self::Session(new)) => {
                old.session == new.session && old.control == new.control && old.pinned == new.pinned
            }
            _ => self == now,
        }
    }
}

/// For each of the lines there are `now`, which of those `before` goes on as
/// it: a session's does whatever it says, and wherever it stands, while its
/// menu has the same lines.
fn kept(before: &[&Item], now: &[Item]) -> Vec<Option<usize>> {
    let mut free: Vec<usize> = (0..before.len()).collect();
    now.iter()
        .map(|item| {
            let mut old = free.iter();
            let at = old.position(|at| before[*at].goes_on_as(item))?;
            Some(free.remove(at))
        })
        .collect()
}

/// A session's row: its agent's mark, its name, after its number where
/// another is just like it, its title, a pin when it is pinned, and one
/// trailing slot for what it is doing, or else its age. Below, what matters
/// now.
#[derive(Debug, Clone, PartialEq)]
struct Session {
    session: SessionRef,
    icon: String,
    number: Option<String>,
    name: String,
    title: String,
    note: Option<String>,
    detail: String,
    status: Status,
    age: Option<String>,
    offline: bool,
    /// This computer may rename, pin and end it.
    control: bool,
    pinned: bool,
    /// How many agents work for it that its agent started.
    subagents: u32,
}

/// What draws a session, for as long as it is listed: its menu hangs from it,
/// and its button may be held down while what it says changes.
struct Row {
    session: SessionRef,
    /// The row, and over its end the button that ends the session.
    whole: gtk::Box,
    button: gtk::Button,
    content: gtk::Box,
    icon: Icon,
    number: gtk::Label,
    name: gtk::Label,
    title: gtk::Label,
    crew: gtk::Box,
    crew_count: gtk::Label,
    spinner: Icon,
    dot: gtk::Box,
    age: gtk::Label,
    note: gtk::Label,
    end: gtk::Button,
    /// It can be ended now.
    ends: Cell<bool>,
    pointer: gtk::EventControllerMotion,
}

impl Row {
    fn new(app: &Rc<App>, item: &Session) -> Rc<Self> {
        let button = gtk::Button::new();
        button.add_css_class("row");
        button.add_css_class("session");
        button.set_focusable(false);
        let content = widgets::vbox(0);
        content.set_valign(gtk::Align::Center);
        let first = widgets::hbox(8);
        let icon = Icon::new(&item.icon, icon::SMALL);
        first.append(&slot(&icon));
        let number = widgets::label("", &["quiet"]);
        first.append(&number);
        let name = widgets::label("", &["name"]);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        first.append(&name);
        let title = widgets::label("", &["quiet"]);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title.set_hexpand(true);
        first.append(&title);
        if item.pinned {
            let pin = Icon::new("pin", 14);
            pin.add_css_class("pin");
            pin.set_valign(gtk::Align::Center);
            first.append(&pin);
        }
        let crew = widgets::hbox(2);
        crew.add_css_class("crew");
        crew.append(&Icon::new("bot", 14));
        let crew_count = widgets::label("", &["quiet"]);
        crew.append(&crew_count);
        first.append(&crew);
        let trailing = widgets::hbox(0);
        trailing.add_css_class("slot");
        trailing.set_valign(gtk::Align::Center);
        // What it holds stands at its end; the slot itself never grows, which
        // the spacer in it would make it do.
        trailing.set_hexpand(false);
        trailing.append(&widgets::spacer());
        let spinner = Icon::spinner();
        trailing.append(&spinner);
        let dot = widgets::dot();
        trailing.append(&dot);
        let age = widgets::label("", &["quiet"]);
        trailing.append(&age);
        first.append(&trailing);
        content.append(&first);
        let note = widgets::label("", &["now"]);
        note.set_ellipsize(gtk::pango::EllipsizeMode::End);
        note.set_single_line_mode(true);
        content.append(&note);
        button.set_child(Some(&content));

        let whole = widgets::hbox(0);
        whole.add_css_class("session-row");
        let over = gtk::Overlay::new();
        over.set_hexpand(true);
        over.set_child(Some(&button));
        whole.append(&over);
        let end = icon::button("x", 14, tr("End session", "セッションを終了"));
        for class in ["icon", "small", "end"] {
            end.add_css_class(class);
        }
        end.set_focusable(false);
        end.set_halign(gtk::Align::End);
        end.set_valign(gtk::Align::Start);
        let (weak, session) = (Rc::downgrade(app), item.session.clone());
        end.connect_clicked(move |_| {
            // The row goes with it: not while the button is at work.
            let (weak, session) = (weak.clone(), session.clone());
            gtk::glib::idle_add_local_once(move || {
                if let Some(app) = weak.upgrade() {
                    app.click(mphant_desk::Click::End { session });
                }
            });
        });
        over.add_overlay(&end);
        widgets::context_menu(&whole, session_menu(item));

        let pointer = gtk::EventControllerMotion::new();
        whole.add_controller(pointer.clone());
        let row = Rc::new(Self {
            session: item.session.clone(),
            whole,
            button,
            content,
            icon,
            number,
            name,
            title,
            crew,
            crew_count,
            spinner,
            dot,
            age,
            note,
            end,
            ends: Cell::new(false),
            pointer,
        });
        let weak = Rc::downgrade(&row);
        row.pointer.connect_contains_pointer_notify(move |_| {
            if let Some(row) = weak.upgrade() {
                row.show_end();
            }
        });
        row.show(item);
        row
    }

    fn show(&self, item: &Session) {
        self.icon.set(&item.icon);
        let number = item.number.as_deref().unwrap_or_default();
        desk::set_or_hide(&self.number, number);
        self.name.set_text(&item.name);
        self.title.set_text(&item.title);
        let age = item.age.as_deref().unwrap_or_default();
        let (says, age) = match item.status {
            Status::Working => (tr("working", "作業中"), ""),
            Status::Blocked => (tr("waits for you", "あなたを待っています"), ""),
            Status::Done => (tr("finished", "完了"), ""),
            Status::Idle | Status::Unknown => (age, age),
        };
        self.spinner.set_visible(item.status == Status::Working);
        let has_dot = matches!(item.status, Status::Blocked | Status::Done);
        self.dot.set_visible(has_dot);
        set_class(&self.dot, "unseen", item.status == Status::Done);
        desk::set_or_hide(&self.age, age);
        self.crew.set_visible(item.subagents > 0);
        self.crew_count.set_text(&item.subagents.to_string());
        let crew = match item.subagents {
            0 => String::new(),
            1 => tr("1 subagent", "サブエージェント 1").into(),
            count => tr(
                format!("{count} subagents"),
                format!("サブエージェント {count}"),
            ),
        };
        let note = item.note.as_deref().unwrap_or_default();
        desk::set_or_hide(&self.note, note);
        set_class(&self.button, "two", !note.is_empty());
        set_class(&self.content, "dimmed", item.offline);
        if self.button.tooltip_text().as_deref() != Some(&item.detail) {
            self.button.set_tooltip_text(Some(&item.detail));
        }
        let pinned = if item.pinned {
            icon::meaning("pin")
        } else {
            ""
        };
        let parts = [
            &item.name,
            icon::meaning(&item.icon),
            pinned,
            says,
            &crew,
            note,
        ];
        let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        widgets::name(&self.button, &parts.join(", "));
        self.ends.set(item.control && !item.offline);
        set_class(&self.whole, "ends", self.ends.get());
        self.show_end();
    }

    /// The button that ends the session is there only under the pointer: a
    /// finger on the row's end means the row.
    fn show_end(&self) {
        let on_it = self.pointer.contains_pointer();
        self.end.set_visible(self.ends.get() && on_it);
    }
}

/// What there is to do with a session.
fn session_menu(item: &Session) -> Vec<MenuItem> {
    let target = Target::Session(item.session.clone()).encode();
    let mut items = vec![MenuItem::new(
        "columns-2",
        tr("Open beside", "横に開く"),
        "win.open-beside",
        &target,
    )];
    if item.control {
        let rename = tr("Rename…", "名前を変更…");
        items.push(MenuItem::new(
            "pencil",
            rename,
            "win.rename-session",
            &target,
        ));
        let pin = if item.pinned {
            tr("Unpin", "ピンを外す")
        } else {
            tr("Pin", "ピン留め")
        };
        items.push(MenuItem::new("pin", pin, "win.pin-session", &target));
        let end = tr("End session", "セッションを終了");
        items.push(MenuItem::new("x", end, "win.end-session", &target).danger());
    }
    items.push(MenuItem::new(
        "undo-2",
        tr("Open what ended last again", "最後に終了したものを開き直す"),
        "win.run",
        "session.reopen",
    ));
    items
}

/// A line of the list with what draws it.
struct Line {
    item: Item,
    widget: gtk::Widget,
    /// Of a session.
    row: Option<Rc<Row>>,
}

pub struct Sidebar {
    pub root: gtk::Box,
    /// The desktop's buttons and the button that hides the sidebar.
    top: gtk::Box,
    fold: gtk::Button,
    controls: gtk::WindowControls,
    /// It stands at the right of the windows.
    right: Cell<bool>,
    list: gtk::Box,
    scroller: gtk::ScrolledWindow,
    lines: RefCell<Vec<Line>>,
    /// The sessions whose rows are drawn as the one on show and as the one
    /// with the cursor.
    marked: RefCell<[Option<SessionRef>; 2]>,
    /// How much of the agents' limits is used, on one machine.
    usage: gtk::Grid,
    used: RefCell<Vec<EngineUsage>>,
    /// The rows that run a command.
    commands: [CommandRow; 4],
    /// The row last brought into view.
    revealed: RefCell<Option<SessionRef>>,
}

impl Sidebar {
    pub fn new(app: &Rc<App>) -> Rc<Self> {
        let root = widgets::vbox(0);
        root.add_css_class("sidebar");
        root.set_size_request(LEAST, -1);
        let strip = widgets::hbox(0);
        strip.add_css_class("strip");
        let controls = gtk::WindowControls::new(gtk::PackType::Start);
        strip.append(&controls);
        strip.append(&widgets::spacer());
        let fold = widgets::icon_button("panel-left", tr("Hide sidebar", "サイドバーを隠す"));
        runs(app, &fold, "sidebar.toggle");
        strip.append(&fold);
        let handle = gtk::WindowHandle::new();
        handle.set_child(Some(&strip));
        root.append(&handle);

        let new = CommandRow::new(
            app,
            "plus",
            tr("New session", "新しいセッション"),
            "agent.new",
        );
        root.append(&new.button);
        let past = CommandRow::new(
            app,
            "history",
            tr("Earlier conversations", "以前の会話"),
            "session.resume",
        );
        root.append(&past.button);

        let list = widgets::vbox(0);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&list));
        root.append(&scroller);

        let usage = gtk::Grid::new();
        usage.add_css_class("usage");
        usage.set_column_spacing(8);
        usage.set_row_spacing(10);
        usage.set_visible(false);
        root.append(&usage);

        let phone = CommandRow::new(
            app,
            "smartphone",
            tr("Add a phone", "スマートフォンを追加"),
            "device.add",
        );
        root.append(&phone.button);
        let settings = CommandRow::new(app, "settings", tr("Settings", "設定"), "app.settings");
        root.append(&settings.button);

        // Its ground gives it the keyboard.
        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(app);
        click.connect_released(move |_, _, _, _| {
            if let Some(app) = weak.upgrade() {
                app.click(mphant_desk::Click::Sidebar);
            }
        });
        list.add_controller(click);
        widgets::context_menu(
            &root,
            vec![
                MenuItem::new(
                    "arrow-left-right",
                    tr("Move to the other side", "反対側に移す"),
                    "win.run",
                    "sidebar.side",
                ),
                MenuItem::new(
                    "eye-off",
                    tr("Hide sidebar", "サイドバーを隠す"),
                    "win.run",
                    "sidebar.toggle",
                ),
            ],
        );
        Rc::new(Self {
            root,
            top: strip,
            fold,
            controls,
            right: Cell::new(false),
            list,
            scroller,
            lines: RefCell::default(),
            marked: RefCell::default(),
            usage,
            used: RefCell::default(),
            commands: [new, past, phone, settings],
            revealed: RefCell::new(None),
        })
    }

    /// Mirrors what stands on top: the desktop's buttons are at the window's
    /// edge, the button that hides the sidebar at the windows'.
    pub fn set_side(&self, right: bool) {
        if self.right.replace(right) == right {
            return;
        }
        let (fold, controls) = (self.fold.upcast_ref(), self.controls.upcast_ref());
        let (first, last): (&gtk::Widget, &gtk::Widget) = if right {
            (fold, controls)
        } else {
            (controls, fold)
        };
        self.top.reorder_child_after(first, gtk::Widget::NONE);
        self.top
            .reorder_child_after(last, self.top.last_child().as_ref());
        self.controls.set_side(if right {
            gtk::PackType::End
        } else {
            gtk::PackType::Start
        });
        icon::set_button(
            &self.fold,
            side_icon(right),
            tr("Hide sidebar", "サイドバーを隠す"),
        );
    }

    /// `current` is the session of the window with the keyboard.
    pub fn show(
        self: &Rc<Self>,
        app: &Rc<App>,
        shown: &mphant_desk::Sidebar,
        current: Option<&SessionRef>,
    ) {
        let items = items(&app.state.borrow().machines, shown);
        let is_drawn = {
            let lines = self.lines.borrow();
            lines.iter().map(|line| &line.item).eq(&items)
        };
        if !is_drawn {
            self.draw(app, items);
        }
        let marked = [current, shown.cursor.as_ref().filter(|_| shown.focused)];
        if !is_drawn || self.marked.borrow().each_ref().map(Option::as_ref) != marked {
            self.mark(marked);
        }
        self.show_usage(app, current);
        self.commands[2].button.set_visible(shown.add_phone);
        let wanted = if shown.focused {
            shown.cursor.as_ref()
        } else {
            current
        };
        if self.revealed.borrow().as_ref() != wanted {
            self.revealed.replace(wanted.cloned());
            self.reveal();
        }
    }

    /// Draws which session is on show, and which one the cursor is on.
    fn mark(&self, [current, cursor]: [Option<&SessionRef>; 2]) {
        self.marked.replace([current.cloned(), cursor.cloned()]);
        let lines = self.lines.borrow();
        for row in lines.iter().filter_map(|line| line.row.as_ref()) {
            let on = Some(&row.session) == current;
            set_class(&row.button, "selected", on);
            set_class(&row.button, "cursor", Some(&row.session) == cursor);
            row.button
                .update_state(&[gtk::accessible::State::Selected(Some(on))]);
        }
    }

    /// The limits are those of the machine the user works on, else of the
    /// first one that has any.
    fn show_usage(&self, app: &App, current: Option<&SessionRef>) {
        let state = app.state.borrow();
        let used = current
            .and_then(|session| state.machine(&session.machine))
            .into_iter()
            .chain(&state.machines)
            .map(|machine| &machine.usage)
            .find(|usage| !usage.is_empty());
        let none = Vec::new();
        let used = used.unwrap_or(&none);
        if *self.used.borrow() == *used {
            return;
        }
        while let Some(child) = self.usage.first_child() {
            self.usage.remove(&child);
        }
        for (row, engine) in (0..).zip(used) {
            let mark = Icon::new(&mphant_desk::icon::agent(Some(&engine.engine)), 14);
            let mark = slot(&mark);
            mark.set_valign(gtk::Align::Start);
            self.usage.attach(&mark, 0, row, 1, 1);
            // The two that say most: the shortest, and the one for a week.
            for (at, window) in (0..).zip(engine.windows.iter().filter(|w| w.models.is_none())) {
                if at == 2 {
                    break;
                }
                self.usage.attach(&meter(engine, window), at + 1, row, 1, 1);
            }
        }
        self.usage.set_visible(!used.is_empty());
        self.used.replace(used.clone());
    }

    /// The keys of the rows that run a command, as they are now.
    pub fn show_keys(&self, commands: &[CommandInfo]) {
        for row in &self.commands {
            let keys = commands
                .iter()
                .find(|command| command.name == row.command)
                .and_then(|command| command.shown.first());
            let keys = keys.map_or("", String::as_str);
            if *row.shown.borrow() != keys {
                row.shown.replace(keys.to_owned());
                desk::set_keys(&row.keys, keys);
            }
            row.keys.set_visible(!keys.is_empty());
        }
    }

    /// Scrolls the wanted row into view once it has its place.
    fn reveal(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        gtk::glib::idle_add_local_once(move || {
            let Some(sidebar) = weak.upgrade() else {
                return;
            };
            let wanted = sidebar.revealed.borrow().clone();
            let bounds = {
                let lines = sidebar.lines.borrow();
                let mut rows = lines.iter().filter_map(|line| line.row.as_ref());
                let row = rows.find(|row| Some(&row.session) == wanted.as_ref());
                row.and_then(|row| row.button.compute_bounds(&sidebar.list))
            };
            let Some(bounds) = bounds else { return };
            let place = sidebar.scroller.vadjustment();
            let top = f64::from(bounds.y());
            place.clamp_page(top, top + f64::from(bounds.height()));
        });
    }

    fn draw(self: &Rc<Self>, app: &Rc<App>, items: Vec<Item>) {
        let before = self.lines.take();
        let kept = kept(
            &before.iter().map(|line| &line.item).collect::<Vec<_>>(),
            &items,
        );
        let mut before: Vec<Option<Line>> = before.into_iter().map(Some).collect();
        let lines: Vec<Line> = items
            .into_iter()
            .zip(kept)
            .map(|(item, kept)| {
                let Some(line) = kept.and_then(|at| before[at].take()) else {
                    return self.line(app, item);
                };
                if let (Item::Session(now), Some(row)) = (&item, &line.row)
                    && line.item != item
                {
                    row.show(now);
                }
                Line { item, ..line }
            })
            .collect();
        for gone in before.into_iter().flatten() {
            self.list.remove(&gone.widget);
        }
        let mut above: Option<gtk::Widget> = None;
        for Line { widget, .. } in &lines {
            if widget.parent().is_none() {
                self.list.insert_child_after(widget, above.as_ref());
            } else if widget.prev_sibling() != above {
                self.list.reorder_child_after(widget, above.as_ref());
            }
            above = Some(widget.clone());
        }
        self.lines.replace(lines);
    }

    fn line(self: &Rc<Self>, app: &Rc<App>, item: Item) -> Line {
        let mut row = None;
        let widget: gtk::Widget = match &item {
            Item::Header {
                machine,
                title,
                detail,
                local,
                away,
            } => header(machine, title, detail, *local, *away).upcast(),
            Item::Note { text, failed } => {
                let line = widgets::text(text, &[if *failed { "error" } else { "detail" }]);
                line.add_css_class("list-note");
                line.set_lines(4);
                line.set_ellipsize(gtk::pango::EllipsizeMode::End);
                line.upcast()
            }
            Item::Connecting => {
                let line = widgets::loading_line(tr("Connecting", "接続しています"));
                line.add_css_class("list-note");
                line.upcast()
            }
            Item::ConnectAgain(machine) => {
                let title = tr("Connect it again", "もう一度接続");
                let button = widgets::small_pill(title, Pill::Normal);
                button.set_focusable(false);
                button.set_action_name(Some("win.connect-again"));
                button.set_action_target_value(Some(&machine.to_variant()));
                button.set_halign(gtk::Align::Start);
                button.set_margin_start(38);
                button.set_margin_top(6);
                button.set_margin_bottom(6);
                button.upcast()
            }
            Item::AddAgain => {
                let button = widgets::small_pill(tr("Add again", "もう一度追加"), Pill::Normal);
                runs(app, &button, "machine.add");
                button.set_halign(gtk::Align::Start);
                button.set_margin_start(38);
                button.set_margin_bottom(6);
                button.upcast()
            }
            Item::Session(item) => {
                let new = Row::new(app, item);
                self.listen(app, &new.button, &item.session);
                row.insert(new).whole.clone().upcast()
            }
        };
        Line { item, widget, row }
    }

    /// A click opens a session where the keyboard is; with Ctrl, beside it.
    fn listen(self: &Rc<Self>, app: &Rc<App>, row: &gtk::Button, session: &SessionRef) {
        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (weak, session) = (Rc::downgrade(app), session.clone());
        click.connect_released(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let split = gesture
                .current_event_state()
                .contains(gtk::gdk::ModifierType::CONTROL_MASK);
            if let Some(app) = weak.upgrade() {
                app.click(mphant_desk::Click::Session {
                    session: session.clone(),
                    split,
                });
            }
        });
        row.add_controller(click);
    }
}

/// When a usage window starts over, as a date and time here.
fn starts_over(at: u64) -> String {
    let when = gtk::glib::DateTime::from_unix_local(at as i64)
        .and_then(|time| time.format("%m-%d %H:%M"))
        .unwrap_or_default();
    tr(
        format!("It starts over on {when}"),
        format!("{when}にリセットされます"),
    )
}

/// Has a button run one of the desk's commands.
pub fn runs(app: &Rc<App>, button: &gtk::Button, command: &'static str) {
    button.set_focusable(false);
    let weak = Rc::downgrade(app);
    button.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.run(command);
        }
    });
}

/// How much of one limit is used: `5h · 42 %` over a bar.
fn meter(engine: &EngineUsage, window: &mphant_protocol::UsageWindow) -> gtk::Box {
    let span = match window.minutes {
        10080 => tr("Week", "週").to_owned(),
        minutes => model::span(minutes),
    };
    let percent = window.used_percent;
    let meter = widgets::vbox(4);
    meter.set_hexpand(true);
    meter.append(&widgets::label(
        &format!("{span} · {percent} %"),
        &["quiet"],
    ));
    let bar = gtk::ProgressBar::new();
    bar.set_fraction(f64::from(percent) / 100.0);
    let says = tr(
        format!("{percent} % of {}'s {span} limit is used", engine.engine),
        format!("{}の{span}の上限のうち{percent}%を使用", engine.engine),
    );
    widgets::name(&bar, &says);
    meter.append(&bar);
    let says = match window.resets_at {
        Some(at) => format!("{says}\n{}", starts_over(at)),
        None => says,
    };
    meter.set_tooltip_text(Some(&says));
    meter
}

/// The machine's name above its sessions. Its menu renames or removes it.
fn header(machine: &str, title: &str, detail: &str, local: bool, away: bool) -> gtk::Box {
    let header = widgets::hbox(8);
    header.add_css_class("section-header");
    let icon = if local { "laptop" } else { "server" };
    header.append(&slot(&Icon::new(icon, icon::SMALL)));
    let name = widgets::label(title, &[]);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name.set_hexpand(true);
    header.append(&name);
    if away {
        header.append(&Icon::new("wifi-off", 14));
    }
    header.set_tooltip_text(Some(detail));
    widgets::context_menu(&header, machine_menu(machine, local));
    header
}

/// What there is to do with a machine.
fn machine_menu(machine: &str, local: bool) -> Vec<MenuItem> {
    let mut items = Vec::new();
    if !local {
        let check = tr("Check connection…", "接続を確認…");
        items.push(MenuItem::new(
            "activity",
            check,
            "win.check-machine",
            machine,
        ));
    }
    let rename = tr("Rename…", "名前を変更…");
    items.push(MenuItem::new(
        "pencil",
        rename,
        "win.rename-machine",
        machine,
    ));
    if !local {
        let remove = tr("Remove…", "削除…");
        items.push(MenuItem::new("trash-2", remove, "win.remove-machine", machine).danger());
    }
    items
}

fn items(machines: &[Machine], shown: &mphant_desk::Sidebar) -> Vec<Item> {
    let mut items = Vec::new();
    if !shown.filter.is_empty() {
        items.push(Item::Note {
            text: format!("/{}", shown.filter),
            failed: false,
        });
    }
    let machines = machines.iter().filter(|machine| machine.shown);
    let several = machines.clone().count() > 1;
    for machine in machines {
        // In the order of the desk.
        let rows = shown.listed.iter();
        let listed: Vec<_> = rows
            .filter(|row| row.session.machine == machine.id)
            .filter_map(|row| {
                let mut sessions = machine.sessions.iter();
                let session = sessions.find(|session| session.id == row.session.session)?;
                Some((session, row))
            })
            .collect();
        if !shown.filter.is_empty() && listed.is_empty() {
            continue;
        }
        // Only when there is more than one machine to tell apart.
        if several {
            items.push(Item::Header {
                machine: machine.id.clone(),
                title: machine.name(),
                detail: machine.connection_detail(),
                local: machine.is_local(),
                away: !matches!(machine.state, ConnState::Connected | ConnState::Connecting),
            });
        }
        let note = |text: String, failed| Item::Note { text, failed };
        match &machine.state {
            ConnState::Connecting if machine.sessions.is_empty() => items.push(Item::Connecting),
            ConnState::NoLogin(why) => {
                items.extend(why.as_ref().map(|why| note(why.clone(), true)));
                items.push(Item::ConnectAgain(machine.id.clone()));
            }
            ConnState::Rejected => {
                items.push(note(
                    tr(
                        "This computer has to be added there again",
                        "このパソコンをもう一度追加する必要があります",
                    )
                    .into(),
                    false,
                ));
                items.push(Item::AddAgain);
            }
            // Its host is in the picker, which opens the terminal.
            ConnState::SignIn => {
                let name = machine.name();
                items.push(note(
                    tr(
                        format!("{name} wants you to sign in"),
                        format!("{name}へのサインインが必要です"),
                    ),
                    false,
                ));
                items.push(Item::AddAgain);
            }
            // That it can be added again is not said: it is only right after
            // the hub itself was checked.
            ConnState::Untrusted(_) => items.push(note(
                tr(
                    "Another hub answers there than the one that was added. Check the machine before you add it again.",
                    "追加したときとは別のハブが応答しています。追加し直す前に、そのマシンを確認してください。",
                )
                .into(),
                true,
            )),
            ConnState::Outdated(why) => items.push(note(why.clone(), true)),
            ConnState::Retrying => items.push(note(machine.no_answer(), false)),
            ConnState::Connected if machine.sessions.is_empty() => {
                items.push(note(tr("No sessions", "セッションはありません").into(), false));
            }
            ConnState::Connected | ConnState::Connecting => {}
        }
        items.extend(listed.into_iter().map(|(session, row)| {
            let place = model::session_detail(session, None);
            let title = session.title.as_deref().unwrap_or_default();
            Item::Session(Box::new(Session {
                session: row.session.clone(),
                icon: row.icon.clone(),
                number: row.mark.clone(),
                name: session.name.clone(),
                title: if title == session.name { "" } else { title }.to_owned(),
                note: row.note.clone(),
                detail: format!("{}  {place}", session.id),
                status: model::status(session.status),
                age: session.active_at.map(model::age_of),
                offline: !machine.connected(),
                control: machine.control,
                pinned: row.pinned,
                subagents: row.subagents,
            }))
        }));
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str, note: &str) -> Session {
        Session {
            session: SessionRef {
                machine: "m".into(),
                session: id.into(),
            },
            icon: "agent-claude".into(),
            number: None,
            name: "src".into(),
            title: String::new(),
            note: Some(note.into()),
            detail: String::new(),
            status: Status::Working,
            age: None,
            offline: false,
            control: true,
            pinned: false,
            subagents: 0,
        }
    }

    #[test]
    fn a_sessions_row_stays_while_what_it_says_changes() {
        let row = |id, note| Item::Session(Box::new(session(id, note)));
        let none = || Item::Note {
            text: "No sessions".into(),
            failed: false,
        };
        let before = [none(), row("1", "3 s"), row("2", "8 s"), none()];
        let before: Vec<&Item> = before.iter().collect();
        let same = [none(), row("1", "4 s"), row("2", "9 s"), none()];
        assert_eq!(kept(&before, &same), [Some(0), Some(1), Some(2), Some(3)]);
        // Others come, go and move around it.
        let moved = [row("3", ""), row("2", "9 s"), Item::Connecting, none()];
        assert_eq!(kept(&before, &moved), [None, Some(2), None, Some(0)]);
        // Its menu has other lines then.
        let watched = Item::Session(Box::new(Session {
            control: false,
            ..session("1", "4 s")
        }));
        assert_eq!(kept(&before, &[watched]), [None]);
        let pinned = Item::Session(Box::new(Session {
            pinned: true,
            ..session("1", "4 s")
        }));
        assert_eq!(kept(&before, &[pinned]), [None]);
    }
}
