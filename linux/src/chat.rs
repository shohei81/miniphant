//! One bot: its header, and its conversation in one centred column — what
//! was said, what the bot did, what waits for the user's decision — with
//! the composer at the bottom, or the bar of a call in its place. While
//! the bot's browser is watched, it stands above the conversation.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib, pango};
use mphant_client::steps;
use mphant_protocol::{ChatMessage, Command, Fix, Role, ServerMessage};

use crate::app::{self, App};
use crate::browser::{self, BrowserView};
use crate::call::{CallBar, Phase};
use crate::model::{self, BotRef, Machine};
use crate::widgets::{self, Pill, SearchField};
use crate::{markdown, sheets};

/// One thing in the column: a message, the steps of a turn that runs one
/// per line, or the steps of a turn that is over folded into one line
/// (`mphant_client::steps`, the rule every app shows a conversation by). A
/// line Miniphant wrote itself, saying that another engine answers from
/// here on, is not one of the steps.
pub(crate) enum Entry<'a> {
    Message(&'a ChatMessage),
    Steps(&'a [ChatMessage]),
    Folded {
        steps: &'a [ChatMessage],
        summary: String,
        failed: bool,
    },
}

impl Entry<'_> {
    pub(crate) fn first(&self) -> u64 {
        self.messages()[0].seq
    }

    pub(crate) fn messages(&self) -> &[ChatMessage] {
        match self {
            Entry::Message(m) => std::slice::from_ref(*m),
            Entry::Steps(steps) | Entry::Folded { steps, .. } => steps,
        }
    }
}

/// `running`: the conversation's last turn still runs.
pub(crate) fn grouping(messages: &[ChatMessage], running: bool) -> Vec<Entry<'_>> {
    let lines: Vec<steps::Line> = messages
        .iter()
        .map(|m| steps::Line {
            kind: match m.role {
                Role::User | Role::Routine => steps::LineKind::Said,
                Role::Action if !model::is_engine_change(m) => steps::LineKind::Step,
                _ => steps::LineKind::Other,
            },
            done: m.done,
            failed: m.failed,
            at: m.at,
        })
        .collect();
    steps::blocks(&lines, running)
        .into_iter()
        .map(|block| match block {
            steps::Block::Message(i) => Entry::Message(&messages[i]),
            steps::Block::Steps { start, end } => Entry::Steps(&messages[start..end]),
            steps::Block::Folded {
                start,
                end,
                failed,
                seconds,
            } => Entry::Folded {
                steps: &messages[start..end],
                summary: steps::summary(end - start, failed, seconds),
                failed,
            },
        })
        .collect()
}

/// An entry as drawn, and what it was drawn from.
struct Drawn {
    first: u64,
    signature: u64,
    widget: gtk::Widget,
    /// The labels a search looks through, in order.
    labels: Vec<gtk::Label>,
}

#[derive(Default)]
struct Search {
    on: bool,
    needle: String,
    /// The match the search is at, counted from 0 at the newest one.
    at: usize,
}

pub struct ChatPage {
    pub root: gtk::Box,
    bot: BotRef,
    name: gtk::Label,
    detail: gtk::Label,
    call_button: gtk::Button,
    watch_button: gtk::Button,
    paned: gtk::Paned,
    browser: Rc<BrowserView>,
    scroller: gtk::ScrolledWindow,
    failure: gtk::Label,
    entries: gtk::Box,
    approvals: gtk::Box,
    approvals_drawn: Cell<u64>,
    busy: gtk::Spinner,
    empty: gtk::Box,
    dock: gtk::Box,
    composer: Rc<widgets::Composer>,
    /// The bot's permission modes, where its harness has two that ask.
    mode: widgets::Select,
    mode_drawn: Cell<u64>,
    call_bar: RefCell<Option<(CallBar, gtk::Widget)>>,
    send_error: gtk::Label,
    drawn: RefCell<Vec<Drawn>>,
    /// Whether the end of the conversation is in view; only then does new
    /// text scroll it.
    at_bottom: Cell<bool>,
    /// The last message the hub was told is seen here.
    seen: Cell<u64>,
    app: std::rc::Weak<App>,
    search: RefCell<Search>,
    search_field: SearchField,
}

