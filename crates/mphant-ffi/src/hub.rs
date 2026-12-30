//! The connection to one machine's hub, and what it reports.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use mphant_client::{Client, DeviceAdded, Observer, Refusal, WantsIn};
use mphant_protocol::login::Login;
use mphant_protocol::{Introduced, Session, Trouble};

use crate::RUNTIME;
use crate::check::Route;
use crate::device::{self, Device};
use crate::session::SessionChatListener;
use crate::words;

#[derive(Debug, Clone, uniffi::Record)]
pub struct Machine {
    pub name: String,
    /// Protocol version advertised by the hub in Welcome.
    pub protocol: u32,
    /// The version of Miniphant the hub comes from, e.g. `0.1.11`. None from
    /// one older than that.
    pub version: Option<String>,
    /// Whether this device may type and start sessions there. When false,
    /// disable those controls instead of waiting for a refusal.
    pub control: bool,
    /// By number.
    pub sessions: Vec<Session>,
}

/// Something an agent or another device wants the user to see now.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Notice {
    /// Names it in [`Hub::seen_notice`] and [`HubObserver::notices_seen`].
    pub id: u64,
    /// The session it is about, when there is one.
    pub session: Option<String>,
    pub title: String,
    pub body: String,
    /// It is about other sessions, too: that this one is on screen does not make
    /// it seen. The hub tells when it was ([`HubObserver::notices_seen`]).
    pub stays: bool,
}

/// Crosses the boundary as its variant plus one message, the `Display` text
/// below. Show the message; branch on the variant.
#[derive(Debug, uniffi::Error)]
#[uniffi(flat_error)]
pub enum HubError {
    /// The machine did not answer.
    Unreachable { message: String },
    /// The hub's certificate is not the one this device was paired with.
    Untrusted { message: String },
    /// The hub does not know this device, e.g. after a revoke.
    Rejected,
    /// Miniphant on the hub's machine is too old for this version.
    Outdated,
    /// The connection is down.
    Closed { message: String },
    /// The peer did not speak the Miniphant protocol.
    Protocol { message: String },
    /// The stored text is no login that leads anywhere:
    /// [`crate::login_machine_id`] tells why.
    InvalidLogin { message: String },
    /// The hub received the command and refused it; `message` says why.
    Refused(Refusal),
}

/// What the client read from the hub's answer, or the hub's refusal.
pub(crate) fn reply<T>(answer: mphant_client::replies::Reply<T>) -> Result<T, HubError> {
    answer?.map_err(HubError::Refused)
}

impl HubError {
    /// What was said of it, in English.
    pub(crate) fn said(&self) -> String {
        match self {
            Self::Unreachable { message } => format!("cannot reach the hub: {message}"),
            Self::Untrusted { message } => {
                format!("the hub's certificate does not match: {message}")
            }
            Self::Rejected => "pair this device again: the hub does not know it".into(),
            Self::Outdated => mphant_client::Error::Outdated.to_string(),
            Self::Closed { message } => format!("the connection was lost: {message}"),
            Self::Protocol { message } => format!("unexpected data from the hub: {message}"),
            Self::InvalidLogin { message } => message.clone(),
            Self::Refused(refusal) => refusal.message.clone(),
        }
    }
}

impl fmt::Display for HubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&words::failure(self))
    }
}

