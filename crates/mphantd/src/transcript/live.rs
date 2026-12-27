//! The answer while it is written: the last message of a conversation, until
//! the transcript has it.
//!
//! It has the number the next message will have. So whatever the transcript
//! says next takes its place, and an answer that goes on moves behind that.

use std::time::{Duration, Instant};

use mphant_protocol::{ChatMessage, Role};

use super::messages::{Transcript, now};
use super::step::shorten;
use super::{MAX_TEXT, attached, omp};
use crate::terminals::Text;
use crate::written::same;

/// How long a complete text is kept although the transcript or the agent went
/// on without it: then it was none of the agent's words.
const DOUBTED: Duration = Duration::from_secs(1);
/// Messages before the last prompt that are looked at for a complete text.
const EARLIER: usize = 30;

#[derive(Default)]
pub(super) struct Live {
    texts: Vec<Text>,
    goes_on: bool,
    /// The last text the transcript has, or will not have.
    past: u64,
    /// What the devices show behind the transcript's messages, and which
    /// texts that is: the one that is written, perhaps under its prompt.
    shown: Vec<(u64, ChatMessage)>,
    /// The transcript went on without it.
    passes: bool,
    /// Since when it is complete and that or the agent went on.
    doubted: Option<Instant>,
}

/// What the devices have to hear.
pub(super) struct Shows {
    /// What they show is gone, and nothing took its place: they have to
    /// forget all messages first.
    pub gone: bool,
    /// Messages that are new or changed.
    pub messages: Vec<ChatMessage>,
}

impl Live {
    pub fn write(&mut self, texts: Vec<Text>, goes_on: bool) {
        self.texts = texts;
        self.goes_on = goes_on;
    }

    /// The devices forgot all messages.
    pub fn cleared(&mut self) {
        self.shown.clear();
    }

    pub fn shown(&self) -> impl DoubleEndedIterator<Item = &ChatMessage> + ExactSizeIterator {
        self.shown.iter().map(|(_, message)| message)
    }

    /// Whether there is a text that the transcript must have a prompt for.
    pub fn waits(&self) -> bool {
        self.goes_on && !self.texts.is_empty()
    }

    fn all_past(&mut self) {
        let last = self.texts.last().map(|text| text.id);
        self.past = self.past.max(last.unwrap_or(0));
    }

    /// The transcript says `messages`, new ones or known ones that changed.
    pub fn passed(&mut self, messages: &[ChatMessage]) {
        let Some(seq) = self.shown().next().map(|message| message.seq) else {
            return;
        };
        for message in messages.iter().filter(|message| message.seq >= seq) {
            match message.role {
                Role::Agent | Role::User => {
                    let mut texts = self.texts.iter().filter(|text| text.id > self.past);
                    let own = texts.find(|text| is(text, message));
                    // Not known again, it is still what was shown. A prompt
                    // may be another one, sent meanwhile.
                    let shown = self.shown.iter().find(|(id, shown)| {
                        *id > self.past && shown.role == message.role && message.role == Role::Agent
                    });
                    let own = own.map(|text| text.id).or(shown.map(|(id, _)| *id));
                    self.past = self.past.max(own.unwrap_or(0));
                }
                Role::Stopped | Role::Problem => self.all_past(),
                Role::Action => self.passes = true,
            }
        }
    }

    /// Finds the text to show behind what `transcript` has.
    pub fn show(&mut self, transcript: &Transcript) -> Shows {
        if !self.goes_on {
            self.all_past();
        }
        // One that is complete is in the transcript in a moment. If that or
        // the agent goes on without it, it was read wrongly.
        if let Some(&(id, _)) = self.shown.last() {
            let over = self.texts.iter().any(|text| text.id == id && text.over);
            let left = self.texts.last().is_some_and(|text| text.id > id);
            if !over || !left && !self.passes {
                self.doubted = None;
            } else if self.doubted.get_or_insert_with(Instant::now).elapsed() >= DOUBTED {
                self.past = self.past.max(id);
                self.doubted = None;
            }
        }
        let next = self.next(transcript);
        let first = transcript.next_seq();
        let end = first + next.len() as u64;
        let gone = self.shown().any(|message| message.seq >= end);
        let before = std::mem::take(&mut self.shown);
        if before.last().map(|(id, _)| *id) != next.last().map(|text| text.id) {
            self.passes = false;
            self.doubted = None;
        }
        let mut messages = Vec::new();
        for (seq, text) in (first..).zip(next) {
            let known = before.iter().find(|(id, _)| *id == text.id);
            let message = match known {
                // It is as it was.
                Some((_, known)) if text.prompt => ChatMessage {
                    seq,
                    ..known.clone()
                },
                _ => message(seq, &text, known.map(|(_, known)| known.at)),
            };
            if gone || !before.iter().any(|(_, shown)| *shown == message) {
                messages.push(message.clone());
            }
            self.shown.push((text.id, message));
        }
        Shows { gone, messages }
    }