impl ChatPage {
    pub fn new(app: &Rc<App>, bot: &BotRef) -> Rc<Self> {
        let root = widgets::vbox(0);
        root.set_vexpand(true);
        let target = app::target(&[&bot.machine, &bot.bot]);

        let call_button = widgets::icon_button("mph-waveform-symbolic", "Call");
        let watch_button = widgets::icon_button("mph-globe-symbolic", "Watch the browser");
        watch_button.set_visible(false);
        let about = widgets::icon_button("mph-sliders-symbolic", "About this bot");
        about.set_action_name(Some("win.bot-page"));
        about.set_action_target_value(Some(&target.to_variant()));
        let menu = gio::Menu::new();
        app::menu_item(&menu, "About this bot…", "win.bot-page", &target);
        app::menu_item(&menu, "Export…", "win.export-bot", &target);
        app::menu_item(&menu, "New conversation…", "win.new-conversation", &target);
        let removal = gio::Menu::new();
        app::menu_item(&removal, "Remove bot…", "win.remove-bot", &target);
        menu.append_section(None, &removal);
        let more = widgets::icon_menu("mph-more-symbolic", "More", &menu);
        let header = widgets::pane_header(
            "",
            "",
            &[
                watch_button.clone().upcast(),
                call_button.clone().upcast(),
                about.upcast(),
                more.upcast(),
            ],
        );
        let strip = header.child().and_downcast::<gtk::Box>().expect("a strip");
        let name = strip
            .first_child()
            .and_downcast::<gtk::Label>()
            .expect("a name");
        let detail = name
            .next_sibling()
            .and_downcast::<gtk::Label>()
            .expect("a detail");
        root.append(&header);

        let failure = widgets::error_line("");
        failure.add_css_class("chat");
        failure.set_visible(false);
        let entries = widgets::vbox(14);
        let approvals = widgets::vbox(14);
        let busy = widgets::spinner();
        busy.set_halign(gtk::Align::Start);
        busy.set_visible(false);
        let column = widgets::vbox(14);
        column.set_valign(gtk::Align::End);
        column.set_vexpand(true);
        column.set_margin_start(24);
        column.set_margin_end(24);
        column.set_margin_bottom(14);
        column.append(&failure);
        column.append(&entries);
        column.append(&approvals);
        column.append(&busy);
        let clamp = adw::Clamp::new();
        clamp.set_maximum_size(728);
        clamp.set_tightening_threshold(728);
        clamp.set_child(Some(&column));
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&clamp));
        let empty = widgets::empty_note("", None);
        empty.set_visible(false);
        let middle = widgets::vbox(0);
        middle.set_vexpand(true);
        middle.append(&empty);
        middle.append(&scroller);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&middle));
        overlay.set_vexpand(true);
        let conversation = widgets::vbox(0);
        conversation.append(&overlay);

        let composer = widgets::Composer::new("Message");
        let mode = widgets::Select::new("Permission mode");
        composer.leading.append(&mode.button);
        let dock = widgets::vbox(8);
        let send_error = widgets::error_line("");
        send_error.set_visible(false);
        let dock_column = widgets::vbox(8);
        dock_column.append(&dock);
        dock_column.append(&send_error);
        dock_column.set_margin_start(24);
        dock_column.set_margin_end(24);
        dock_column.set_margin_bottom(18);
        let dock_clamp = adw::Clamp::new();
        dock_clamp.set_maximum_size(728);
        dock_clamp.set_tightening_threshold(728);
        dock_clamp.set_child(Some(&dock_column));
        conversation.append(&dock_clamp);
        let browser = BrowserView::new(app, bot);
        browser.root.set_visible(false);
        let paned = gtk::Paned::new(gtk::Orientation::Vertical);
        paned.add_css_class("browser-split");
        paned.set_vexpand(true);
        paned.set_start_child(Some(&browser.root));
        paned.set_end_child(Some(&conversation));
        paned.set_shrink_start_child(false);
        paned.set_shrink_end_child(false);
        root.append(&paned);

        let page = Rc::new_cyclic(|weak: &std::rc::Weak<ChatPage>| {
            let (changed, stepped, closed) = (weak.clone(), weak.clone(), weak.clone());
            let search_field = SearchField::new(
                move |needle| {
                    if let Some(page) = changed.upgrade() {
                        let mut search = page.search.borrow_mut();
                        search.needle = needle;
                        // A search starts at the newest match.
                        search.at = 0;
                        drop(search);
                        page.mark_matches(true);
                    }
                },
                move |step| {
                    if let Some(page) = stepped.upgrade() {
                        page.step(step);
                    }
                },
                move || {
                    if let Some(page) = closed.upgrade() {
                        page.end_find();
                    }
                },
            );
            search_field.root.set_visible(false);
            overlay.add_overlay(&search_field.root);
            Self {
                root,
                bot: bot.clone(),
                name,
                detail,
                call_button: call_button.clone(),
                watch_button: watch_button.clone(),
                paned,
                browser,
                scroller: scroller.clone(),
                failure,
                entries,
                approvals,
                approvals_drawn: Cell::new(0),
                busy,
                empty,
                dock,
                composer,
                mode,
                mode_drawn: Cell::new(0),
                call_bar: RefCell::new(None),
                send_error,
                drawn: RefCell::new(Vec::new()),
                at_bottom: Cell::new(true),
                seen: Cell::new(0),
                app: Rc::downgrade(app),
                search: RefCell::new(Search::default()),
                search_field,
            }
        });

        // Following the end: within a line or two of it counts as at it.
        let adjustment = scroller.vadjustment();
        let weak = Rc::downgrade(&page);
        adjustment.connect_value_changed(move |adjustment| {
            if let Some(page) = weak.upgrade() {
                let end = adjustment.upper() - adjustment.page_size();
                page.at_bottom.set(adjustment.value() >= end - 48.0);
                page.report_seen();
            }
        });
        let weak = Rc::downgrade(&page);
        adjustment.connect_upper_notify(move |adjustment| {
            if let Some(page) = weak.upgrade()
                && page.at_bottom.get()
            {
                adjustment.set_value(adjustment.upper() - adjustment.page_size());
                // The upper bound moves while the viewport lays out what
                // grew, and a value set then is not where it puts its child
                // until it lays it out again, which it must be asked to do
                // once this layout is over: a long conversation opened
                // showed its start with the scroll bar at its end.
                if let Some(viewport) = page.scroller.child() {
                    glib::idle_add_local_once(move || viewport.queue_allocate());
                }
            }
        });

        let weak = Rc::downgrade(app);
        let wanted = bot.clone();
        call_button.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            let on_call = app
                .state
                .borrow()
                .call
                .as_ref()
                .is_some_and(|c| c.bot == wanted && c.is_up());
            if on_call {
                app.end_call()
            } else {
                app.start_call(wanted.clone())
            }
        });
        let weak = Rc::downgrade(app);
        let wanted = bot.clone();
        watch_button.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            let watching = app
                .state
                .borrow()
                .browser
                .as_ref()
                .is_some_and(|w| w.bot == wanted);
            if watching {
                browser::leave(&app);
            } else {
                browser::watch(&app, &wanted);
            }
        });
        let weak = Rc::downgrade(app);
        let to = bot.clone();
        let page_weak = Rc::downgrade(&page);
        page.composer.on_send(move |text| {
            let (Some(app), Some(page)) = (weak.upgrade(), page_weak.upgrade()) else {
                return;
            };
            page.at_bottom.set(true);
            let (said, back) = (text.clone(), page_weak.clone());
            // The hub takes a message even while the bot is busy and queues it.
            app.call(
                &to.machine,
                Command::Say {
                    bot: to.bot.clone(),
                    text,
                },
                move |_, answer| {
                    let Some(page) = back.upgrade() else { return };
                    match answer {
                        Ok(_) => page.send_error.set_visible(false),
                        Err(why) => {
                            // Give the words back rather than lose them.
                            if page.composer.draft().is_empty() {
                                page.composer.set_draft(&said);
                            }
                            page.send_error.set_text(&why);
                            page.send_error.set_visible(true);
                        }
                    }
                },
            );
        });
        let weak = Rc::downgrade(app);
        let to = bot.clone();
        page.composer.on_stop(move || {
            if let Some(app) = weak.upgrade() {
                app.stop_bot(&to);
            }
        });
        // `+` offers a call.
        let weak = Rc::downgrade(app);
        let to = bot.clone();
        page.composer.more.item("Call", false, move || {
            if let Some(app) = weak.upgrade() {
                app.start_call(to.clone());
            }
        });

        // Again whenever the page is built for the bot; reconnects reload
        // through the app.
        app.load_history(&bot.machine, &bot.bot);
        page.update(app);
        page.composer.focus();
        page
    }

    pub fn update(&self, app: &Rc<App>) {
        let state = app.state.borrow();
        let Some(machine) = state.machine(&self.bot.machine) else {
            return;
        };
        let Some(bot) = machine.bot(&self.bot.bot) else {
            return;
        };
        self.name.set_text(&bot.title);
        self.detail.set_text(&crate::assistant::next_by_itself(bot));
        let call = state.call.as_ref().filter(|c| c.bot == self.bot);
        let on_call = call.is_some_and(|c| c.is_up());
        self.call_button
            .set_sensitive(machine.control && machine.connected());
        if on_call {
            self.call_button.add_css_class("on");
            self.call_button.set_tooltip_text(Some("End call"));
        } else {
            self.call_button.remove_css_class("on");
            self.call_button.set_tooltip_text(Some("Call"));
        }
        let watching = state.browser.as_ref().is_some_and(|w| w.bot == self.bot);
        self.watch_button.set_visible(bot.browser || watching);
        let says = if watching {
            self.watch_button.add_css_class("on");
            "Stop watching the browser"
        } else {
            self.watch_button.remove_css_class("on");
            "Watch the browser"
        };
        self.watch_button.set_tooltip_text(Some(says));
        widgets::name(&self.watch_button, says);

        let empty_chat = machine.chats.get(&self.bot.bot);
        let messages: &[ChatMessage] = empty_chat.map_or(&[], |c| &c.messages);
        let approvals: Vec<_> = machine
            .approvals
            .iter()
            .filter(|a| a.bot.as_deref() == Some(&bot.name))
            .collect();
        let loaded = empty_chat.is_some_and(|c| c.loaded);
        let failure = empty_chat.and_then(|c| c.failure.clone());
        let nothing = loaded && messages.is_empty() && approvals.is_empty() && failure.is_none();
        self.empty.set_visible(nothing);
        self.scroller.set_visible(!nothing);
        if nothing && let Some(line) = self.empty.first_child().and_downcast::<gtk::Label>() {
            line.set_text(&format!("Say something to {}", bot.title));
        }
        self.failure.set_visible(failure.is_some());
        self.failure.set_text(failure.as_deref().unwrap_or(""));

        self.draw_entries(app, machine, messages);

        let signature = hash(&(
            approvals
                .iter()
                .map(|a| (a.id, &a.title, &a.detail))
                .collect::<Vec<_>>(),
            machine.control,
            approvals
                .iter()
                .map(|a| state.deciding.contains(&(machine.id.clone(), a.id)))
                .collect::<Vec<_>>(),
            bot.browser,
            watching,
        ));
        if self.approvals_drawn.replace(signature) != signature {
            widgets::clear(&self.approvals);
            for (index, approval) in approvals.iter().enumerate() {
                self.approvals.append(&approval_card(
                    app,
                    &state,
                    machine,
                    approval,
                    index == 0,
                    false,
                ));
            }
        }
        // Before the first word or step of a turn there is nothing else to
        // show that the bot is at it.
        self.busy
            .set_visible(bot.busy && messages.iter().all(|m| m.done));

        // The dock: a call's bar in the composer's place while it lasts.
        let title = bot.title.clone();
        self.composer.set_placeholder(&if machine.control {
            format!("Message {title}")
        } else {
            "This device is paired read-only".to_owned()
        });
        self.composer.set_enabled(machine.control);
        self.composer.set_can_stop(bot.busy && machine.control);
        self.composer
            .more
            .button
            .set_visible(machine.control && machine.connected());
        self.draw_mode(app, machine.control, bot);
        let live = call.filter(|c| c.is_up());
        let ended = call.and_then(|c| match &c.phase {
            Phase::Ended(why) => Some(why.clone()),
            _ => None,
        });
        let mut call_bar = self.call_bar.borrow_mut();
        match live {
            Some(call) => {
                if call_bar.is_none() {
                    widgets::clear(&self.dock);
                    let bar = CallBar::new(app, &title);
                    let widget: gtk::Widget = bar.root.clone().upcast();
                    self.dock.append(&widget);
                    *call_bar = Some((bar, widget));
                }
                let (bar, _) = call_bar.as_ref().expect("made above");
                bar.update(app, call);
            }
            None => {
                if call_bar.take().is_some() || self.dock.first_child().is_none() || ended.is_some()
                {
                    widgets::clear(&self.dock);
                    // What the hub also wrote into the conversation is shown
                    // there, with what can be done about it.
                    if let Some(why) = ended
                        && !messages
                            .iter()
                            .any(|m| m.problem.as_ref().is_some_and(|p| p.voice) && m.text == why)
                    {
                        let line = widgets::hbox(8);
                        let error = widgets::error_line(&why);
                        error.set_hexpand(true);
                        line.append(&error);
                        let close = widgets::small_pill("Close", Pill::Normal);
                        let weak = Rc::downgrade(app);
                        close.connect_clicked(move |_| {
                            if let Some(app) = weak.upgrade() {
                                app.end_call();
                            }
                        });
                        line.append(&close);
                        self.dock.append(&line);
                    }
                    self.dock.append(&self.composer.root);
                }
            }
        }
        drop(call_bar);
        drop(state);
        self.update_browser(app);
    }

    /// The permission switch: only the modes in which the bot's harness
    /// still asks before it acts, and only where there are two (the hub
    /// offers no others). Absent otherwise, with nothing in its place.
    fn draw_mode(&self, app: &Rc<App>, control: bool, bot: &mphant_protocol::Bot) {
        let shown = control && bot.modes.len() > 1;
        self.mode.button.set_visible(shown);
        let drawn = hash(&(shown, &bot.modes, &bot.mode));
        if !shown || self.mode_drawn.replace(drawn) == drawn {
            return;
        }
        let current = bot
            .modes
            .iter()
            .find(|m| Some(&m.id) == bot.mode.as_ref())
            .unwrap_or(&bot.modes[0]);
        self.mode.set_title(&current.name);
        self.mode.clear();
        self.mode
            .header(&format!("Modes in which {} asks before acting", bot.title));
        for mode in &bot.modes {
            let weak = Rc::downgrade(app);
            let (to, id) = (self.bot.clone(), mode.id.clone());
            let error = self.send_error.clone();
            self.mode.item(&mode.name, mode.id == current.id, move || {
                let Some(app) = weak.upgrade() else { return };
                let error = error.clone();
                app.call(
                    &to.machine,
                    Command::SetBotMode {
                        bot: to.bot.clone(),
                        mode: id.clone(),
                    },
                    move |_, answer| match answer {
                        Ok(_) => error.set_visible(false),
                        Err(why) => {
                            error.set_text(&why);
                            error.set_visible(true);
                        }
                    },
                );
            });
        }
    }

    /// Draws the bot's browser while it is watched; true when it is.
    pub fn update_browser(&self, app: &Rc<App>) -> bool {
        let state = app.state.borrow();
        let Some(watch) = state.browser.as_ref().filter(|w| w.bot == self.bot) else {
            if self.browser.root.is_visible() {
                self.browser.root.set_visible(false);
                self.browser.reset();
            }
            return false;
        };
        let machine = state.machine(&self.bot.machine);
        let control = machine.is_some_and(|m| m.control);
        let connected = machine.is_some_and(Machine::connected);
        if !self.browser.root.is_visible() {
            self.browser.root.set_visible(true);
            // Half the pane, with the conversation under it.
            let height = self.paned.height();
            self.paned
                .set_position(if height > 0 { height / 2 } else { 360 });
        }
        self.browser.update(app, watch, control, connected);
        true
    }

    /// The conversation is seen down to its last message while it is on
    /// screen at its end with the window in front (#33).
    pub fn report_seen(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let last = {
            let state = app.state.borrow();
            if state.settings.is_some() {
                return;
            }
            state
                .machine(&self.bot.machine)
                .and_then(|m| m.chats.get(&self.bot.bot))
                .and_then(|c| c.messages.last())
                .map(|m| m.seq)
        };
        let Some(last) = last else { return };
        if !self.at_bottom.get() || !app.window.is_active() || last <= self.seen.get() {
            return;
        }
        self.seen.set(last);
        app.seen(&self.bot, last);
    }

    fn draw_entries(&self, app: &Rc<App>, machine: &Machine, messages: &[ChatMessage]) {
        let bot = machine.bot(&self.bot.bot).expect("checked by the caller");
        let chat = machine.chats.get(&self.bot.bot);
        let entries = grouping(messages, bot.busy);
        let mut drawn = self.drawn.borrow_mut();
        let mut changed = false;
        for (index, entry) in entries.iter().enumerate() {
            let signature = signature(entry, machine, bot.busy, chat.map(|c| &c.fixed));
            if drawn
                .get(index)
                .is_some_and(|d| d.first == entry.first() && d.signature == signature)
            {
                continue;
            }
            let (widget, labels) = draw(
                app,
                machine,
                bot,
                entry,
                chat.is_some_and(
                    |c| matches!(entry, Entry::Message(m) if c.fixed.contains(&m.seq)),
                ),
            );
            widget.set_tooltip_text(Some(&time_of(&entry.messages()[0])));
            let fresh = Drawn {
                first: entry.first(),
                signature,
                widget,
                labels,
            };
            if let Some(old) = drawn.get_mut(index) {
                self.entries
                    .insert_child_after(&fresh.widget, Some(&old.widget));
                self.entries.remove(&old.widget);
                *old = fresh;
            } else {
                self.entries.append(&fresh.widget);
                drawn.push(fresh);
            }
            changed = true;
        }
        while drawn.len() > entries.len() {
            let gone = drawn.pop().expect("longer");
            self.entries.remove(&gone.widget);
            changed = true;
        }
        drop(drawn);
        if changed && self.search.borrow().on {
            self.mark_matches(false);
        }
    }

    // MARK: - Search

    /// 0 opens the search; 1 and -1 go on towards older or newer matches.
    pub fn find(&self, step: i32) {
        if step == 0 || !self.search.borrow().on {
            self.search.borrow_mut().on = true;
            self.search_field.root.set_visible(true);
            self.search_field.entry.grab_focus();
            self.mark_matches(true);
        } else {
            self.step(step);
        }
    }

    fn end_find(&self) {
        *self.search.borrow_mut() = Search::default();
        self.search_field.entry.set_text("");
        self.search_field.root.set_visible(false);
        self.mark_matches(false);
        self.composer.focus();
    }

    fn step(&self, offset: i32) {
        let total = self.matches().len();
        if total == 0 {
            return;
        }
        let mut search = self.search.borrow_mut();
        let at = search.at.min(total - 1) as i32;
        search.at = (at + offset).rem_euclid(total as i32) as usize;
        drop(search);
        self.mark_matches(true);
    }

    /// Every place the words stand in the conversation, oldest first: the
    /// label, and the byte range in its text.
    fn matches(&self) -> Vec<(gtk::Label, (usize, usize))> {
        let search = self.search.borrow();
        if !search.on || search.needle.is_empty() {
            return Vec::new();
        }
        let drawn = self.drawn.borrow();
        let mut found = Vec::new();
        for label in drawn.iter().flat_map(|d| d.labels.iter()) {
            let text = label.text();
            for range in widgets::find_all(&text, &search.needle) {
                found.push((label.clone(), range));
            }
        }
        found
    }

    /// Marks every match on the pressed fill and the one the search is at
    /// in ink, as a primary button is drawn; `scroll` brings that one into
    /// view.
    fn mark_matches(&self, scroll: bool) {
        for label in self.drawn.borrow().iter().flat_map(|d| d.labels.iter()) {
            label.set_attributes(None);
        }
        let found = self.matches();
        let total = found.len();
        let at = self.search.borrow().at.min(total.saturating_sub(1));
        let current = (total > 0).then(|| total - 1 - at);
        self.search_field.show_count(total, current.map(|_| at));
        paint(&found, current);
        if scroll && let Some(index) = current {
            let label = found[index].0.clone();
            let scroller = self.scroller.clone();
            // Whoever searches is looking elsewhere than at the end.
            self.at_bottom.set(false);
            glib::idle_add_local_once(move || {
                if let Some(child) = scroller.child()
                    && let Some(point) =
                        label.compute_point(&child, &gtk::graphene::Point::new(0.0, 0.0))
                {
                    let adjustment = scroller.vadjustment();
                    adjustment
                        .set_value((point.y() as f64 - adjustment.page_size() / 3.0).max(0.0));
                }
            });
        }
    }
}

