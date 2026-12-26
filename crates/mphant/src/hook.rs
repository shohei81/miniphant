//! `mph hook <harness>`: what a harness runs when one of its conversations
//! starts, so that the hub knows which one its session shows, and while it
//! writes an answer, so that devices can show that. It is run inside the
//! user's agent, which would show whatever it printed and may take a failure
//! for a reason to stop: it does neither, whatever happens.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, IsTerminal, Read};
use std::path::Path;

use serde_json::{Value, json};

/// The most of a hook's input that is read, and of one line of it. An answer
/// comes in pieces.
const MAX_INPUT: u64 = 1 << 20;

/// The label the id of an agent's conversation is kept under. Claude Code was
/// the first to tell it.
const CONVERSATION: &str = "claude-session";
/// The label a piece of an answer is told with. The hub takes it off again.
const SAYS: &str = "says";

/// The terminal this runs in.
struct Terminal {
    socket: OsString,
    id: u64,
}

impl Terminal {
    /// None when there is none, or this is run by hand and nothing will come.
    fn here() -> Option<Self> {
        if std::io::stdin().is_terminal() {
            return None;
        }
        Some(Self {
            socket: std::env::var_os("MPHANT_TERMINAL_SOCKET")?,
            id: std::env::var("MPHANT_SESSION").ok()?.parse().ok()?,
        })
    }

    fn report(&self, key: &str, value: &str) -> Option<()> {
        mphant_term::report(Path::new(&self.socket), self.id, key, value).ok()
    }
}

/// Tells the terminal this runs in which conversation Claude Code shows, or
/// what it just wrote. `None` when there is nothing to tell or nobody to tell
/// it to.
pub fn claude() -> Option<()> {
    let terminal = Terminal::here()?;
    let mut input = Vec::new();
    let stdin = std::io::stdin().lock();
    stdin.take(MAX_INPUT).read_to_end(&mut input).ok()?;
    let input: Value = serde_json::from_slice(&input).ok()?;
    if input["hook_event_name"] == "MessageDisplay" {
        return terminal.report(SAYS, &piece(&input)?);
    }
    let id = input["session_id"].as_str().filter(|id| !id.is_empty())?;
    terminal.report(CONVERSATION, id)
}

/// The lines Claude Code just showed of a message, as the hub takes them.
fn piece(input: &Value) -> Option<String> {
    // What a subagent says is not said to the user.
    if input["agent_id"].is_string() {
        return None;
    }
    let piece = json!({
        "message": input["message_id"].as_str()?,
        "index": input["index"].as_u64()?,
        "text": input["delta"].as_str().unwrap_or_default(),
        "end": input["final"].as_bool().unwrap_or(false),
    });
    Some(piece.to_string())
}

/// Passes on pieces of answers, one on each line, for as long as they come,
/// and between them which conversation the agent shows now.
pub fn pieces() -> Option<()> {
    let terminal = Terminal::here()?;
    let mut input = BufReader::new(std::io::stdin().lock());
    loop {
        let mut line = String::new();
        let read = input.by_ref().take(MAX_INPUT).read_line(&mut line).ok()?;
        if read == 0 {
            return None;
        }
        let line = line.trim_end();
        match conversation(line) {
            Some(id) => terminal.report(CONVERSATION, &id),
            None => terminal.report(SAYS, line),
        };
    }
}

/// The id in a line that tells of a conversation, `{"session":"…"}`.
fn conversation(line: &str) -> Option<String> {
    if !line.starts_with("{\"session\":") {
        return None;
    }
    let line: Value = serde_json::from_str(line).ok()?;
    let id = line["session"].as_str().filter(|id| !id.is_empty())?;
    Some(id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_claude_code_shows_is_told_unless_a_subagent_said_it() {
        let mut shown = json!({
            "hook_event_name": "MessageDisplay",
            "session_id": "0f3c",
            "turn_id": "t",
            "message_id": "m",
            "index": 2,
            "final": false,
            "delta": "One line.\n",
        });
        let told: Value = serde_json::from_str(&piece(&shown).unwrap()).unwrap();
        let expected = json!({ "message": "m", "index": 2, "text": "One line.\n", "end": false });
        assert_eq!(told, expected);
        shown["agent_id"] = "a".into();
        assert_eq!(piece(&shown), None);
    }

    #[test]
    fn a_line_of_pis_tells_a_piece_or_its_conversation() {
        assert_eq!(conversation(r#"{"session":"a-1"}"#).as_deref(), Some("a-1"));
        let piece = r#"{"message":"m","index":0,"text":"{\"session\":\"b\"}"}"#;
        assert_eq!(conversation(piece), None);
        assert_eq!(conversation(r#"{"session":""}"#), None);
    }
}
