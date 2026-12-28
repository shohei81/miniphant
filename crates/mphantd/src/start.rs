//! Starting the programs of others. An update may be writing one at that
//! moment, and Linux starts none that is open for writing: that is no sign of
//! one that is missing, so it is tried again for a while.

use std::io::{ErrorKind, Result};
use std::process::Output;
use std::thread;
use std::time::{Duration, Instant};

use tokio::process::{Child, Command};
use tokio::time::sleep;

const WRITTEN: Duration = Duration::from_secs(2);
const PAUSE: Duration = Duration::from_millis(20);

fn is_busy<T>(started: &Result<T>, since: Instant) -> bool {
    let busy = |e: &std::io::Error| e.kind() == ErrorKind::ExecutableFileBusy;
    started.as_ref().is_err_and(busy) && since.elapsed() < WRITTEN
}

pub(crate) async fn spawn(command: &mut Command) -> Result<Child> {
    let since = Instant::now();
    loop {
        let started = command.spawn();
        if !is_busy(&started, since) {
            return started;
        }
        sleep(PAUSE).await;
    }
}

/// What it prints, as far as `command` has that piped.
pub(crate) async fn output(command: &mut Command) -> Result<Output> {
    spawn(command).await?.wait_with_output().await
}

/// [`spawn`] for one who may be kept waiting.
pub(crate) fn spawn_now(command: &mut std::process::Command) -> Result<std::process::Child> {
    let since = Instant::now();
    loop {
        let started = command.spawn();
        if !is_busy(&started, since) {
            return started;
        }
        thread::sleep(PAUSE);
    }
}
