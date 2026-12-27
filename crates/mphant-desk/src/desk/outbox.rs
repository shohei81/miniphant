//! What was sent to agents and stands in no conversation yet: messages that
//! wait for their machine, and those that are on their way.

use std::time::Duration;

use super::compose::{Draft, SavedDraft};
use super::{Content, Desk, Pane};
use crate::clock::Instant;
use crate::{Attachment, Effect, Outgoing, Response, SessionRef, Status, Unsent};

/// How long an agent at rest may take to write a message down.
pub(super) const PATIENCE: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Progress {
    /// Nothing was heard of it yet.
    New,
    /// It has not gone out.
    Waits,
    /// It went out: the agent may have it.
    Sent,
    /// The agent has it, for less than [`PATIENCE`] when it says since when.
    Taken(Option<Instant>),
}

/// A message that left the composer, until the conversation has it.
#[derive(Debug, Clone)]
pub(super) struct Posted {
    /// The key it goes by at the hub, once the app has it.
    key: Option<u64>,
    /// As it was written.
    text: String,
    files: Vec<Attachment>,
    progress: Progress,
    /// The number of the user's last message in the conversation before it.
    /// Unknown once the connection broke, as messages may be numbered anew
    /// then, and of a command, which no conversation has.
    after: Option<u64>,
}

impl Posted {
    fn is_command(&self) -> bool {
        is_command(&self.text)
    }

    fn is_taken(&self) -> bool {
        matches!(self.progress, Progress::Taken(_))
    }

    /// It waits when its machine is away, whether or not the app has heard so
    /// yet.
    fn waits_away(&self) -> bool {
        matches!(self.progress, Progress::New | Progress::Waits)
    }
}

pub(super) fn is_command(text: &str) -> bool {
    text.starts_with(['/', '!'])
}

impl Desk {
    // ── What the app tells ─────────────────────────────────────────────

    /// The [`Effect::Send`] to this session that was carried out just now goes
    /// by this key.
    pub fn sent(&mut self, session: &SessionRef, key: u64) {
        let mut posted = self.posted.get_mut(session).into_iter().flatten();
        if let Some(one) = posted.find(|one| one.key.is_none()) {
            one.key = Some(key);
        }
    }

    /// All prompts to a session that its hub has not answered yet, by their
    /// keys and whether they went out, whenever they change.
    pub fn set_prompts(&mut self, session: &SessionRef, prompts: &[(u64, bool)]) -> Response {
        let mut back = Vec::new();
        for one in self.posted.get_mut(session).into_iter().flatten() {
            let Some(key) = one.key else { continue };
            let prompt = prompts.iter().find(|(other, _)| *other == key);
            one.progress = match (prompt, one.progress) {
                (Some((_, true)), _) => Progress::Sent,
                (Some((_, false)), _) => Progress::Waits,
                (None, Progress::Sent) => Progress::Taken(Some(Instant::now())),
                (None, Progress::Waits) => {
                    // It was taken back.
                    back.push(key);
                    continue;
                }
                (None, progress) => progress,
            };
        }
        if !back.is_empty() {
            self.put_back(session, |one| {
                one.key.is_some_and(|key| back.contains(&key))
            });
        }
        self.respond(true, Vec::new())
    }

    /// These prompts are not sent any more, nor is an [`Effect::Send`] that
    /// got no key: they are in the composer again, above what was written
    /// since. `why` is about the first; none when only the app let go of the
    /// connection they waited for.
    pub fn returned(
        &mut self,
        session: &SessionRef,
        keys: &[u64],
        why: Option<Unsent>,
    ) -> Response {
        self.put_back(session, |one| one.key.is_none_or(|key| keys.contains(&key)));
        match why {
            Some(Unsent::Refused { reason }) => self.agent_refused(session, &reason),
            Some(why) => self.say_unsent(&why),
            None => {}
        }
        self.respond(true, Vec::new())
    }

    /// Something for the agent of `session` was refused, `problem` says why: its
    /// own screen shows what is in the way.
    pub fn agent_refused(&mut self, session: &SessionRef, problem: &str) {
        let is_here = self.pane().content.session() == Some(session) && !self.pane().dialog;
        if !is_here || !self.is_reached(session) || !self.has_screen() {
            return self.say(problem, true);
        }
        let offer = self.tr("{keys} opens its screen", "{keys}で画面を開けます");
        self.propose("agent.dialog", &format!("{problem} {offer}"));
        if let Some((message, _)) = &mut self.message {
            message.error = true;
        }
    }

