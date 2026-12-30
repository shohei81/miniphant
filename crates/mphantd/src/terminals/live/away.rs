//! A session without a terminal: the process that held it is gone, and it is
//! opened again in a moment. Devices have it on their list meanwhile, with what
//! was known of it.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::path::Path;

use mphant_protocol::SessionStatus;
use mphant_term::{Held, Host, Size};
use serde::{Deserialize, Serialize};

use super::{Agent, GIVEN, LIGHT, Live, NAME, PINNED, TOLD, millis, status_label};
use crate::agents::{self, Known, Offers, Uses};
use crate::git::Place;
use crate::status::Status;
use crate::terminals::{STARTUP, folder_name};
use crate::transcript::{self, Reference, Roots};

/// What it takes to open a session again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Again {
    pub id: u64,
    pub cwd: String,
    /// The harness in it; none for a shell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The id of its conversation, and whether anything was said in it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub said: bool,
    /// It works in a tree that the hub made.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tree: bool,
    /// The name the user gave it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// As the harness lists them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub vim: bool,
    /// It is shown dark on light.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub light: bool,
    /// When it last did something, in seconds since the epoch.
    pub active: u64,
    pub status: SessionStatus,
    /// It has no terminal yet at the host there is now.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub away: bool,
}

impl Again {
    /// What the list calls it.
    pub fn title(&self, user: &Path) -> String {
        let name = self.name.clone();
        name.unwrap_or_else(|| folder_name(&self.cwd, user))
    }

    pub fn known(&self) -> Option<&'static Known> {
        agents::named(self.agent.as_deref()?)
    }

    /// Has on the disk what was said in it. Agents leave that to the system, which
    /// may take half a minute: a computer that loses its power by then has an empty
    /// file of a new conversation.
    pub fn keep_said(&self, roots: &Roots) {
        let agent = self.agent.as_deref();
        let session = agent.zip(self.conversation.as_deref());
        let reference = Reference {
            session: session.and_then(|(agent, id)| transcript::by_id(roots, agent, id)),
            cwd: Some(self.cwd.clone()),
        };
        // It is the agent's own: nothing is lost here that it would have kept.
        if let Some(file) = transcript::file(&reference, roots) {
            let _ = File::open(file).and_then(|file| file.sync_all());
        }
    }

    /// The labels its terminal had.
    pub fn labels(&self) -> BTreeMap<String, String> {
        let given = self.agent.clone().map(|agent| match &self.conversation {
            Some(id) => format!("{agent} {id}"),
            None => agent,
        });
        [
            (NAME, self.name.clone()),
            (PINNED, self.pinned.then(|| "yes".to_owned())),
            (LIGHT, self.light.then(String::new)),
            (GIVEN, given),
            (TOLD, Some(status_label(self.status, self.active))),
        ]
        .into_iter()
        .filter_map(|(key, value)| Some((key.to_owned(), value?)))
        .collect()
    }
}

impl Live {
    /// `one` until it has a terminal, for devices to show at `size`.
    pub fn away(one: Again, size: Size) -> Self {
        let held = Held {
            id: one.id,
            pid: 0,
            size,
            labels: one.labels(),
            started_at: one.active,
            replay: Vec::new(),
            fresh: 0,
            offset: 0,
        };
        let (mut live, _) = Self::new(held);
        live.cwd = Some(one.cwd.clone());
        live.back = Some(one);
        live.shown = live.state();
        live
    }

    /// It has no terminal yet.
    pub fn is_away(&self) -> bool {
        self.first == 0
    }

    /// It has none, or one in which its agent has not started yet.
    pub fn comes_back(&self) -> bool {
        self.back.is_some()
    }

    /// The devices that show `before` go on with this.
    pub fn takes_windows(&mut self, before: &mut Self) {
        self.windows = std::mem::take(&mut before.windows);
        self.owner = before.owner.take();
        self.settling = before.settling.take();
        self.writes = std::mem::take(&mut before.writes);
        self.turns = std::mem::take(&mut before.turns);
    }

    /// It is still on its way back until its agent runs.
    pub fn takes_back(&mut self, before: &mut Self) {
        self.back = before.back.take().filter(|_| self.awaits());
    }

    /// Its terminal is there. What the user did to it while it was being opened
    /// counts.
    pub fn opened(&mut self, before: &Self, host: &Host, id: u64) {
        if self.name != before.name {
            self.name.clone_from(&before.name);
            host.label(id, NAME, self.name.as_deref());
        }
        if self.pinned != before.pinned {
            self.pinned = before.pinned;
            host.label(id, PINNED, self.pinned.then_some("yes"));
        }
        self.status = Status::new(before.status.told());
        let size = before.screen.size();
        if self.screen.size() != size {
            self.screen.resize(size);
            host.resize(id, size);
        }
    }

