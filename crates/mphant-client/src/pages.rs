//! The way from a web view on this device to the pages on a hub's machine: what
//! programs serve there on its loopback, and the HTML files of a session.
//!
//! A page is to find itself where it would at the machine, at
//! `http://localhost:<the same port>`: cookies, addresses of an API on another
//! port and live reload depend on it. So the client listens on that port of this
//! device's own loopback ([`DoorWay::Ports`]), or where other programs could go
//! there too, on a phone with Android, is an HTTP proxy with a password for the
//! web view alone ([`DoorWay::Proxy`]). Files it serves itself, the same way
//! everywhere.
//!
//! Whoever connects proves first that he may: on a computer that he is the user of
//! this program, and then with what he asks for, by the password of the proxy or the key
//! of the files. What a page of the internet has a browser ask is refused.

mod files;
mod http;
mod link;
mod owner;
mod proxy;
mod relay;
mod waiting;

use std::collections::{BTreeMap, HashSet};
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use mphant_protocol::{Command, Page, Why};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::sync::{Mutex as AsyncMutex, Semaphore};
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::{sleep, timeout};

use crate::client::Up;
use crate::replies::{self, Refusal, Reply};
use crate::tunnel::{self, Tunnel};
use crate::{Client, Error, Route};
use files::Site;
use http::{First, Head};
use link::Target;
pub use link::{PageLink, page_link};
pub use proxy::DoorProxy;
use waiting::{One, Waiting};

/// How many connections go through one at once; further ones wait. The hub has
/// room for more than one app of a device.
const MOST: usize = 120;
/// What is read of a connection at a time: as much as the hub takes in a piece.
const PIECE: usize = mphant_protocol::stream::MAX_DATA;
/// How many ports are open for one session, as its programs choose them.
const PORTS: usize = 16;
/// How long somebody who connects has to say what he wants.
const PATIENCE: Duration = Duration::from_secs(10);
/// How often it looks which ports a session has, while a page is on show.
const LOOKS: Duration = Duration::from_secs(5);
/// How long the first page waits for those beside it, as programs that are asked
/// for the first time may take their time.
const BESIDE: Duration = Duration::from_millis(1500);
/// How soon it listens again when the system took a port away, as iOS does while
/// the app sleeps.
const AGAIN: Duration = Duration::from_millis(200);

/// How a web view comes to the machine's pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DoorWay {
    /// By the same ports of this device's loopback. Another program of this
    /// device can go there too, as at the machine itself.
    Ports,
    /// By an HTTP proxy for which the web view alone has the password.
    Proxy,
}

/// The way from a web view to the machine's pages, open as long as somebody has
/// it: [`Client::page_door`].
pub struct PageDoor {
    inner: Arc<Inner>,
    /// What listens. It ends with the door.
    _tasks: Arc<Tasks>,
}

type Tasks = Mutex<JoinSet<()>>;

struct Inner {
    client: Weak<Client>,
    way: DoorWay,
    proxy: Option<DoorProxy>,
    ports: Mutex<Ports>,
    /// Held while a port is opened.
    opening: AsyncMutex<()>,
    sites: Mutex<Vec<Arc<Site>>>,
    /// Room for connections of those that may come.
    room: Semaphore,
    /// Those that did not prove it yet.
    waiting: Waiting,
    /// One at a time looks whose a connection is.
    looks: Semaphore,
    tasks: Weak<Tasks>,
    runtime: Handle,
}

#[derive(Default)]
struct Ports {
    /// Where it listens here for a port of the machine.
    open: BTreeMap<u16, Listens>,
    /// The sessions whose pages are on show: all their ports are open.
    sessions: HashSet<String>,
}

/// A port of this device, and what serves it.
struct Listens {
    at: u16,
    /// Whose it is, when it was opened beside a page of it.
    beside: Option<String>,
    task: Option<AbortHandle>,
}

