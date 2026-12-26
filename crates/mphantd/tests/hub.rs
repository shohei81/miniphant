//! End-to-end tests: the real `mphd` on a loopback port, the real client
//! core, and terminals running a shell and a stand-in for a coding agent.

mod common;

#[path = "hub/pairing.rs"]
mod pairing;
#[path = "hub/sessions.rs"]
mod sessions;
