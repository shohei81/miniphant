//! A page's web view. It does what the desk asks of it and tells what becomes of it. It
//! lives as long as the desk names its page, and keeps the way to the machine open as
//! long.
//!
//! What a page is made of is not trusted: it gets no permission, no way into the app,
//! and no window but this one. WebKit runs it in a sandbox of its own, a Flatpak's in a
//! smaller one than the app's.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use mphant_client::pages::{DoorWay, PageDoor};
use mphant_client::{Client, Error, Refusal};
use mphant_desk::{PageAt, PageSaid, Scroll};
use webkit6::prelude::*;
use webkit6::{
    ContextMenuAction, FindOptions, LoadEvent, NavigationType, NetworkSession, PolicyDecision,
    PolicyDecisionType, ScriptDialog, ScriptDialogType, WebView,
};

use super::way::{self, Came, Way};
use crate::hub;
use crate::l10n::tr;
use crate::widgets::{self, Pill, Sheet};

/// What the desk hears of it.
pub enum Event {
    /// It is led there next.
    Leads(String),
    Said(PageSaid),
    /// Nothing answers, or it is refused for this reason.
    Failed(Option<String>),
    /// It is not to go to this itself.
    Goes {
        link: String,
        by_user: bool,
    },
    Found(bool),
    /// The mouse left a caret in one of its fields.
    Writes,
}

/// What its own scripts do is out of the page's sight and reach.
const WORLD: Option<&str> = Some("miniphant");

const PHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) \
    AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1";

/// What scrolls is the page or, in many, the part of it in the middle.
const SCROLL: &str = r#"
    let one = document.elementFromPoint(innerWidth / 2, innerHeight / 2);
    const scrolls = (one) => one.scrollHeight > one.clientHeight
        && /auto|scroll/.test(getComputedStyle(one).overflowY);
    while (one && !scrolls(one)) one = one.parentElement;
    one ??= document.scrollingElement;
    one?.scrollBy({ top: points + screens * one.clientHeight, behavior: "instant" });
"#;

/// Whether the caret is in a field.
const FIELD: &str = r#"
    let one = document.activeElement;
    while (one?.shadowRoot?.activeElement) one = one.shadowRoot.activeElement;
    const plain = ["button", "checkbox", "radio", "submit", "reset", "file", "range"];
    return !!one && (one.isContentEditable || /^(TEXTAREA|SELECT|IFRAME)$/.test(one.tagName)
        || one.tagName === "INPUT" && !plain.includes(one.type));
"#;

/// An address it asked for that is not where the app has led it.
struct Stray {
    address: String,
    by_user: bool,
    came: Came,
}

pub struct Web {
    pub view: WebView,
    tell: Rc<dyn Fn(Event)>,
    door: RefCell<Option<Arc<PageDoor>>>,
    /// The number of the last load: an earlier one that comes back is over.
    loads: Cell<u32>,
    /// Where the desk's page is on this device, up to the port, and where those before
    /// it were, which it can go back to.
    led: RefCell<Option<String>>,
    known: RefCell<HashSet<String>>,
    strays: RefCell<Vec<Stray>>,
    /// A page has begun to come, and nothing of it is there.
    pending: Cell<bool>,
    said: RefCell<Option<PageSaid>>,
    /// When its process ended last.
    ended: Cell<Option<Instant>>,
    /// When the user last clicked or typed in it.
    used: Cell<Option<Instant>>,
    /// How many sentences it has had the user answer, and that he wants no more.
    asked: Cell<u32>,
    silenced: Cell<bool>,
    sheet: RefCell<Option<adw::Dialog>>,
    input: Option<webkit6::InputMethodContext>,
}

/// What the pages of a machine keep, for as long as the app runs: nothing of it is
/// written down.
pub fn store() -> NetworkSession {
    let store = NetworkSession::new_ephemeral();
    // Files are not brought here by a page.
    store.connect_download_started(|_, download| download.cancel());
    store
}

