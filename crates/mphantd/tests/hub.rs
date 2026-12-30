//! End-to-end tests: the real `mphd` on a loopback port, the real client
//! core, and terminals running a shell and a stand-in for a coding agent.

mod common;

#[path = "hub/awake.rs"]
mod awake;
#[path = "hub/diagnostics.rs"]
mod diagnostics;
#[path = "hub/mentions.rs"]
mod mentions;
#[path = "hub/pages.rs"]
mod pages;
#[path = "hub/pairing.rs"]
mod pairing;
#[path = "hub/prompts.rs"]
mod prompts;
#[path = "hub/returns.rs"]
mod returns;
#[path = "hub/sessions.rs"]
mod sessions;
#[path = "hub/subagents.rs"]
mod subagents;
#[path = "hub/worktrees.rs"]
mod worktrees;