impl PageDoor {
    pub(crate) fn new(client: &Arc<Client>, way: DoorWay) -> Self {
        let proxy = match way {
            DoorWay::Ports => None,
            DoorWay::Proxy => proxy::bind().ok(),
        };
        let (proxy, listener) = proxy.unzip();
        let tasks = Arc::new(Tasks::default());
        let inner = Arc::new(Inner {
            client: Arc::downgrade(client),
            way,
            proxy,
            ports: Mutex::default(),
            opening: AsyncMutex::default(),
            sites: Mutex::default(),
            room: Semaphore::new(MOST),
            waiting: Waiting::default(),
            looks: Semaphore::new(1),
            tasks: Arc::downgrade(&tasks),
            runtime: Handle::current(),
        });
        if let Some(listener) = listener {
            inner.spawn(listen(inner.clone(), vec![listener], Leads::Proxy));
        }
        if way == DoorWay::Ports {
            inner.spawn(keep_up(inner.clone()));
        }
        Self {
            inner,
            _tasks: tasks,
        }
    }

    /// The address to load for a link to a page of the machine, or for a port
    /// alone ([`page_link`]). Refused when nothing answers there. With
    /// [`DoorWay::Ports`] it listens first, for the other pages of the same
    /// session as well, so that they find each other, and goes on with those
    /// that come later.
    pub async fn address(&self, link: &str) -> Reply<String> {
        let Some(target) = Target::read(link) else {
            let message = format!("`{link}` is no page of that machine");
            let why = Some(Why::Missing);
            return Ok(Err(Refusal { message, why }));
        };
        let (client, up) = self.inner.client().await?;
        if let Err(refusal) = may(&up) {
            return Ok(Err(refusal));
        }
        let mut first = client.tunnel(target.port);
        // The others may come later, and this one is there.
        let beside = async { Ok(timeout(BESIDE, known(&client)).await) };
        let pages = match tokio::try_join!(first.opened(), beside) {
            Ok(((), Ok(Ok(Ok(pages))))) => pages,
            Ok(_) => Vec::new(),
            Err(refusal) => return Ok(Err(refusal)),
        };
        let page = pages.iter().find(|page| page.port == target.port);
        let https = target.https.unwrap_or(page.is_some_and(|page| page.https));
        if self.inner.way == DoorWay::Proxy || up.route == Route::Local {
            return Ok(Ok(target.address(https, target.port)));
        }
        let port = match self.inner.open(target.port, None).await {
            Ok(port) => port,
            Err(e) => return Ok(Err(e.to_string().into())),
        };
        if let Some(session) = page.and_then(|page| page.session.clone()) {
            self.inner.ports().sessions.insert(session);
            self.inner.open_all(&pages).await;
        }
        Ok(Ok(target.address(https, port)))
    }

    /// The address to load for an HTML file of the session's folder, `path`
    /// relative to that. What the file names beside it is found as well, and
    /// nothing outside of the folder nor anything hidden in it: see
    /// [`Command::Download`]. Refused for an absolute path and one with `..`. Load it
    /// again for what has changed.
    pub async fn file(&self, session: &str, path: &str) -> Reply<String> {
        let Some(path) = inside(path) else {
            let message = format!("`{path}` is not inside the session's folder");
            let why = Some(Why::Outside);
            return Ok(Err(Refusal { message, why }));
        };
        let (_, up) = self.inner.client().await?;
        if let Err(refusal) = may(&up) {
            return Ok(Err(refusal));
        }
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        Ok(match self.inner.site(session, folder).await {
            Ok(site) => Ok(site.address(&path, self.inner.way)),
            Err(e) => Err(e.to_string().into()),
        })
    }

    /// Where the proxy is, for the web view's settings; none with
    /// [`DoorWay::Ports`].
    pub fn proxy(&self) -> Option<DoorProxy> {
        self.inner.proxy.clone()
    }
}

/// `path` in its shortest form, if it cannot lead out of a folder.
fn inside(path: &str) -> Option<String> {
    let parts = path.split('/').filter(|part| !matches!(*part, "" | "."));
    let is_inside = !path.starts_with('/') && parts.clone().all(|part| part != "..");
    is_inside.then(|| parts.collect::<Vec<_>>().join("/"))
}

/// Whether this device may see pages of that hub.
fn may(up: &Up) -> Result<(), Refusal> {
    if up.protocol < tunnel::SINCE {
        return Err(tunnel::outdated());
    }
    if !up.control {
        return Err(Refusal {
            message: "this device is paired read-only".into(),
            why: Some(Why::WatchOnly),
        });
    }
    Ok(())
}

/// The port of an address that names none.
fn usual_port(https: bool) -> u16 {
    if https { 443 } else { 80 }
}