/// Marks every match on the pressed fill and the one at `current` in ink,
/// as a primary button is drawn.
pub(crate) fn paint(found: &[(gtk::Label, (usize, usize))], current: Option<usize>) {
    let dark = adw::StyleManager::default().is_dark();
    let (ink, fill) = if dark {
        ((0xf5f5, 0xf5f5, 0xf5f5), (0x3a3a, 0x3a3a, 0x3a3a))
    } else {
        ((0x0d0d, 0x0d0d, 0x0d0d), (0xe8e8, 0xe8e8, 0xe8e8))
    };
    let (paper,) = if dark {
        ((0, 0, 0),)
    } else {
        ((0xffff, 0xffff, 0xffff),)
    };
    let mut lists: Vec<(gtk::Label, pango::AttrList)> = Vec::new();
    for (index, (label, (start, end))) in found.iter().enumerate() {
        let list = match lists.iter().position(|(l, _)| l == label) {
            Some(i) => lists[i].1.clone(),
            None => {
                let list = pango::AttrList::new();
                lists.push((label.clone(), list.clone()));
                list
            }
        };
        let on = Some(index) == current;
        let (r, g, b) = if on { ink } else { fill };
        let mut background = pango::AttrColor::new_background(r, g, b);
        background.set_start_index(*start as u32);
        background.set_end_index(*end as u32);
        list.insert(background);
        if on {
            let mut foreground = pango::AttrColor::new_foreground(paper.0, paper.1, paper.2);
            foreground.set_start_index(*start as u32);
            foreground.set_end_index(*end as u32);
            list.insert(foreground);
        }
    }
    for (label, list) in &lists {
        label.set_attributes(Some(list));
    }
}

