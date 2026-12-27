//! What an agent has begun and not ended, for the one step of it that it asks
//! the user about: its screen may show only a part of that.
//!
//! The transcripts are followed as for a device that looks at them, so each
//! time only what is new is read, and of what goes on the entry it stands in.

use super::find::locate;
use super::messages::Transcript;
use super::reader::{Follow, Read};
use super::step::Act;
use super::{Reference, Roots};

/// A step that goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pending {
    /// No other step has it.
    pub key: String,
    /// What its harness calls the tool.
    pub tool: String,
    /// None for one whose words cannot be read.
    pub act: Option<Act>,
    /// When it was called, in milliseconds since the Unix epoch.
    pub began: Option<i64>,
    /// Its harness wrote down that it asks about it.
    pub asked: bool,
}

/// Reads the conversations of an agent and its subagents again and again.
#[derive(Default)]
pub(crate) struct Steps {
    readings: Vec<Reading>,
}

struct Reading {
    reference: Reference,
    follow: Option<Follow>,
    transcript: Transcript,
}

impl Steps {
    /// What goes on in `conversations` now. One that cannot be read has
    /// nothing.
    pub fn read(&mut self, conversations: &[Reference], roots: &Roots) -> Vec<Pending> {
        self.readings
            .retain(|reading| conversations.contains(&reading.reference));
        for reference in conversations {
            if self
                .readings
                .iter()
                .all(|reading| reading.reference != *reference)
            {
                let mut transcript = Transcript::default();
                transcript.restart(reference.cwd.clone());
                self.readings.push(Reading {
                    reference: reference.clone(),
                    follow: None,
                    transcript,
                });
            }
        }
        let readings = self.readings.iter_mut();
        readings
            .flat_map(|reading| reading.read(roots).unwrap_or_default())
            .collect()
    }
}

impl Reading {
    fn read(&mut self, roots: &Roots) -> Option<Vec<Pending>> {
        let session = self.reference.session.as_ref()?;
        let cwd = self.reference.cwd.as_deref();
        if self.follow.is_none() {
            self.transcript.restart(self.reference.cwd.clone());
            self.follow = Some(Follow::new(locate(roots, session, cwd)?));
        }
        let follow = self.follow.as_mut().expect("just made");
        loop {
            match follow.read(&mut self.transcript) {
                Ok(Read::Again) => {
                    *follow = follow.again();
                    self.transcript.restart(self.reference.cwd.clone());
                }
                Ok(_) if follow.is_behind() => {}
                Ok(_) => break,
                Err(_) => {
                    self.follow = None;
                    return None;
                }
            }
        }
        let store = follow.store();
        let mut pending = Vec::new();
        for open in follow.open(&self.transcript) {
            let record = store.record(&open.place).ok().flatten().unwrap_or_default();
            let tool = record.tool.clone();
            let acts = record.acts(cwd);
            pending.extend(acts.into_iter().enumerate().map(|(at, act)| Pending {
                key: format!("{}/{}/{at}", session.value, open.place.key),
                tool: tool.clone(),
                act,
                began: open.began,
                asked: open.asked,
            }));
        }
        Some(pending)
    }
}
