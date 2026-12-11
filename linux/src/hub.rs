//! The bridge between a hub connection, which reports on Tokio's threads,
//! and the app, which lives on GTK's: events go through a channel and are
//! applied in order on the main loop. Call audio goes straight to the
//! player instead, so that it never waits for the interface, and a
//! browser's pictures are decoded before they get there.

use std::sync::{Arc, Mutex};

use gtk::{gdk, glib};
use mphant_client::{Machine, Notice, Observer, Status};
use mphant_protocol::{Approval, Bot, BrowserFrame, ChatMessage, PairingLink};

use crate::audio::Player;
use crate::model::MachineId;

pub enum Event {
    Status(Status),
    Machine(Machine),
    Bots(Vec<Bot>),
    Approvals(Vec<Approval>),
    Notice(Notice),
    Chat(String, ChatMessage),
    Answered(String),
    Cleared(String),
    SessionChat(String, ChatMessage),
    SessionCleared(String),
    /// A bot's conversation was seen on some device down to `seq`.
    ChatSeen(String, u64),
    /// These notices were seen on some device.
    NoticesSeen(Vec<u64>),
    /// The hub moved to the relay this link names.
    RelayChanged(PairingLink),
    CallEnded(Option<String>),
    /// A picture of the browser this connection watches, decoded; `None`
    /// when it could not be.
    BrowserFrame(BrowserFrame, Option<gdk::Texture>),
    /// No more pictures come from this bot's browser.
    BrowserClosed(String),
}

/// An event, the machine it is about, and the connection that reported it.
pub type Envelope = (MachineId, u64, Event);

pub struct Forward {
    pub machine: MachineId,
    pub generation: u64,
    pub events: async_channel::Sender<Envelope>,
    pub player: Arc<Mutex<Option<Player>>>,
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

    fn bots_changed(&self, bots: Vec<Bot>) {
        self.post(Event::Bots(bots));
    }

    fn approvals_changed(&self, approvals: Vec<Approval>) {
        self.post(Event::Approvals(approvals));
    }

    fn notice(&self, notice: Notice) {
        self.post(Event::Notice(notice));
    }

    fn chat_message(&self, bot: String, message: ChatMessage) {
        self.post(Event::Chat(bot, message));
    }

    fn chat_answered(&self, bot: String, _seq: u64) {
        self.post(Event::Answered(bot));
    }

    fn chat_cleared(&self, bot: String) {
        self.post(Event::Cleared(bot));
    }

    fn session_chat_message(&self, session: String, message: ChatMessage) {
        self.post(Event::SessionChat(session, message));
    }

    fn session_chat_cleared(&self, session: String) {
        self.post(Event::SessionCleared(session));
    }

    fn chat_seen(&self, bot: String, seq: u64) {
        self.post(Event::ChatSeen(bot, seq));
    }

    fn notices_seen(&self, notices: Vec<u64>) {
        self.post(Event::NoticesSeen(notices));
    }

    fn relay_changed(&self, link: PairingLink) {
        self.post(Event::RelayChanged(link));
    }

    fn call_audio(&self, audio: Vec<u8>) {
        if let Some(player) = self.player.lock().unwrap().as_ref() {
            player.play(audio);
        }
    }

    fn call_interrupted(&self) {
        if let Some(player) = self.player.lock().unwrap().as_ref() {
            player.interrupt();
        }
    }

    fn call_ended(&self, reason: Option<String>) {
        self.post(Event::CallEnded(reason));
    }

    fn browser_frame(&self, frame: BrowserFrame, jpeg: Vec<u8>) {
        let texture = gdk::Texture::from_bytes(&glib::Bytes::from_owned(jpeg)).ok();
        self.post(Event::BrowserFrame(frame, texture));
    }

    fn browser_closed(&self, bot: String) {
        self.post(Event::BrowserClosed(bot));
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
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}
