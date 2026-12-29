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
pub use link::{Held, Host, HostEvent, Incompatible, Open, Running, report, running, socket, stop};
#[cfg(feature = "host")]
pub use pty::runs;

/// How many cells a terminal has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "host", derive(serde::Serialize, serde::Deserialize))]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

impl Size {
    /// The size of an agent's terminal that nobody sees, behind its
    /// conversation: the one it has, unless the agent has too little room in
    /// that to draw what the hub reads.
    pub fn unseen(has: Option<Self>) -> Self {
        const LARGE: Size = Size {
            cols: 100,
            rows: 40,
        };
        match has {
            Some(has) if has.cols >= 80 && has.rows >= 24 => has,
            Some(has) => Self {
                cols: has.cols.max(LARGE.cols),
                rows: has.rows.max(LARGE.rows),
            },
            None => LARGE,
        }
    }
}
