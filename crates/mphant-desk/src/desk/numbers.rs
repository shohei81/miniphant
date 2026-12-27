//! The numbers of the sessions, one for each over all machines, as those of
//! buffers in Vim. The hubs count their own from 1, each for itself.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use super::Desk;
use crate::{Machine, SessionRef};

/// What names a session in a message to an agent, before its number.
pub(super) const MENTION: &str = "@session:";

/// By number.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Numbers(Vec<(u32, SessionRef)>);

impl Numbers {
    /// The number of a session, also for the conversation of a subagent.
    pub fn of(&self, session: &SessionRef) -> Option<u32> {
        let is_it =
            |one: &SessionRef| one.machine == session.machine && one.session == session.main();
        let mut all = self.0.iter();
        all.find(|(_, one)| is_it(one)).map(|(number, _)| *number)
    }

    pub fn session(&self, number: u32) -> Option<&SessionRef> {
        let at = self.0.binary_search_by_key(&number, |(number, _)| *number);
        at.ok().map(|at| &self.0[at].1)
    }

    pub fn retain(&mut self, stays: impl Fn(&SessionRef) -> bool) {
        self.0.retain(|(_, session)| stays(session));
    }

    /// What ended goes on as this session.
    pub fn rename(&mut self, old: &SessionRef, new: &SessionRef) {
        if old != new && self.of(old).is_some() {
            self.retain(|session| session != new);
            let mut all = self.0.iter_mut();
            if let Some((_, session)) = all.find(|(_, session)| session == old) {
                *session = new.clone();
            }
        }
    }

    /// The lowest that no session has, unless this one has a number.
    pub fn give(&mut self, session: SessionRef) {
        if self.of(&session).is_none() {
            let taken = self.0.iter().zip(1..);
            let free = taken.take_while(|((number, _), at)| number == at).count();
            self.0.insert(free, (free as u32 + 1, session));
        }
    }

    /// The hub's own, where that is free.
    fn give_own(&mut self, session: &SessionRef) {
        if let Ok(number @ 1..) = session.session.parse::<u32>()
            && self.of(session).is_none()
            && let Err(at) = self.0.binary_search_by_key(&number, |(number, _)| *number)
        {
            self.0.insert(at, (number, session.clone()));
        }
    }
}

impl Desk {
    /// Gives every session a number that has none.
    pub(super) fn number_sessions(&mut self) {
        let sessions = |machine: &Machine| {
            let sessions = machine.sessions.iter();
            let mut all: Vec<_> = sessions.map(|info| SessionRef::of(machine, info)).collect();
            all.sort_by_key(|session| session.session.parse::<u32>().ok());
            all
        };
        // A desk that never gave numbers takes over those the user knows.
        if let Some(heard) = &mut self.unnumbered {
            let is_new = |machine: &&Machine| machine.connected && !heard.contains(&machine.id);
            let new: Vec<&Machine> = self.machines.iter().filter(is_new).collect();
            for machine in new {
                heard.push(machine.id.clone());
                for session in sessions(machine) {
                    self.numbers.give_own(&session);
                }
            }
        }
        for session in self.machines.iter().flat_map(sessions) {
            self.numbers.give(session);
        }
    }

    /// The number of a session in words; empty when it was never heard of.
    pub(super) fn number_of(&self, session: &SessionRef) -> String {
        let number = self.numbers.of(session);
        number.map_or_else(String::new, |number| number.to_string())
    }

    /// `text` from the conversation of `session`, where the hub's own numbers
    /// name other sessions of its machine, with the numbers they have here.
    pub fn numbered<'a>(&self, session: &SessionRef, text: &'a str) -> Cow<'a, str> {
        renamed(text, |id| {
            self.numbers.of(&SessionRef {
                machine: session.machine.clone(),
                session: id.into(),
            })
        })
    }

    /// The other way round, for what is sent to the agent of `session`.
    pub(super) fn for_hub<'a>(&self, session: &SessionRef, text: &'a str) -> Cow<'a, str> {
        renamed(text, |number| {
            let named = self.numbers.session(number.parse().ok()?)?;
            (named.machine == session.machine).then_some(&named.session)
        })
    }
}

/// `text` with another number wherever `new` has one for it.
fn renamed<T: ToString>(text: &str, new: impl Fn(&str) -> Option<T>) -> Cow<'_, str> {
    let mut told = String::new();
    let mut done = 0;
    for (at, _) in text.match_indices(MENTION) {
        let number = at + MENTION.len();
        let digits = text[number..].bytes().take_while(u8::is_ascii_digit);
        let end = number + digits.count();
        if let Some(new) = new(&text[number..end]) {
            told.push_str(&text[done..number]);
            told.push_str(&new.to_string());
            done = end;
        }
    }
    if done == 0 {
        return text.into();
    }
    told.push_str(&text[done..]);
    told.into()
}
