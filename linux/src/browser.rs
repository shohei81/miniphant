//! A bot's browser on this device (#44): its pictures as the hub sends them,
//! taking it over with the pointer and the keyboard, handing it back, and
//! forgetting it. One browser is shown at a time, in its bot's chat above
//! the conversation.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gdk, glib};
use mphant_client::Client;
use mphant_protocol::{
    BrowserFrame, BrowserInput, Command, PointerAction, PointerButton, ServerMessage,
};
use tokio::sync::mpsc;

use crate::app::App;
use crate::model::BotRef;
use crate::widgets::{self, Pill};

/// The latest picture of the browser, ready to be drawn.
pub struct Frame {
    pub seq: u64,
    /// The size input is measured in.
    pub width: u32,
    pub height: u32,
    pub url: String,
    pub title: String,
    pub texture: gdk::Texture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Asked for; no picture yet.
    Opening,
    Showing,
    /// Not open on the hub: closed after a quiet while, forgotten, or the
    /// connection was lost. Watched again once the hub says it is open.
    Closed,
}

/// The browser on show, and whether this device has it.
pub struct Watch {
    pub bot: BotRef,
    pub phase: Phase,
    pub frame: Option<Frame>,
    /// This device took it over.
    pub held: bool,
    /// A take-over on its way.
    pub asking: bool,
    pub error: Option<String>,
    /// Where the user's input goes, in order, while held. Dropping it hands
    /// the browser back once what was put is in.
    input: Option<mpsc::UnboundedSender<BrowserInput>>,
}

impl Watch {
    fn new(bot: &BotRef, phase: Phase) -> Self {
        Self {
            bot: bot.clone(),
            phase,
            frame: None,
            held: false,
            asking: false,
            error: None,
            input: None,
        }
    }

    fn let_go(&mut self) {
        self.held = false;
        self.input = None;
    }
}

fn is_open(app: &App, bot: &BotRef) -> bool {
    app.state
        .borrow()
        .machine(&bot.machine)
        .and_then(|m| m.bot(&bot.bot))
        .is_some_and(|b| b.browser)
}

/// Shows the bot's browser in its chat.
pub fn watch(app: &Rc<App>, bot: &BotRef) {
    let watched = app.state.borrow().browser.as_ref().map(|w| w.bot.clone());
    if watched.as_ref().is_some_and(|w| w != bot) {
        leave(app);
    }
    {
        let mut state = app.state.borrow_mut();
        match state.browser.as_mut() {
            Some(watch) if watch.phase != Phase::Closed => return,
            Some(watch) => {
                watch.phase = Phase::Opening;
                watch.error = None;
            }
            None => state.browser = Some(Watch::new(bot, Phase::Opening)),
        }
    }
    ask_frames(app, bot);
    app.pane_changed();
}

fn ask_frames(app: &Rc<App>, bot: &BotRef) {
    let wanted = bot.clone();
    let command = Command::WatchBrowser {
        bot: bot.bot.clone(),
    };
    app.call(&bot.machine, command, move |app, answer| {
        let Err(why) = answer else { return };
        let mut state = app.state.borrow_mut();
        let Some(watch) = state.browser.as_mut().filter(|w| w.bot == wanted) else {
            return;
        };
        if watch.phase == Phase::Opening {
            watch.phase = Phase::Closed;
        }
        watch.error = Some(why);
        drop(state);
        app.pane_changed();
    });
}

/// Stops showing the browser, handing it back if this device has it.
pub fn leave(app: &Rc<App>) {
    let Some(watch) = app.state.borrow_mut().browser.take() else {
        return;
    };
    // Dropping the watch drops its input, which hands the browser back.
    let bot = watch.bot.clone();
    drop(watch);
    let command = Command::LeaveBrowser { bot: bot.bot };
    app.call(&bot.machine, command, |_, _| {});
    app.pane_changed();
}