/// The pages of the machine, without asking what is known already.
async fn known(client: &Client) -> Reply<Vec<Page>> {
    let pages = Command::Pages {
        session: None,
        known: true,
    };
    replies::pages(client.call(pages).await?)
}

/// Has the ports of the sessions on show open here as they come.
async fn keep_up(inner: Arc<Inner>) {
    loop {
        sleep(LOOKS).await;
        if inner.ports().sessions.is_empty() {
            continue;
        }
        let Some(client) = inner.client.upgrade() else {
            return;
        };
        if let Ok(Ok(pages)) = known(&client).await {
            inner.open_all(&pages).await;
        }
    }
}

impl Inner {
    fn ports(&self) -> MutexGuard<'_, Ports> {
        self.ports.lock().expect("ports lock")
    }

    fn sites(&self) -> MutexGuard<'_, Vec<Arc<Site>>> {
        self.sites.lock().expect("sites lock")
    }

    /// Does `work` as long as the door is open and the client is there; none when
    /// they are not.
    fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) -> Option<AbortHandle> {
        let (tasks, client) = (self.tasks.upgrade()?, self.client.upgrade()?);
        let gone = client.gone();
        let work = async move {
            tokio::select! {
                () = gone => {}
                () = work => {}
            }
        };
        let mut tasks = tasks.lock().expect("tasks lock");
        Some(tasks.spawn_on(work, &self.runtime))
    }

    /// The client once it has a hub, now or soon.
    async fn client(&self) -> Result<(Arc<Client>, Up), Error> {
        let gone = || Error::Closed("connection lost".into());
        let client = self.client.upgrade().ok_or_else(gone)?;
        let up = client.up().await?;
        Ok((client, up))
    }

    /// A connection to `port` of the machine.
    async fn tunnel(&self, port: u16) -> io::Result<Tunnel> {
        let (client, _) = self.client().await.map_err(io::Error::other)?;
        Ok(client.tunnel(port))
    }

    /// Listens for `port` of the machine: at the same one or, when that is taken here,
    /// at another. `beside` a page of a session on show another is of no use, nor more
    /// than [`PORTS`] of them. Returns where.
    async fn open(self: &Arc<Self>, port: u16, beside: Option<&str>) -> io::Result<u16> {
        let _opening = self.opening.lock().await;
        let known = self.ports().open.get(&port).map(|open| open.at);
        let listeners = match known {
            Some(at) if answers(at).await => return Ok(at),
            Some(at) => {
                let dead = self.ports().open.remove(&port);
                ended(dead.and_then(|dead| dead.task)).await;
                bind(at).await?
            }
            None => match bind(port).await {
                Err(_) if beside.is_none() => bind(0).await?,
                bound => bound?,
            },
        };
        let at = listeners[0].local_addr()?.port();
        let task = self.spawn(listen(self.clone(), listeners, Leads::Port(port)));
        let beside = beside.map(str::to_owned);
        self.ports().open.insert(port, Listens { at, beside, task });
        Ok(at)
    }

    /// Opens those of `pages` that belong to the sessions on show and are known to be
    /// pages. One whose port is taken here is left out: the others would not find it
    /// at another.
    async fn open_all(self: &Arc<Self>, pages: &[Page]) {
        for page in pages.iter().filter(|page| !page.silent) {
            let Some(session) = &page.session else {
                continue;
            };
            let is_wanted = {
                let ports = self.ports();
                let of_it = |port: &&Listens| port.beside.as_ref() == Some(session);
                // With the one that the user opened.
                let has_room = ports.open.values().filter(of_it).count() + 1 < PORTS;
                let is_new = !ports.open.contains_key(&page.port);
                has_room && is_new && ports.sessions.contains(session)
            };
            if is_wanted {
                let _ = self.open(page.port, Some(session)).await;
            }
        }
    }

    /// Where the files of a session are served to the pages in its `folder`.
    async fn site(self: &Arc<Self>, session: &str, folder: &str) -> io::Result<Arc<Site>> {
        let _opening = self.opening.lock().await;
        let it = |site: &&Arc<Site>| site.session == session && site.folder == folder;
        let known = self.sites().iter().find(it).cloned();
        // Nobody listens at a port that only the proxy knows.
        if self.way == DoorWay::Proxy {
            return Ok(known.unwrap_or_else(|| {
                let site = Arc::new(Site::new(session, folder, files::made_up_port()));
                self.sites().push(site.clone());
                site
            }));
        }
        let (site, listeners) = match known {
            Some(site) if answers(site.port).await => return Ok(site),
            Some(site) => {
                let dead = site.task.lock().expect("task lock").take();
                ended(dead).await;
                let listeners = bind(site.port).await?;
                (site, listeners)
            }
            None => {
                let listeners = bind(0).await?;
                let port = listeners[0].local_addr()?.port();
                let site = Arc::new(Site::new(session, folder, port));
                self.sites().push(site.clone());
                (site, listeners)
            }
        };
        let task = self.spawn(listen(self.clone(), listeners, Leads::Site(site.clone())));
        *site.task.lock().expect("task lock") = task;
        Ok(site)
    }
}