pub(crate) fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// What an entry is drawn from; a change draws it again.
fn signature(
    entry: &Entry,
    machine: &Machine,
    busy: bool,
    fixed: Option<&std::collections::HashSet<u64>>,
) -> u64 {
    let messages = entry.messages();
    let folded = matches!(entry, Entry::Folded { .. });
    let problem = messages.iter().any(|m| m.role == Role::Problem);
    hash(&(
        messages
            .iter()
            .map(|m| (m.seq, &m.text, m.done, m.failed))
            .collect::<Vec<_>>(),
        folded,
        problem && busy,
        problem && fixed.is_some_and(|f| messages.iter().any(|m| f.contains(&m.seq))),
        problem && machine.control,
        problem && machine.connected(),
    ))
}

pub(crate) fn time_of(message: &ChatMessage) -> String {
    glib::DateTime::from_unix_local(message.at)
        .and_then(|t| t.format("%e %b %Y, %H:%M"))
        .map(|t| t.trim().to_owned())
        .unwrap_or_default()
}

fn draw(
    app: &Rc<App>,
    machine: &Machine,
    bot: &mphant_protocol::Bot,
    entry: &Entry,
    fixed: bool,
) -> (gtk::Widget, Vec<gtk::Label>) {
    match entry {
        Entry::Message(message) if message.role == Role::Problem => {
            problem_line(app, machine, bot, message, fixed)
        }
        _ => draw_plain(entry),
    }
}