/// Takes the bot's browser over, opening it if it is closed, and shows it.
/// Also how the user signs in to a site for the bot.
pub fn take_over(app: &Rc<App>, bot: &BotRef) {
    let watched = app.state.borrow().browser.as_ref().map(|w| w.bot.clone());
    if watched.as_ref().is_some_and(|w| w != bot) {
        leave(app);
    }
    if watched.as_ref() != Some(bot) {
        // Its pictures are asked for once it is open.
        let open = is_open(app, bot);
        let phase = if open { Phase::Opening } else { Phase::Closed };
        app.state.borrow_mut().browser = Some(Watch::new(bot, phase));
        if open {
            ask_frames(app, bot);
        }
    }
    {
        let mut state = app.state.borrow_mut();
        let Some(watch) = state.browser.as_mut() else {
            return;
        };
        if watch.held || watch.asking {
            return;
        }
        watch.asking = true;
        watch.error = None;
        if watch.phase == Phase::Closed {
            watch.phase = Phase::Opening;
        }
    }
    app.pane_changed();
    let wanted = bot.clone();
    let command = Command::TakeOver {
        bot: bot.bot.clone(),
    };
    app.call(&bot.machine, command, move |app, answer| {
        let client = app
            .state
            .borrow()
            .machine(&wanted.machine)
            .and_then(|m| m.client.clone());
        let mut state = app.state.borrow_mut();
        let Some(watch) = state.browser.as_mut().filter(|w| w.bot == wanted) else {
            drop(state);
            // The view was closed meanwhile: the bot goes on.
            if answer.is_ok() {
                let command = Command::HandBack { bot: wanted.bot };
                app.call(&wanted.machine, command, |_, _| {});
            }
            return;
        };
        watch.asking = false;
        let mut watch_again = false;
        match (answer, client) {
            (Ok(_), Some(client)) => {
                watch.held = true;
                watch.input = Some(pump(app, client, &wanted));
                // Taking over opens a closed browser.
                watch_again = watch.phase != Phase::Showing;
                if watch_again {
                    watch.phase = Phase::Opening;
                }
            }
            (Ok(_), None) => {}
            (Err(why), _) => {
                watch.error = Some(why);
                if watch.frame.is_none() && !watch.held {
                    watch.phase = Phase::Closed;
                }
            }
        }
        drop(state);
        if watch_again {
            ask_frames(app, &wanted);
        }
        app.pane_changed();
    });
}

/// Gives the browser back to the bot once what the user put in is in.
pub fn hand_back(app: &Rc<App>) {
    if let Some(watch) = app.state.borrow_mut().browser.as_mut() {
        watch.let_go();
    }
    app.pane_changed();
}

/// Puts what the user did into the browser they took over.
fn put(app: &App, input: BrowserInput) {
    if let Some(sender) = app
        .state
        .borrow()
        .browser
        .as_ref()
        .and_then(|w| w.input.as_ref())
    {
        let _ = sender.send(input);
    }
}

/// Sends the user's input one command at a time, in order, merging what
/// piled up meanwhile, and hands the browser back once its sender is gone.
/// A refusal ends the hold: the user is told and may take it over again.
fn pump(app: &Rc<App>, client: Arc<Client>, bot: &BotRef) -> mpsc::UnboundedSender<BrowserInput> {
    let (sender, mut inputs) = mpsc::unbounded_channel::<BrowserInput>();
    let (failed, failure) = async_channel::bounded::<String>(1);
    let name = bot.bot.clone();
    app.rt.spawn(async move {
        let mut batch = Vec::new();
        'put: while let Some(first) = inputs.recv().await {
            batch.push(first);
            while let Ok(more) = inputs.try_recv() {
                batch.push(more);
            }
            for input in coalesce(std::mem::take(&mut batch)) {
                let command = Command::BrowserInput {
                    bot: name.clone(),
                    input,
                };
                let why = match client.call(command).await {
                    Ok(ServerMessage::Failed { message, .. }) => message,
                    Ok(_) => continue,
                    Err(e) => e.to_string(),
                };
                let _ = failed.send(why).await;
                break 'put;
            }
        }
        let _ = client.call(Command::HandBack { bot: name }).await;
    });
    let (weak, wanted) = (Rc::downgrade(app), bot.clone());
    glib::spawn_future_local(async move {
        let Ok(why) = failure.recv().await else {
            return;
        };
        let Some(app) = weak.upgrade() else { return };
        if let Some(watch) = app
            .state
            .borrow_mut()
            .browser
            .as_mut()
            .filter(|w| w.bot == wanted && w.held)
        {
            watch.let_go();
            watch.error = Some(crate::hub::sentence(&why));
        }
        app.pane_changed();
    });
    sender
}

/// What piled up while the last input was on its way, with what can be one
/// command made one: moves to the last, scrolls added up, text joined.
pub fn coalesce(inputs: Vec<BrowserInput>) -> Vec<BrowserInput> {
    let mut merged: Vec<BrowserInput> = Vec::with_capacity(inputs.len());
    for input in inputs {
        match (merged.last_mut(), input) {
            (
                Some(BrowserInput::Pointer {
                    action: PointerAction::Move,
                    x,
                    y,
                    button,
                    ..
                }),
                BrowserInput::Pointer {
                    action: PointerAction::Move,
                    x: to_x,
                    y: to_y,
                    button: with,
                    ..
                },
            ) if *button == with => {
                (*x, *y) = (to_x, to_y);
            }
            (
                Some(BrowserInput::Wheel { x, y, dx, dy }),
                BrowserInput::Wheel {
                    x: at_x,
                    y: at_y,
                    dx: more_x,
                    dy: more_y,
                },
            ) => {
                (*x, *y) = (at_x, at_y);
                *dx += more_x;
                *dy += more_y;
            }
            (Some(BrowserInput::Text { text }), BrowserInput::Text { text: more }) => {
                text.push_str(&more);
            }
            (_, input) => merged.push(input),
        }
    }
    merged
}