impl From<mphant_client::Error> for HubError {
    fn from(error: mphant_client::Error) -> Self {
        use mphant_client::Error;
        match error {
            Error::Unreachable(message) => Self::Unreachable { message },
            Error::Untrusted(message) => Self::Untrusted { message },
            Error::Rejected => Self::Rejected,
            Error::Outdated => Self::Outdated,
            Error::Closed(message) => Self::Closed { message },
            Error::Protocol(message) => Self::Protocol { message },
            #[cfg(feature = "mobile")]
            Error::Ssh(error) => Self::Unreachable {
                message: error.to_string(),
            },
            #[cfg(feature = "desktop")]
            Error::Host(error) => Self::Unreachable {
                message: error.to_string(),
            },
            // Only said to an invitation, which no command is.
            Error::Used => Self::Refused(Error::Used.to_string().into()),
        }
    }
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum Status {
    Connecting,
    Connected,
    /// The connection failed and is being retried; `reason` says why.
    /// [`Hub::reconnect`] retries at once.
    Retrying {
        reason: String,
        trouble: Away,
    },
    /// Miniphant on the hub's machine is too old for this version: say to
    /// update it there. The connection is tried again now and then, and on
    /// [`Hub::reconnect`].
    Outdated,
    /// The hub no longer knows this device, e.g. after a revoke. It must be
    /// paired again.
    Rejected,
    /// The hub's certificate is not the one this device was paired with: its
    /// identity was reset, or something sits in between. Pair again only
    /// after checking the machine.
    Untrusted {
        reason: String,
    },
    /// Over SSH: the machine was reached, but its hub does not run there. It
    /// is tried again; joining the machine again starts it.
    HubStopped,
    /// Over SSH, on phones: the machine shows another key than the one the
    /// user said yes to, or the app knows none. It was set up anew, or something else
    /// answers in its place. Nothing was sent to it. Connect with `host_key`
    /// only after the user checked the fingerprint.
    HostKeyChanged {
        host_key: String,
        fingerprint: String,
    },
    /// Over SSH, on phones: the machine did not take the key or the password.
    SignInRefused,
    /// Over SSH, on computers: `ssh` has something to ask the user, such as a
    /// password. Run `command` in a terminal window, then call
    /// [`Hub::reconnect`]; nothing is tried before that.
    NeedsPerson {
        command: Vec<String>,
    },
    /// Over SSH, on computers: `ssh` refuses the machine, which shows another
    /// host key than the one it is known by. `ssh` says what to do, in a
    /// terminal. Nothing was sent to the machine.
    HostRefused,
}

/// What keeps a hub away that is tried again, by what helps, for an app that says
/// it in its own language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Away {
    /// Nothing answers yet.
    Silent,
    /// Over SSH: Miniphant is not on the machine any more.
    NoHub,
    /// Over SSH: the machine's SSH server forwards no connections.
    ForwardingOff,
    /// Over SSH: the machine hung up as the app signed in, mostly because it
    /// lets in some users only.
    HungUp,
    /// Anything else, which the reason tells.
    Other,
}

impl From<Trouble> for Away {
    fn from(trouble: Trouble) -> Self {
        match trouble {
            Trouble::Away => Self::Silent,
            Trouble::NoHub => Self::NoHub,
            Trouble::ForwardingOff => Self::ForwardingOff,
            Trouble::HungUp => Self::HungUp,
            _ => Self::Other,
        }
    }
}

impl From<mphant_client::Status> for Status {
    fn from(status: mphant_client::Status) -> Self {
        use mphant_client::Error as E;
        use mphant_client::Status as S;
        #[cfg(feature = "desktop")]
        use mphant_client::hosts::HostError as Host;
        #[cfg(feature = "mobile")]
        use mphant_client::ssh::Error as Ssh;
        match status {
            S::Connecting => Self::Connecting,
            S::Connected => Self::Connected,
            #[cfg(feature = "mobile")]
            S::Retrying(E::Ssh(Ssh::HubStopped)) => Self::HubStopped,
            #[cfg(feature = "mobile")]
            S::Stopped(E::Ssh(Ssh::HostKeyUnknown(shown) | Ssh::HostKeyChanged { shown, .. })) => {
                Self::HostKeyChanged {
                    host_key: shown.to_string(),
                    fingerprint: shown.fingerprint(),
                }
            }
            #[cfg(feature = "mobile")]
            S::Stopped(E::Ssh(_)) => Self::SignInRefused,
            #[cfg(feature = "desktop")]
            S::Retrying(E::Host(Host::HubStopped)) => Self::HubStopped,
            #[cfg(feature = "desktop")]
            S::Retrying(E::Host(Host::NeedsPerson { command })) => Self::NeedsPerson { command },
            #[cfg(feature = "desktop")]
            S::Stopped(E::Host(_)) => Self::HostRefused,
            S::Retrying(E::Outdated) => Self::Outdated,
            S::Retrying(e) => Self::Retrying {
                reason: words::status(&e),
                trouble: e.trouble().into(),
            },
            S::Stopped(E::Rejected) => Self::Rejected,
            S::Stopped(e) => Self::Untrusted {
                reason: words::status(&e),
            },
        }
    }
}

