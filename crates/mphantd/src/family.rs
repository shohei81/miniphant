//! Child processes that take what they started with them. A harness or an
//! app server is often a launcher such as `npx` whose real work happens in
//! a grandchild, which killing the launcher alone would leave running.

use std::io;

use tokio::process::{Child, Command};

/// A child in a process group of its own. Dropping it kills the group.
pub(crate) struct Family {
    pub(crate) child: Child,
    group: Option<i32>,
}

impl Family {
    pub(crate) fn spawn(command: &mut Command) -> io::Result<Self> {
        let child = command.process_group(0).kill_on_drop(true).spawn()?;
        // The group is named after its first process.
        let group = child.id().and_then(|pid| i32::try_from(pid).ok());
        Ok(Self { child, group })
    }
}

impl Drop for Family {
    fn drop(&mut self) {
        if let Some(group) = self.group {
            // SAFETY: `killpg` only takes two integers. The group was made
            // for this child, so nothing else is in it.
            unsafe { libc::killpg(group, libc::SIGKILL) };
        }
    }
}
