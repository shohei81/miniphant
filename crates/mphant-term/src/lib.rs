//! Terminals, apart from any app: what one shows ([`Screen`]), what the keys
//! of a keyboard send it ([`keys`]), and, with the feature `host`, the small
//! process that keeps the programs running ([`host`]) while the hub that uses
//! them ([`Host`]) comes and goes.

pub mod keys;
mod query;
mod redraw;
mod scan;
mod screen;
#[cfg(test)]
mod tests;
mod vt;

#[cfg(feature = "host")]
pub mod host;
#[cfg(feature = "host")]
mod link;
#[cfg(feature = "host")]
mod place;
#[cfg(feature = "host")]
mod pty;
#[cfg(feature = "host")]
mod wire;

pub use screen::{Color, Cursor, CursorShape, Fed, Modes, Mouse, Run, Screen};

#[cfg(feature = "host")]
pub use link::{Held, Host, HostEvent, Incompatible, Open, Running, report, running, stop};
#[cfg(feature = "host")]
pub use pty::runs;

/// How many cells a terminal has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "host", derive(serde::Serialize, serde::Deserialize))]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}
