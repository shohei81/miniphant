//! End-to-end tests: a real hub on a loopback port, a real client, and a
//! scripted stand-in for herdr.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use mphant_client::{
    Client, Connection, Error, ImportChoices, Imported, KeepAlive, Machine, Notice, Observer,
    Status, TransferError,
};
use mphant_protocol::{
    Approval, Bot, ChatMessage, Command, Connector, ConnectorState, Fix, MAX_ARCHIVE_BYTES,
    MAX_NOTES_BYTES, Mark, PairingCode, PairingLink, Problem, ProblemKind, Refusal, Role, Routine,
    ServerMessage, Session,
};
use mphantd::transcript::Roots;
use mphantd::vault::{Backend, Vault};
use mphantd::{Config, devices};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, UnixListener};
use tokio::sync::{broadcast, mpsc};
use tokio::time::timeout;

mod fakes;
#[path = "common/hub.rs"]
mod support;
use support::*;

#[path = "hub/apps.rs"]
mod apps;
#[path = "hub/bots.rs"]
mod bots;
#[path = "hub/browser.rs"]
mod browser;
#[path = "hub/conformance.rs"]
mod conformance;
#[path = "hub/connector_setup.rs"]
mod connector_setup;
#[path = "hub/connectors.rs"]
mod connectors;
#[path = "hub/grok_bot.rs"]
mod grok_bot;
#[path = "hub/harness.rs"]
mod harness;
#[path = "hub/mcp_http.rs"]
mod mcp_http;
#[path = "hub/mcp_oauth.rs"]
mod mcp_oauth;
#[path = "hub/memory.rs"]
mod memory;
#[path = "hub/models.rs"]
mod models;
#[path = "hub/pairing.rs"]
mod pairing;
#[path = "hub/relay_mcp.rs"]
mod relay_mcp;
#[path = "hub/relay_oauth.rs"]
mod relay_oauth;
#[path = "hub/remote.rs"]
mod remote;
#[path = "hub/sessions.rs"]
mod sessions;
#[path = "hub/stand_ins.rs"]
mod stand_ins;
#[path = "hub/standin.rs"]
mod standin;
#[path = "hub/voice.rs"]
mod voice;