/// A picture of a browser this device watches arrived.
pub fn frame(app: &Rc<App>, machine: &str, frame: BrowserFrame, texture: Option<gdk::Texture>) {
    let bot = BotRef {
        machine: machine.to_owned(),
        bot: frame.bot.clone(),
    };
    let ours = {
        let mut state = app.state.borrow_mut();
        let watch = state.browser.as_mut().filter(|w| w.bot == bot);
        match (watch, texture) {
            (Some(watch), Some(texture)) => {
                watch.phase = Phase::Showing;
                watch.frame = Some(Frame {
                    seq: frame.seq,
                    width: frame.width,
                    height: frame.height,
                    url: frame.url,
                    title: frame.title,
                    texture,
                });
                true
            }
            _ => false,
        }
    };
    // A picture that cannot be drawn, or one that came after leaving, is
    // passed over so the next can come.
    if !ours || !app.show_browser_frame() {
        seen(app, &bot, frame.seq);
    }
}

/// The picture `seq` is on screen; the next may come.
pub fn seen(app: &Rc<App>, bot: &BotRef, seq: u64) {
    let command = Command::FrameSeen {
        bot: bot.bot.clone(),
        seq,
    };
    app.call(&bot.machine, command, |_, _| {});
}

/// No more pictures come from a bot's browser: it closed, or the
/// connection was lost.
pub fn closed(app: &Rc<App>, machine: &str, bot: &str) {
    let mut state = app.state.borrow_mut();
    let Some(watch) = state
        .browser
        .as_mut()
        .filter(|w| w.bot.machine == machine && w.bot.bot == bot)
    else {
        return;
    };
    watch.phase = Phase::Closed;
    watch.frame = None;
    watch.let_go();
    drop(state);
    app.pane_changed();
}

/// The hub's list of bots changed: a closed browser that is open again is
/// watched again, and a removed bot's is left.
pub fn bots_changed(app: &Rc<App>, machine: &str) {
    let (bot, again, gone) = {
        let state = app.state.borrow();
        let Some(watch) = state.browser.as_ref().filter(|w| w.bot.machine == machine) else {
            return;
        };
        let found = state.machine(machine).and_then(|m| m.bot(&watch.bot.bot));
        (
            watch.bot.clone(),
            found.is_some_and(|b| b.browser) && watch.phase == Phase::Closed && !watch.asking,
            found.is_none(),
        )
    };
    if gone {
        leave(app);
    } else if again {
        if let Some(watch) = app.state.borrow_mut().browser.as_mut() {
            watch.phase = Phase::Opening;
            watch.error = None;
        }
        ask_frames(app, &bot);
    }
}

/// Whether an approval is one the bot's browser waits on.
pub fn is_browser_approval(title: &str) -> bool {
    title.starts_with("browser: ")
}

/// What a browser approval asks about, as the hub words its detail: the
/// page, the element acted on, and what the form holds.
#[derive(Debug, PartialEq, Eq)]
pub struct Asked {
    pub page: String,
    pub element: Option<String>,
    pub fields: Vec<(String, String)>,
}

pub fn asked(detail: &str) -> Option<Asked> {
    let mut lines = detail.lines();
    let page = lines.next()?.strip_prefix("Page: ")?.to_owned();
    let mut asked = Asked {
        page,
        element: None,
        fields: Vec::new(),
    };
    let mut in_form = false;
    for line in lines {
        if in_form {
            match line.strip_prefix("  ").and_then(|l| l.split_once(": ")) {
                Some((label, value)) => asked.fields.push((label.to_owned(), value.to_owned())),
                // A value that went on over several lines.
                None => match asked.fields.last_mut() {
                    Some((_, value)) => {
                        value.push('\n');
                        value.push_str(line);
                    }
                    None => return None,
                },
            }
        } else if let Some(element) = line.strip_prefix("Element: ") {
            asked.element = Some(element.to_owned());
        } else if line == "Form:" {
            in_form = true;
        } else {
            return None;
        }
    }
    Some(asked)
}

/// An address as typed, made one the browser may open: `https://` when
/// it names no scheme; `None` for any scheme but http and https.
pub fn address(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let lower = typed.to_lowercase();
    if typed.is_empty() || typed.contains(char::is_whitespace) {
        None
    } else if lower.starts_with("https://") || lower.starts_with("http://") {
        Some(typed.to_owned())
    } else if typed.contains("://") || lower.starts_with("javascript:") {
        None
    } else {
        Some(format!("https://{typed}"))
    }
}

