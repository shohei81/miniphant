//! What the agent of a session is writing, for the devices that follow its
//! conversation: as the harness tells it itself, through the hook or the
//! extension it was started with ([`super::SAYS`]), else from its screen.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::written::{self, Block, Kept};

/// How long after someone last asked the screen is still read for it.
const ASKED: Duration = Duration::from_secs(3);
/// How long a harness that should tell it itself is waited for.
const TELLS: Duration = Duration::from_secs(1);
/// How long rows have to stand that do not follow on those seen before.
const APART: Duration = Duration::from_millis(300);
/// Texts that are kept: those the transcript may not have yet.
const LATEST: usize = 6;
/// Characters by which one text is known as the beginning of another.
const BEGINS: usize = 12;
/// How long after its last word the agent may still be writing although the
/// session does not seem to work: that is told after a moment.
const LASTS: Duration = Duration::from_millis(1500);

/// A text of the agent's, from its beginning to where it is now, or a prompt
/// it took up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Text {
    /// Grows from one text to the next, and stays the same for one.
    pub id: u64,
    pub text: Arc<str>,
    /// It is complete.
    pub over: bool,
    /// The user said it.
    pub prompt: bool,
}

#[derive(Default)]
pub(super) struct Writes {
    /// The latest texts its screen showed.
    texts: Vec<Text>,
    /// When it last wrote something.
    changed: Option<Instant>,
    asked: Option<Instant>,
    /// The harness was heard itself, so that its screen is not needed.
    pub told: bool,
    /// The latest messages it told.
    messages: Vec<Message>,
    /// The texts of this turn that the screen showed, the latest last, and
    /// which ones they are.
    screen: Vec<(u64, Kept)>,
    /// Since when that shows one the harness should have told.
    waits: Option<Instant>,
    /// Since when it shows rows that follow on nothing of the latest.
    apart: Option<Instant>,
}

/// A message as it comes from a harness, in pieces that may overtake each
/// other.
struct Message {
    name: String,
    id: u64,
    prompt: bool,
    /// What is there without a gap: every piece before `next`.
    text: String,
    next: u32,
    /// Those behind a gap.
    early: BTreeMap<u32, String>,
    end: Option<u32>,
    over: bool,
    /// `text` as it was asked for, until there is more of it.
    asked: Option<Arc<str>>,
}

/// One piece, as `mph hook` reports it.
#[derive(Deserialize)]
struct Piece {
    message: String,
    index: u32,
    #[serde(default)]
    text: String,
    /// It is the last one.
    #[serde(default)]
    end: bool,
    /// The user said it.
    #[serde(default)]
    prompt: bool,
}

/// Never given twice, also when another agent runs in the terminal.
fn next_id() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

impl Message {
    fn take(&mut self, piece: Piece) {
        if piece.end {
            self.end = Some(piece.index);
        }
        if piece.index >= self.next {
            self.early.insert(piece.index, piece.text);
        }
        while let Some(piece) = self.early.remove(&self.next) {
            self.text.push_str(&piece);
            self.next += 1;
            self.over = false;
            self.asked = None;
        }
        self.over |= self.end.is_some_and(|end| self.next > end);
    }

    fn text(&mut self) -> Text {
        let text = self.asked.get_or_insert_with(|| self.text.as_str().into());
        Text {
            id: self.id,
            text: text.clone(),
            over: self.over,
            prompt: self.prompt,
        }
    }
}

impl Writes {
    /// Somebody follows the conversation. Returns whether nobody did so far.
    pub fn ask(&mut self, now: Instant) -> bool {
        let first = !self.asked(now);
        self.asked = Some(now);
        first
    }

    /// Whether the screen is to be read for what it says.
    pub fn asked(&self, now: Instant) -> bool {
        self.asked
            .is_some_and(|at| now.saturating_duration_since(at) < ASKED)
    }

    /// The latest texts, and whether the agent still writes. `works`: the
    /// session is in the middle of a turn.
    pub fn texts(&mut self, works: bool, now: Instant) -> (Vec<Text>, bool) {
        let texts = if self.told {
            let messages = self.messages.iter_mut();
            let said = messages.filter(|message| !message.text.trim().is_empty());
            said.map(Message::text).collect()
        } else {
            self.texts.clone()
        };
        (texts, works || self.lasts(now))
    }

    fn lasts(&self, now: Instant) -> bool {
        self.changed
            .is_some_and(|at| now.saturating_duration_since(at) < LASTS)
    }

    /// Another agent, or none, has the terminal.
    pub fn forget(&mut self) {
        *self = Self {
            asked: self.asked,
            ..Self::default()
        };
    }

    /// The harness itself told a piece of a message.
    pub fn hear(&mut self, report: &str, works: bool, now: Instant) {
        let Ok(piece) = serde_json::from_str::<Piece>(report) else {
            return;
        };
        self.begin(works, now);
        // Also one that shows nothing yet, as those in front of it are late.
        self.changed = Some(now);
        if !std::mem::replace(&mut self.told, true) {
            self.texts.clear();
            self.screen.clear();
        }
        if let Some(known) = self.messages.iter_mut().find(|m| m.name == piece.message) {
            return known.take(piece);
        }
        let mut message = Message {
            name: piece.message.clone(),
            id: next_id(),
            prompt: piece.prompt,
            text: String::new(),
            next: 0,
            early: BTreeMap::new(),
            end: None,
            over: false,
            asked: None,
        };
        message.take(piece);
        // What it wrote before is complete, whether that was told or not.
        self.messages
            .iter_mut()
            .for_each(|before| before.over = true);
        self.messages.push(message);
        let keeps = self.messages.len().saturating_sub(LATEST);
        self.messages.drain(..keeps);
    }