/// The version of the protocol this app speaks, for its About page; a hub
/// says its own in [`Machine::protocol`].
#[uniffi::export]
pub fn protocol_version() -> u32 {
    mphant_protocol::PROTOCOL_VERSION
}

/// Implemented by the app. Called on a background thread; hop to the UI
/// thread and return quickly.
#[uniffi::export(with_foreign)]
pub trait HubObserver: Send + Sync {
    fn status_changed(&self, status: Status);
    /// How the hub is reached, whenever it was.
    fn route_changed(&self, route: Route);
    fn machine_changed(&self, machine: Machine);
    /// Show it as a notification. It is not repeated to devices that
    /// connect later.
    fn notice(&self, notice: Notice);
    /// These notices ([`Notice::id`]) were seen on some device: clear their
    /// notifications.
    fn notices_seen(&self, notices: Vec<u64>);
    /// The hub is found elsewhere from now on. Store `login` in place of the
    /// one the hub was connected with.
    fn login_changed(&self, login: String);
    /// Another device was paired with the machine. Only devices with control
    /// hear it.
    fn device_added(&self, device: DeviceAdded);
    /// The user gives this device other machines of his: enroll with them,
    /// [`Device::enroll_with_all`]. Heard only within ten minutes after this
    /// device came with a code, and only what the app sent that showed it: no
    /// hub can say this by itself.
    fn introduced(&self, machines: Vec<Introduced>);
    /// The machine that was let in to this computer lets it in as well, as the
    /// user chose with [`AskAnswer::AllowBoth`](mphant_protocol::AskAnswer):
    /// enroll with it, [`Device::enroll_with_all`] with this one, without a
    /// question. Only heard from the hub on the app's own computer while the
    /// app has it visible ([`Hub::set_visible`]); never on phones.
    fn let_back(&self, back: Introduced);
    /// The machine that asks to be let in now: show a card over everything,
    /// with its number large, and answer with [`Hub::answer_ask`]. None when
    /// it asks no more, was answered on another device, or the connection is
    /// gone. Only devices with control hear it.
    fn asked(&self, ask: Option<WantsIn>);
    /// After [`Hub::set_visible`]: the [`crate::login_machine_id`] the hub is
    /// announced with on the local network, none once it is not visible for
    /// this app any more. The app leaves that machine out of those it finds.
    fn visible(&self, peer: Option<String>);
}

/// The listener of each session this connection follows.
pub(crate) type Listeners = Arc<Mutex<HashMap<String, Arc<dyn SessionChatListener>>>>;

struct Bridge {
    observer: Arc<dyn HubObserver>,
    listeners: Listeners,
    name: Arc<Mutex<String>>,
}

impl Bridge {
    fn listener(&self, session: &str) -> Option<Arc<dyn SessionChatListener>> {
        self.listeners
            .lock()
            .expect("listeners lock")
            .get(session)
            .cloned()
    }
}

impl Observer for Bridge {
    fn status_changed(&self, status: mphant_client::Status) {
        self.observer.status_changed(status.into());
    }

    fn route_changed(&self, route: mphant_client::Route) {
        self.observer.route_changed(route.into());
    }

    fn machine_changed(&self, machine: mphant_client::Machine) {
        self.name
            .lock()
            .expect("name lock")
            .clone_from(&machine.name);
        self.observer.machine_changed(Machine {
            name: machine.name,
            protocol: machine.protocol,
            version: machine.version,
            control: machine.control,
            sessions: machine.sessions,
        });
    }

    fn notice(&self, notice: mphant_client::Notice) {
        let stays = notice.returned.is_some();
        let own = notice
            .returned
            .map(|returned| returned.sentences(words::is_japanese()));
        let (title, body) = own.unwrap_or((notice.title, notice.body));
        self.observer.notice(Notice {
            id: notice.id,
            session: notice.session,
            title,
            body,
            stays,
        });
    }

    fn session_chat_message(&self, session: String, message: mphant_protocol::ChatMessage) {
        if let Some(listener) = self.listener(&session) {
            listener.message(message);
        }
    }

    fn session_chat_cleared(&self, session: String) {
        if let Some(listener) = self.listener(&session) {
            listener.cleared();
        }
    }

    fn notices_seen(&self, notices: Vec<u64>) {
        self.observer.notices_seen(notices);
    }

