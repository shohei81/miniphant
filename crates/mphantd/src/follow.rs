//! Sessions' conversations as devices follow them: one reader of a
//! transcript for however many connections look at it.

use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use mphant_protocol::diagnostics::TroubleKind;
use mphant_protocol::{ChatMessage, MAX_MESSAGE_BYTES, ServerMessage, Why};
use tokio::sync::watch;
use tokio::time::{sleep_until, timeout_at};

use crate::Hub;
use crate::refusal::Refused;
use crate::terminals::{Terminals, Text, parts};
use crate::transcript::{self, Follower};
use crate::transfer;

/// How often a followed session's transcript is read while something happens in
/// the session, and how often at most what its agent is writing.
const POLL: Duration = Duration::from_millis(300);
const WRITES: Duration = Duration::from_millis(100);
/// How long after the last sign of life that goes on: what the terminal shows
/// may be written down a little later.
const LINGERS: Duration = Duration::from_secs(6);
/// How often it is read when nothing happens, for what is written without a
/// sign, as by another program that has the conversation open. More than the two
/// seconds after which a newer file is looked for again, so that each read does
/// that too, and less than the three for which a screen is read for whoever
/// asked, so that its next words are not missed.
const QUIET: Duration = Duration::from_millis(2500);

/// Why a shell's conversation is not there, nor that of an agent the hub has
/// no reader for.
fn unreadable() -> Refused {
    let said = "this session's conversation cannot be read; read its terminal instead";
    Refused(Why::Screen, said.into())
}

/// What one look at a followed session's conversation found changed, for the
/// connections that follow it.
#[derive(Clone)]
pub(crate) struct SessionEvent {
    pub session: Arc<str>,
    /// All at once: a connection falls behind by looks, however long a
    /// conversation is that is read anew.
    pub changes: Arc<[Change]>,
}

#[derive(Clone)]
pub(crate) struct Change {
    /// The follower's count of updates; see [`Follower::poll`].
    pub rev: u64,
    /// The number of the message; none when all are to be forgotten.
    pub message: Option<u64>,
    pub json: Arc<str>,
}

/// Tells when a session's conversation may have changed. Its transcript itself
/// tells nothing, but an agent that writes there shows something as well.
struct Signs {
    terminals: Terminals,
    session: String,
    heard: Option<watch::Receiver<()>>,
    /// When something last happened, and when that was last told.
    stirred: Instant,
    told: Instant,
}

impl Signs {
    fn new(terminals: Terminals, session: String) -> Self {
        let now = Instant::now();
        Self {
            heard: terminals.signs(&session),
            terminals,
            session,
            stirred: now,
            told: now,
        }
    }

    /// Something was found that nothing told of.
    fn stir(&mut self) {
        self.stirred = Instant::now();
    }

    /// When it is time `now` to read the transcript, which was `read` last,
    /// although nothing happens.
    fn due(&self, read: Instant, now: Instant) -> Instant {
        let quiet = now.saturating_duration_since(self.stirred) >= LINGERS;
        (read + if quiet { QUIET } else { POLL }).max(self.told + WRITES)
    }

    /// Waits until something happens in the session, or it is time to read its
    /// transcript, which was `read` last, without that.
    async fn next(&mut self, read: Instant) {
        let soonest = self.told + WRITES;
        let due = self.due(read, Instant::now());
        let sign = async {
            let heard = match &mut self.heard {
                Some(heard) => heard.changed().await.is_ok(),
                None => false,
            };
            if !heard {
                // The session is gone.
                std::future::pending::<()>().await;
            }
            self.stirred = Instant::now();
            sleep_until(soonest.into()).await;
        };
        let _ = timeout_at(due.into(), sign).await;
        self.told = Instant::now();
        // Before anything is read, so that what happens meanwhile is told next.
        // The terminal may be another one, after its host was away.
        self.heard = self.terminals.signs(&self.session);
    }
}

/// A session's transcript, read while connections hold this.
#[derive(Default)]
pub(crate) struct Followed {
    reader: Follower,
    /// Whether some device was given what was read. Until then nobody waits
    /// for changes, and what a long conversation begins with is told to
    /// nobody but who asked. Locked from reading until the connections have
    /// the changes, so that they get them in order.
    given: Mutex<bool>,
}

