//! Notices, and what the user has seen on one device, told to all of them
//! so their notifications clear (#33).
//!
//! A notice is seen when a device opened it ([`Command::SeenNotice`]), or,
//! for one about a session, when that session was on screen after it came
//! ([`Command::Seen`]).
//!
//! The one that says which sessions came back ([`Hub::tell_returned`]) is kept for
//! devices that connect later, as after a restart all of them do.
//!
//! [`Command::Seen`]: mphant_protocol::Command::Seen
//! [`Command::SeenNotice`]: mphant_protocol::Command::SeenNotice

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use mphant_protocol::ServerMessage;
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

use crate::Hub;

const MAX_TITLE: usize = 120;
const MAX_BODY: usize = 4000;

/// Notices remembered as unseen, and as seen for devices that connect.
const KEPT_NOTICES: usize = 64;

/// How long devices are told that sessions came back.
const STANDS: Duration = Duration::from_secs(24 * 60 * 60);

/// The notices the hub sent, as far as it remembers them.
pub(crate) struct Notices {
    next: u64,
    /// Not seen yet, oldest first, each with the session it is about.
    unseen: VecDeque<(u64, Option<String>)>,
    /// Seen, oldest first.
    seen: VecDeque<u64>,
    standing: Option<Standing>,
    /// Marked when there is another one that stands: each connection takes it
    /// itself ([`Hub::standing_for`]).
    stands: watch::Sender<()>,
}

/// A notice that each device hears, whenever it connects.
struct Standing {
    id: u64,
    message: ServerMessage,
    until: Instant,
    /// The digests of those that heard it for sure ([`Hub::heard_returned`]).
    told: HashSet<String>,
    /// The sessions it names that nobody has looked at since. After the last of
    /// them it has been seen.
    unseen: Vec<String>,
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
            standing: None,
            stands: watch::Sender::new(()),
        }
    }

    /// Has each device hear `message` once, those that connect later as well. A day
    /// later nobody hears it any more.
    fn stand(&mut self, message: ServerMessage, id: u64, unseen: Vec<String>) {
        self.standing = Some(Standing {
            id,
            message,
            until: Instant::now() + STANDS,
            told: HashSet::new(),
            unseen,
        });
        self.stands.send_replace(());
    }

    /// Nobody needs to look at the sessions any more that `is_done` picks. Returns
    /// the notice if it named no other one.
    fn looked(&mut self, is_done: impl Fn(&str) -> bool) -> Option<u64> {
        let standing = self.standing.as_mut()?;
        let before = standing.unseen.len();
        standing.unseen.retain(|session| !is_done(session));
        (before > 0 && standing.unseen.is_empty()).then_some(standing.id)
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
        self.standing
            .take_if(|standing| taken.contains(&standing.id));
        for id in &taken {
            self.keep_seen(*id);
        }
        taken
    }

    /// Tells devices that connect that it was seen.
    fn keep_seen(&mut self, id: u64) {
        if self.seen.len() == KEPT_NOTICES {
            self.seen.pop_front();
        }
        self.seen.push_back(id);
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
            returned: None,
        });
        Ok(id)
    }

    /// Tells the devices once what became of the sessions whenever the process that
    /// held them was gone, those that connect later as well.
    pub(crate) async fn tell_returned(self: Arc<Self>) {
        let mut returns = self.terminals.returns();
        let mut list = self.terminals.sessions();
        // They may be back already.
        returns.mark_changed();
        loop {
            let until = {
                let notices = self.notices.lock().expect("notices lock");
                notices.standing.as_ref().map(|standing| standing.until)
            };
            let over = async {
                match until {
                    Some(until) => sleep_until(until).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                changed = returns.changed() => match changed {
                    Ok(()) => self.say_returned(),
                    Err(_) => return,
                },
                _ = list.changed(), if until.is_some() => {
                    let now = list.borrow_and_update().clone();
                    self.looked(|session| now.iter().all(|one| one.id != session));
                }
                () = over => self.unsay_returned(),
            }
        }
    }

    fn say_returned(&self) {
        let Some((returned, sessions)) = self.terminals.returned() else {
            return;
        };
        self.unsay_returned();
        let (title, body) = returned.sentences(false);
        let mut notices = self.notices.lock().expect("notices lock");
        let id = notices.issue(None);
        let message = ServerMessage::Notice {
            id,
            session: sessions.first().cloned(),
            title,
            body,
            returned: Some(returned),
        };
        let before = self.terminals.tells_returned(id);
        notices.stand(message, id, sessions);
        drop(notices);
        if let Some(before) = before {
            self.replaced(before);
        }
    }

    /// Tells when there may be something new for [`Self::standing_for`].
    pub(crate) fn stands(&self) -> watch::Receiver<()> {
        let notices = self.notices.lock().expect("notices lock");
        notices.stands.subscribe()
    }

    /// A notice, maybe of the hub before this one, says nothing any more that counts.
    fn replaced(&self, notice: u64) {
        let mut notices = self.notices.lock().expect("notices lock");
        if notices.seen.contains(&notice) {
            return;
        }
        notices.keep_seen(notice);
        drop(notices);
        let notices = vec![notice];
        self.tell(&ServerMessage::NoticesSeen { notices });
    }

    /// No device hears any more what came back the last time.
    fn unsay_returned(&self) {
        let standing = self.notices.lock().expect("notices lock").standing.take();
        if let Some(Standing { id: over, .. }) = standing {
            self.see(|id, _| id == over);
        }
    }

    /// What a connection of `device` is to hear now of sessions that came back, with
    /// the number of the notice. `last` is the one this connection was given before.
    /// One that `arrives` hears nothing that its device heard already; all that are
    /// there as the notice comes hear it, as one of them may be about to end.
    pub(crate) fn standing_for(
        &self,
        device: &str,
        arrives: bool,
        last: &mut Option<u64>,
    ) -> Option<(u64, ServerMessage)> {
        let notices = self.notices.lock().expect("notices lock");
        let standing = notices.standing.as_ref()?;
        if last.replace(standing.id) == Some(standing.id)
            || arrives && standing.told.contains(device)
        {
            return None;
        }
        Some((standing.id, standing.message.clone()))
    }

    /// The device answered after it was given the notice, so that it heard it. One
    /// whose connection was dead or ended at once did not.
    pub(crate) fn heard_returned(&self, device: &str, notice: u64) {
        {
            let mut notices = self.notices.lock().expect("notices lock");
            let standing = notices.standing.as_mut();
            if let Some(standing) = standing.filter(|standing| standing.id == notice) {
                standing.told.insert(device.to_owned());
            }
        }
        if device != self.own.token_sha256 {
            self.terminals.told_returned(notice);
        }
    }

    fn looked(&self, is_done: impl Fn(&str) -> bool) {
        let seen = self.notices.lock().expect("notices lock").looked(is_done);
        if let Some(seen) = seen {
            self.seen_notice(seen);
        }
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
        self.looked(|one| one == session);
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