/// An entry drawn without what only a bot's chat offers: a problem is its
/// sentence alone.
pub(crate) fn draw_plain(entry: &Entry) -> (gtk::Widget, Vec<gtk::Label>) {
    match entry {
        Entry::Steps(steps) => {
            let (block, labels) = step_lines(steps);
            (block.upcast(), labels)
        }
        Entry::Folded {
            steps,
            summary,
            failed,
        } => {
            // `Worked · N steps · T ›`, opening in place to the steps; the
            // hairline under it moves under the last step.
            let block = widgets::vbox(0);
            block.add_css_class("folded");
            let fold = gtk::Button::with_label(&format!("{summary} ›"));
            fold.add_css_class("fold");
            fold.add_css_class("step");
            if *failed {
                fold.add_css_class("failed");
            }
            fold.set_halign(gtk::Align::Start);
            widgets::name(&fold, summary);
            fold.update_state(&[gtk::accessible::State::Expanded(Some(false))]);
            let (lines, labels) = step_lines(steps);
            lines.set_visible(false);
            lines.set_margin_bottom(6);
            let (shown, summary) = (lines.clone(), summary.clone());
            fold.connect_clicked(move |fold| {
                let open = !shown.is_visible();
                shown.set_visible(open);
                fold.set_label(&format!("{summary} {}", if open { "⌄" } else { "›" }));
                fold.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
            });
            block.append(&fold);
            block.append(&lines);
            (block.upcast(), labels)
        }
        Entry::Message(message) => match message.role {
            Role::User => {
                let (bubble, label) = bubble(&message.text);
                (bubble.upcast(), vec![label])
            }
            Role::Routine => {
                let block = widgets::vbox(4);
                let from = widgets::label("From a routine", &["detail"]);
                from.set_halign(gtk::Align::End);
                block.append(&from);
                let (bubble, label) = bubble(&message.text);
                block.append(&bubble);
                (block.upcast(), vec![label])
            }
            Role::Bot if message.text.is_empty() && !message.done => {
                (widgets::spinner().upcast(), Vec::new())
            }
            Role::Bot => {
                let block = widgets::vbox(8);
                let mut labels = Vec::new();
                for part in markdown::blocks(&message.text) {
                    let (widget, label) = markdown::render(&part);
                    block.append(&widget);
                    labels.extend(label);
                }
                if message.done {
                    // Copy, drawn only while the pointer is over the reply
                    // or it has the keyboard: the reply as Markdown.
                    block.add_css_class("reply");
                    let copy = widgets::icon_button("edit-copy-symbolic", "Copy");
                    copy.add_css_class("copy");
                    copy.set_halign(gtk::Align::Start);
                    let text = message.text.clone();
                    copy.connect_clicked(move |copy| copy.clipboard().set_text(&text));
                    block.append(&copy);
                }
                (block.upcast(), labels)
            }
            Role::Action if model::is_engine_change(message) => {
                let line = widgets::quiet_line(&message.text);
                (line.clone().upcast(), vec![line])
            }
            Role::Action => {
                let (line, label) = step_line(message);
                (line.upcast(), vec![label])
            }
            Role::Problem => {
                let line = widgets::error_line(&message.text);
                line.add_css_class("chat");
                (line.clone().upcast(), vec![line])
            }
        },
    }
}