impl Followed {
    /// Why its transcript cannot be read, if it cannot.
    pub fn complaint(&self) -> Option<String> {
        self.reader.complaint()
    }
}

/// A session's conversation as it was read for one device.
pub(crate) struct History {
    /// Held for as long as the device follows the session.
    pub followed: Arc<Followed>,
    /// The number of the last update `messages` include.
    pub rev: u64,
    pub messages: Vec<ChatMessage>,
}

impl Hub {
    /// A session's transcript, which is read from now on if no connection
    /// follows it yet, until none holds it.
    fn followed(self: &Arc<Self>, session: &str) -> Result<Arc<Followed>> {
        let transcript = self.terminals.transcript(session)?;
        transcript.with_context(unreadable)?;
        let mut followers = self.followers.lock().expect("followers lock");
        if let Some(followed) = followers.get(session).and_then(Weak::upgrade) {
            return Ok(followed);
        }
        followers.retain(|_, followed| followed.strong_count() > 0);
        let followed = Arc::new(Followed::default());
        followers.insert(session.to_owned(), Arc::downgrade(&followed));
        let (hub, held, session) = (self.clone(), Arc::downgrade(&followed), session.to_owned());
        let mut signs = Signs::new(self.terminals.clone(), session.clone());
        tokio::spawn(async move {
            let mut read = Instant::now();
            let mut before = (Vec::new(), false);
            loop {
                signs.next(read).await;
                let Some(followed) = held.upgrade() else {
                    return;
                };
                let writes = hub.terminals.writes(&session).unwrap_or_default();
                // What was said before a text is in the transcript when it
                // begins, and the text itself soon after its end.
                let turns = |texts: &[Text]| -> Vec<(u64, bool)> {
                    texts.iter().map(|text| (text.id, text.over)).collect()
                };
                let reads = read.elapsed() >= POLL || turns(&writes.0) != turns(&before.0);
                if reads {
                    read = Instant::now();
                }
                if reads || writes != before {
                    let polled = hub.poll_session(&session, followed, reads, writes.clone(), false);
                    if polled.await {
                        signs.stir();
                    }
                }
                before = writes;
            }
        });
        Ok(followed)
    }

    /// Reads what is new in a session's transcript, if it `reads` that now,
    /// and tells the connections that follow it, also of the texts its agent
    /// `writes`. With `gives` a device is given the history next, and hears
    /// what changes after that. Returns whether they were told anything.
    async fn poll_session(
        self: &Arc<Self>,
        session: &str,
        followed: Arc<Followed>,
        reads: bool,
        writes: (Vec<Text>, bool),
        gives: bool,
    ) -> bool {
        // A session that is gone, or whose agent is, keeps what was read.
        let reference = self.terminals.transcript(session).ok().flatten();
        let hub = self.clone();
        let session: Arc<str> = session.into();
        let polled = tokio::task::spawn_blocking(move || {
            let mut given = followed.given.lock().expect("given lock");
            let mut changes = Vec::new();
            let mut publish = |rev, update| {
                if !*given {
                    return;
                }
                let (number, message) = match update {
                    transcript::Update::Message(message) => (
                        Some(message.seq),
                        ServerMessage::SessionChat {
                            session: session.to_string(),
                            message,
                        },
                    ),
                    transcript::Update::Cleared => (
                        None,
                        ServerMessage::SessionCleared {
                            session: session.to_string(),
                        },
                    ),
                };
                let json = serde_json::to_string(&message).expect("session updates serialize");
                changes.push(Change {
                    rev,
                    message: number,
                    json: json.into(),
                });
            };
            let reader = &followed.reader;
            if reads {
                let before = reader.complaint();
                reader.poll(reference.as_ref(), &hub.config.transcripts, &mut publish);
                if let Some(complaint) = reader.complaint().filter(|_| before.is_none()) {
                    let kind = TroubleKind::Transcript;
                    hub.troubles.note(kind, Some(&session), complaint);
                }
            }
            reader.write(writes.0, writes.1, publish);
            let tells = !changes.is_empty();
            if tells {
                let _ = hub.session_events.send(SessionEvent {
                    session,
                    changes: changes.into(),
                });
            }
            *given |= gives;
            tells
        });
        polled.await.unwrap_or_else(|e| {
            eprintln!("mphd: following a session failed: {e}");
            false
        })
    }