/// Where a point of the view falls on a picture of `frame` pixels drawn in
/// it as large as fits, centred. Outside the picture: `None`, or with
/// `clamp` its nearest edge, for a drag that left it.
pub fn to_frame(
    view: (f64, f64),
    frame: (u32, u32),
    at: (f64, f64),
    clamp: bool,
) -> Option<(i32, i32)> {
    let (fw, fh) = (f64::from(frame.0), f64::from(frame.1));
    if view.0 <= 0.0 || view.1 <= 0.0 || fw <= 0.0 || fh <= 0.0 {
        return None;
    }
    let scale = (view.0 / fw).min(view.1 / fh);
    let x = (at.0 - (view.0 - fw * scale) / 2.0) / scale;
    let y = (at.1 - (view.1 - fh * scale) / 2.0) / scale;
    if clamp {
        Some((x.clamp(0.0, fw - 1.0) as i32, y.clamp(0.0, fh - 1.0) as i32))
    } else if (0.0..fw).contains(&x) && (0.0..fh).contains(&y) {
        Some((x as i32, y as i32))
    } else {
        None
    }
}

/// The keys the hub can press, as the web names them.
const KEYS: &[(gdk::Key, &str)] = &[
    (gdk::Key::Return, "Enter"),
    (gdk::Key::KP_Enter, "Enter"),
    (gdk::Key::ISO_Enter, "Enter"),
    (gdk::Key::BackSpace, "Backspace"),
    (gdk::Key::Tab, "Tab"),
    (gdk::Key::KP_Tab, "Tab"),
    (gdk::Key::Escape, "Escape"),
    (gdk::Key::Delete, "Delete"),
    (gdk::Key::KP_Delete, "Delete"),
    (gdk::Key::Left, "ArrowLeft"),
    (gdk::Key::KP_Left, "ArrowLeft"),
    (gdk::Key::Right, "ArrowRight"),
    (gdk::Key::KP_Right, "ArrowRight"),
    (gdk::Key::Up, "ArrowUp"),
    (gdk::Key::KP_Up, "ArrowUp"),
    (gdk::Key::Down, "ArrowDown"),
    (gdk::Key::KP_Down, "ArrowDown"),
    (gdk::Key::Home, "Home"),
    (gdk::Key::KP_Home, "Home"),
    (gdk::Key::End, "End"),
    (gdk::Key::KP_End, "End"),
    (gdk::Key::Page_Up, "PageUp"),
    (gdk::Key::KP_Page_Up, "PageUp"),
    (gdk::Key::Page_Down, "PageDown"),
    (gdk::Key::KP_Page_Down, "PageDown"),
];

fn key_name(key: gdk::Key) -> Option<&'static str> {
    KEYS.iter().find(|(k, _)| *k == key).map(|(_, name)| *name)
}

/// What the pointer did last, for drags and double clicks.
#[derive(Clone, Copy, Default)]
struct Pointer {
    /// Where it is, in the view.
    at: (f64, f64),
    /// The button held down.
    held: Option<PointerButton>,
    /// The last press: when, where, with what, and its count.
    pressed: Option<(Instant, (f64, f64), PointerButton, u32)>,
}

/// The browser in a bot's chat: what page it shows, the picture, and Take
/// over or Hand back. While taken over, the picture takes the pointer and
/// the keyboard, and an address field stands where the page's address is.
pub struct BrowserView {
    pub root: gtk::Box,
    bot: BotRef,
    title: gtk::Label,
    url: gtk::Label,
    top: gtk::Stack,
    address: gtk::Entry,
    take: gtk::Button,
    stage: gtk::Stack,
    picture: gtk::Picture,
    note_spinner: gtk::Spinner,
    note_text: gtk::Label,
    error: gtk::Label,
    /// The picture drawn, and the size input is measured in.
    shown: Cell<Option<(u64, u32, u32)>>,
    held: Cell<bool>,
    pointer: Cell<Pointer>,
    app: Weak<App>,
}