/// Steps one per line.
fn step_lines(steps: &[ChatMessage]) -> (gtk::Box, Vec<gtk::Label>) {
    let block = widgets::vbox(0);
    let labels = steps
        .iter()
        .map(|step| {
            let (line, label) = step_line(step);
            block.append(&line);
            label
        })
        .collect();
    (block, labels)
}

/// Your message: a fill bubble at the right.
fn bubble(text: &str) -> (gtk::Box, gtk::Label) {
    let label = widgets::text(text, &["chat"]);
    label.set_max_width_chars(56);
    let bubble = widgets::hbox(0);
    bubble.add_css_class("bubble");
    bubble.append(&label);
    bubble.set_halign(gtk::Align::End);
    (bubble, label)
}

/// Something the bot did, on one line of secondary text. A spinner leads it
/// while it runs; it is red if it failed.
fn step_line(message: &ChatMessage) -> (gtk::Box, gtk::Label) {
    let line = widgets::hbox(8);
    if !message.done {
        line.append(&widgets::spinner());
    }
    let label = widgets::label(&message.text, &["step"]);
    if message.failed {
        label.add_css_class("failed");
    }
    label.set_ellipsize(pango::EllipsizeMode::End);
    label.set_selectable(true);
    label.set_focusable(false);
    line.append(&label);
    let state = if !message.done {
        "working"
    } else if message.failed {
        "failed"
    } else {
        ""
    };
    line.update_property(&[gtk::accessible::Property::Description(state)]);
    (line, label)
}

