//! Wire types shared by the Miniphant hub (`mphantd`) and its clients.
//!
//! Messages are JSON text frames over WebSocket.

use serde::{Deserialize, Serialize};

/// Default address the hub listens on and clients connect to.
pub const DEFAULT_ADDR: &str = "127.0.0.1:4747";

/// One agent terminal on a machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// Stable for the lifetime of the terminal, unlike `pane_id`.
    pub id: String,
    /// herdr pane address, used to attach or send input.
    pub pane_id: String,
    pub workspace: String,
    /// Harness name as detected by herdr, e.g. `claude` or `codex`.
    pub agent: String,
    /// herdr agent status, e.g. `working`, `blocked`, `idle`.
    pub status: String,
    pub title: Option<String>,
    pub cwd: Option<String>,
}

/// Sent by the hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// The full session list of the hub's machine, ordered by workspace.
    /// Sent on connect and again whenever it changes.
    Sessions {
        machine: String,
        sessions: Vec<Session>,
    },
}