/// Ends what listens at a port that the system took away, as iOS does while the app
/// sleeps.
async fn ended(task: Option<AbortHandle>) {
    let Some(task) = task else {
        return;
    };
    task.abort();
    while !task.is_finished() {
        sleep(Duration::from_millis(1)).await;
    }
}

/// Listens on `port` of this device's loopback, or on a free one for 0: for IPv4,
/// and for IPv6 if there is that, as `localhost` is either.
async fn bind(port: u16) -> io::Result<Vec<TcpListener>> {
    // Apple's systems give away the port of a program that listens everywhere.
    if port != 0 && cfg!(target_vendor = "apple") && answers(port).await {
        return Err(ErrorKind::AddrInUse.into());
    }
    const TRIES: usize = 8;
    for _ in 0..TRIES {
        let first = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
        let at = first.local_addr()?.port();
        return match TcpListener::bind((Ipv6Addr::LOCALHOST, at)).await {
            Ok(second) => Ok(vec![first, second]),
            Err(e) if e.kind() == ErrorKind::AddrInUse && port == 0 => continue,
            Err(e) if e.kind() == ErrorKind::AddrInUse => Err(e),
            Err(_) => Ok(vec![first]),
        };
    }
    Err(ErrorKind::AddrInUse.into())
}

/// Whether some program of this device listens on `port`.
async fn answers(port: u16) -> bool {
    let answers = async |at: IpAddr| {
        let open = timeout(Duration::from_secs(1), TcpStream::connect((at, port))).await;
        // One that does not even take it is there, too.
        open.is_err() || open.is_ok_and(|open| open.is_ok())
    };
    answers(Ipv4Addr::LOCALHOST.into()).await || answers(Ipv6Addr::LOCALHOST.into()).await
}

/// Where connections to a listener go.
#[derive(Clone)]
enum Leads {
    /// To this port of the machine.
    Port(u16),
    Site(Arc<Site>),
    Proxy,
}

/// Serves what connects, until it is dropped.
async fn listen(inner: Arc<Inner>, mut listeners: Vec<TcpListener>, leads: Leads) {
    let mut open = JoinSet::new();
    loop {
        // One for IPv4, and one for IPv6 where there is that.
        let accepted = match &listeners[..] {
            [first, second, ..] => tokio::select! {
                accepted = first.accept() => accepted,
                accepted = second.accept() => accepted,
            },
            [one] => one.accept().await,
            [] => return,
        };
        while open.try_join_next().is_some() {}
        match accepted {
            Ok((stream, _)) => {
                let _ = stream.set_nodelay(true);
                let waits = inner.waiting.enter().await;
                open.spawn(serve(inner.clone(), stream, waits, leads.clone()));
            }
            Err(_) => again(&mut listeners).await,
        }
    }
}

/// Listens anew where it did.
async fn again(listeners: &mut [TcpListener]) {
    sleep(AGAIN).await;
    for listener in listeners {
        // Until then the old one says what is wrong, and it is tried again.
        if let Ok(at) = listener.local_addr()
            && let Ok(new) = TcpListener::bind(at).await
        {
            *listener = new;
        }
    }
}