/// Why a bot could not answer: the hub's sentence and, under it, what can be
/// done about it from here. Trying again, when that can help; the one fix
/// the hub names, when this app can apply it; and the error itself.
fn problem_line(
    app: &Rc<App>,
    machine: &Machine,
    bot: &mphant_protocol::Bot,
    message: &ChatMessage,
    fixed: bool,
) -> (gtk::Widget, Vec<gtk::Label>) {
    let block = widgets::vbox(8);
    let sentence = widgets::error_line(&message.text);
    sentence.add_css_class("chat");
    block.append(&sentence);
    let Some(problem) = &message.problem else {
        return (block.upcast(), vec![sentence]);
    };
    let failure = widgets::error_line("");
    failure.set_visible(false);
    let actions = widgets::hbox(8);
    let usable = machine.control && machine.connected();
    let bot_ref = BotRef {
        machine: machine.id.clone(),
        bot: bot.name.clone(),
    };
    // A problem that ended a voice call left no message to answer again,
    // and the engine it is about is the voice model.
    if !problem.voice && (problem.retry || fixed) {
        let retry = widgets::small_pill("Try again", Pill::Normal);
        retry.set_tooltip_text(Some("Have the bot answer the same message again"));
        retry.set_sensitive(usable && !bot.busy);
        let (weak, to, seq, failed) = (
            Rc::downgrade(app),
            bot_ref.clone(),
            message.seq,
            failure.clone(),
        );
        retry.connect_clicked(move |button| {
            let Some(app) = weak.upgrade() else { return };
            button.set_sensitive(false);
            let failed = failed.clone();
            app.call(
                &to.machine,
                Command::Retry {
                    bot: to.bot.clone(),
                    problem: Some(seq),
                },
                move |_, answer| match answer {
                    Ok(ServerMessage::Retrying { .. }) | Ok(_) => failed.set_visible(false),
                    Err(why) => {
                        failed.set_text(&why);
                        failed.set_visible(true);
                    }
                },
            );
        });
        actions.append(&retry);
    }
    if problem.fix == Some(Fix::AddKey)
        && let Some(secret) = problem.secret.clone()
    {
        let add = widgets::small_pill("Add key", Pill::Normal);
        add.set_tooltip_text(Some("Store the key in the hub's vault"));
        add.set_sensitive(usable);
        let (weak, id, sentence_text) =
            (Rc::downgrade(app), machine.id.clone(), message.text.clone());
        let bot_name = bot.name.clone();
        add.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                sheets::add_key(&app, &id, &bot_name, &sentence_text, &secret);
            }
        });
        actions.append(&add);
    }
    if problem.fix == Some(Fix::ChangeEngine) {
        let change = widgets::small_pill("Change engine", Pill::Normal);
        change.set_tooltip_text(Some(if problem.voice {
            "Open the voice settings"
        } else {
            "Open the bot's settings"
        }));
        change.set_sensitive(usable);
        let (weak, to, voice) = (Rc::downgrade(app), bot_ref.clone(), problem.voice);
        change.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            if voice {
                app.show_voice_settings(&to.machine, false)
            } else {
                sheets::bot_sheet(&app, Some(to.clone()))
            }
        });
        actions.append(&change);
    }
    let details = widgets::small_pill("Details", Pill::Plain);
    details.set_tooltip_text(Some("Show the error as the hub recorded it"));
    let (weak, to, seq) = (Rc::downgrade(app), bot_ref, message.seq);
    details.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            sheets::problem_detail(&app, &to, seq);
        }
    });
    actions.append(&details);
    block.append(&actions);
    block.append(&failure);
    (block.upcast(), vec![sentence])
}

