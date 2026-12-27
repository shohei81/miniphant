//! The size of a terminal, for every app.

use mphant_term::Size;

/// How many characters fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ScreenSize {
    pub cols: u16,
    pub rows: u16,
}

/// The size to give an agent's terminal that nobody sees, behind its
/// conversation: the one it `has`, unless that is too small for what the hub
/// reads there. None for one that is still to start.
#[uniffi::export]
pub fn unseen_size(has: Option<ScreenSize>) -> ScreenSize {
    let has = has.map(|ScreenSize { cols, rows }| Size { cols, rows });
    let Size { cols, rows } = Size::unseen(has);
    ScreenSize { cols, rows }
}