    fn login_changed(&self, login: Login) {
        self.observer.login_changed(login.to_string());
    }

    fn device_added(&self, device: DeviceAdded) {
        self.observer.device_added(device);
    }

    fn introduced(&self, machines: Vec<Introduced>) {
        self.observer.introduced(machines);
    }

    fn let_back(&self, back: Introduced) {
        self.observer.let_back(back);
    }

    fn asked(&self, ask: Option<WantsIn>) {
        self.observer.asked(ask);
    }

    fn visible(&self, peer: Option<String>) {
        self.observer.visible(peer);
    }
}

/// A live connection to one machine's hub. A command fails at once while
/// there is no connection, rather than reach the hub minutes late; only what
/// goes through [`Hub::send_prompt`] waits.
#[derive(uniffi::Object)]
pub struct Hub {
    pub(crate) client: Arc<Client>,
    pub(crate) listeners: Listeners,
    /// What the machine is called, as last heard.
    name: Arc<Mutex<String>>,
}

impl Hub {
    pub(crate) fn machine_name(&self) -> String {
        self.name.lock().expect("name lock").clone()
    }

    pub(crate) fn start(
        observer: Arc<dyn HubObserver>,
        client: impl FnOnce(Arc<dyn Observer>) -> Client,
    ) -> Arc<Self> {
        let _runtime = RUNTIME.enter();
        let listeners = Listeners::default();
        let name = Arc::<Mutex<String>>::default();
        let bridge = Bridge {
            observer,
            listeners: listeners.clone(),
            name: name.clone(),
        };
        Arc::new(Self {
            client: Arc::new(client(Arc::new(bridge))),
            listeners,
            name,
        })
    }
}

#[uniffi::export]
impl Hub {
    /// Starts connecting with a login ([`crate::Enrolled::login`], or what
    /// `mphd login` printed for the hub on this computer) and keeps
    /// reconnecting until the object is released. `device` is this device's
    /// one [`Device`].
    #[uniffi::constructor]
    pub fn connect(
        login: String,
        device: Arc<Device>,
        observer: Arc<dyn HubObserver>,
    ) -> Result<Arc<Self>, HubError> {
        let login = device::login(&login)?;
        let device = device.0.clone();
        Ok(Self::start(observer, |bridge| {
            Client::start(login, Some(device), bridge)
        }))
    }

    /// Retries a failed connection now instead of after the backoff, e.g.
    /// when the user asks for it. Does nothing while connected.
    pub fn reconnect(&self) {
        self.client.reconnect();
    }

    /// How the hub is reached right now, none while it is not; [`HubObserver::route_changed`] says
    /// when that changes.
    pub fn route(&self) -> Option<Route> {
        self.client.route().map(Into::into)
    }

    /// Shows a notice on every device connected to this hub, this one
    /// included, about `session` when it names one. Returns the notice's
    /// [`Notice::id`], which tells it from another device's notice with the
    /// same words.
    pub async fn notify(
        &self,
        title: String,
        body: String,
        session: Option<String>,
    ) -> Result<Option<u64>, HubError> {
        reply(self.client.notify(title, body, session).await)
    }

    /// Says the notice `notice` ([`Notice::id`]) was seen on this device:
    /// its notification was opened, or the app showed it while in front.
    /// Every device then hears [`HubObserver::notices_seen`].
    pub async fn seen_notice(&self, notice: u64) -> Result<(), HubError> {
        reply(self.client.seen_notice(notice).await)
    }
}

#[cfg(all(test, feature = "mobile"))]
mod tests {
    use mphant_client::{Error, Status as S, ssh};

    use super::{Away, Status};

    #[test]
    fn what_keeps_a_hub_away_is_told_by_what_helps() {
        let away = |error| match Status::from(S::Retrying(error)) {
            Status::Retrying { trouble, .. } => trouble,
            other => panic!("{other:?}"),
        };
        assert_eq!(away(Error::Closed("gone".into())), Away::Silent);
        assert_eq!(away(ssh::Error::NoHub.into()), Away::NoHub);
        assert_eq!(away(ssh::Error::NoForwarding.into()), Away::ForwardingOff);
        assert_eq!(away(Error::Protocol("what".into())), Away::Other);
    }
}
