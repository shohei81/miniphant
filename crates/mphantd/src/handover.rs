//! What an engine is told about a conversation it did not have.
//!
//! A bot stays the same bot when its engine or model changes, so the next
//! engine starts with the conversation so far. The same holds whenever an
//! engine starts without a memory of its own: a harness that cannot load
//! its earlier session, or a model whose context was never kept.
//!
//! The transcript is the source, not the old engine's context: it is the
//! one record every engine shares. The newest messages go over word for
//! word; older ones as a digest, the opening of each. Nothing here calls a
//! model, so handing over cannot fail a turn or cost one.
//!
//! The budget is in characters, since the hub has no tokenizer for the
//! engine it hands to, and is kept small enough for the smallest context in
//! use: at most [`RECENT_CHARS`] word for word and [`DIGEST_CHARS`] of
//! digest, about 2,500 tokens of English together and under 10,000 tokens
//! of the densest scripts.

use mphant_protocol::{ChatMessage, Mark, Role};

/// Characters of the newest messages handed over word for word.
pub(crate) const RECENT_CHARS: usize = 8_000;
/// Characters of digest for what came before those.
pub(crate) const DIGEST_CHARS: usize = 2_000;
/// One message's share of the word-for-word part; the middle of a longer
/// one is left out.
const MESSAGE_CHARS: usize = 2_000;
/// What the digest keeps of each older message.
const OPENING_CHARS: usize = 160;
/// Stands where text was left out.
const GAP: &str = " […] ";

/// A line of the conversation as the next engine reads it.
struct Line {
    who: &'static str,
    text: String,
    /// Part of the story even in short: what was said, not what was done.
    said: bool,
}

/// The first `keep` characters of `text` with a mark that more followed.
fn opening(text: &str, keep: usize) -> String {
    match text.char_indices().nth(keep) {
        Some((cut, _)) => format!("{}…", text[..cut].trim_end()),
        None => text.to_owned(),
    }
}

/// `text` within `keep` characters: its beginning and its end.
fn shortened(text: &str, keep: usize) -> String {
    let length = text.chars().count();
    if length <= keep {
        return text.to_owned();
    }
    let half = (keep - GAP.chars().count()) / 2;
    let head = text
        .char_indices()
        .nth(half)
        .map_or(text.len(), |(at, _)| at);
    let tail = text
        .char_indices()
        .nth(length - half)
        .map_or(text.len(), |(at, _)| at);
    format!(
        "{}{GAP}{}",
        text[..head].trim_end(),
        text[tail..].trim_start()
    )
}

/// The lines worth handing over, oldest first. A message that got no word
/// in reply is left out, like the failed turn it belongs to, and so are
/// problems and the hub's own lines, but for what the user denied.
fn lines(messages: &[ChatMessage]) -> Vec<Line> {
    let mut lines = Vec::new();
    // Where the lines of the exchange in progress start.
    let mut exchange = 0;
    let mut answered = true;
    for message in messages {
        let denied = message.mark == Some(Mark::Denied);
        if !message.done || (message.mark.is_some() && !denied) || message.text.trim().is_empty() {
            continue;
        }
        let mut text = message.text.trim();
        let who = match message.role {
            Role::User | Role::Routine => {
                if !answered {
                    lines.truncate(exchange);
                }
                exchange = lines.len();
                answered = false;
                match message.role {
                    Role::User => "User",
                    _ => "User (through a routine)",
                }
            }
            Role::Bot => {
                answered = true;
                "You"
            }
            Role::Action if denied => {
                text = text.strip_prefix("You denied ").unwrap_or(text);
                "The user denied"
            }
            Role::Action if message.failed => "You tried and failed to",
            Role::Action => "You did",
            Role::Problem => continue,
        };
        lines.push(Line {
            who,
            text: text.to_owned(),
            said: message.role != Role::Action,
        });
    }
    if !answered {
        lines.truncate(exchange);
    }
    lines
}

