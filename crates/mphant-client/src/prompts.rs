//! The prompts a [`crate::Client`] was given and its hub has not answered
//! yet. They wait while there is no connection and go out in order once there
//! is one: of each session one at a time, so that nothing overtakes a prompt
//! that is refused.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::future::pending;
use std::mem;
use std::sync::Arc;
use std::time::SystemTime;

use mphant_protocol::{Command, MAX_MESSAGE_BYTES, MeantFor, ServerMessage, Why};
use tokio::sync::oneshot;
use tokio::time::sleep;

use crate::replies::Refusal;

/// The most a request holds beside the text of its prompt.
const AROUND: usize = 1024;

/// What a hub says from protocol 22 on of words for an agent that is gone.
pub(crate) fn has_ended() -> Refusal {
    Refusal {
        message: "Start the agent again first: it has ended, and the shell would run this.".into(),
        why: Some(Why::NoSession),
    }
}

/// Hears what becomes of the prompts to one session. Called from the client's
/// background task; implementations must not block.
pub trait PromptSink: Send + Sync + 'static {
    /// All prompts to the session that the hub has not answered yet, in order,
    /// whenever they change. One that is missing now was submitted, was
    /// taken back, or was heard of in [`returned`](Self::returned) just
    /// before.
    fn waiting(&self, prompts: Vec<WaitingPrompt>);
    /// These are not sent any more, in order: give them back to the user.
    /// `why` is about the first; the others were written after it, for an
    /// agent that has it, and come back with it.
    fn returned(&self, prompts: Vec<WaitingPrompt>, why: Unsent);
}

/// A prompt the hub has not answered yet.
#[derive(Clone, PartialEq, Eq)]
pub struct WaitingPrompt {
    /// Names it to [`crate::Client::cancel_prompt`].
    pub key: u64,
    pub text: String,
    /// It went out, so it cannot be taken back: the agent may have it. The
    /// client finds out, on the next connection if this one breaks.
    pub sent: bool,
}

impl fmt::Debug for WaitingPrompt {
    /// Without the text, which is nobody's business in a log.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sent = if self.sent { "sent" } else { "waits" };
        write!(f, "WaitingPrompt({}, {sent})", self.key)
    }
}

/// Why a prompt came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsent {
    /// The hub refused it, e.g. because the agent asks something or the session
    /// has ended; or the hub does not let this device in any more. `reason`
    /// says it in words.
    Refused { reason: Refusal },
    /// It waited for [`mphant_protocol::PROMPT_KEY_LASTS`].
    Late,
    /// It went out, and the connection broke before the answer: the agent may
    /// have it or not. The hub is older than protocol 21 and would type it
    /// again, or did not come back in time.
    Unknown,
}

enum State {
    Waits,
    /// Sent on the connection there is, as the request with this id.
    Asked(u64),
    /// Sent on one that broke before the answer.
    Unsure,
}

struct Prompt {
    key: u64,
    text: String,
    meant_for: Option<MeantFor>,
    /// When it is not sent by itself any more.
    until: SystemTime,
    state: State,
}

impl Prompt {
    fn shown(&self) -> WaitingPrompt {
        WaitingPrompt {
            key: self.key,
            text: self.text.clone(),
            sent: !matches!(self.state, State::Waits),
        }
    }
}

/// A prompt as the app gives it to the client.
pub(crate) struct New {
    pub session: String,
    pub key: u64,
    pub text: String,
    /// The agent there was when it was written.
    pub meant_for: Option<MeantFor>,
    pub until: SystemTime,
    pub sink: Arc<dyn PromptSink>,
}

pub(crate) enum What {
    Send(New),
    /// Take back the one with this key; answered with whether it was.
    Cancel(u64, oneshot::Sender<bool>),
}

/// What waits for one session. Only the first may have gone out.
struct Queue {
    sink: Arc<dyn PromptSink>,
    prompts: VecDeque<Prompt>,
    /// The sink has yet to hear of it.
    changed: bool,
}

impl Queue {
    /// Gives back the prompt at `first` and those behind it.
    fn give_back(&mut self, first: usize, why: Unsent) {
        let prompts = self.prompts.split_off(first);
        let why = match prompts[0].state {
            State::Unsure => Unsent::Unknown,
            _ => why,
        };
        let shown = prompts.iter().map(Prompt::shown).collect();
        self.sink.returned(shown, why);
        self.changed = true;
    }
}

#[derive(Default)]
pub(crate) struct Prompts {
    /// By session.
    queues: BTreeMap<String, Queue>,
    /// The hub knows a prompt by its key when it comes again, as far as the
    /// last connection told.
    by_key: bool,
}

impl Prompts {
    pub fn ask(&mut self, what: What) {
        match what {
            What::Send(new) => self.add(new),
            What::Cancel(key, answer) => {
                let _ = answer.send(self.cancel(key));
            }
        }
    }