    /// The app let go of its connection to a machine, and with it of the
    /// prompts that wait there: they are in the composers again.
    pub fn parted(&mut self, machine: &str) {
        self.give_back_all(machine);
        self.tidy();
    }

    pub(super) fn give_back_all(&mut self, machine: &str) {
        let sessions: Vec<SessionRef> = self
            .posted
            .keys()
            .filter(|session| session.machine == machine)
            .cloned()
            .collect();
        for session in sessions {
            if self.is_unsure(&session) {
                self.say_unsent(&Unsent::Unknown);
            }
            self.put_back(&session, |one| !one.is_taken());
        }
    }

    pub(super) fn say_unsent(&mut self, why: &Unsent) {
        let text = match why {
            Unsent::Refused { reason } => reason,
            Unsent::Late => self.tr(
                "Send it now? It waited here for an hour.",
                "今送信しますか？1時間、接続を待っていました。",
            ),
            Unsent::Unknown => self.tr(
                "Look whether the agent has it before you send it again: the connection broke before the answer.",
                "送り直す前に、エージェントに届いているか確かめてください。応答の前に接続が切れました。",
            ),
        };
        let text = text.to_string();
        self.say(&text, true);
    }

    // ── What becomes of them ───────────────────────────────────────────

    /// A message leaves the composer.
    pub(super) fn post(&mut self, session: &SessionRef, text: String, files: Vec<Attachment>) {
        let is_there = self.is_reached(session) && !is_command(&text);
        let blocks = self.blocks.get(session).filter(|_| is_there);
        let last = blocks.map(|blocks| {
            let said = blocks.iter().rfind(|block| block.user);
            said.map_or(0, |block| block.seq)
        });
        let posted = self.posted.entry(session.clone()).or_default();
        let before = posted.iter().filter_map(|one| one.after).max();
        posted.push(Posted {
            key: None,
            text,
            files,
            progress: Progress::New,
            after: last.map(|last| last.max(before.unwrap_or(0))),
        });
    }

    fn put_back(&mut self, session: &SessionRef, is: impl Fn(&Posted) -> bool) {
        let Some(posted) = self.posted.get_mut(session) else {
            return;
        };
        let back: Vec<Posted> = posted.extract_if(.., |one| is(one)).collect();
        if !back.is_empty() {
            let draft = self.drafts.entry(session.clone()).or_default();
            draft.put_back(back.into_iter().map(|one| (one.text, one.files)));
        }
    }

    /// The numbers in a conversation say nothing any more.
    pub(super) fn renumbered(&mut self, is: impl Fn(&SessionRef) -> bool) {
        for (session, posted) in &mut self.posted {
            if is(session) {
                posted.iter_mut().for_each(|one| one.after = None);
            }
        }
    }

    pub(super) fn is_reached(&self, session: &SessionRef) -> bool {
        self.machine(&session.machine)
            .is_some_and(|machine| machine.connected)
    }

    /// Nobody knows of one whether the agent has it.
    fn is_unsure(&self, session: &SessionRef) -> bool {
        let mut posted = self.posted.get(session).into_iter().flatten();
        posted.any(|one| one.progress == Progress::Sent)
    }

    /// What is written to an agent, with what waits to be sent to it: only the
    /// running app sends that.
    pub(super) fn kept(&self, session: &SessionRef) -> Option<SavedDraft> {
        let draft = self.drafts.get(session);
        let posted = self.posted.get(session).into_iter().flatten();
        let mut waiting = posted.filter(|one| !one.is_taken()).peekable();
        if waiting.peek().is_none() {
            return draft?.saved();
        }
        let mut draft = draft.cloned().unwrap_or_default();
        draft.unsure |= self.is_unsure(session);
        draft.put_back(waiting.map(|one| (one.text.clone(), one.files.clone())));
        draft.saved()
    }

