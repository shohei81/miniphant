//! The machine that lives in the app, to try it without a computer.

use mphant_client::demo;

use crate::words::is_japanese;

/// What to keep for the demo as a login: [`crate::Hub::connect`] and everything
/// else takes it as that of any machine. It needs no network. It speaks the
/// language of [`crate::words::speak`] at the time it is connected to, and each
/// connection begins its story anew.
#[uniffi::export]
pub fn demo_login() -> String {
    demo::login(is_japanese()).to_string()
}

/// What the demo is called, until it says so itself.
#[uniffi::export]
pub fn demo_name() -> String {
    demo::name(is_japanese())
}

/// Whether this is the login of the demo.
#[uniffi::export]
pub fn login_is_demo(login: String) -> bool {
    login.parse().is_ok_and(|login| demo::is_demo(&login))
}
