//! The bridge between a hub connection, which reports on Tokio's threads,
//! and the app, which lives on GTK's: events go through a channel and are
//! applied in order on the main loop.

use mphant_client::{DeviceAdded, Machine, Notice, Observer, Route, Status, WantsIn};
use mphant_protocol::login::Login;
use mphant_protocol::{ChatMessage, Introduced};

use crate::model::MachineId;

pub enum Event {
    Status(Status),
    Machine(Machine),
    Notice(Notice),
    Chat(String, ChatMessage),
    ChatCleared(String),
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

/// A hub's answer or failure, worded for the user.
pub fn message(error: &mphant_client::Error) -> String {
    sentence(&error.to_string())
}

/// Starts with a capital and ends with a full stop, as the app's sentences do.
pub fn sentence(text: &str) -> String {
    let mut chars = text.trim().chars();
    let mut out: String = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => return String::new(),
    };
    if !out.ends_with(['.', '!', '?', '。']) {
        out.push('.');
    }
    out
}