    /// The texts to show: the first that `transcript` does not have, with
    /// the prompt it answers if that is missing too. Without its prompt it
    /// would stand in front of that.
    fn next(&mut self, transcript: &Transcript) -> Vec<Text> {
        let has = |text: &Text| {
            // A complete one may be of before the last prompt, if nobody
            // looked then. What is shown stays until its own is there.
            let shown = self.shown.iter().any(|(id, _)| *id == text.id);
            let earlier = if text.over && !shown { EARLIER } else { 0 };
            transcript.turn(earlier).any(|message| is(text, message))
        };
        let mut past = self.past;
        let mut prompted = transcript.turn(0).next().is_some();
        let mut next: Vec<Text> = Vec::new();
        for text in self.texts.iter().filter(|text| text.id > self.past) {
            if next.is_empty() && has(text) {
                if text.over {
                    past = text.id;
                }
            } else if text.prompt {
                prompted = true;
                next = vec![text.clone()];
            } else if prompted {
                next.push(text.clone());
                break;
            }
        }
        self.past = past;
        next
    }
}

/// Whether `text` is what the transcript has as `message`.
fn is(text: &Text, message: &ChatMessage) -> bool {
    if text.prompt {
        let said = omp::typed(&text.text);
        let said = attached::mentioned(&said);
        let (said, _) = attached::cut(&said, true);
        return message.role == Role::User && same(said, &message.text);
    }
    message.role == Role::Agent && same(&text.text, &message.text)
}