fn settings() -> webkit6::Settings {
    let settings = webkit6::Settings::new();
    // For who makes the page.
    settings.set_enable_developer_extras(true);
    settings.set_enable_back_forward_navigation_gestures(true);
    settings.set_enable_fullscreen(false);
    settings.set_enable_media_stream(false);
    settings.set_enable_webrtc(false);
    settings.set_javascript_can_access_clipboard(false);
    settings
}

impl Web {
    /// `store`: of the machine whose page it is. `tell` is called once whatever it is
    /// told in the middle of is over.
    pub fn new(store: &NetworkSession, tell: impl Fn(Event) + 'static) -> Rc<Self> {
        let view = WebView::builder()
            .network_session(store)
            .settings(&settings())
            .build();
        let input = view.input_method_context();
        let web = Rc::new(Self {
            view,
            tell: Rc::new(tell),
            door: RefCell::default(),
            loads: Cell::new(0),
            led: RefCell::default(),
            known: RefCell::default(),
            strays: RefCell::default(),
            pending: Cell::new(false),
            said: RefCell::default(),
            ended: Cell::new(None),
            used: Cell::new(None),
            asked: Cell::new(0),
            silenced: Cell::new(false),
            sheet: RefCell::default(),
            input,
        });
        web.watch();
        web.refuse();
        web.answer();
        web
    }

