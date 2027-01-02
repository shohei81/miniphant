//! Pages: what programs serve on a session's machine and its HTML files, for a
//! web view of the app.

use std::sync::Arc;

use mphant_client::pages;
use mphant_protocol::Page;

use crate::hub::{Hub, HubError, reply};
use crate::{RUNTIME, background};

/// What a program serves on the hub's machine.
#[uniffi::remote(Record)]
pub struct Page {
    pub port: u16,
    /// Its address begins with `https`: [`page_address`] has it whole.
    pub https: bool,
    /// The page's title, if it has one.
    pub title: Option<String>,
    /// The program that serves it, e.g. `vite`: what to call a page without a
    /// title.
    pub program: String,
    /// The session it was started from, or in whose folder it works.
    pub session: Option<String>,
    /// It has said nothing yet, and may still be building its page.
    #[uniffi(default = false)]
    pub silent: bool,
}

/// The address of a page at its machine, to show, and for
/// [`PageDoor::address`].
#[uniffi::export]
pub fn page_address(page: &Page) -> String {
    page.address()
}

pub type DoorWay = pages::DoorWay;

/// How the web view comes to the machine's pages.
#[uniffi::remote(Enum)]
pub enum DoorWay {
    /// By the same ports of this device's loopback. For Macs, Linux and iPhones.
    Ports,
    /// By an HTTP proxy with a password ([`PageDoor::proxy`]). For Android, where
    /// other apps could go to a port, too.
    Proxy,
}

pub type DoorProxy = pages::DoorProxy;

/// The proxy, on `127.0.0.1` of this device. The web view sends it all that is
/// for `localhost`, `127.0.0.1` and `[::1]`, and gives user and password to whoever
/// asks for them with this `realm`, and to nobody else: a page at `127.0.0.1` can ask,
/// too, and does not know it.
#[uniffi::remote(Record)]
pub struct DoorProxy {
    pub port: u16,
    /// Made up at each start.
    pub realm: String,
    pub user: String,
    pub password: String,
}

pub type PageLink = pages::PageLink;

/// Where a link leads.
#[uniffi::remote(Enum)]
pub enum PageLink {
    /// A page that a program serves on the session's machine: its address there,
    /// for [`PageDoor::address`].
    Page { address: String },
    /// An HTML file of the session's folder, relative to that, for
    /// [`PageDoor::file`].
    File { path: String },
}

/// Where a link in a message leads: to a page of the session's machine, to an HTML
/// file in its `folder` ([`Session::cwd`](mphant_protocol::Session::cwd)), or to
/// neither. Also for what the user types: a port alone will do.
#[uniffi::export]
pub fn page_link(link: String, folder: Option<String>) -> Option<PageLink> {
    pages::page_link(&link, folder.as_deref())
}

pub type PageSpan = mphant_desk::PageSpan;

/// A piece of a text that leads to a page, for the apps to draw as a link.
#[uniffi::remote(Record)]
pub struct PageSpan {
    /// In characters (grapheme clusters).
    pub start: u32,
    /// Up to but not including.
    pub end: u32,
    /// For [`page_link`]: an address, or the path of a file.
    pub link: String,
}

/// What of a text leads to a page of the session's machine, to draw as links. An
/// HTML file only where the text is code: in a sentence its name is mostly just a
/// name.
#[uniffi::export]
pub fn page_spans(text: String, code: bool) -> Vec<PageSpan> {
    mphant_desk::page_spans(&text, code)
}

/// The way from this device's web view to the machine's pages. It is open until
/// the app lets the object go.
#[derive(uniffi::Object)]
pub struct PageDoor(Arc<pages::PageDoor>);

#[uniffi::export]
impl Hub {
    /// What programs of the user serve as web pages on this machine: for
    /// `session` alone, or without one all that belongs to a session or works
    /// below the home folder. The machine asks each for its title, which takes a
    /// second at most: ask when the list is opened. Refused by hubs before
    /// protocol 24, and needs control access.
    pub async fn pages(&self, session: Option<String>) -> Result<Vec<Page>, HubError> {
        reply(self.client.pages(session).await)
    }

    /// Leads this device's web view to the machine's pages. All that asks shares
    /// one; it closes when the last one lets it go. Keep it as long as a page is
    /// on show, and no longer.
    ///
    /// Give the web view a store of its own for each machine
    /// ([`crate::login_machine_id`]), or one that is not kept, for cookies, for what
    /// pages keep and for their service workers: `http://localhost:5173` is another
    /// page on another machine, and would else be served by what this one left.
    pub fn page_door(&self, way: DoorWay) -> Arc<PageDoor> {
        let _runtime = RUNTIME.enter();
        Arc::new(PageDoor(self.client.page_door(way)))
    }
}

#[uniffi::export]
impl PageDoor {
    /// The address to load for a link or a port of the machine. Refused when
    /// nothing answers there. With [`DoorWay::Ports`] it listens first, and for the
    /// other pages of the same session as well, so that they find each other. Ask
    /// again before the page is loaded anew after the app was in the background.
    pub async fn address(&self, link: String) -> Result<String, HubError> {
        let door = self.0.clone();
        reply(background(async move { Ok::<_, HubError>(door.address(&link).await) }).await?)
    }

    /// The same for an HTML file of the session's folder, `path` relative to that.
    /// Refused for an absolute path and one with `..`. The page reads what lies in the
    /// folder and is not hidden, and in the home folder only what is beside it.
    /// Load the page again when what is in the folder has changed.
    pub async fn file(&self, session: String, path: String) -> Result<String, HubError> {
        let door = self.0.clone();
        let file = async move { Ok::<_, HubError>(door.file(&session, &path).await) };
        reply(background(file).await?)
    }

    /// For the web view's proxy settings; none with [`DoorWay::Ports`].
    pub fn proxy(&self) -> Option<DoorProxy> {
        self.0.proxy()
    }
}