    fn add(&mut self, new: New) {
        let queue = self.queues.entry(new.session).or_insert_with(|| Queue {
            sink: new.sink.clone(),
            prompts: VecDeque::new(),
            changed: false,
        });
        queue.sink = new.sink;
        queue.prompts.push_back(Prompt {
            key: new.key,
            text: new.text,
            meant_for: new.meant_for,
            until: new.until,
            state: State::Waits,
        });
        queue.changed = true;
        // The hub would end each connection it came on.
        let last = queue.prompts.len() - 1;
        let json = serde_json::to_string(&queue.prompts[last].text).expect("text is JSON");
        if json.len() + AROUND > MAX_MESSAGE_BYTES {
            let reason = Refusal {
                message: "Put it into a file: it is too long to send.".into(),
                why: Some(Why::TooLarge),
            };
            queue.give_back(last, Unsent::Refused { reason });
        }
    }

    /// Takes one back that has not gone out.
    fn cancel(&mut self, key: u64) -> bool {
        self.queues.values_mut().any(|queue| {
            let waits = |prompt: &Prompt| prompt.key == key && matches!(prompt.state, State::Waits);
            let Some(at) = queue.prompts.iter().position(waits) else {
                return false;
            };
            queue.prompts.remove(at);
            queue.changed = true;
            true
        })
    }

    /// There is a connection to a hub of this `protocol`.
    pub fn connected(&mut self, protocol: u32) {
        self.by_key = protocol >= 21;
        self.settle();
    }

    pub fn disconnected(&mut self) {
        for queue in self.queues.values_mut() {
            if let Some(first) = queue.prompts.front_mut()
                && matches!(first.state, State::Asked(_))
            {
                first.state = State::Unsure;
            }
        }
        self.settle();
    }

    /// Gives back what the hub would type a second time. Those behind it still
    /// go out: most likely the agent has what came before them.
    fn settle(&mut self) {
        if self.by_key {
            return;
        }
        for queue in self.queues.values_mut() {
            if queue
                .prompts
                .front()
                .is_some_and(|first| matches!(first.state, State::Unsure))
            {
                let behind = queue.prompts.split_off(1);
                queue.give_back(0, Unsent::Unknown);
                queue.prompts = behind;
            }
        }
    }

    /// Hands what may go out now to `request`, which returns the id the
    /// answer will have. `is_there` says whether the session still has the agent
    /// a prompt is meant for; it waits while that is not known, and comes back
    /// if not.
    pub fn send(
        &mut self,
        is_there: impl Fn(&str, &MeantFor) -> Option<bool>,
        mut request: impl FnMut(Option<MeantFor>, Command) -> u64,
    ) {
        self.expire();
        for (session, queue) in &mut self.queues {
            if let Some(first) = queue.prompts.front_mut()
                && !matches!(first.state, State::Asked(_))
            {
                let meant_for = first.meant_for.as_ref();
                match meant_for.map_or(Some(true), |meant| is_there(session, meant)) {
                    Some(true) => {}
                    Some(false) => {
                        let reason = has_ended();
                        queue.give_back(0, Unsent::Refused { reason });
                        continue;
                    }
                    None => continue,
                }
                let prompt = Command::Prompt {
                    session: session.clone(),
                    text: first.text.clone(),
                    key: Some(first.key),
                };
                let id = request(first.meant_for.clone(), prompt);
                first.state = State::Asked(id);
                queue.changed = true;
            }
        }
    }

    /// Whether the hub's `reply` was the answer to a prompt.
    pub fn answered(&mut self, reply: &ServerMessage) -> bool {
        let id = reply.reply_id();
        let asked = |queue: &&mut Queue| {
            let first = queue.prompts.front();
            first.is_some_and(|first| matches!(first.state, State::Asked(by) if Some(by) == id))
        };
        let Some(queue) = self.queues.values_mut().find(asked) else {
            return false;
        };
        if let ServerMessage::Failed { message, why, .. } = reply {
            let reason = Refusal {
                message: message.clone(),
                why: why.clone(),
            };
            queue.give_back(0, Unsent::Refused { reason });
        } else {
            queue.prompts.pop_front();
            queue.changed = true;
        }
        true
    }

    /// Gives everything back: `reason` says why there is no connection any
    /// more.
    pub fn give_up(&mut self, reason: &str) {
        for queue in self.queues.values_mut().filter(|q| !q.prompts.is_empty()) {
            let reason = reason.into();
            queue.give_back(0, Unsent::Refused { reason });
        }
    }

    /// Gives back what waited for too long. What the hub is asked for now is
    /// about to be answered.
    fn expire(&mut self) {
        if self.queues.is_empty() {
            return;
        }
        let now = SystemTime::now();
        let late =
            |prompt: &Prompt| prompt.until <= now && !matches!(prompt.state, State::Asked(_));
        for queue in self.queues.values_mut() {
            if let Some(first) = queue.prompts.iter().position(late) {
                queue.give_back(first, Unsent::Late);
            }
        }
    }

    /// Comes back when one has waited for too long.
    pub async fn late(&self) {
        let prompts = self.queues.values().flat_map(|queue| &queue.prompts);
        match prompts.map(|prompt| prompt.until).min() {
            Some(until) => {
                let left = until.duration_since(SystemTime::now());
                sleep(left.unwrap_or_default()).await;
            }
            None => pending().await,
        }
    }

    /// Tells the sinks what changed.
    pub fn tell(&mut self) {
        self.expire();
        for queue in self.queues.values_mut() {
            if mem::take(&mut queue.changed) {
                queue
                    .sink
                    .waiting(queue.prompts.iter().map(Prompt::shown).collect());
            }
        }
        self.queues.retain(|_, queue| !queue.prompts.is_empty());
    }
}
