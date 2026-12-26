//! Sessions' conversations as devices follow them: one reader of a
//! transcript for however many connections look at it.

use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use mphant_protocol::{ChatMessage, MAX_MESSAGE_BYTES, ServerMessage};
use tokio::time::sleep;

use crate::Hub;
use crate::terminals::Text;
use crate::transcript::{self, Follower};
use crate::transfer;

/// How often a followed session's transcript is read, and how often what its
/// agent is writing.
const POLL: Duration = Duration::from_millis(300);
const WRITES: Duration = Duration::from_millis(100);

/// Why a shell's conversation is not there, nor that of an agent the hub has
/// no reader for.
const UNREADABLE: &str = "this session's conversation cannot be read; read its terminal instead";

/// A change in a followed session's conversation, for the connections that
/// follow it.
#[derive(Clone)]
pub(crate) struct SessionEvent {
    pub session: Arc<str>,
    /// The follower's count of updates; see [`Follower::poll`].
    pub rev: u64,
    pub json: Arc<str>,
}

/// A session's conversation as it was read for one device.
pub(crate) struct History {
    /// Held for as long as the device follows the session.
    pub follower: Arc<Follower>,
    /// The number of the last update `messages` include.
    pub rev: u64,
    pub messages: Vec<ChatMessage>,
}

impl Hub {
    /// The follower of a session's transcript, started if no connection
    /// follows it yet. It stops once no connection holds it.
    fn follower(self: &Arc<Self>, session: &str) -> Result<Arc<Follower>> {
        self.terminals.transcript(session)?.context(UNREADABLE)?;
        let mut followers = self.followers.lock().expect("followers lock");
        if let Some(follower) = followers.get(session).and_then(Weak::upgrade) {
            return Ok(follower);
        }
        followers.retain(|_, follower| follower.strong_count() > 0);
        let follower = Arc::new(Follower::default());
        followers.insert(session.to_owned(), Arc::downgrade(&follower));
        let (hub, held, session) = (self.clone(), Arc::downgrade(&follower), session.to_owned());
        tokio::spawn(async move {
            let mut read = Instant::now();
            let mut before = (Vec::new(), false);
            loop {
                sleep(WRITES).await;
                let Some(follower) = held.upgrade() else {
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
                    hub.poll_session(&session, follower, reads, writes.clone())
                        .await;
                }
                before = writes;
            }
        });
        Ok(follower)
    }

    /// Reads what is new in a session's transcript, if it `reads` that now,
    /// and tells the connections that follow it, also of the texts its agent
    /// `writes`.
    async fn poll_session(
        self: &Arc<Self>,
        session: &str,
        follower: Arc<Follower>,
        reads: bool,
        writes: (Vec<Text>, bool),
    ) {
        // A session that is gone, or whose agent is, keeps what was read.
        let reference = self.terminals.transcript(session).ok().flatten();
        let hub = self.clone();
        let session: Arc<str> = session.into();
        let polled = tokio::task::spawn_blocking(move || {
            let mut publish = |rev, update| {
                let message = match update {
                    transcript::Update::Message(message) => ServerMessage::SessionChat {
                        session: session.to_string(),
                        message,
                    },
                    transcript::Update::Cleared => ServerMessage::SessionCleared {
                        session: session.to_string(),
                    },
                };
                let json = serde_json::to_string(&message).expect("session updates serialize");
                let _ = hub.session_events.send(SessionEvent {
                    session: session.clone(),
                    rev,
                    json: json.into(),
                });
            };
            if reads {
                follower.poll(reference.as_ref(), &hub.config.transcripts, &mut publish);
            }
            follower.write(writes.0, writes.1, publish);
        });
        if let Err(e) = polled.await {
            eprintln!("mphd: following a session failed: {e}");
        }
    }

    /// Reads one step of a conversation some connection follows: `seq` is
    /// its number in that reading.
    pub(crate) async fn step_detail(&self, session: &str, seq: u64) -> Result<transcript::Detail> {
        // Refuses a session that is gone.
        self.terminals.transcript(session)?;
        let follower = self
            .followers
            .lock()
            .expect("followers lock")
            .get(session)
            .and_then(Weak::upgrade)
            .context("Open this session's conversation first.")?;
        tokio::task::spawn_blocking(move || follower.detail(seq)).await?
    }

    /// Writes the session's conversation into a file for another agent to read
    /// ([`mphant_protocol::Command::WriteConversation`]). Returns its path.
    pub(crate) async fn write_conversation(&self, session: &str) -> Result<String> {
        const NONE: &str = "There is no conversation in this session yet.";
        let (reference, title) = self.terminals.conversation(session)?.context(UNREADABLE)?;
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
        let follower = self.follower(session)?;
        self.terminals.looked(session)?;
        let writes = self.terminals.writes(session).unwrap_or_default();
        self.poll_session(session, follower.clone(), true, writes)
            .await;
        let (rev, mut messages) = follower.history((limit as usize).min(transcript::KEPT));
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
            follower,
            rev,
            messages,
        })
    }
}
