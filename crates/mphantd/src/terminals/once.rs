//! A prompt that comes with a key of its device's is submitted once, however
//! often it comes ([`mphant_protocol::Command::Prompt`]).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Error, Result};
use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use mphant_protocol::{MeantFor, PROMPT_KEY_LASTS, Why};

use super::Terminals;
use crate::refusal::{self, Refused};

/// How long a key is known: twice the time a device uses it for, as its clock
/// may be set meanwhile.
const KNOWN: Duration = PROMPT_KEY_LASTS.saturating_mul(2);

/// What came of a prompt, or will: that it was submitted, or why not.
type Outcome = Shared<BoxFuture<'static, Result<(), (Option<Why>, String)>>>;

/// The prompts that came lately and when, by their marks: the device and its
/// key.
#[derive(Default)]
pub(super) struct Prompted(Mutex<HashMap<String, (Instant, Outcome)>>);

impl Terminals {
    /// [`Self::prompt`], once for each `key` of a `device`, named by the digest
    /// of its secret. It goes on when nobody waits for it any more, and all who
    /// ask hear the same of it.
    pub async fn prompt_once(
        &self,
        session: String,
        text: String,
        meant: Option<MeantFor>,
        device: &str,
        key: u64,
    ) -> Result<()> {
        let mark = format!("{device:.16}:{key}");
        let outcome = {
            let mut prompted = self.0.prompted.0.lock().expect("prompts lock");
            prompted.retain(|_, (since, _)| since.elapsed() < KNOWN);
            let known = prompted.entry(mark.clone()).or_insert_with(|| {
                let this = self.clone();
                let submitted = tokio::spawn(async move {
                    let meant = meant.as_ref();
                    this.submit_new(&session, &text, meant, &mark).await
                });
                let outcome = submitted
                    .map(|end| end.map_err(Error::from).flatten())
                    .map(|end| end.map_err(|e| (refusal::why(&e), format!("{e:#}"))));
                (Instant::now(), outcome.boxed().shared())
            });
            known.1.clone()
        };
        outcome.await.map_err(|(why, said)| match why {
            Some(why) => Refused(why, said).into(),
            None => Error::msg(said),
        })
    }

    async fn submit_new(
        &self,
        session: &str,
        text: &str,
        meant: Option<&MeantFor>,
        mark: &str,
    ) -> Result<()> {
        let terminal = self.terminal(session)?;
        // The hub before this one was asked for it, and typed it.
        if terminal.live().had(mark) {
            return Ok(());
        }
        self.submit(&terminal, text, meant, Some(mark)).await
    }
}
