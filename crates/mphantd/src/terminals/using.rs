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
    /// `anew`: it counts also where it is what the screen said before.
    fn shows(&mut self, said: Option<String>, at: u64, anew: bool) {
        if said.is_none() || self.shown == said && !anew {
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
    /// What its banner says.
    #[serde(skip)]
    banner: Uses,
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

    /// It was started with this, as far as that was chosen.
    pub fn began(&mut self, with: Uses) {
        self.model.now = with.model.or(self.model.now.take());
        self.effort.now = with.effort.or(self.effort.now.take());
    }

    /// Its screen says this now, as far as it does, and its `banner` that. A
    /// banner may go on saying what the agent began with: it counts until
    /// anything else was heard, and when it changes.
    pub fn sees(&mut self, says: Uses, banner: Uses, at: u64) {
        let started = self.started;
        let (known, since) = &mut self.sees;
        let (began, one) = (&mut self.banner, (&self.model, &self.effort));
        for (known, says, began, banner, one) in [
            (
                &mut known.model,
                says.model,
                &mut began.model,
                banner.model,
                one.0,
            ),
            (
                &mut known.effort,
                says.effort,
                &mut began.effort,
                banner.effort,
                one.1,
            ),
        ] {
            let mut says = says;
            if banner.is_some() && *began != banner {
                if began.is_some() || one.since <= started {
                    says = says.or_else(|| banner.clone());
                }
                *began = banner;
            }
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
        let (at, anew) = (*at, self.asked.is_some());
        self.model.shows(heard.model, at, anew);
        self.effort.shows(heard.effort, at, anew);
        if self.model.now.is_none() {
            // What it began with stays when the default becomes another.
            self.model.now = default.map(str::to_owned);
        }
        self.told = listed.told(self.model.now.as_deref(), self.effort.now.as_deref());
    }

    /// It is about to be told to use this model, and what its screen says from
    /// now on is the answer to that; none once it was told.
    pub fn asked(&mut self, model: Option<&str>) {
        self.asked = model.map(str::to_owned);
        if model.is_some() {
            self.sees = Default::default();
        }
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
    fn what_it_was_started_with_counts_until_something_says_else() {
        let mut using = Using::new(Uses::default(), 10);
        using.began(Uses {
            model: some("b"),
            effort: None,
        });
        assert_eq!((&using.model, &using.effort.now), (&one("b", 10), &None));
        using.model.shows(some("a"), 20, false);
        assert_eq!(using.model.now, some("a"));
        // One known from its command line, which tells the effort only.
        let effort = Uses {
            model: None,
            effort: some("high"),
        };
        let mut using = Using::new(effort, 10);
        using.began(Uses::default());
        assert_eq!(using.effort, one("high", 10));
    }

    #[test]
    fn what_changed_last_counts() {
        let mut model = one("a", 10);
        model.shows(some("a"), 11, false);
        // Chosen on its screen, before any turn with it.
        model.shows(some("b"), 20, false);
        assert_eq!(model.now, some("b"));
        // The turn that ends now began with the one before.
        model.writes(Some(&("a".to_owned(), 15)), false);
        assert_eq!(model.now, some("b"));
        model.writes(Some(&("a".to_owned(), 25)), false);
        assert_eq!(model.now, some("b"));
        model.writes(Some(&("b".to_owned(), 30)), false);
        // Another one, which the screen does not say.
        model.writes(Some(&("c".to_owned(), 40)), false);
        model.shows(some("b"), 50, false);
        model.shows(None, 51, false);
        assert_eq!(model.now, some("c"));
        // It was told to use the one that its screen named last.
        model.shows(some("b"), 60, true);
        assert_eq!(model.now, some("b"));
    }

    #[test]
    fn a_banner_counts_until_something_else_was_heard_and_when_it_changes() {
        let says = |model: Option<&str>| Uses {
            model: model.map(str::to_owned),
            effort: None,
        };
        let mut using = Using::new(Uses::default(), 10);
        let sees = |using: &mut Using, model, banner, at| {
            using.sees(says(model), says(Some(banner)), at);
            using.sees.0.model.clone().unwrap()
        };
        assert_eq!(sees(&mut using, None, "a", 11), "a");
        assert_eq!(sees(&mut using, Some("b"), "a", 20), "b");
        assert_eq!(sees(&mut using, None, "a", 30), "b");
        assert_eq!(sees(&mut using, None, "c", 40), "c");
        // A later hub sees it for the first time.
        let mut using = Using::new(Uses::default(), 10);
        using.model.shows(some("b"), 20, false);
        using.sees(says(None), says(Some("a")), 50);
        assert_eq!(using.sees.0.model, None);
    }

    #[test]
    fn a_name_several_models_have_gives_way_to_the_transcript() {
        let mut model = one("Thinker", 20);
        model.writes(Some(&("a/thinker".to_owned(), 19)), true);
        assert_eq!((model.now, model.since), (some("a/thinker"), 20));
    }
}