    /// The screen shows `block` last among what `agent` wrote since the last
    /// prompt, in `cols` columns. `tells`: the harness should tell it.
    pub fn see(&mut self, agent: &str, block: Block, cols: usize, tells: bool, now: Instant) {
        if self.told {
            return;
        }
        if tells && now.saturating_duration_since(*self.waits.get_or_insert(now)) < TELLS {
            return;
        }
        self.begin(true, now);
        let over = block.over;
        let was_over = |id: u64| self.texts.iter().any(|text| text.id == id && text.over);
        let goes_on = |(id, kept): &(u64, Kept)| kept.goes_on(&block, was_over(*id));
        let known = self.screen.iter().rposition(goes_on);
        // One before the latest shows for a moment while that is drawn anew.
        if known.is_some_and(|at| at + 1 < self.screen.len()) {
            return;
        }
        if known.is_none() {
            self.screen.push((next_id(), Kept::default()));
            let keeps = self.screen.len().saturating_sub(LATEST);
            self.screen.drain(..keeps);
        }
        let Some((id, kept)) = self.screen.last_mut() else {
            return;
        };
        // Half a drawing may show rows without what is above them.
        let apart = !kept.follows(&block);
        if apart && now.saturating_duration_since(*self.apart.get_or_insert(now)) < APART {
            return;
        }
        self.apart = None;
        kept.take(block);
        let text = Text {
            id: *id,
            text: written::markdown(agent, kept.rows(), cols).into(),
            over,
            prompt: false,
        };
        if text.text.is_empty() {
            return;
        }
        // One that was taken for complete and went on is not two.
        let begins = |before: &Text| {
            before.id < text.id
                && before.text.chars().count() >= BEGINS
                && text.text.starts_with(&*before.text)
        };
        self.texts.retain(|before| !begins(before));
        self.put(text, now);
    }

    /// Texts of a turn before are nobody's any more once a new one begins.
    fn begin(&mut self, works: bool, now: Instant) {
        if !works && !self.lasts(now) {
            self.texts.clear();
            self.messages.clear();
            self.screen.clear();
        }
    }

    /// The agent began another turn.
    pub fn turn(&mut self, now: Instant) {
        self.waits = None;
        self.begin(false, now);
    }

    fn put(&mut self, text: Text, now: Instant) {
        match self.texts.iter_mut().find(|known| known.id == text.id) {
            Some(known) if *known == text => return,
            // While it is drawn anew its end may be missing for a moment.
            Some(known) if !text.over && known.text.starts_with(&*text.text) => return,
            Some(known) => *known = text,
            None => {
                // What it wrote before is complete.
                self.texts.iter_mut().for_each(|text| text.over = true);
                self.texts.push(text);
            }
        }
        let keeps = self.texts.len().saturating_sub(LATEST);
        self.texts.drain(..keeps);
        self.changed = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(writes: &mut Writes) -> Vec<(String, bool)> {
        let texts = writes.texts(true, Instant::now()).0.into_iter();
        texts
            .map(|text| (text.text.to_string(), text.over))
            .collect()
    }

    #[test]
    fn pieces_that_overtake_each_other_are_put_in_order() {
        let now = Instant::now();
        let mut writes = Writes::default();
        let mut hear = |report: &str| {
            writes.hear(report, true, now);
            told(&mut writes)
        };
        assert_eq!(hear(r#"{"message":"a","index":1,"text":"two\n"}"#), []);
        let both = hear(r#"{"message":"a","index":0,"text":"one\n"}"#);
        assert_eq!(both, [("one\ntwo\n".to_owned(), false)]);
        // The end came before the piece in front of it.
        let late = hear(r#"{"message":"a","index":3,"end":true}"#);
        assert_eq!(late, both);
        let all = hear(r#"{"message":"a","index":2,"text":"three"}"#);
        assert_eq!(all, [("one\ntwo\nthree".to_owned(), true)]);
        hear("no report");
        // Told once more, it says no more.
        assert_eq!(hear(r#"{"message":"a","index":1,"text":"two\n"}"#), all);
        let next = hear(r#"{"message":"b","index":0,"text":"next"}"#);
        assert_eq!(next[1], ("next".to_owned(), false));
        // One that begins ends the one before it, unless that has more after
        // all, and stands behind it whichever shows first.
        assert!(hear(r#"{"message":"c","index":1,"text":"c"}"#)[1].1);
        assert_eq!(hear(r#"{"message":"d","index":0,"text":"d"}"#).len(), 3);
        let late = hear(r#"{"message":"b","index":1,"text":" one"}"#);
        assert_eq!(late[1], ("next one".to_owned(), false));
        let late = hear(r#"{"message":"c","index":0,"text":"c"}"#);
        let last: Vec<&str> = late[2..].iter().map(|(text, _)| &**text).collect();
        assert_eq!(last, ["cc", "d"]);
    }

    #[test]
    fn texts_of_a_turn_before_are_gone_once_another_begins() {
        let start = Instant::now();
        let mut writes = Writes::default();
        writes.hear(r#"{"message":"a","index":0,"text":"one"}"#, true, start);
        assert!(writes.texts(false, start).1, "the last word was just now");
        let later = start + LASTS * 2;
        assert!(!writes.texts(false, later).1);
        writes.hear(r#"{"message":"b","index":0,"text":"two"}"#, false, later);
        assert_eq!(told(&mut writes), [("two".to_owned(), false)]);
    }
}