    /// Whether the conversation still lacks each of the messages: every message
    /// of the user in it stands for the first one sent before it.
    fn missing(&self, session: &SessionRef, posted: &[Posted]) -> Vec<bool> {
        let blocks = self.blocks.get(session).map_or(&[][..], Vec::as_slice);
        let said = || blocks.iter().rev().filter(|block| block.user);
        let works = self
            .info(session)
            .is_some_and(|info| info.status == Status::Working);
        let first = posted.iter().find_map(|one| one.after);
        let mut arrived = first.map_or(0, |first| {
            said().take_while(|block| block.seq > first).count()
        });
        let missing = posted.iter().map(|one| {
            let is_new = match one.progress {
                Progress::New | Progress::Waits => return true,
                Progress::Sent => true,
                Progress::Taken(since) => since.is_some(),
            };
            if one.after.is_none() {
                let mut last = said().take(posted.len());
                return !one.is_taken()
                    || is_new
                        && !one.is_command()
                        && last.all(|block| block.text.trim() != one.text);
            }
            let has = arrived > 0;
            arrived = arrived.saturating_sub(1);
            // One the agent took nowhere goes once it is at rest.
            !has && (works || is_new)
        });
        missing.collect()
    }

    /// Forgets the messages the conversations have.
    pub(super) fn settle_posted(&mut self) {
        let mut all = std::mem::take(&mut self.posted);
        all.retain(|session, posted| {
            if posted.iter().any(Posted::is_taken) {
                let missing = self.missing(session, posted);
                let counts = |(one, missing): (&Posted, &bool)| one.after.is_some() && *missing;
                // They are counted together.
                let lacks = posted.iter().zip(&missing).any(counts);
                let mut missing = missing.into_iter();
                posted.retain(|one| {
                    let missing = missing.next() == Some(true);
                    !one.is_taken() || missing || lacks && one.after.is_some()
                });
            }
            !posted.is_empty()
        });
        self.posted = all;
    }

    /// Until when messages are given to stand in their conversations.
    pub(super) fn posted_until(&self) -> Option<Instant> {
        let posted = self.posted.values().flatten();
        let since = posted.filter_map(|one| match one.progress {
            Progress::Taken(since) => since,
            _ => None,
        });
        since.min().map(|since| since + PATIENCE)
    }

    /// That time is over for the first of them.
    pub(super) fn lose_patience(&mut self) {
        let until = self.posted_until();
        for one in self.posted.values_mut().flatten() {
            if let Progress::Taken(Some(since)) = one.progress
                && Some(since + PATIENCE) == until
            {
                one.progress = Progress::Taken(None);
            }
        }
    }

    // ── What the user does and sees ────────────────────────────────────

    /// Takes back the message with this key, or the last one that waits.
    pub(super) fn take_back(&mut self, key: Option<u64>, out: &mut Vec<Effect>) {
        let Some(session) = self.some_session() else {
            return;
        };
        let is_reached = self.is_reached(&session);
        let posted = self.posted.get(&session).into_iter().flatten();
        let mut waiting = posted
            .filter(|one| one.progress == Progress::Waits || !is_reached && one.waits_away())
            .filter_map(|one| one.key);
        let last = waiting.rfind(|one| key.is_none_or(|key| *one == key));
        let Some(key) = last else {
            let text = self.tr("All is sent", "すべて送信済みです");
            return self.say(text, false);
        };
        if self.pane().content == Content::Session(session.clone()) {
            self.write_here();
        }
        out.push(Effect::TakeBack { session, key });
    }

    /// What stands at the end of a window's conversation.
    pub(super) fn outgoing(&self, pane: &Pane) -> Vec<Outgoing> {
        let Some(session) = pane.content.session().filter(|_| self.is_chat(pane)) else {
            return Vec::new();
        };
        let posted = self.posted.get(session).map_or(&[][..], Vec::as_slice);
        let is_reached = self.is_reached(session);
        let missing = self.missing(session, posted);
        let shown = posted.iter().zip(missing).filter(|(one, missing)| {
            // A command is taken before one sees it go.
            *missing && !(is_reached && one.is_command())
        });
        shown
            .map(|(one, _)| Outgoing {
                key: one.key.unwrap_or_default(),
                text: one.text.clone(),
                files: one.files.clone(),
                waits: !is_reached && one.waits_away(),
            })
            .collect()
    }
}

impl Draft {
    /// Writes messages that were not sent above what is written, in order.
    pub fn put_back(&mut self, messages: impl Iterator<Item = (String, Vec<Attachment>)>) {
        let (mut texts, mut files): (Vec<_>, Vec<_>) = messages.unzip();
        self.sent.retain(|sent| !texts.contains(sent));
        texts.push(self.editor.whole());
        texts.retain(|text| !text.trim().is_empty());
        self.editor.set(&texts.join("\n\n"));
        files.push(std::mem::take(&mut self.files));
        self.files = files.concat();
    }
}