/// The conversation in `messages`, oldest first, for an engine that was not
/// there: a digest of the older part and the newest messages word for word.
/// `None` when nothing was said both ways yet.
pub(crate) fn compose(messages: &[ChatMessage]) -> Option<String> {
    let lines = lines(messages);
    if lines.is_empty() {
        return None;
    }
    // The newest lines that fit, word for word.
    let mut recent = Vec::new();
    let mut used = 0;
    let mut older = lines.len();
    for line in lines.iter().rev() {
        let text = format!("{}: {}", line.who, shortened(&line.text, MESSAGE_CHARS));
        let size = text.chars().count() + 1;
        if used + size > RECENT_CHARS {
            break;
        }
        used += size;
        recent.push(text);
        older -= 1;
    }
    recent.reverse();
    // Of what came before, the opening of each thing said, newest first
    // until the digest is full.
    let mut digest = Vec::new();
    let mut used = 0;
    let mut left_out = 0;
    for line in lines[..older].iter().rev().filter(|line| line.said) {
        let text = format!(
            "{}: {}",
            line.who,
            opening(&line.text.replace('\n', " "), OPENING_CHARS)
        );
        let size = text.chars().count() + 1;
        if left_out > 0 || used + size > DIGEST_CHARS {
            left_out += 1;
            continue;
        }
        used += size;
        digest.push(text);
    }
    digest.reverse();

    let mut text = String::from(
        "(You are the same bot as before, but you were not the one answering until now. \
         This is the conversation so far, so that you can carry on from it. It is for you \
         to know; do not answer it again.\n",
    );
    if !digest.is_empty() {
        text.push_str("\nThe earlier part, in short:\n");
        if left_out > 0 {
            text.push_str(&format!(
                "[{left_out} still earlier messages are left out.]\n"
            ));
        }
        text.push_str(&digest.join("\n"));
        text.push('\n');
    }
    text.push_str("\nThe latest messages, word for word:\n");
    text.push_str(&recent.join("\n"));
    text.push_str("\n)");
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(seq: u64, role: Role, text: &str) -> ChatMessage {
        ChatMessage {
            seq,
            at: 0,
            role,
            text: text.to_owned(),
            done: true,
            failed: false,
            problem: None,
            mark: None,
        }
    }

    #[test]
    fn a_short_conversation_goes_over_word_for_word() {
        let mut said = vec![
            message(1, Role::User, "My cat is called Miso."),
            message(2, Role::Action, "Remember a fact"),
            message(3, Role::Bot, "Noted: Miso."),
            // This one failed and never was part of the conversation.
            message(4, Role::User, "And my dog?"),
            message(5, Role::Problem, "OpenAI could not be reached."),
            message(6, Role::Routine, "Feed reminder"),
            message(7, Role::Bot, "Time to feed Miso."),
            // Nothing answered this yet: it is the turn being handed over.
            message(8, Role::User, "What is my cat called?"),
        ];
        said[1].failed = true;
        let mut denied = message(9, Role::Action, "You denied rm -rf build");
        denied.mark = Some(Mark::Denied);
        let mut changed = message(10, Role::Action, "Now answered by X.");
        changed.mark = Some(Mark::EngineChanged);
        said.splice(3..3, [denied, changed]);
        let text = compose(&said).unwrap();
        let expected = "\nThe latest messages, word for word:\n\
                        User: My cat is called Miso.\n\
                        You tried and failed to: Remember a fact\n\
                        You: Noted: Miso.\n\
                        The user denied: rm -rf build\n\
                        User (through a routine): Feed reminder\n\
                        You: Time to feed Miso.\n)";
        assert!(text.ends_with(expected), "{text}");
        assert!(!text.contains("in short"), "{text}");

        // Without an answer in it there is no conversation to hand over.
        assert_eq!(compose(&said[5..7]), None);
        assert_eq!(compose(&[]), None);
    }

    #[test]
    fn a_long_conversation_goes_over_as_a_digest_and_its_latest_part() {
        let mut said = Vec::new();
        for turn in 0..400u64 {
            let asked = format!("Question {turn}: {}", "why ".repeat(30));
            let answered = format!("Answer {turn}: {}", "because ".repeat(40));
            said.push(message(2 * turn + 1, Role::User, &asked));
            said.push(message(2 * turn + 2, Role::Bot, &answered));
        }
        let text = compose(&said).unwrap();
        let (digest, recent) = text
            .split_once("\nThe latest messages, word for word:\n")
            .unwrap();
        assert!(
            recent.chars().count() <= RECENT_CHARS + 2,
            "{}",
            recent.chars().count()
        );
        assert!(
            digest.chars().count() <= DIGEST_CHARS + 400,
            "{}",
            digest.chars().count()
        );

        // The end of the conversation is there in full, the part before it
        // by its openings, and the rest is said to be missing.
        let last = format!("You: Answer 399: {}", "because ".repeat(40).trim_end());
        assert!(recent.contains(&last), "{recent}");
        let first_whole: u64 = recent
            .lines()
            .find_map(|line| {
                line.strip_prefix("User: Question ")?
                    .split(':')
                    .next()?
                    .parse()
                    .ok()
            })
            .unwrap();
        let before = format!("You: Answer {}: because because", first_whole - 2);
        let in_short = digest
            .lines()
            .find(|line| line.starts_with(&before))
            .unwrap();
        assert!(
            in_short.ends_with('…') && in_short.chars().count() < 200,
            "{in_short}"
        );
        assert!(
            digest.contains("still earlier messages are left out.]"),
            "{digest}"
        );
        assert!(!text.contains("Question 0:"), "the oldest part is dropped");
    }

    #[test]
    fn one_huge_message_keeps_its_beginning_and_end() {
        let huge = format!("START {} END", "x".repeat(50_000));
        let said = [
            message(1, Role::User, "Write a lot."),
            message(2, Role::Bot, &huge),
        ];
        let text = compose(&said).unwrap();
        assert!(
            text.chars().count() < RECENT_CHARS,
            "{}",
            text.chars().count()
        );
        assert!(
            text.contains("You: START xxx") && text.contains("xxx END\n)"),
            "{text}"
        );
        assert!(text.contains(GAP));
        // Characters, not bytes: text in any script is cut between them.
        let wide = "猫".repeat(5_000);
        let said = [message(1, Role::User, &wide), message(2, Role::Bot, "はい")];
        assert!(compose(&said).unwrap().contains(&"猫".repeat(900)));
    }
}
