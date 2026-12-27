//! A session's terminal for libghostty, whose surfaces can only run a
//! command: see `mphant_client::surface`.

use std::sync::Arc;

use mphant_client::Refusal;
use mphant_client::surface::{Surface, SurfaceSink};
use mphant_protocol::TerminalState;

use crate::hub::{Hub, HubError};
use crate::{RUNTIME, words};

/// Implemented by the app for one terminal, passed to
/// [`Hub::terminal_pipe`]. Called in order, on a background thread.
#[uniffi::export(with_foreign)]
pub trait TerminalPipeListener: Send + Sync {
    fn state(&self, state: TerminalState);
    /// The session ended, or `reason` says why it is not shown. The last
    /// call; the command ends too.
    fn detached(&self, reason: Option<String>);
}

struct Listener(Arc<dyn TerminalPipeListener>);

impl SurfaceSink for Listener {
    fn state(&self, state: TerminalState) {
        self.0.state(state);
    }

    fn detached(&self, reason: Option<Refusal>) {
        self.0
            .detached(reason.map(|refusal| words::refusal(&refusal)));
    }
}

/// A session's terminal at the end of a private socket. Give the surface
/// `mph attach --pipe <path>` to run. The bytes go over the app's own
/// connection to the hub; after a lost one the terminal is shown again by
/// itself. When the command goes away, another can take its place. Release
/// it to stop showing the terminal; the session goes on.
#[derive(uniffi::Object)]
pub struct TerminalPipe(Surface);

#[uniffi::export]
impl TerminalPipe {
    pub fn path(&self) -> String {
        self.0.path().display().to_string()
    }

    /// The terminal's state as last heard; none before that.
    pub fn state(&self) -> Option<TerminalState> {
        self.0.state()
    }

    /// Gives the terminal this size, whichever device had its own. While
    /// another device has it, the surface's own size changes stay here, so
    /// that the app can make the surface as large as the other's.
    pub fn claim(&self, cols: u16, rows: u16) {
        self.0.claim(cols, rows);
    }

    /// Whether the terminal takes the surface's size: it is on show. Else it
    /// is behind its conversation, and has the size it had or is given with
    /// [`claim`](Self::claim).
    pub fn set_follows(&self, follows: bool) {
        self.0.set_follows(follows);
    }

    /// The app shows terminals light on dark now, or no longer.
    pub fn set_dark(&self, dark: bool) {
        self.0.set_dark(dark);
    }
}

#[uniffi::export]
impl Hub {
    /// Serves the session's terminal to a command this app runs. `dark`:
    /// the app shows terminals light on dark. `follows`: see
    /// [`TerminalPipe::set_follows`].
    pub fn terminal_pipe(
        &self,
        session: String,
        dark: bool,
        follows: bool,
        listener: Arc<dyn TerminalPipeListener>,
    ) -> Result<Arc<TerminalPipe>, HubError> {
        let _runtime = RUNTIME.enter();
        Surface::open(
            &self.client,
            session,
            dark,
            follows,
            Arc::new(Listener(listener)),
        )
        .map(|surface| Arc::new(TerminalPipe(surface)))
        .map_err(|e| HubError::Closed {
            message: e.to_string(),
        })
    }
}
