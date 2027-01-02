//! Pages: what the desk asks of their web views, and what these tell it.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use mphant_client::Client;
use mphant_client::pages::{DoorWay, PageDoor};
use mphant_desk::{Click, Mode, Page, PageAct, Part, Rect, Shown, View, Window, WindowId};
use mphant_protocol::{Command, ServerMessage};

use super::App;
use super::effects::Message;
use super::windows::{Note, away};
use crate::l10n::tr;
use crate::page::{self, Act, Event, PagePane, Web};
use crate::widgets;

/// A page's place, and the sentence over it.
pub(super) struct Paged {
    pub pane: Rc<PagePane>,
    note: Note,
    /// The browser's way to the machine, when it has shown the page.
    door: RefCell<Option<Arc<PageDoor>>>,
}

impl App {
    /// Lets go of the pages that the desk names no more.
    pub(super) fn keep_pages(&self, shown: &Shown) {
        self.pages
            .borrow_mut()
            .retain(|number, _| shown.pages.contains(number));
    }

    fn paged(self: &Rc<Self>, number: u64) -> Rc<Paged> {
        if let Some(known) = self.pages.borrow().get(&number) {
            return known.clone();
        }
        let weak = Rc::downgrade(self);
        let pane = PagePane::new(move |act| {
            let weak = weak.clone();
            // What it is pressed in may go with it: not while that is still at work.
            soon(move || {
                if let Some(app) = weak.upgrade() {
                    app.page_pressed(number, act);
                }
            });
        });
        let paged = Rc::new(Paged {
            pane,
            note: Note::new(),
            door: RefCell::default(),
        });
        self.pages.borrow_mut().insert(number, paged.clone());
        paged
    }

    pub(super) fn show_page(self: &Rc<Self>, window: &Window) {
        let (Some(page), View::Page { session, .. }) = (&window.page, &window.view) else {
            return;
        };
        let paged = self.paged(page.number);
        let away = {
            let state = self.state.borrow();
            state.machine(&session.machine).and_then(away)
        };
        if let Some((text, comes)) = &away {
            paged.note.show(text, *comes);
        }
        let note = away.is_some().then(|| paged.note.root.upcast_ref());
        paged.pane.show(page, self.zoom.get(), note);
    }

    /// Where a page stands, whichever window that is.
    pub(super) fn page_place(&self, window: &Window) -> Option<gtk::Widget> {
        let number = window.page.as_ref()?.number;
        let pages = self.pages.borrow();
        Some(pages.get(&number)?.pane.root.clone().upcast())
    }

    /// The pages that wait behind what is on show. They stay in the window: GTK
    /// complains of a web view that left it and comes back while a screen reader listens.
    pub(super) fn pages_off_show(&self, shown: &Shown) -> Vec<(gtk::Widget, Rect)> {
        let windows = shown.windows.iter();
        let on_show: Vec<u64> = windows
            .filter_map(|window| Some(window.page.as_ref()?.number))
            .collect();
        let mut waiting = Vec::new();
        for (number, paged) in self.pages.borrow().iter() {
            let is_on_show = on_show.contains(number);
            paged.pane.root.set_visible(is_on_show);
            if !is_on_show {
                waiting.push((paged.pane.root.clone().upcast(), Rect::default()));
            }
        }
        waiting
    }

    fn window_of(&self, number: u64) -> Option<Window> {
        let shown = self.desk.borrow().shown();
        let mut windows = shown.windows.into_iter();
        windows.find(|window| {
            window
                .page
                .as_ref()
                .is_some_and(|page| page.number == number)
        })
    }

    fn page_pressed(self: &Rc<Self>, number: u64, act: Act) {
        let Some(Window { id, part, .. }) = self.window_of(number) else {
            return;
        };
        match act {
            Act::Press => self.click(Click::Window { window: id, part }),
            Act::Start => self.click(Click::StartPage { window: id }),
            Act::Again => self.run("page.reload"),
        }
    }

    /// The page with the keyboard, while there is something of it to see, and whether
    /// what is typed is for it.
    pub(super) fn page_with_keys(&self, shown: &Shown) -> Option<(Rc<Web>, bool)> {
        if shown.sidebar.focused || matches!(shown.mode, Mode::Pick | Mode::Prompt) {
            return None;
        }
        let window = shown.windows.iter().find(|window| window.focused)?;
        let number = window.page.as_ref()?.number;
        let web = self.pages.borrow().get(&number)?.pane.web_here()?;
        Some((web, matches!(shown.mode, Mode::Insert | Mode::Program)))
    }

    pub(super) fn has_page(&self, window: WindowId) -> bool {
        let shown = self.desk.borrow().shown();
        let mut windows = shown.windows.iter();
        windows.any(|one| one.id == window && one.page.is_some())
    }

    /// Hands keys the desk held to the page with the keyboard.
    pub(super) fn pass_to_page(&self, events: Vec<gdk::Event>) {
        self.passed.borrow_mut().extend(events.iter().cloned());
        for event in events {
            // Nothing else has a key go the way of one that was pressed.
            #[allow(deprecated)]
            if let Some(display) = event.display() {
                display.put_event(&event);
            }
        }
    }

    /// Whether a key comes from [`pass_to_page`](Self::pass_to_page).
    pub(super) fn is_passed(&self, event: &gdk::Event) -> bool {
        let mut passed = self.passed.borrow_mut();
        let known = passed.iter().position(|one| one.as_ptr() == event.as_ptr());
        known.map(|at| passed.remove(at)).is_some()
    }

    fn client_of(&self, machine: &str) -> Option<Arc<Client>> {
        self.state.borrow().machine(machine)?.client.clone()
    }

