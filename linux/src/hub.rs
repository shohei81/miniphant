//! The bridge between a hub connection, which reports on Tokio's threads,
//! and the app, which lives on GTK's: events go through a channel and are
//! applied in order on the main loop.

use std::fmt;
use std::io::{self, ErrorKind};

use mphant_client::{
    DeviceAdded, Machine, Notice, Observer, PromptSink, Refusal, Route, Status, Unsent,
    WaitingPrompt, WantsIn,
};
use mphant_desk::trouble::{self, Trouble, Why};
use mphant_protocol::login::Login;
use mphant_protocol::{ChatMessage, Introduced};

use crate::l10n::tr;
use crate::model::MachineId;

pub enum Event {
    Status(Status),
    Machine(Machine),
    Notice(Notice),
    Chat(String, ChatMessage),
    ChatCleared(String),
    /// The prompts to a session its hub has not answered yet.
    Prompts(String, Vec<WaitingPrompt>),
    /// Those that are not sent any more, and why.
    Returned(String, Vec<WaitingPrompt>, Unsent),
    /// These notices were seen on some device.
    NoticesSeen(Vec<u64>),
    /// How the hub is reached now.
    Route(Route),
    /// To be kept in place of the one before: the way to the hub changed.
    Login(Login),
    DeviceAdded(DeviceAdded),
    /// Invitations to the user's other machines.
    Introduced(Vec<Introduced>),
    /// The way to a machine that was let in both ways.
    LetBack(Introduced),
    /// The machine that wants in there, or none any more.
    Asked(Option<WantsIn>),
    /// The fingerprint the hub is seen by nearby, while it is.
    Visible(Option<String>),
}

/// An event, the machine it is about, and the connection that reported it.
pub type Envelope = (MachineId, u64, Event);

pub struct Forward {
    pub machine: MachineId,
    pub generation: u64,
    pub events: async_channel::Sender<Envelope>,
}

impl Forward {
    fn post(&self, event: Event) {
        // Unbounded: sending never waits, and fails only once the app is gone.
        let _ = self
            .events
            .try_send((self.machine.clone(), self.generation, event));
    }
}

impl Observer for Forward {
    fn status_changed(&self, status: Status) {
        self.post(Event::Status(status));
    }

    fn machine_changed(&self, machine: Machine) {
        self.post(Event::Machine(machine));
    }

    fn notice(&self, notice: Notice) {
        self.post(Event::Notice(notice));
    }

    fn session_chat_message(&self, session: String, message: ChatMessage) {
        self.post(Event::Chat(session, message));
    }

    fn session_chat_cleared(&self, session: String) {
        self.post(Event::ChatCleared(session));
    }

    fn notices_seen(&self, notices: Vec<u64>) {
        self.post(Event::NoticesSeen(notices));
    }

    fn route_changed(&self, route: Route) {
        self.post(Event::Route(route));
    }

    fn login_changed(&self, login: Login) {
        self.post(Event::Login(login));
    }

    fn device_added(&self, device: DeviceAdded) {
        self.post(Event::DeviceAdded(device));
    }

    fn introduced(&self, machines: Vec<Introduced>) {
        self.post(Event::Introduced(machines));
    }

    fn let_back(&self, back: Introduced) {
        self.post(Event::LetBack(back));
    }

    fn asked(&self, ask: Option<WantsIn>) {
        self.post(Event::Asked(ask));
    }

    fn visible(&self, peer: Option<String>) {
        self.post(Event::Visible(peer));
    }
}

/// Hears of the prompts to one session.
pub struct Prompts {
    pub session: String,
    pub forward: Forward,
}

impl PromptSink for Prompts {
    fn waiting(&self, prompts: Vec<WaitingPrompt>) {
        self.forward
            .post(Event::Prompts(self.session.clone(), prompts));
    }

    fn returned(&self, prompts: Vec<WaitingPrompt>, why: Unsent) {
        self.forward
            .post(Event::Returned(self.session.clone(), prompts, why));
    }
}

/// The app's sentence for what went wrong. What was `said` of it is for
/// `:messages` and the log.
pub fn explain(trouble: Trouble, said: impl fmt::Display) -> String {
    let said = said.to_string();
    if !said.trim().is_empty() {
        eprintln!("miniphant: {}", said.trim());
    }
    trouble::explain(&trouble, &said, tr(false, true))
}

/// A connection's failure.
pub fn message(error: &mphant_client::Error) -> String {
    explain(error.trouble(), error)
}

pub fn refused(refusal: &Refusal) -> String {
    explain(Trouble::Refused(refusal.why.clone()), refusal)
}

/// The same for what a program said.
pub fn other(said: impl fmt::Display) -> String {
    explain(Trouble::Other, said)
}

/// The same for a file of this computer that could not be read or written.
pub fn system(error: &io::Error) -> String {
    let why = match error.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Why::Denied,
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Why::Full,
        ErrorKind::NotFound => Why::Missing,
        _ => return other(error),
    };
    explain(Trouble::Refused(Some(why)), error)
}