    /// In the order they came.
    fn tell(&self, event: Event) {
        let tell = self.tell.clone();
        let mut event = Some(event);
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            if let Some(event) = event.take() {
                tell(event);
            }
            glib::ControlFlow::Break
        });
    }

    // ── What the desk asks for ─────────────────────────────────────────

    pub fn load(
        self: &Rc<Self>,
        at: PageAt,
        session: String,
        client: Arc<Client>,
        runtime: &tokio::runtime::Handle,
        again: bool,
    ) {
        let number = self.loads.get() + 1;
        self.loads.set(number);
        let is_address = matches!(at, PageAt::Address(_));
        let asks = runtime.spawn(async move {
            let door = client.page_door(DoorWay::Ports);
            let address = address(&door, &session, &at).await;
            (door, address)
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let answer = asks.await;
            let Some(web) = weak.upgrade().filter(|web| web.loads.get() == number) else {
                return;
            };
            let why = match answer {
                Ok((door, Ok(Ok(address)))) => {
                    web.door.replace(Some(door));
                    return web.go(&address, again);
                }
                // The desk knows that this device may have pages: what a machine refuses
                // then is a port where nobody answers.
                Ok((_, Ok(Err(_)))) if is_address => None,
                Ok((_, Ok(Err(refusal)))) => Some(hub::refused(&refusal)),
                Ok((_, Err(e))) => Some(hub::message(&e)),
                Err(e) => Some(hub::other(e)),
            };
            web.tell(Event::Failed(why));
        });
    }

    fn go(&self, address: &str, again: bool) {
        self.tell(Event::Leads(address.to_owned()));
        let led = way::origin(address);
        self.known.borrow_mut().extend(led.clone());
        self.led.replace(led.clone());
        self.silenced.set(false);
        self.asked.set(0);
        let now = self.view.uri().and_then(|now| way::origin(&now));
        if again && self.said.borrow().is_some() && now == led {
            self.view.reload();
        } else {
            self.view.load_uri(address);
        }
    }

    pub fn back(&self) {
        self.view.go_back();
    }

    pub fn forward(&self) {
        self.view.go_forward();
    }

    /// Tells it that it is on a phone. Only a page that loads anew believes it.
    pub fn set_phone(&self, phone: bool) {
        let Some(settings) = WebViewExt::settings(&self.view) else {
            return;
        };
        if (settings.user_agent().as_deref() == Some(PHONE)) != phone {
            settings.set_user_agent(phone.then_some(PHONE));
            if self.said.borrow().is_some() {
                self.view.reload();
            }
        }
    }

    /// By how much its text is larger, as the app's is.
    pub fn set_zoom(&self, zoom: f64) {
        if self.view.zoom_level() != zoom {
            self.view.set_zoom_level(zoom);
        }
    }

    /// Whether what is typed is for it. Else an input method would take keys that are
    /// commands.
    pub fn set_typed(&self, typed: bool) {
        let wanted = self.input.as_ref().filter(|_| typed);
        if self.view.input_method_context().as_ref() != wanted {
            self.view.set_input_method_context(wanted);
        }
    }

    pub fn is_used(&self) {
        self.used.set(Some(Instant::now()));
    }

    /// What it does now the user may have meant.
    fn in_use(&self) -> bool {
        const LATELY: Duration = Duration::from_secs(2);
        self.used.get().is_some_and(|at| at.elapsed() < LATELY)
    }

    pub fn scroll(&self, by: Scroll) {
        let (points, screens) = match by {
            Scroll::Lines(lines) => (f64::from(lines) * 40.0, 0.0),
            Scroll::HalfPages(halves) => (0.0, f64::from(halves) / 2.0),
            Scroll::Top => (-1e7, 0.0),
            Scroll::Bottom => (1e7, 0.0),
        };
        let with = glib::VariantDict::new(None);
        with.insert("points", points);
        with.insert("screens", screens);
        self.run(SCROLL, Some(&with.end()));
    }

    /// Goes to the next place with `text`; `ahead` from where one is, while it is typed.
    pub fn find(&self, text: &str, back: bool, ahead: bool) {
        let Some(finder) = self.view.find_controller() else {
            return;
        };
        if text.is_empty() {
            finder.search_finish();
            return self.run("getSelection().removeAllRanges()", None);
        }
        if ahead {
            self.run(
                "const at = getSelection(); if (at.rangeCount) at.collapseToStart();",
                None,
            );
        }
        let mut options = FindOptions::WRAP_AROUND;
        options.set(FindOptions::BACKWARDS, back);
        let has_capitals = text.contains(char::is_uppercase);
        options.set(FindOptions::CASE_INSENSITIVE, !has_capitals);
        finder.search(text, options.bits(), u32::MAX);
    }

    /// What is on show, and what is selected in it. Asked for at once: the view may be off
    /// show a moment later.
    pub fn capture(&self, done: impl FnOnce(Option<gdk::Texture>, String) + 'static) {
        type Came = (Option<Option<gdk::Texture>>, Option<String>);
        let came: Rc<RefCell<Came>> = Rc::default();
        let done = Rc::new(RefCell::new(Some(done)));
        let tell = {
            let came = came.clone();
            Rc::new(move || {
                let both = came.take();
                match both {
                    (Some(picture), Some(selected)) => {
                        if let Some(done) = done.take() {
                            done(picture, selected);
                        }
                    }
                    one => {
                        came.replace(one);
                    }
                }
            })
        };
        let (selected, told) = (came.clone(), tell.clone());
        self.view.call_async_javascript_function(
            "return String(getSelection())",
            None,
            WORLD,
            None,
            gio::Cancellable::NONE,
            move |said| {
                let said = said.map(|said| said.to_str().into());
                selected.borrow_mut().1 = Some(said.unwrap_or_default());
                told();
            },
        );
        self.view.snapshot(
            webkit6::SnapshotRegion::Visible,
            webkit6::SnapshotOptions::NONE,
            gio::Cancellable::NONE,
            move |picture| {
                came.borrow_mut().0 = Some(picture.ok());
                tell();
            },
        );
    }

    /// Where it is on this device.
    pub fn address(&self) -> Option<String> {
        self.view.uri().map(Into::into)
    }

    pub fn copy(&self) {
        self.view.execute_editing_command("Copy");
    }

    fn run(&self, script: &str, with: Option<&glib::Variant>) {
        self.view.call_async_javascript_function(
            script,
            with,
            WORLD,
            None,
            gio::Cancellable::NONE,
            |_| (),
        );
    }

    // ── What becomes of it ─────────────────────────────────────────────

    fn watch(self: &Rc<Self>) {
        let view = &self.view;
        let says = || {
            let weak = Rc::downgrade(self);
            move || {
                if let Some(web) = weak.upgrade() {
                    web.say(false);
                }
            }
        };
        let say = says();
        view.connect_uri_notify(move |_| say());
        let say = says();
        view.connect_title_notify(move |_| say());
        if let Some(list) = view.back_forward_list() {
            let say = says();
            list.connect_local("changed", false, move |_| {
                say();
                None
            });
        }
        let weak = Rc::downgrade(self);
        view.connect_load_changed(move |_, event| {
            if let Some(web) = weak.upgrade() {
                web.loads(event);
            }
        });
        let weak = Rc::downgrade(self);
        view.connect_load_failed(move |_, _, address, error| {
            if let Some(web) = weak.upgrade() {
                web.failed(address, error);
            }
            // WebKit has a page of its own for it.
            true
        });
        let weak = Rc::downgrade(self);
        view.connect_load_failed_with_tls_errors(move |view, address, certificate, _| {
            let Some(web) = weak.upgrade() else {
                return false;
            };
            // A program on one's own machine signs its certificate itself.
            let host = glib::Uri::parse(address, glib::UriFlags::NONE);
            let host = host.ok().and_then(|address| address.host());
            match (view.network_session(), host) {
                (Some(store), Some(host)) if way::is_here(address) => {
                    store.allow_tls_certificate_for_host(certificate, &host);
                    view.load_uri(address);
                }
                _ => web.fail(None),
            }
            true
        });
        let weak = Rc::downgrade(self);
        view.connect_web_process_terminated(move |view, _| {
            let Some(web) = weak.upgrade() else { return };
            const SOON: Duration = Duration::from_secs(10);
            let before = web.ended.replace(Some(Instant::now()));
            if before.is_none_or(|before| before.elapsed() > SOON) {
                return view.reload();
            }
            web.fail(Some(tr(
                "This page broke off twice in a row.",
                "このページは続けて2回中断しました。",
            )));
        });
        if let Some(finder) = view.find_controller() {
            let weak = Rc::downgrade(self);
            finder.connect_found_text(move |_, _| {
                if let Some(web) = weak.upgrade() {
                    web.tell(Event::Found(true));
                }
            });
            let weak = Rc::downgrade(self);
            finder.connect_failed_to_find_text(move |_| {
                if let Some(web) = weak.upgrade() {
                    web.tell(Event::Found(false));
                }
            });
        }
        let mouse = gtk::EventControllerLegacy::new();
        mouse.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        mouse.connect_event(move |_, event| {
            let kind = event.event_type();
            let is_release = kind == gdk::EventType::ButtonRelease;
            if (is_release || kind == gdk::EventType::ButtonPress)
                && let Some(web) = weak.upgrade()
            {
                web.is_used();
                if is_release {
                    web.look_for_field();
                }
            }
            glib::Propagation::Proceed
        });
        view.add_controller(mouse);
    }

    fn look_for_field(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        // Once the page has had the click.
        glib::idle_add_local_once(move || {
            let Some(web) = weak.upgrade() else { return };
            web.view.call_async_javascript_function(
                FIELD,
                None,
                WORLD,
                None,
                gio::Cancellable::NONE,
                move |writes| {
                    if writes.is_ok_and(|writes| writes.to_boolean())
                        && let Some(web) = weak.upgrade()
                    {
                        web.tell(Event::Writes);
                    }
                },
            );
        });
    }

    fn loads(&self, event: LoadEvent) {
        match event {
            LoadEvent::Started => self.pending.set(true),
            LoadEvent::Committed => {
                self.pending.set(false);
                self.strays.take();
                // One it went back to may come without being asked for.
                let now = self.view.uri().and_then(|now| way::origin(&now));
                if now
                    .as_ref()
                    .is_some_and(|now| self.known.borrow().contains(now))
                {
                    self.led.replace(now);
                }
                self.say(true);
            }
            _ => {}
        }
    }

    /// Tells what it has, once something of a page is there.
    fn say(&self, came: bool) {
        if self.pending.get() || !came && self.said.borrow().is_none() {
            return;
        }
        let Some(address) = self.address() else {
            return;
        };
        let now = PageSaid {
            address,
            title: self.view.title().map(Into::into).unwrap_or_default(),
            back: self.view.can_go_back(),
            forward: self.view.can_go_forward(),
        };
        if came || self.said.borrow().as_ref() != Some(&now) {
            self.said.replace(Some(now.clone()));
            self.tell(Event::Said(now));
        }
    }

    fn failed(&self, address: &str, error: &glib::Error) {
        self.pending.set(false);
        // Another one took its place, or it was kept from going on.
        if error.matches(webkit6::NetworkError::Cancelled)
            || error.matches(webkit6::PolicyError::FrameLoadInterruptedByPolicyChange)
        {
            return;
        }
        // At a port of the machine that is not open here yet, or away from it.
        if way::origin(address) != *self.led.borrow() {
            return self.strays_to(address);
        }
        self.fail(None);
    }

    fn fail(&self, why: Option<&str>) {
        self.said.take();
        self.tell(Event::Failed(why.map(Into::into)));
    }

    // ── Where it may go ────────────────────────────────────────────────

    fn goes(&self, link: &str, by_user: bool) {
        let link = link.to_owned();
        self.tell(Event::Goes { link, by_user });
    }

    fn stray(&self, address: &str) -> (bool, Came) {
        let strays = self.strays.borrow();
        let stray = strays.iter().rfind(|stray| stray.address == address);
        stray.map_or_else(Default::default, |stray| (stray.by_user, stray.came))
    }

    fn strays_to(&self, address: &str) {
        let (by_user, _) = self.stray(address);
        self.goes(address, by_user);
    }

    /// Whether a page goes on to somewhere, or a frame in it.
    fn decide(&self, decision: &PolicyDecision, kind: PolicyDecisionType) -> Option<()> {
        if kind == PolicyDecisionType::Response {
            return self.decide_answer(decision);
        }
        let action = decision
            .downcast_ref::<webkit6::NavigationPolicyDecision>()?
            .navigation_action()?;
        let request = action.request()?;
        let address = request.uri()?;
        let by_user = action.is_user_gesture();
        if kind == PolicyDecisionType::NewWindowAction {
            decision.ignore();
            self.open(&request, by_user);
            return Some(());
        }
        let kind = action.navigation_type();
        match way::leaves(&address, kind == NavigationType::LinkClicked) {
            Way::Here => {
                if way::origin(&address) != *self.led.borrow() {
                    let came = Came {
                        back: kind == NavigationType::BackForward,
                        sends: request.http_method().is_some_and(|method| method != "GET"),
                    };
                    self.strays.borrow_mut().push(Stray {
                        address: address.into(),
                        by_user,
                        came,
                    });
                }
                decision.use_();
            }
            Way::Asked => {
                decision.ignore();
                self.goes(&address, by_user);
            }
            Way::Nowhere => decision.ignore(),
        }
        Some(())
    }

    fn decide_answer(&self, decision: &PolicyDecision) -> Option<()> {
        let answer = decision.downcast_ref::<webkit6::ResponsePolicyDecision>()?;
        if !answer.is_main_frame_main_resource() {
            decision.use_();
            return Some(());
        }
        let address = answer.response()?.uri()?;
        let (_, came) = self.stray(&address);
        let way = {
            let (led, known) = (self.led.borrow(), self.known.borrow());
            way::lands(&address, came, led.as_deref(), &known)
        };
        if way != Way::Here {
            decision.ignore();
            self.strays_to(&address);
        } else if answer.is_mime_type_supported() {
            decision.use_();
        } else {
            decision.ignore();
            // What it cannot show the browser can.
            if self.in_use() {
                widgets::open_link(&address, self.window().as_ref());
            }
        }
        Some(())
    }

    /// What is to have a window of its own goes on in this one.
    fn open(&self, request: &webkit6::URIRequest, by_user: bool) {
        let Some(address) = request.uri() else { return };
        if way::origin(&address) == *self.led.borrow() {
            self.view.load_request(request);
        } else if way::leaves(&address, true) != Way::Nowhere {
            self.goes(&address, by_user);
        }
    }

    fn window(&self) -> Option<gtk::Window> {
        self.view.root().and_downcast()
    }

    /// Everything a page could ask for that is not for it.
    fn refuse(self: &Rc<Self>) {
        let view = &self.view;
        let weak = Rc::downgrade(self);
        view.connect_decide_policy(move |_, decision, kind| {
            let decided = weak.upgrade().and_then(|web| web.decide(decision, kind));
            if decided.is_none() {
                decision.ignore();
            }
            true
        });
        let weak = Rc::downgrade(self);
        view.connect_create(move |_, action| {
            if let (Some(web), Some(request)) = (weak.upgrade(), action.request()) {
                web.open(&request, action.is_user_gesture());
            }
            None
        });
        view.connect_permission_request(|_, request| {
            request.deny();
            true
        });
        view.connect_query_permission_state(|_, query| {
            query.finish(webkit6::PermissionState::Denied);
            true
        });
        view.connect_show_notification(|_, _| true);
        view.connect_context_menu(|_, menu, _| {
            use ContextMenuAction as A;
            let is_kept = |action| {
                !matches!(
                    action,
                    A::OpenLinkInNewWindow
                        | A::DownloadLinkToDisk
                        | A::OpenImageInNewWindow
                        | A::DownloadImageToDisk
                        | A::OpenFrameInNewWindow
                        | A::OpenVideoInNewWindow
                        | A::DownloadVideoToDisk
                        | A::OpenAudioInNewWindow
                        | A::DownloadAudioToDisk
                )
            };
            let mut after_line = true;
            for item in menu.items() {
                let is_line = item.is_separator();
                if is_line && after_line || !is_line && !is_kept(item.stock_action()) {
                    menu.remove(&item);
                } else {
                    after_line = is_line;
                }
            }
            false
        });
    }

    // ── What it asks of the user ───────────────────────────────────────

    fn answer(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.view.connect_script_dialog(move |_, script| {
            if let Some(web) = weak.upgrade() {
                web.ask(script);
            }
            true
        });
        let weak = Rc::downgrade(self);
        self.view.connect_run_file_chooser(move |_, request| {
            let dialog = gtk::FileDialog::new();
            dialog.set_default_filter(request.mime_types_filter().as_ref());
            let window = weak.upgrade().and_then(|web| web.window());
            let request_ = request.clone();
            let chosen = move |files: Vec<gio::File>| {
                let paths = files.iter().filter_map(gio::File::path);
                let paths: Vec<String> = paths
                    .filter_map(|path| path.into_os_string().into_string().ok())
                    .collect();
                if paths.is_empty() {
                    request_.cancel();
                } else {
                    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
                    request_.select_files(&paths);
                }
            };
            if request.selects_multiple() {
                dialog.open_multiple(window.as_ref(), gio::Cancellable::NONE, move |files| {
                    let files = files.iter().flat_map(|files| files.iter::<gio::File>());
                    chosen(files.filter_map(Result::ok).collect());
                });
            } else {
                dialog.open(window.as_ref(), gio::Cancellable::NONE, move |file| {
                    chosen(file.ok().into_iter().collect());
                });
            }
            true
        });
    }

    /// Says what a script says, with the page's name over it. One that is not on show is
    /// not to interrupt, and one that goes on and on can be told to stop.
    fn ask(self: &Rc<Self>, script: &ScriptDialog) {
        /// A longer one would push the buttons off the screen.
        const LONG: usize = 2000;
        let script = script.clone();
        let kind = script.dialog_type();
        if kind == ScriptDialogType::BeforeUnloadConfirm {
            script.confirm_set_confirmed(true);
        }
        let window = self.window().filter(|_| self.view.is_mapped());
        let is_asked = kind != ScriptDialogType::BeforeUnloadConfirm && !self.silenced.get();
        let Some(window) = window.filter(|_| is_asked) else {
            return script.close();
        };
        let name = self.view.title().filter(|title| !title.is_empty());
        let name = name.map(String::from).or_else(|| {
            let address = glib::Uri::parse(&self.view.uri()?, glib::UriFlags::NONE).ok()?;
            address.host().map(Into::into)
        });
        let name = name.unwrap_or_default();
        let title = tr(
            format!("“{name}” says"),
            format!("「{name}」からのメッセージ"),
        );
        let message = script.message().unwrap_or_default();
        let message: String = message.chars().take(LONG).collect();
        let sheet = Sheet::new(&title, &message, 380);
        let field = (kind == ScriptDialogType::Prompt).then(|| {
            let field = widgets::entry("");
            field.set_text(&script.prompt_get_default_text().unwrap_or_default());
            widgets::name(&field, if message.is_empty() { &title } else { &message });
            sheet.content.append(&field);
            field
        });
        self.asked.set(self.asked.get() + 1);
        let quiet = (self.asked.get() > 1).then(|| {
            let quiet = gtk::CheckButton::with_label(tr(
                "Quiet until it loads again",
                "次に読み込むまで表示しない",
            ));
            sheet.content.append(&quiet);
            quiet
        });
        if kind != ScriptDialogType::Alert {
            sheet.cancel(tr("Cancel", "キャンセル"));
        }
        let ok = widgets::pill("OK", Pill::Primary);
        sheet.actions.append(&ok);
        let agreed = Rc::new(Cell::new(false));
        let (agrees, dialog) = (agreed.clone(), sheet.dialog.downgrade());
        ok.connect_clicked(move |_| {
            agrees.set(true);
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        });
        match &field {
            Some(field) => {
                widgets::submits(&ok, &[field.upcast_ref()]);
                sheet.dialog.set_focus(Some(field));
            }
            None => sheet.dialog.set_focus(Some(&ok)),
        }
        let weak = Rc::downgrade(self);
        sheet.dialog.connect_closed(move |_| {
            if kind == ScriptDialogType::Confirm {
                script.confirm_set_confirmed(agreed.get());
            }
            if let Some(field) = field.as_ref().filter(|_| agreed.get()) {
                script.prompt_set_text(&field.text());
            }
            script.close();
            if let Some(web) = weak.upgrade() {
                web.sheet.take();
                let is_quiet = quiet.as_ref().is_some_and(gtk::CheckButton::is_active);
                web.silenced.set(is_quiet);
                widgets::give_keyboard_back(&web.view);
            }
        });
        self.sheet.replace(Some(sheet.dialog.clone()));
        sheet.present(&window);
    }
}

impl Drop for Web {
    fn drop(&mut self) {
        self.view.stop_loading();
        if let Some(sheet) = self.sheet.take() {
            sheet.force_close();
        }
    }
}

/// Where a page is on this device.
pub async fn address(
    door: &PageDoor,
    session: &str,
    at: &PageAt,
) -> Result<Result<String, Refusal>, Error> {
    match at {
        PageAt::Address(link) => door.address(link).await,
        PageAt::File { path, place } => {
            let address = door.file(session, path).await?;
            Ok(address.map(|address| address + place))
        }
    }
}