    pub(super) fn work_page(self: &Rc<Self>, number: u64, act: PageAct) {
        if act == PageAct::Browse {
            return self.browse(number);
        }
        if let PageAct::Load { session, at, again } = act {
            let Some(client) = self.client_of(&session.machine) else {
                return;
            };
            if !self.sandboxed.get() {
                let act = PageAct::Load { session, at, again };
                return self.try_sandbox(number, act);
            }
            let web = self.paged(number).pane.web_or(|| {
                let mut stores = self.stores.borrow_mut();
                let store = stores
                    .entry(session.machine)
                    .or_insert_with(page::web::store);
                let weak = Rc::downgrade(self);
                Web::new(store, move |event| {
                    if let Some(app) = weak.upgrade() {
                        app.hear_page(number, event);
                    }
                })
            });
            return web.load(at, session.session, client, &self.rt, again);
        }
        let pages = self.pages.borrow();
        let Some(web) = pages.get(&number).and_then(|paged| paged.pane.web()) else {
            return;
        };
        drop(pages);
        match act {
            PageAct::Load { .. } | PageAct::Browse => {}
            PageAct::Back => web.back(),
            PageAct::Forward => web.forward(),
            PageAct::Scroll(by) => web.scroll(by),
            PageAct::Find { text, back, ahead } => web.find(&text, back, ahead),
            PageAct::Tell { draft, session } => {
                let Some(client) = self.client_of(&session.machine) else {
                    return;
                };
                let weak = Rc::downgrade(self);
                web.capture(move |picture, selected| {
                    let Some(app) = weak.upgrade() else { return };
                    app.desk.borrow_mut().page_quoted(draft, &selected);
                    app.changed();
                    if let Some(picture) = picture {
                        app.send_picture(Message { draft, client }, picture);
                    }
                });
            }
        }
    }

    /// Goes on with the first page once it is known that WebKit can make its sandbox.
    fn try_sandbox(self: &Rc<Self>, number: u64, act: PageAct) {
        let tries = self.rt.spawn_blocking(page::has_sandbox);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let has_one = tries.await.unwrap_or(false);
            let Some(app) = weak.upgrade() else { return };
            if has_one {
                app.sandboxed.set(true);
                return app.work_page(number, act);
            }
            let why = tr(
                "Allow user namespaces on this computer, and pages open here: each runs in a \
                 sandbox. The menu above (⋯) opens it in the browser.",
                "このコンピュータでユーザー名前空間を許可すると、ページがここで開きます\
                 （サンドボックスの中で動くためです）。上のメニュー（⋯）からブラウザで開けます。",
            );
            app.hear_page(number, Event::Failed(Some(why.into())));
        });
    }

    fn send_picture(self: &Rc<Self>, to: Message, picture: gdk::Texture) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let file = gio::spawn_blocking(move || page::picture_file(&picture)).await;
            if let (Some(app), Ok(Some((name, bytes)))) = (weak.upgrade(), file) {
                app.upload(to, name.to_owned(), bytes);
            }
        });
    }

    /// Opens a page in the browser, which has the same way to the machine as long as the
    /// page is here.
    fn browse(self: &Rc<Self>, number: u64) {
        let Some(View::Page { session, at }) = self.window_of(number).map(|window| window.view)
        else {
            return;
        };
        let Some(client) = self.client_of(&session.machine) else {
            return;
        };
        // Whoever asks for a file shows a key first, which the address has.
        let asks = self.rt.spawn(async move {
            let door = client.page_door(DoorWay::Ports);
            let address = page::web::address(&door, &session.session, &at).await;
            (door, address)
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            if let (Ok((door, Ok(Ok(address)))), Some(app)) = (asks.await, weak.upgrade()) {
                widgets::open_link(&address, Some(app.window.upcast_ref()));
                app.paged(number).door.replace(Some(door));
            }
        });
    }

    fn hear_page(self: &Rc<Self>, number: u64, event: Event) {
        let response = {
            let mut desk = self.desk.borrow_mut();
            match event {
                Event::Leads(address) => return desk.page_leads(number, &address),
                Event::Said(said) => desk.page_said(number, said),
                Event::Failed(why) => desk.page_failed(number, why.as_deref()),
                Event::Goes { link, by_user } => desk.page_goes(number, &link, by_user),
                Event::Found(found) => {
                    desk.page_found(number, found);
                    drop(desk);
                    return self.changed();
                }
                Event::Writes => {
                    drop(desk);
                    let window = self.window_of(number).filter(|window| window.focused);
                    if let Some(window) = window {
                        self.click(Click::Window {
                            window: window.id,
                            part: Part::Terminal,
                        });
                    }
                    return;
                }
            }
        };
        self.respond(response);
    }

    pub(super) fn ask_pages(self: &Rc<Self>, machine: String, session: Option<String>) {
        let command = Command::Pages {
            session: session.clone(),
            known: false,
        };
        let of = machine.clone();
        self.call(&machine, command, move |app, answer| {
            let pages: Vec<Page> = match answer {
                Ok(ServerMessage::Pages { pages, .. }) => pages,
                _ => Vec::new(),
            };
            let mut desk = app.desk.borrow_mut();
            desk.set_pages(&of, session.as_deref(), pages);
            drop(desk);
            app.changed();
        });
    }
}

/// Before the next key, and with nothing at work.
fn soon(act: impl FnOnce() + 'static) {
    let mut act = Some(act);
    glib::idle_add_local_full(glib::Priority::HIGH, move || {
        if let Some(act) = act.take() {
            act();
        }
        glib::ControlFlow::Break
    });
}
