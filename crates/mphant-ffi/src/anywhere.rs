//! The way to use this computer from anywhere, for the desktop app.

use mphant_desk::anywhere::{self as desk, Anywhere, AnywhereFacts, AnywhereHelp, AnywhereStep};

/// What the app knows of it.
#[uniffi::remote(Record)]
pub struct AnywhereFacts {
    pub mac: bool,
    /// Tailscale is on this computer.
    pub installed: bool,
    /// It is on, and gave this computer its address.
    pub on: bool,
    /// A phone or tablet is paired.
    pub phone: bool,
    /// The one that came over Tailscale last.
    pub came: Option<String>,
}

#[uniffi::remote(Record)]
pub struct Anywhere {
    /// Whether this computer is reached from anywhere, in a few words.
    pub state: String,
    /// What the steps are for, and what Tailscale is.
    pub about: String,
    pub steps: Vec<AnywhereStep>,
}

#[uniffi::remote(Record)]
pub struct AnywhereStep {
    pub done: bool,
    pub title: String,
    pub detail: String,
    /// What helps with it; none when it is done, or an earlier one comes first.
    pub help: Option<AnywhereHelp>,
}

#[uniffi::remote(Enum)]
pub enum AnywhereHelp {
    Install,
    SignIn,
    AddPhone,
    /// Shows [`tailscale_page`] as a code.
    Code,
}

/// The guide as far as it is done.
#[uniffi::export]
pub fn anywhere(facts: AnywhereFacts, japanese: bool) -> Anywhere {
    desk::anywhere(&facts, japanese)
}

/// What the button of a step says.
#[uniffi::export]
pub fn anywhere_button(help: AnywhereHelp, japanese: bool) -> String {
    help.title(true, japanese)
}

/// Under the code that lets a device in: from where it reaches the machine,
/// which is this computer unless it is named.
#[uniffi::export]
pub fn invited_from(on_tailscale: bool, elsewhere: Option<String>, japanese: bool) -> String {
    desk::invited_from(on_tailscale, elsewhere.as_deref(), japanese)
}

/// The side of the white tile a code `modules` wide stands on: `most`, or less
/// where there is no `room` for that. `scale` is how many pixels a point has.
#[uniffi::export]
pub fn code_tile(most: f64, room: f64, modules: u32, scale: f64) -> f64 {
    mphant_desk::code::code_tile(most, room, modules, scale)
}

/// The side of one module on a tile, in pixels of the screen.
#[uniffi::export]
pub fn code_module(tile: f64, modules: u32, scale: f64) -> u32 {
    mphant_desk::code::code_module(tile, modules, scale)
}

/// Where a phone gets Tailscale.
#[uniffi::export]
pub fn tailscale_page() -> String {
    desk::TAILSCALE.into()
}

/// Where a phone gets Miniphant.
#[uniffi::export]
pub fn app_page(japanese: bool) -> String {
    desk::app_page(japanese).into()
}
