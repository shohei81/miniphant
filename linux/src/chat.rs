//! One bot: its header, and its conversation in one centred column — what
//! was said, what the bot did, what waits for the user's decision — with
//! the composer at the bottom, or the bar of a call in its place. While
//! the bot's browser is watched, it stands above the conversation.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use mphant_protocol::{ChatMessage, Command};

use crate::app::{self, App};
use crate::approval::approval_card;
use crate::browser::{self, BrowserView};
use crate::call::{CallBar, Phase};
use crate::conversation::{Entry, draw, grouping, hash, paint, signature, time_of};
use crate::model::{BotRef, Machine};
use crate::widgets::{self, Pill, SearchField};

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
    /// What the hub warned about the bot, with a button that dismisses it.
    warning: gtk::Box,
    warning_text: gtk::Label,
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
        let warning_text = widgets::text("", &["body"]);
        warning_text.set_hexpand(true);
        let dismiss = widgets::small_pill("Close", Pill::Normal);
        dismiss.set_valign(gtk::Align::Center);
        let warning = widgets::hbox(12);
        warning.add_css_class("bot-warning");
        warning.set_margin_start(16);
        warning.set_margin_end(16);
        warning.set_margin_top(8);
        warning.set_margin_bottom(8);
        warning.append(&warning_text);
        warning.append(&dismiss);
        warning.set_visible(false);
        root.append(&warning);
        let (weak, dismissed) = (Rc::downgrade(app), bot.clone());
        dismiss.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            if let Some(m) = app.state.borrow_mut().machine_mut(&dismissed.machine) {
                m.chat(&dismissed.bot).warning = None;
            }
            app.pane_changed();
        });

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
        column.set_margin_bottom(14);
        column.append(&failure);
        column.append(&entries);
        column.append(&approvals);
        column.append(&busy);
        let clamp = widgets::reading_clamp(&column, 0);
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
        dock_column.set_margin_bottom(18);
        let dock_clamp = widgets::reading_clamp(&dock_column, 32);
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
                warning,
                warning_text,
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
        self.detail
            .set_text(&crate::model::bot_detail(bot, &machine.name()));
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
        let warning = empty_chat.and_then(|c| c.warning.as_deref());
        self.warning.set_visible(warning.is_some());
        self.warning_text.set_text(warning.unwrap_or(""));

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
