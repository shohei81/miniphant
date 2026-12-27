//! Prompts that wait for their machine, and what becomes of them.

use std::sync::Arc;

use mphant_client::{PromptSink, WaitingPrompt};

use crate::hub::Hub;
use crate::words;

/// A prompt the hub has not answered yet: [`Hub::send_prompt`].
#[uniffi::remote(Record)]
pub struct WaitingPrompt {
    /// Names it to [`Hub::cancel_prompt`].
    pub key: u64,
    pub text: String,
    /// It went out, so it cannot be taken back: the agent may have it. What
    /// became of it is known once the hub answers, on the next connection if
    /// this one breaks. Until then it is shown like one that was sent.
    pub sent: bool,
}

/// Why a prompt came back: [`PromptListener::returned`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Unsent {
    /// The hub refused it, e.g. because the agent asks something or the
    /// session has ended; or the hub does not let this device in any more.
    /// `reason` says it in words.
    Refused { reason: String },
    /// It waited for an hour.
    Late,
    /// It went out, and the connection broke before the answer: the agent may
    /// have it or not, so the user has to look. Only with a hub older than
    /// protocol 21, or one that did not come back in time.
    Unknown,
}

impl From<mphant_client::Unsent> for Unsent {
    fn from(why: mphant_client::Unsent) -> Self {
        use mphant_client::Unsent as U;
        match why {
            U::Refused { reason } => Self::Refused {
                reason: words::refusal(&reason),
            },
            U::Late => Self::Late,
            U::Unknown => Self::Unknown,
        }
    }
}

/// Implemented by the app for the prompts to one session, passed to
/// [`Hub::send_prompt`]. Called on a background thread.
#[uniffi::export(with_foreign)]
pub trait PromptListener: Send + Sync {
    /// All prompts to the session that the hub has not answered yet, in order,
    /// whenever they change: replace the ones there were. One that is missing
    /// now was submitted, was taken back, or was heard of in `returned` just
    /// before. What waits is a draft: keep it over the end of the app, which
    /// is the end of the queue.
    fn waiting(&self, prompts: Vec<WaitingPrompt>);
    /// These are not sent any more, in order: put them back into the composer,
    /// together. `why` is about the first; the others were written after it,
    /// for an agent that has it, and come back with it.
    fn returned(&self, prompts: Vec<WaitingPrompt>, why: Unsent);
}

/// Hands on what the client says of a session's prompts.
struct Heard(Arc<dyn PromptListener>);

impl PromptSink for Heard {
    fn waiting(&self, prompts: Vec<WaitingPrompt>) {
        self.0.waiting(prompts);
    }

    fn returned(&self, prompts: Vec<WaitingPrompt>, why: mphant_client::Unsent) {
        self.0.returned(prompts, why.into());
    }
}

#[uniffi::export]
impl Hub {
    /// Submits a prompt as [`prompt`](Self::prompt) does, now or once the
    /// machine is there again, and returns the key that names it. Those to one
    /// session go out in order, each once the one before it was submitted, and
    /// each is submitted once, also when the connection breaks meanwhile.
    /// `listener` hears of all prompts to the session from now on: which wait,
    /// and which come back because they were refused or waited for an hour.
    /// What waits is gone when this object is released, and nobody hears of
    /// it.
    pub fn send_prompt(
        &self,
        session: String,
        text: String,
        listener: Arc<dyn PromptListener>,
    ) -> u64 {
        self.client
            .send_prompt(session, text, Arc::new(Heard(listener)))
    }

    /// Takes back the prompt with this [`WaitingPrompt::key`], and returns
    /// whether it did: false once it went out.
    pub async fn cancel_prompt(&self, key: u64) -> bool {
        self.client.cancel_prompt(key).await
    }
}