/// Something that waits for the user's decision: what would be done, who
/// asks, the exact input, and the two answers. `opens_chat` leads to the
/// asking bot's chat, for the inbox.
pub fn approval_card(
    app: &Rc<App>,
    state: &app::State,
    machine: &Machine,
    approval: &mphant_protocol::Approval,
    primary: bool,
    opens_chat: bool,
) -> gtk::Box {
    let card = widgets::card();
    let asker = state.asker(machine, approval);
    // In the bot's own chat its machine is already known.
    let asker = if opens_chat && state.machines.len() > 1 {
        format!("{asker} on {}", machine.name())
    } else {
        asker
    };
    card.append(&widgets::card_title(
        &approval.title,
        &format!("{asker} asks before it does this"),
    ));
    let from_browser = browser::is_browser_approval(&approval.title);
    match from_browser
        .then(|| browser::asked(&approval.detail))
        .flatten()
    {
        Some(asked) => card.append(&asked_well(&asked)),
        None if !approval.detail.is_empty() => card.append(&widgets::well(&approval.detail)),
        None => {}
    }
    let actions = widgets::hbox(8);
    if opens_chat && let Some(bot) = &approval.bot {
        let open = widgets::pill("Open chat", Pill::Plain);
        let (weak, to) = (
            Rc::downgrade(app),
            BotRef {
                machine: machine.id.clone(),
                bot: bot.clone(),
            },
        );
        open.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.select_bot(to.clone());
            }
        });
        actions.append(&open);
    }
    // The page the bot is on, while its browser is open.
    if let Some(bot) = approval.bot.as_ref().filter(|_| from_browser)
        && machine.bot(bot).is_some_and(|b| b.browser)
    {
        let to = BotRef {
            machine: machine.id.clone(),
            bot: bot.clone(),
        };
        let watching = state.browser.as_ref().is_some_and(|w| w.bot == to);
        if !watching {
            let watch = widgets::pill("Watch", Pill::Plain);
            widgets::name(&watch, "Watch the browser");
            let weak = Rc::downgrade(app);
            watch.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.select_bot(to.clone());
                    browser::watch(&app, &to);
                }
            });
            actions.append(&watch);
        }
    }
    if !machine.control {
        actions.append(&widgets::label(
            "This device is paired read-only",
            &["detail"],
        ));
    }
    actions.append(&widgets::spacer());
    let deciding = state.deciding.contains(&(machine.id.clone(), approval.id));
    for (text, allow) in [("Deny", false), ("Allow", true)] {
        let button = widgets::pill(
            text,
            if allow && primary {
                Pill::Primary
            } else {
                Pill::Normal
            },
        );
        button.set_sensitive(machine.control && !deciding);
        let (weak, id, approval_id) = (Rc::downgrade(app), machine.id.clone(), approval.id);
        button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.decide(&id, approval_id, allow);
            }
        });
        actions.append(&button);
    }
    card.append(&actions);
    widgets::name(&card, &format!("Approval: {}", approval.title));
    card
}

/// What a browser approval is about, laid out: the page, the element acted
/// on, and below them what the form holds, each named.
fn asked_well(asked: &browser::Asked) -> gtk::Grid {
    let grid = gtk::Grid::new();
    grid.add_css_class("well");
    grid.set_column_spacing(16);
    grid.set_row_spacing(4);
    let mut rows: Vec<(&str, &str, bool)> = vec![("Page", &asked.page, false)];
    if let Some(element) = &asked.element {
        rows.push(("Element", element, false));
    }
    for (index, (label, value)) in asked.fields.iter().enumerate() {
        rows.push((label, value, index == 0));
    }
    for (row, (name, value, first_field)) in rows.into_iter().enumerate() {
        let name = widgets::label(name, &["detail"]);
        name.set_valign(gtk::Align::Start);
        let value = widgets::text(value, &["mono"]);
        value.set_hexpand(true);
        if first_field {
            name.set_margin_top(8);
            value.set_margin_top(8);
        }
        grid.attach(&name, 0, row as i32, 1, 1);
        grid.attach(&value, 1, row as i32, 1, 1);
    }
    grid
}