impl BrowserView {
    pub fn new(app: &Rc<App>, bot: &BotRef) -> Rc<Self> {
        let root = widgets::vbox(0);
        root.add_css_class("browser");

        let bar = widgets::hbox(12);
        bar.set_margin_start(24);
        bar.set_margin_end(24);
        bar.set_margin_top(8);
        bar.set_margin_bottom(8);
        let lines = widgets::vbox(0);
        lines.set_valign(gtk::Align::Center);
        let title = widgets::label("", &["name"]);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let url = widgets::label("", &["detail"]);
        url.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        url.set_selectable(true);
        url.set_focusable(false);
        lines.append(&title);
        lines.append(&url);
        let address = widgets::entry("Address");
        address.set_valign(gtk::Align::Center);
        address.set_input_purpose(gtk::InputPurpose::Url);
        address.update_property(&[gtk::accessible::Property::Label("Address")]);
        let top = gtk::Stack::new();
        top.set_hhomogeneous(true);
        top.set_vhomogeneous(true);
        top.set_hexpand(true);
        top.add_named(&lines, Some("page"));
        top.add_named(&address, Some("address"));
        bar.append(&top);
        let take = widgets::small_pill("Take over", Pill::Normal);
        bar.append(&take);
        root.append(&bar);

        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_can_shrink(true);
        picture.set_focusable(true);
        picture.set_vexpand(true);
        picture.set_hexpand(true);
        picture.update_property(&[gtk::accessible::Property::Label("The bot's browser")]);
        let note = widgets::vbox(0);
        note.set_valign(gtk::Align::Center);
        note.set_halign(gtk::Align::Center);
        let line = widgets::hbox(8);
        let note_spinner = widgets::spinner();
        let note_text = widgets::label("", &["detail"]);
        line.append(&note_spinner);
        line.append(&note_text);
        note.append(&line);
        let stage = gtk::Stack::new();
        stage.add_css_class("stage");
        stage.set_vexpand(true);
        stage.set_margin_start(24);
        stage.set_margin_end(24);
        stage.add_named(&picture, Some("picture"));
        stage.add_named(&note, Some("note"));
        root.append(&stage);

        let error = widgets::error_line("");
        error.set_margin_start(24);
        error.set_margin_end(24);
        error.set_margin_top(8);
        error.set_visible(false);
        root.append(&error);

        let view = Rc::new(Self {
            root,
            bot: bot.clone(),
            title,
            url,
            top,
            address,
            take,
            stage,
            picture,
            note_spinner,
            note_text,
            error,
            shown: Cell::new(None),
            held: Cell::new(false),
            pointer: Cell::new(Pointer::default()),
            app: Rc::downgrade(app),
        });
        view.connect(app);
        view
    }

