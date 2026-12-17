//! The scripted programs a test hub talks to: MCP servers, ACP harnesses, a
//! Chromium, model providers, an Agents API and vendors' services. They are
//! built into the test binary itself, so no test needs another language:
//! started as `<test binary> mph-fake <role> <arguments…>`, the binary runs
//! the role before the test harness starts, and exits when it is done.
//!
//! The roles, each described in its own module:
//!
//! | role          | stands in for                                     |
//! |---------------|---------------------------------------------------|
//! | `app`         | an MCP app with six mail tools ([`mcp`])          |
//! | `app-pair`    | an MCP app that reads and sends ([`mcp`])         |
//! | `app-sender`  | an MCP app whose one tool sends ([`mcp`])         |
//! | `playwright`  | Playwright MCP ([`mcp`])                          |
//! | `agent`       | a harness speaking ACP ([`acp`])                  |
//! | `harness`     | a harness that uses the bot's tools ([`acp`])     |
//! | `chrome`      | Chromium on its debugging pipe ([`chrome`])       |
//! | `provider`    | a chat completions provider ([`models`])          |
//! | `shopper`     | a text-only model that shops ([`models`])         |
//! | `agents`      | OpenAI's Agents API ([`agents`])                  |
//! | `service`     | a connector's vendor's MCP server ([`service`])   |
//! | `tasks`       | a service with its own sign-in ([`service`])      |

#![allow(dead_code)]

mod acp;
mod agents;
mod chrome;
mod http;
mod json;
mod mcp;
mod models;
mod service;

use std::path::{Path, PathBuf};

/// The first argument that makes the test binary a stand-in.
const MARK: &str = "mph-fake";

/// Runs before `main`: a test binary started as a stand-in never reaches
/// the test harness.
#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(
    target_vendor = "apple",
    unsafe(link_section = "__DATA,__mod_init_func")
)]
static RUN_AS_FAKE: extern "C" fn() = run_as_fake;

extern "C" fn run_as_fake() {
    let mut args = std::env::args();
    if args.nth(1).as_deref() != Some(MARK) {
        return;
    }
    let role = args.next().unwrap_or_default();
    let args: Vec<String> = args.collect();
    // As a script would: a peer gone is an error to handle, not a signal.
    unsafe extern "C" {
        fn signal(signum: i32, handler: usize) -> usize;
    }
    const SIGPIPE: i32 = 13;
    const SIG_IGN: usize = 1;
    unsafe { signal(SIGPIPE, SIG_IGN) };
    let ran = std::panic::catch_unwind(|| run(&role, &args));
    std::process::exit(if ran.is_ok() { 0 } else { 1 });
}

fn run(role: &str, args: &[String]) {
    match role {
        "app" => mcp::app(args),
        "app-pair" => mcp::app_pair(args),
        "app-sender" => mcp::app_sender(),
        "playwright" => mcp::playwright(args),
        "agent" => acp::agent(args),
        "harness" => acp::harness(args),
        "chrome" => chrome::chrome(args),
        "provider" => models::provider(args),
        "shopper" => models::shopper(args),
        "agents" => agents::agents(args),
        "service" => service::service(args),
        "tasks" => service::tasks(args),
        other => panic!("no stand-in {other:?}"),
    }
}

/// The test binary, which every stand-in is.
pub fn exe() -> PathBuf {
    std::env::current_exe().unwrap()
}

/// The command that starts the stand-in `role` with `args`.
pub fn command<S: AsRef<str>>(role: &str, args: &[S]) -> Vec<String> {
    let mut command = vec![exe().display().to_string(), MARK.into(), role.into()];
    command.extend(args.iter().map(|arg| arg.as_ref().to_owned()));
    command
}

/// [`command`] as a TOML array.
pub fn toml_command<S: AsRef<str>>(role: &str, args: &[S]) -> String {
    let items: Vec<String> = command(role, args)
        .iter()
        .map(|item| format!("{item:?}"))
        .collect();
    format!("[{}]", items.join(", "))
}

/// Writes an executable at `path` that starts the stand-in `role` with
/// `args` and then its own arguments, for what is started by its path
/// alone, such as the browser.
pub fn install(path: &Path, role: &str, args: &[&str]) {
    use std::os::unix::fs::PermissionsExt;
    let quoted: Vec<String> = command(role, args)
        .iter()
        .map(|item| format!("'{}'", item.replace('\'', r"'\''")))
        .collect();
    std::fs::write(
        path,
        format!("#!/bin/sh\nexec {} \"$@\"\n", quoted.join(" ")),
    )
    .unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// [`install`]s the scripted Chromium at `home/fake-chrome`; it logs to
/// `home/chrome.log` and looks for its switches beside it.
pub fn install_chrome(home: &Path) {
    install(
        &home.join("fake-chrome"),
        "chrome",
        &[&home.display().to_string()],
    );
}
