//! Notices, and what the user has seen on one device, told to all of them
//! so their notifications clear (#33).
//!
//! A notice is seen when a device opened it ([`Command::SeenNotice`]), or,
//! for one about a session, when that session was on screen after it came
//! ([`Command::Seen`]).
//!
//! [`Command::Seen`]: mphant_protocol::Command::Seen
//! [`Command::SeenNotice`]: mphant_protocol::Command::SeenNotice

use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use mphant_protocol::ServerMessage;

use crate::Hub;

const MAX_TITLE: usize = 120;
const MAX_BODY: usize = 4000;

/// Notices remembered as unseen, and as seen for devices that connect.
const KEPT_NOTICES: usize = 64;

/// The notices the hub sent, as far as it remembers them.
pub(crate) struct Notices {
    next: u64,
    /// Not seen yet, oldest first, each with the session it is about.
    unseen: VecDeque<(u64, Option<String>)>,
    /// Seen, oldest first.
    seen: VecDeque<u64>,
}

impl Notices {
    pub(crate) fn new() -> Self {
        // Ids from the clock keep growing across restarts, so a device never
        // takes a new notice for one it showed before.
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1, |d| d.as_millis() as u64);
        Self {
            next: millis.max(1),
            unseen: VecDeque::new(),
            seen: VecDeque::new(),
        }
    }

    /// The id of a notice being sent now.
    fn issue(&mut self, session: Option<String>) -> u64 {
        let id = self.next;
        self.next += 1;
        if self.unseen.len() == KEPT_NOTICES {
            self.unseen.pop_front();
        }
        self.unseen.push_back((id, session));
        id
    }

    /// Takes the unseen notices `which` picks and returns their ids.
    fn see(&mut self, which: impl Fn(u64, Option<&str>) -> bool) -> Vec<u64> {
        let mut taken = Vec::new();
        self.unseen.retain(|(id, session)| {
            let picked = which(*id, session.as_deref());
            if picked {
                taken.push(*id);
            }
            !picked
        });
        for id in &taken {
            if self.seen.len() == KEPT_NOTICES {
                self.seen.pop_front();
            }
            self.seen.push_back(*id);
        }
        taken
    }
}

impl Hub {
    fn tell(&self, message: &ServerMessage) {
        let json = serde_json::to_string(message).expect("events serialize");
        // No receivers only means no device is connected right now.
        let _ = self.events.send(json.into());
    }

    /// Shows a notice on every connected device and returns its id.
    pub(crate) fn notify(&self, title: &str, body: String, session: Option<String>) -> Result<u64> {
        let title = title.trim();
        if title.is_empty() || title.chars().count() > MAX_TITLE {
            bail!("a notice title has 1 to {MAX_TITLE} characters");
        }
        if body.chars().count() > MAX_BODY {
            bail!("a notice body has at most {MAX_BODY} characters");
        }
        if let Some(session) = &session {
            self.known(session)?;
        }
        let id = self
            .notices
            .lock()
            .expect("notices lock")
            .issue(session.clone());
        self.tell(&ServerMessage::Notice {
            id,
            session,
            title: title.to_owned(),
            body,
        });
        Ok(id)
    }

    fn known(&self, session: &str) -> Result<()> {
        if !self
            .terminals
            .sessions()
            .borrow()
            .iter()
            .any(|s| s.id == session)
        {
            bail!("no such session");
        }
        Ok(())
    }

    /// The session was on screen on some device.
    pub(crate) fn seen(&self, session: &str) -> Result<()> {
        self.terminals.seen(session)?;
        self.see(|_, about| about == Some(session));
        Ok(())
    }

    /// The notice was seen on some device. One seen before, or too long ago
    /// to remember, is nothing new.
    pub(crate) fn seen_notice(&self, notice: u64) {
        self.see(|id, _| id == notice);
    }

    fn see(&self, which: impl Fn(u64, Option<&str>) -> bool) {
        let notices = self.notices.lock().expect("notices lock").see(which);
        if !notices.is_empty() {
            self.tell(&ServerMessage::NoticesSeen { notices });
        }
    }

    /// The notices seen most recently, for a device that connects.
    pub(crate) fn seen_so_far(&self) -> Option<ServerMessage> {
        let notices = self.notices.lock().expect("notices lock");
        (!notices.seen.is_empty()).then(|| ServerMessage::NoticesSeen {
            notices: notices.seen.iter().copied().collect(),
        })
    }
}