async fn serve(inner: Arc<Inner>, mut stream: TcpStream, waits: One, leads: Leads) {
    let served = async {
        let Some(asked) = hear(&inner, &mut stream, waits, &leads).await? else {
            return Ok(());
        };
        let _room = inner.room.acquire().await.map_err(io::Error::other)?;
        match (asked, leads) {
            (Asked::First(first), Leads::Port(port)) => {
                let tunnel = inner.tunnel(port).await?;
                relay::relay(&mut stream, tunnel, first, false).await
            }
            (Asked::Request(request, _), Leads::Site(site)) => {
                site.answer(&inner, &mut stream, &request).await
            }
            (Asked::Request(request, sent), _) => {
                proxy::serve(&inner, &mut stream, request, sent).await
            }
            (Asked::First(_), _) => unreachable!("only a port hears that"),
        }
    };
    if served.await.is_err() {
        // So that half an answer is not taken for a whole one.
        let _ = stream.set_zero_linger();
    }
}

/// What somebody wants who may come.
enum Asked {
    /// Of a program, whatever it is.
    First(First),
    /// Of the proxy or of files, with the password or the key, and what came behind it.
    Request(Head, Vec<u8>),
}

/// Hears what is asked for by one that connected. None for one that had his answer; an
/// error for one that may not come, is too slow, or was here longest while many wait.
async fn hear(
    inner: &Inner,
    stream: &mut TcpStream,
    waits: One,
    leads: &Leads,
) -> io::Result<Option<Asked>> {
    let asked = async {
        let look = inner.looks.acquire().await.map_err(io::Error::other)?;
        if !owner::is_own(stream).await? {
            return Err(ErrorKind::PermissionDenied.into());
        }
        drop(look);
        Ok(match leads {
            Leads::Port(_) => First::read(stream, Vec::new()).await?.map(Asked::First),
            Leads::Site(site) => {
                let request = site.hear(stream).await?;
                request.map(|request| Asked::Request(request, Vec::new()))
            }
            Leads::Proxy => {
                let proxy = inner.proxy.as_ref().expect("the way is a proxy");
                let request = proxy::hear(proxy, stream).await?;
                request.map(|(request, sent)| Asked::Request(request, sent))
            }
        })
    };
    tokio::select! {
        asked = timeout(PATIENCE, asked) => asked?,
        () = waits.pressed() => Err(ErrorKind::ConnectionAborted.into()),
    }
}

#[cfg(test)]
mod tests {
    use mphant_protocol::login::{Login, Reach};

    use super::*;

    struct Deaf;

    impl crate::Observer for Deaf {
        fn status_changed(&self, _: crate::Status) {}
        fn machine_changed(&self, _: crate::Machine) {}
        fn notice(&self, _: crate::Notice) {}
        fn session_chat_message(&self, _: String, _: mphant_protocol::ChatMessage) {}
        fn session_chat_cleared(&self, _: String) {}
        fn notices_seen(&self, _: Vec<u64>) {}
        fn route_changed(&self, _: Route) {}
        fn login_changed(&self, _: Login) {}
        fn device_added(&self, _: crate::DeviceAdded) {}
        fn introduced(&self, _: Vec<mphant_protocol::Introduced>) {}
        fn asked(&self, _: Option<crate::WantsIn>) {}
        fn let_back(&self, _: mphant_protocol::Introduced) {}
        fn visible(&self, _: Option<String>) {}
    }

    #[tokio::test]
    async fn a_port_that_the_system_took_away_is_opened_again() {
        let nobody = Login {
            reach: Reach::Local("127.0.0.1:1".parse().unwrap()),
            fingerprint: [0; 32],
            secret: [0; 32],
        };
        let client = Arc::new(Client::start(nobody, None, Arc::new(Deaf)));
        let door = client.page_door(DoorWay::Ports);
        let site = door.inner.site("3", "").await.unwrap();
        let port = {
            let free = bind(0).await.unwrap();
            free[0].local_addr().unwrap().port()
        };
        assert_eq!(door.inner.open(port, None).await.unwrap(), port);
        // It listens no more and does not know.
        door._tasks.lock().unwrap().abort_all();
        while answers(port).await || answers(site.port).await {
            sleep(Duration::from_millis(1)).await;
        }
        assert_eq!(door.inner.open(port, None).await.unwrap(), port);
        assert!(answers(port).await);
        let again = door.inner.site("3", "").await.unwrap();
        assert!(Arc::ptr_eq(&site, &again), "pages of it would be strangers");
        assert!(answers(site.port).await);
    }
}