    /// Reads one step of a conversation some connection follows: `seq` is
    /// its number in that reading.
    pub(crate) async fn step_detail(&self, session: &str, seq: u64) -> Result<transcript::Detail> {
        // Refuses a session that is gone.
        self.terminals.transcript(session)?;
        let followed = self
            .followers
            .lock()
            .expect("followers lock")
            .get(session)
            .and_then(Weak::upgrade)
            .context("Open this session's conversation first.")?;
        tokio::task::spawn_blocking(move || followed.reader.detail(seq)).await?
    }

    /// Writes the session's conversation into a file for another agent to read
    /// ([`mphant_protocol::Command::WriteConversation`]). Returns its path.
    pub(crate) async fn write_conversation(&self, session: &str) -> Result<String> {
        const NONE: &str = "There is no conversation in this session yet.";
        let conversation = self.terminals.conversation(session)?;
        let (reference, title) = conversation.with_context(unreadable)?;
        let (home, roots) = (self.config.home.clone(), self.config.transcripts.clone());
        tokio::task::spawn_blocking(move || {
            let text = transcript::markdown(&reference, &roots, title)?.context(NONE)?;
            transfer::keep(&home, "conversation.md", text.as_bytes())
        })
        .await?
    }

    /// Starts following a session and reads its history: at most `limit`
    /// messages, fewer if more would not fit into one message.
    pub(crate) async fn session_history(
        self: &Arc<Self>,
        session: &str,
        limit: u32,
    ) -> Result<History> {
        self.terminals.seek(session).await?;
        let followed = self.followed(session)?;
        self.terminals.looked(parts(session).0)?;
        let writes = self.terminals.writes(session).unwrap_or_default();
        self.poll_session(session, followed.clone(), true, writes, true)
            .await;
        let (rev, mut messages) = followed
            .reader
            .history((limit as usize).min(transcript::KEPT));
        // Newest first, as many as fit beside the envelope.
        let mut room = MAX_MESSAGE_BYTES - 4096;
        let mut fit = 0;
        for message in messages.iter().rev() {
            let size = serde_json::to_string(message).map_or(usize::MAX, |json| json.len() + 1);
            let Some(left) = room.checked_sub(size) else {
                break;
            };
            room = left;
            fit += 1;
        }
        messages.drain(..messages.len() - fit);
        Ok(History {
            followed,
            rev,
            messages,
        })
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::timeout;

    use super::*;
    use crate::terminals::tests::{WAIT, open, sessions};

    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_left_alone_is_looked_at_seldom_and_at_once_when_it_stirs() {
        let (terminals, home) = sessions("signs").await;
        let id = open(&terminals, &home, None).await;
        let mut signs = Signs::new(terminals.clone(), id.clone());
        let long_ago = Instant::now().checked_sub(LINGERS).unwrap();
        // Its shell is seen to for a while after it started.
        let quiet = async {
            loop {
                signs.stirred = long_ago;
                signs.next(Instant::now()).await;
                if signs.stirred == long_ago {
                    return;
                }
            }
        };
        let quiet = timeout(WAIT, quiet).await;
        quiet.expect("it never comes to rest");
        let read = Instant::now();
        assert_eq!(signs.due(read, read), read + QUIET);

        terminals.keys(&id, &["a".to_owned()], None).unwrap();
        let stirs = async {
            while signs.stirred == long_ago {
                signs.next(Instant::now()).await;
            }
        };
        timeout(WAIT, stirs).await.expect("it told of nothing");
        // What it shows may be written down only now.
        let (stirred, read) = (signs.stirred, signs.told);
        for (later, waits) in [
            (Duration::ZERO, POLL),
            (LINGERS - POLL, POLL),
            (LINGERS, QUIET),
        ] {
            assert_eq!(signs.due(read, stirred + later), read + waits);
        }
        terminals.close(&id).await.unwrap();
        // One that is gone is no sign after the other.
        let gone = Instant::now();
        let ends = timeout(WAIT, signs.next(gone)).await;
        ends.expect("it is read without a sign too");
        assert!(gone.elapsed() >= WRITES / 2);
        std::fs::remove_dir_all(home).unwrap();
    }
}