/// The message that shows `text`, which began at `at` or just now.
fn message(seq: u64, text: &Text, at: Option<i64>) -> ChatMessage {
    let typed = omp::typed(&text.text);
    let told = attached::mentioned(&typed);
    let (said, paths) = match text.prompt {
        true => attached::cut(&told, true),
        false => (text.text.trim_end(), Vec::new()),
    };
    ChatMessage {
        seq,
        at: at.unwrap_or_else(now),
        role: if text.prompt { Role::User } else { Role::Agent },
        text: shorten(said, MAX_TEXT),
        done: text.prompt,
        failed: false,
        step: None,
        files: paths.into_iter().map(attached::file).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::messages::{Event, put, stopped};

    /// A conversation as a device keeps it.
    #[derive(Default)]
    struct Talk {
        transcript: Transcript,
        live: Live,
        device: Vec<ChatMessage>,
        /// Every text the device ever showed last.
        seen: Vec<String>,
        /// How often it had to forget everything.
        cleared: usize,
        keys: u32,
    }

    impl Talk {
        fn hears(&mut self, message: ChatMessage) {
            match self.device.iter_mut().find(|m| m.seq == message.seq) {
                Some(known) => *known = message,
                None => self.device.push(message),
            }
        }

        fn shows(&mut self) -> Vec<(&str, bool)> {
            let shows = self.live.show(&self.transcript);
            if shows.gone {
                self.cleared += 1;
                self.device = self.transcript.last(100);
            }
            for message in shows.messages {
                self.hears(message);
            }
            let last = self.device.last().map(|m| m.text.clone());
            self.seen.extend(last);
            self.device.iter().map(|m| (&*m.text, m.done)).collect()
        }

        fn says(&mut self, role: Role, text: &str) {
            self.keys += 1;
            let event = put(self.keys.to_string(), 1, role, text.to_owned());
            self.event(event);
        }

        fn event(&mut self, event: Event) {
            use crate::transcript::messages::Change;
            if let Some(Change::Message(message)) = self.transcript.apply(event) {
                self.live.passed(std::slice::from_ref(&message));
                self.hears(message);
            }
        }

        fn writes(&mut self, texts: &[(u64, &str, bool)], goes_on: bool) {
            let texts = texts.iter().map(|&(id, text, over)| Text {
                id,
                text: text.trim_start_matches("> ").into(),
                over,
                prompt: text.starts_with("> "),
            });
            self.live.write(texts.collect(), goes_on);
        }
    }

    #[test]
    fn an_answer_grows_and_is_replaced_in_its_place() {
        let mut talk = Talk::default();
        // Nothing is shown before the prompt it answers.
        talk.writes(&[(1, "Here", false)], true);
        assert_eq!(talk.shows(), []);
        talk.says(Role::User, "go");
        assert_eq!(talk.shows(), [("go", true), ("Here", false)]);
        talk.writes(&[(1, "Here is what I found", false)], true);
        assert_eq!(talk.shows()[1], ("Here is what I found", false));
        let seq = talk.device[1].seq;
        talk.says(Role::Agent, "Here is **what** I found.");
        assert_eq!(
            talk.shows(),
            [("go", true), ("Here is **what** I found.", true)]
        );
        assert_eq!(talk.device[1].seq, seq);
        // What the screen still shows of it is not shown again.
        talk.writes(&[(1, "Here is what I found.", true)], true);
        assert_eq!(talk.shows().len(), 2);
        talk.writes(&[], false);
        assert_eq!(talk.shows().len(), 2);
        assert_eq!(talk.cleared, 0);
    }

    #[test]
    fn texts_between_steps_come_one_after_the_other() {
        let mut talk = Talk::default();
        talk.says(Role::User, "go");
        talk.writes(&[(1, "First I look.", true)], true);
        talk.shows();
        // The next one begins before the transcript has the first.
        let both = [(1, "First I look.", true), (2, "Then", false)];
        talk.writes(&both, true);
        assert_eq!(talk.shows(), [("go", true), ("First I look.", false)]);
        talk.says(Role::Agent, "First I look.");
        talk.says(Role::Action, "Bash: ls");
        let shown = talk.shows();
        assert_eq!(shown[1..3], [("First I look.", true), ("Bash: ls", true)]);
        assert_eq!(shown[3], ("Then", false));
        // A prompt that was sent meanwhile stands above it.
        talk.says(Role::User, "and more");
        assert_eq!(talk.shows()[3..], [("and more", true), ("Then", false)]);
        assert_eq!(talk.cleared, 0);
    }

    #[test]
    fn a_prompt_that_is_written_down_late_stands_above_its_answer() {
        let mut talk = Talk::default();
        talk.writes(&[(1, "> go", true)], true);
        assert_eq!(talk.shows(), [("go", true)]);
        let turn = [(1, "> go", true), (2, "Here", false)];
        talk.writes(&turn, true);
        assert_eq!(talk.shows(), [("go", true), ("Here", false)]);
        talk.says(Role::User, "go");
        assert_eq!(talk.shows(), [("go", true), ("Here", false)]);
        talk.says(Role::Agent, "Here it is");
        assert_eq!(talk.shows(), [("go", true), ("Here it is", true)]);
        // The next turn's is there before it answers.
        talk.says(Role::User, "more");
        let turn = [(3, "> more", true), (4, "Now", false)];
        talk.writes(&turn, true);
        assert_eq!(talk.shows()[2..], [("more", true), ("Now", false)]);
        assert_eq!(talk.cleared, 0);
    }

    #[test]
    fn a_text_that_was_none_is_let_go() {
        let mut talk = Talk::default();
        talk.says(Role::User, "go");
        talk.writes(&[(1, "Half a drawing", true), (2, "Then", false)], true);
        assert_eq!(talk.shows()[1], ("Half a drawing", false));
        talk.shows();
        std::thread::sleep(DOUBTED);
        assert_eq!(talk.shows()[1], ("Then", false));
        assert_eq!((talk.device.len(), talk.cleared), (2, 0));
    }

    #[test]
    fn who_looks_later_sees_nothing_twice() {
        let mut talk = Talk::default();
        for (role, text) in [
            (Role::User, "go"),
            (Role::Agent, "First I look."),
            (Role::User, "and more"),
        ] {
            talk.says(role, text);
        }
        let turn = [(1, "> go", true), (2, "First I look.", true)];
        let more = [(3, "> and more", true), (4, "Then", false)];
        talk.writes(&[turn, more].concat(), true);
        assert_eq!(talk.shows()[2..], [("and more", true), ("Then", false)]);
    }

    #[test]
    fn a_turn_that_is_stopped_leaves_nothing_of_it() {
        let mut talk = Talk::default();
        talk.says(Role::User, "go");
        talk.writes(&[(1, "Half", false)], true);
        talk.shows();
        talk.event(stopped("s".to_owned(), 2));
        assert_eq!(talk.shows(), [("go", true), ("Stopped.", true)]);
        // Its screen shows it a little longer.
        talk.writes(&[(1, "Half", true)], true);
        assert_eq!(talk.shows().len(), 2);
        assert_eq!(talk.cleared, 0);

        // One whose end nobody wrote down.
        talk.says(Role::User, "again");
        talk.writes(&[(2, "Other", false)], true);
        assert_eq!(talk.shows().last(), Some(&("Other", false)));
        talk.writes(&[(2, "Other", false)], false);
        assert_eq!(talk.shows().last(), Some(&("again", true)));
        assert_eq!(talk.cleared, 1);
    }
}
