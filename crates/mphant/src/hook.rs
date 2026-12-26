//! `mph hook <harness>`: what a harness runs when one of its conversations
//! starts, so that the hub knows which one its session shows. It is run
//! inside the user's agent, which would show whatever it printed and may
//! take a failure for a reason to stop: it does neither, whatever happens.

use std::io::{IsTerminal, Read};
use std::path::Path;

use serde_json::Value;

/// The most of a hook's input that is read; Claude Code's is under a KiB.
const MAX_INPUT: u64 = 1 << 20;

/// The label a Claude Code conversation's id is kept under.
const CLAUDE_SESSION: &str = "claude-session";

/// Tells the terminal this runs in which conversation Claude Code shows.
/// `None` when there is nothing to tell or nobody to tell it to.
pub fn claude() -> Option<()> {
    let socket = std::env::var_os("MPHANT_TERMINAL_SOCKET")?;
    let terminal = std::env::var("MPHANT_SESSION").ok()?.parse().ok()?;
    let input = std::io::stdin();
    // Run by hand, nothing will come.
    if input.is_terminal() {
        return None;
    }
    let mut json = Vec::new();
    input.lock().take(MAX_INPUT).read_to_end(&mut json).ok()?;
    let conversation = conversation(&json)?;
    mphant_term::report(Path::new(&socket), terminal, CLAUDE_SESSION, &conversation).ok()
}

/// The conversation's id in what Claude Code gives a hook.
fn conversation(json: &[u8]) -> Option<String> {
    let input: Value = serde_json::from_slice(json).ok()?;
    let id = input["session_id"].as_str()?;
    (!id.is_empty()).then(|| id.to_owned())
}
