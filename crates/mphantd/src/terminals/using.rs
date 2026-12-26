//! What an agent uses now, out of what its screen and its transcript say of
//! that, each in its own time.

use serde::{Deserialize, Serialize};

use crate::agents::{Listed, Uses};
use crate::transcript::Wrote;

/// The model or the effort. Whichever source changed what it says last is
/// right: a screen may go on showing what counted when the agent started, and
/// a transcript knows of another model only with the next turn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct One {
    now: Option<String>,
    /// When that was so first, in milliseconds since the Unix epoch.
    since: u64,
    shown: Option<String>,
    wrote: Option<String>,
}

impl One {
    fn shows(&mut self, said: Option<String>, at: u64) {
        if said.is_none() || self.shown == said {
            return;
        }
        self.shown.clone_from(&said);
        if at >= self.since {
            (self.now, self.since) = (said, at);
        }
    }

    /// `vague`: what is known now is less than the transcript tells.
    fn writes(&mut self, said: Option<&(String, u64)>, vague: bool) {
        let Some((said, at)) = said else {
            return;
        };
        if self.wrote.as_ref() == Some(said) {
            return;
        }
        self.wrote = Some(said.clone());
        if *at > self.since || vague {
            (self.now, self.since) = (Some(said.clone()), self.since.max(*at));
        }
    }

    /// It was told to use `wanted`, and its screen says nothing of that.
    fn takes(&mut self, wanted: Option<&str>, at: u64) {
        if let Some(wanted) = wanted
            && self.shown.is_none()
        {
            (self.now, self.since) = (Some(wanted.to_owned()), at);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Using {
    model: One,
    effort: One,
    /// What the devices hear.
    pub told: Uses,
    /// When the agent started: what was written before is another run's.
    started: u64,
    /// What its screen says, in its own words, and since when.
    #[serde(skip)]
    sees: (Uses, u64),
    /// The model it is being told to use.
    #[serde(skip)]
    asked: Option<String>,
    /// The list that was gone by, unless something is new since.
    #[serde(skip)]
    list: Option<u64>,
}

impl Using {
    /// Of an agent started at `started` with what its command line says.
    pub fn new(given: Uses, started: u64) -> Self {
        let one = |now| One {
            now,
            since: started,
            ..One::default()
        };
        Self {
            model: one(given.model),
            effort: one(given.effort),
            started,
            ..Self::default()
        }
    }

    /// Its screen says this now, as far as it does.
    pub fn sees(&mut self, says: Uses, at: u64) {
        let (known, since) = &mut self.sees;
        for (known, says) in [
            (&mut known.model, says.model),
            (&mut known.effort, says.effort),
        ] {
            if says.is_some() && *known != says {
                (*known, *since) = (says, at);
                self.list = None;
            }
        }
    }

    /// Its transcript says this. Returns whether that is new.
    pub fn reads(&mut self, listed: Listed, wrote: &Wrote) -> bool {
        let before = (self.model.now.clone(), self.effort.now.clone());
        let of = |said: &Option<(String, u64)>| {
            let mut said = said.clone();
            said.take_if(|(_, at)| *at < self.started);
            said
        };
        let (model, effort) = (of(&wrote.model), of(&wrote.effort));
        let now = self.model.now.as_deref();
        let vague = now.is_none_or(|now| listed.model(now).is_none());
        self.model.writes(model.as_ref(), vague);
        self.effort.writes(effort.as_ref(), false);
        let new = before != (self.model.now.clone(), self.effort.now.clone());
        if new {
            self.list = None;
        }
        new
    }

    /// Makes out what to tell of all that, by the list with this `number`.
    pub fn learn(&mut self, listed: Listed, number: u64) {
        if self.list == Some(number) {
            return;
        }
        self.list = Some(number);
        let default = listed.harness.default_model.as_deref();
        let likely = [self.asked.as_deref(), self.model.now.as_deref().or(default)];
        let (said, at) = &self.sees;
        let heard = listed.heard(said, &likely);
        let at = *at;
        self.model.shows(heard.model, at);
        self.effort.shows(heard.effort, at);
        if self.model.now.is_none() {
            // What it began with stays when the default becomes another.
            self.model.now = default.map(str::to_owned);
        }
        self.told = listed.told(self.model.now.as_deref(), self.effort.now.as_deref());
    }

    /// It is about to be told to use this model.
    pub fn asked(&mut self, model: Option<&str>) {
        self.asked = model.map(str::to_owned);
    }

    /// It was told to use `wanted` at `at`.
    pub fn takes(&mut self, wanted: &Uses, at: u64) {
        self.model.takes(wanted.model.as_deref(), at);
        self.effort.takes(wanted.effort.as_deref(), at);
        self.list = None;
    }

    /// Whether it uses what is `wanted`.
    pub fn has(&self, wanted: &Uses) -> bool {
        let is =
            |wanted: &Option<String>, told: &Option<String>| wanted.is_none() || wanted == told;
        is(&wanted.model, &self.told.model) && is(&wanted.effort, &self.told.effort)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(text: &str) -> Option<String> {
        Some(text.to_owned())
    }

    fn one(now: &str, since: u64) -> One {
        One {
            now: some(now),
            since,
            ..One::default()
        }
    }

    #[test]
    fn what_changed_last_counts() {
        let mut model = one("a", 10);
        model.shows(some("a"), 11);
        // Chosen on its screen, before any turn with it.
        model.shows(some("b"), 20);
        assert_eq!(model.now, some("b"));
        // The turn that ends now began with the one before.
        model.writes(Some(&("a".to_owned(), 15)), false);
        assert_eq!(model.now, some("b"));
        model.writes(Some(&("a".to_owned(), 25)), false);
        assert_eq!(model.now, some("b"));
        model.writes(Some(&("b".to_owned(), 30)), false);
        // Another one, which the screen does not say.
        model.writes(Some(&("c".to_owned(), 40)), false);
        model.shows(some("b"), 50);
        model.shows(None, 51);
        assert_eq!(model.now, some("c"));
    }

    #[test]
    fn a_name_several_models_have_gives_way_to_the_transcript() {
        let mut model = one("Thinker", 20);
        model.writes(Some(&("a/thinker".to_owned(), 19)), true);
        assert_eq!((model.now, model.since), (some("a/thinker"), 20));
    }
}