    /// Forgets what it was once its agent is there or will not come.
    pub(super) fn settle_back(&mut self) {
        let Some(back) = &self.back else {
            return;
        };
        if let Some(agent) = &mut self.agent {
            agent.kept = back.conversation.clone().filter(|_| back.said);
        } else if self.awaits() {
            // Unless a program that nobody knows has long been in its place.
            let taken = self.front != self.first && self.fronted.elapsed() >= STARTUP * 2;
            if !taken {
                return;
            }
        }
        self.back = None;
    }

    /// It will not be opened again.
    pub fn stays_away(&mut self) {
        self.back = None;
        self.ended = self.given.take().map(|(name, _)| name);
    }

    /// Where its conversation is; none for what has none that the hub reads.
    pub fn reference(&self, roots: &Roots) -> Option<Reference> {
        let kept = |known: &Known, id: Option<&str>| transcript::by_id(roots, known.name, id?);
        let session = match (&self.agent, &self.back) {
            (Some(agent), _) if agent.chats() => agent
                .conversation()
                .or_else(|| kept(agent.known, agent.kept.as_deref())),
            (None, Some(back)) => {
                let known = back.known()?;
                if !transcript::AGENTS.contains(&known.name) {
                    return None;
                }
                kept(known, back.conversation.as_deref().filter(|_| back.said))
            }
            _ => return None,
        };
        Some(Reference {
            session,
            cwd: self.cwd.clone(),
        })
    }

    /// What it takes to open it again, with what was `known` of that before. None
    /// as long as nobody knows its folder.
    pub fn again(
        &self,
        id: u64,
        known: Option<&Again>,
        places: &HashMap<String, Place>,
        offers: &Offers,
    ) -> Option<Again> {
        let mut again = match &self.back {
            Some(back) => back.clone(),
            None => self.runs_now(known, offers)?,
        };
        let same = known.filter(|known| known.cwd == again.cwd);
        again.tree = match places.get(&again.cwd) {
            Some(place) => place.ours,
            None => same.is_some_and(|known| known.tree),
        };
        Some(Again {
            id,
            name: self.name.clone(),
            pinned: self.pinned,
            light: self.light,
            active: self.active,
            status: self.status.told(),
            away: self.is_away(),
            ..again
        })
    }

    /// The part of it that what runs there tells.
    fn runs_now(&self, known: Option<&Again>, offers: &Offers) -> Option<Again> {
        let cwd = self.cwd.clone()?;
        let stopped = self.parked.as_ref().filter(|agent| agent.lives());
        // One that an earlier hub noted is found again only in a moment.
        let noted = self.noted.as_ref().filter(|noted| {
            let started = agents::started(noted.pid);
            started.is_some_and(|started| millis(started) == noted.started)
        });
        let given = self.given.as_ref().filter(|_| self.awaits());
        let agent = self.agent.as_ref().or(stopped);
        let (name, conversation, vim) = match (agent, noted, given) {
            (Some(agent), ..) => (
                agent.name(),
                agent.conversation_id().map(str::to_owned),
                agent.vim || agent.in_vim,
            ),
            (None, Some(noted), _) => (
                noted.name.as_str(),
                self.owns(),
                noted.vim || known.is_some_and(|known| known.vim),
            ),
            (None, None, Some((name, id))) => (name.as_str(), id.clone(), false),
            (None, None, None) => {
                return Some(Again {
                    cwd,
                    ..Again::default()
                });
            }
        };
        let known = known.filter(|known| known.agent.as_deref() == Some(name));
        let same = known.filter(|known| known.conversation == conversation);
        let uses = agent.and_then(|agent| listed(agent, offers));
        let uses = uses.or_else(|| {
            let known = known?;
            Some(Uses {
                model: known.model.clone(),
                effort: known.effort.clone(),
            })
        });
        let Uses { model, effort } = uses.unwrap_or_default();
        let kept = agent.and_then(|agent| agent.kept.as_deref());
        Some(Again {
            cwd,
            said: conversation.is_some() && kept == conversation.as_deref()
                || same.is_some_and(|known| known.said),
            agent: Some(name.to_owned()),
            conversation,
            model,
            effort,
            vim: vim || self.vim,
            ..Again::default()
        })
    }
}

/// The model and the effort `agent` uses, as far as its harness lists them: it
/// would not start with another name. None before it has listed any.
fn listed(agent: &Agent, offers: &Offers) -> Option<Uses> {
    offers.listed(agent.known, |listed, _| {
        if listed.harness.models.is_empty() {
            return None;
        }
        let told = &agent.using.told;
        let model = told.model.as_deref().and_then(|id| listed.model(id));
        let effort = model.and_then(|model| {
            let effort = told.effort.as_ref()?;
            model.efforts.contains(effort).then(|| effort.clone())
        });
        Some(Uses {
            model: model.map(|model| model.id.clone()),
            effort,
        })
    })
}
