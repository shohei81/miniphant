//! `mph hook claude`, run inside the user's agent: whatever it is given and
//! wherever it runs, it succeeds and prints nothing.

mod common;

use std::io::Write;
use std::process::Stdio;

use common::Home;

#[test]
fn a_hook_never_fails_or_prints() {
    let home = Home::new("hook", "quiet");
    let socket = home.0.join("no.sock");
    let good = r#"{"session_id":"0f3c","hook_event_name":"SessionStart","source":"clear"}"#;
    for (input, terminal) in [
        (good, None),
        (good, Some("3")),
        (good, Some("three")),
        ("", Some("3")),
        ("{\"session_id\":", Some("3")),
        ("{\"session_id\":7}", Some("3")),
    ] {
        let mut mph = home.command(&["hook", "claude"]);
        mph.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(terminal) = terminal {
            mph.env("MPHANT_SESSION", terminal)
                .env("MPHANT_TERMINAL_SOCKET", &socket);
        }
        let mut child = mph.spawn().unwrap();
        // It need not read what it has no use for.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{input}: {out:?}");
        assert!(
            out.stdout.is_empty() && out.stderr.is_empty(),
            "{input}: {out:?}"
        );
    }
}