    fn connect(self: &Rc<Self>, app: &Rc<App>) {
        let (weak, bot) = (Rc::downgrade(app), self.bot.clone());
        self.take.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            let held = app.state.borrow().browser.as_ref().is_some_and(|w| w.held);
            if held {
                hand_back(&app);
            } else {
                take_over(&app, &bot);
            }
        });

        let view = Rc::downgrade(self);
        self.address.connect_activate(move |entry| {
            let Some(view) = view.upgrade() else { return };
            let Some(app) = view.app.upgrade() else {
                return;
            };
            match address(&entry.text()) {
                Some(url) => {
                    view.error.set_visible(false);
                    put(&app, BrowserInput::Navigate { url });
                    view.picture.grab_focus();
                }
                None => {
                    view.error
                        .set_text("Only http and https addresses can be opened.");
                    view.error.set_visible(true);
                }
            }
        });

        // The pointer: presses, releases and moves as they come, so that a
        // drag selects and a double click counts.
        let pointer = gtk::EventControllerLegacy::new();
        let view = Rc::downgrade(self);
        pointer.connect_event(move |_, event| match view.upgrade() {
            Some(view) if view.held.get() => view.pointer_event(event),
            _ => glib::Propagation::Proceed,
        });
        self.picture.add_controller(pointer);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let view = Rc::downgrade(self);
        scroll.connect_scroll(move |controller, dx, dy| match view.upgrade() {
            Some(view) if view.held.get() => view.scroll(controller.unit(), dx, dy),
            _ => glib::Propagation::Proceed,
        });
        self.picture.add_controller(scroll);

        // The keyboard: text through the input method, so composed and
        // non-Latin text arrives whole; the keys it leaves by name.
        let im = gtk::IMMulticontext::new();
        im.set_client_widget(Some(&self.picture));
        let view = Rc::downgrade(self);
        im.connect_commit(move |_, text| {
            if let Some(view) = view.upgrade()
                && view.held.get()
                && let Some(app) = view.app.upgrade()
            {
                // A space by itself also presses what has the focus.
                put(
                    &app,
                    if text == " " {
                        BrowserInput::Key { key: " ".into() }
                    } else {
                        BrowserInput::Text { text: text.into() }
                    },
                );
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_im_context(Some(&im));
        let view = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let Some(view) = view.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if !view.held.get() {
                return glib::Propagation::Proceed;
            }
            view.key(key, modifiers)
        });
        self.picture.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        let (entered, left) = (im.clone(), im);
        focus.connect_enter(move |_| entered.focus_in());
        focus.connect_leave(move |_| left.focus_out());
        self.picture.add_controller(focus);
    }

    /// Where an event happened, in the picture's own coordinates.
    fn position_of(&self, event: &gdk::Event) -> Option<(f64, f64)> {
        let (x, y) = event.position()?;
        let native = self.picture.native()?;
        let (sx, sy) = native.surface_transform();
        let point = native.compute_point(
            &self.picture,
            &gtk::graphene::Point::new((x - sx) as f32, (y - sy) as f32),
        )?;
        Some((f64::from(point.x()), f64::from(point.y())))
    }

    fn in_frame(&self, at: (f64, f64), clamp: bool) -> Option<(i32, i32)> {
        let (_, width, height) = self.shown.get()?;
        let view = (
            f64::from(self.picture.width()),
            f64::from(self.picture.height()),
        );
        to_frame(view, (width, height), at, clamp)
    }

    fn pointer_event(&self, event: &gdk::Event) -> glib::Propagation {
        let Some(app) = self.app.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let kind = event.event_type();
        if !matches!(
            kind,
            gdk::EventType::ButtonPress
                | gdk::EventType::ButtonRelease
                | gdk::EventType::MotionNotify
        ) {
            return glib::Propagation::Proceed;
        }
        let Some(at) = self.position_of(event) else {
            return glib::Propagation::Proceed;
        };
        let mut pointer = self.pointer.get();
        pointer.at = at;
        let button_of =
            |event: &gdk::Event| match event.downcast_ref::<gdk::ButtonEvent>().map(|b| b.button())
            {
                Some(1) => Some(PointerButton::Left),
                Some(2) => Some(PointerButton::Middle),
                Some(3) => Some(PointerButton::Right),
                _ => None,
            };
        let input = match kind {
            gdk::EventType::ButtonPress => {
                self.picture.grab_focus();
                let (Some(button), Some((x, y))) = (button_of(event), self.in_frame(at, false))
                else {
                    self.pointer.set(pointer);
                    return glib::Propagation::Proceed;
                };
                let settings = gtk::Settings::default();
                let (time, distance) = settings.map_or((400, 5), |s| {
                    (s.gtk_double_click_time(), s.gtk_double_click_distance())
                });
                let now = Instant::now();
                let clicks = match pointer.pressed {
                    Some((when, (px, py), with, 1))
                        if with == button
                            && now.duration_since(when)
                                <= Duration::from_millis(time.max(0) as u64)
                            && (px - at.0).abs() <= f64::from(distance)
                            && (py - at.1).abs() <= f64::from(distance) =>
                    {
                        2
                    }
                    _ => 1,
                };
                pointer.pressed = Some((now, at, button, clicks));
                pointer.held = Some(button);
                BrowserInput::Pointer {
                    action: PointerAction::Down,
                    x,
                    y,
                    button,
                    clicks,
                }
            }
            gdk::EventType::ButtonRelease => {
                let Some(button) = pointer.held.take() else {
                    self.pointer.set(pointer);
                    return glib::Propagation::Proceed;
                };
                let Some((x, y)) = self.in_frame(at, true) else {
                    self.pointer.set(pointer);
                    return glib::Propagation::Proceed;
                };
                let clicks = pointer.pressed.map_or(1, |(.., clicks)| clicks);
                BrowserInput::Pointer {
                    action: PointerAction::Up,
                    x,
                    y,
                    button,
                    clicks,
                }
            }
            _ => {
                let dragging = pointer.held.is_some();
                let Some((x, y)) = self.in_frame(at, dragging) else {
                    self.pointer.set(pointer);
                    return glib::Propagation::Proceed;
                };
                BrowserInput::Pointer {
                    action: PointerAction::Move,
                    x,
                    y,
                    button: pointer.held.unwrap_or(PointerButton::None),
                    clicks: 1,
                }
            }
        };
        self.pointer.set(pointer);
        put(&app, input);
        glib::Propagation::Stop
    }

    fn scroll(&self, unit: gdk::ScrollUnit, dx: f64, dy: f64) -> glib::Propagation {
        let (Some(app), Some((_, width, height))) = (self.app.upgrade(), self.shown.get()) else {
            return glib::Propagation::Proceed;
        };
        let at = self.pointer.get().at;
        let Some((x, y)) = self.in_frame(at, true) else {
            return glib::Propagation::Proceed;
        };
        // A wheel's step is about 100 pixels in a browser; a touchpad's
        // move is in the view's pixels, larger in the picture's.
        let factor = if unit == gdk::ScrollUnit::Wheel {
            100.0
        } else {
            let view = f64::from(self.picture.width()).max(1.0);
            let shown =
                (view / f64::from(width)).min(f64::from(self.picture.height()) / f64::from(height));
            1.0 / shown.max(f64::EPSILON)
        };
        let (dx, dy) = ((dx * factor).round() as i32, (dy * factor).round() as i32);
        if dx != 0 || dy != 0 {
            put(&app, BrowserInput::Wheel { x, y, dx, dy });
        }
        glib::Propagation::Stop
    }

    fn key(&self, key: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        let Some(app) = self.app.upgrade() else {
            return glib::Propagation::Proceed;
        };
        if modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
            // Pasting is typing what was copied; other shortcuts stay the
            // app's.
            if key.to_lower() != gdk::Key::v {
                return glib::Propagation::Proceed;
            }
            let (clipboard, weak) = (self.picture.clipboard(), Rc::downgrade(&app));
            glib::spawn_future_local(async move {
                if let Ok(Some(text)) = clipboard.read_text_future().await
                    && let Some(app) = weak.upgrade()
                {
                    put(&app, BrowserInput::Text { text: text.into() });
                }
            });
            return glib::Propagation::Stop;
        }
        match key_name(key) {
            Some(name) => {
                put(&app, BrowserInput::Key { key: name.into() });
                glib::Propagation::Stop
            }
            None => glib::Propagation::Proceed,
        }
    }

    /// Forgets what was shown, for the next time the browser is watched.
    pub fn reset(&self) {
        self.shown.set(None);
        self.held.set(false);
        self.pointer.set(Pointer::default());
        self.picture.set_paintable(gdk::Paintable::NONE);
        self.top.set_visible_child_name("page");
        self.error.set_visible(false);
    }

    /// Draws what the watch holds now. A new picture is drawn, and the hub
    /// told once it is on screen.
    pub fn update(&self, app: &Rc<App>, watch: &Watch, control: bool, connected: bool) {
        let (title, url) = watch
            .frame
            .as_ref()
            .map_or(("", ""), |f| (f.title.as_str(), f.url.as_str()));
        self.title
            .set_text(if title.is_empty() { "Browser" } else { title });
        self.url.set_text(if url.is_empty() { " " } else { url });

        // A blank page has no address worth editing.
        let address = if url == "about:blank" { "" } else { url };
        let was_held = self.held.replace(watch.held);
        let typing = self
            .address
            .state_flags()
            .contains(gtk::StateFlags::FOCUS_WITHIN);
        if watch.held && !was_held {
            self.address.set_text(address);
            self.top.set_visible_child_name("address");
            // Where to go first, unless the page is already somewhere.
            if address.is_empty() {
                self.address.grab_focus();
            } else {
                self.picture.grab_focus();
            }
        } else if watch.held && !typing && self.address.text() != address {
            self.address.set_text(address);
        } else if !watch.held && was_held {
            self.top.set_visible_child_name("page");
            self.pointer.set(Pointer::default());
        }

        self.take.set_visible(control);
        self.take
            .set_label(if watch.held { "Hand back" } else { "Take over" });
        self.take
            .update_property(&[gtk::accessible::Property::Label(if watch.held {
                "Hand the browser back to the bot"
            } else {
                "Take over the browser"
            })]);
        self.take.set_sensitive(connected && !watch.asking);

        match &watch.frame {
            Some(frame) => {
                self.stage.set_visible_child_name("picture");
                if self.shown.get().map(|(seq, ..)| seq) != Some(frame.seq) {
                    self.shown.set(Some((frame.seq, frame.width, frame.height)));
                    self.picture.set_paintable(Some(&frame.texture));
                    self.after_paint(app, frame.seq);
                }
            }
            None => {
                self.shown.set(None);
                self.picture.set_paintable(gdk::Paintable::NONE);
                self.stage.set_visible_child_name("note");
                let opening = watch.phase == Phase::Opening;
                self.note_spinner.set_visible(opening);
                self.note_spinner.set_spinning(opening);
                self.note_text.set_text(match (opening, control) {
                    (true, _) => "Opening the browser",
                    (false, true) => {
                        "The browser is closed. It opens when the bot uses it, or when you take it over."
                    }
                    (false, false) => "The browser is closed. It opens when the bot uses it.",
                });
            }
        }
        match &watch.error {
            Some(why) => {
                self.error.set_text(why);
                self.error.set_visible(true);
            }
            None => self.error.set_visible(false),
        }
    }

    /// Tells the hub the picture `seq` was seen once it is painted, so the
    /// next comes only as fast as this screen draws them.
    fn after_paint(&self, app: &Rc<App>, seq: u64) {
        let Some(clock) = self.picture.frame_clock() else {
            seen(app, &self.bot, seq);
            return;
        };
        let handler: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::default();
        let (once, weak, bot) = (handler.clone(), Rc::downgrade(app), self.bot.clone());
        let id = clock.connect_after_paint(move |clock| {
            if let Some(id) = once.borrow_mut().take() {
                clock.disconnect(id);
            }
            if let Some(app) = weak.upgrade() {
                seen(&app, &bot, seq);
            }
        });
        *handler.borrow_mut() = Some(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(x: i32, y: i32) -> BrowserInput {
        BrowserInput::Pointer {
            action: PointerAction::Move,
            x,
            y,
            button: PointerButton::None,
            clicks: 1,
        }
    }

    #[test]
    fn piled_up_input_is_merged_without_reordering_what_matters() {
        let down = BrowserInput::Pointer {
            action: PointerAction::Down,
            x: 5,
            y: 6,
            button: PointerButton::Left,
            clicks: 1,
        };
        let merged = coalesce(vec![
            moved(1, 1),
            moved(2, 2),
            moved(5, 6),
            down.clone(),
            BrowserInput::Text { text: "An".into() },
            BrowserInput::Text { text: "n".into() },
            BrowserInput::Key {
                key: "Enter".into(),
            },
            BrowserInput::Wheel {
                x: 1,
                y: 1,
                dx: 0,
                dy: 100,
            },
            BrowserInput::Wheel {
                x: 2,
                y: 2,
                dx: 10,
                dy: 100,
            },
            moved(7, 7),
        ]);
        assert_eq!(
            merged,
            vec![
                moved(5, 6),
                down,
                BrowserInput::Text { text: "Ann".into() },
                BrowserInput::Key {
                    key: "Enter".into()
                },
                BrowserInput::Wheel {
                    x: 2,
                    y: 2,
                    dx: 10,
                    dy: 200
                },
                moved(7, 7),
            ]
        );
    }

    #[test]
    fn a_drag_keeps_its_button_apart_from_a_plain_move() {
        let drag = BrowserInput::Pointer {
            action: PointerAction::Move,
            x: 3,
            y: 3,
            button: PointerButton::Left,
            clicks: 1,
        };
        assert_eq!(coalesce(vec![moved(1, 1), drag.clone()]).len(), 2);
        assert_eq!(coalesce(vec![drag.clone(), drag.clone()]), vec![drag]);
    }

    #[test]
    fn points_map_to_the_picture_as_it_is_letterboxed() {
        // A 1280 x 720 page in a 640 x 480 view: half size, 60 px bands
        // above and below.
        assert_eq!(
            to_frame((640.0, 480.0), (1280, 720), (320.0, 240.0), false),
            Some((640, 360))
        );
        assert_eq!(
            to_frame((640.0, 480.0), (1280, 720), (0.0, 60.0), false),
            Some((0, 0))
        );
        assert_eq!(
            to_frame((640.0, 480.0), (1280, 720), (10.0, 30.0), false),
            None
        );
        assert_eq!(
            to_frame((640.0, 480.0), (1280, 720), (700.0, 30.0), true),
            Some((1279, 0))
        );
        // Taller than wide: bands at the sides, and drawn larger.
        assert_eq!(
            to_frame((1000.0, 400.0), (400, 200), (300.0, 100.0), false),
            Some((100, 50))
        );
    }

    #[test]
    fn browser_approvals_read_as_page_element_and_form() {
        let detail = "Page: https://shop.example/quote\nElement: button \"Request a quote\"\nForm:\n  Name: Ann\n  Password: •••\n  Note: one\ntwo";
        assert_eq!(
            asked(detail),
            Some(Asked {
                page: "https://shop.example/quote".into(),
                element: Some("button \"Request a quote\"".into()),
                fields: vec![
                    ("Name".into(), "Ann".into()),
                    ("Password".into(), "•••".into()),
                    ("Note".into(), "one\ntwo".into()),
                ],
            })
        );
        assert_eq!(
            asked("Page: https://shop.example/"),
            Some(Asked {
                page: "https://shop.example/".into(),
                element: None,
                fields: Vec::new(),
            })
        );
        // Anything else is shown as the hub wrote it.
        assert_eq!(asked("{\n  \"paths\": [\"/tmp/a\"]\n}"), None);
    }

    #[test]
    fn typed_addresses_open_only_on_the_web() {
        assert_eq!(
            address(" shop.example/quote "),
            Some("https://shop.example/quote".into())
        );
        assert_eq!(
            address("http://127.0.0.1:8000/"),
            Some("http://127.0.0.1:8000/".into())
        );
        assert_eq!(address("file:///etc/passwd"), None);
        assert_eq!(address("javascript:alert(1)"), None);
        assert_eq!(address("two words"), None);
        assert_eq!(address(""), None);
    }
}
