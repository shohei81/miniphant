//! What an app shows when something went wrong: a sentence in its language, made
//! in one place for all apps, that says what helps. Where no kind is known, a
//! phone shows what the hub said; the macOS app keeps that for `:messages`.

use std::sync::atomic::{AtomicBool, Ordering};

use mphant_client::{Error, Refusal};
use mphant_protocol::trouble::{Trouble, Why};

use crate::hub::HubError;

static JAPANESE: AtomicBool = AtomicBool::new(false);

/// The language of every sentence that says why something did not happen:
/// English, or Japanese. Say it as the app starts, and when it changes.
#[uniffi::export]
pub fn speak(japanese: bool) {
    JAPANESE.store(japanese, Ordering::Relaxed);
}

pub(crate) fn is_japanese() -> bool {
    JAPANESE.load(Ordering::Relaxed)
}

fn of(trouble: &Trouble, said: String) -> String {
    let japanese = is_japanese();
    #[cfg(feature = "desktop")]
    return mphant_desk::trouble::explain(trouble, &said, japanese);
    #[cfg(not(feature = "desktop"))]
    trouble.sentence(japanese).unwrap_or(said)
}

pub(crate) fn error(error: &Error) -> String {
    of(&error.trouble(), error.to_string())
}

pub(crate) fn failure(error: &HubError) -> String {
    let trouble = match error {
        HubError::Unreachable { .. } | HubError::Closed { .. } => Trouble::Away,
        HubError::Untrusted { .. } => Trouble::Untrusted,
        HubError::Rejected | HubError::InvalidLogin { .. } => Trouble::Rejected,
        HubError::Outdated => Trouble::Outdated,
        HubError::Protocol { .. } => Trouble::Other,
        HubError::Refused(refusal) => Trouble::Refused(refusal.why.clone()),
    };
    of(&trouble, error.said())
}

pub(crate) fn refusal(refusal: &Refusal) -> String {
    of(
        &Trouble::Refused(refusal.why.clone()),
        refusal.message.clone(),
    )
}

/// Why there is no connection: beside what the app says of it itself, so on a
/// phone as it was said.
pub(crate) fn status(error: &Error) -> String {
    #[cfg(feature = "desktop")]
    return self::error(error);
    #[cfg(not(feature = "desktop"))]
    error.to_string()
}

/// What the hub says of an agent.
pub(crate) fn note(why: Option<Why>, said: Option<String>) -> Option<String> {
    let said = said?;
    let sentence = why.and_then(|why| why.sentence(is_japanese()));
    Some(sentence.unwrap_or(said))
}

/// The sentence for what the system or a program said, which is kept for
/// `:messages`.
#[cfg(feature = "desktop")]
#[uniffi::export]
pub fn explain_failure(said: String) -> String {
    of(&Trouble::Other, said)
}

#[cfg(all(test, feature = "desktop"))]
mod tests {
    use super::*;

    #[test]
    fn what_the_hub_or_the_system_said_is_not_what_shows() {
        speak(true);
        let shown = |error: Error| HubError::from(error).to_string();
        let mut all = vec![
            shown(Error::Closed("try again once it is back".into())),
            shown(Error::Unreachable("os error 61".into())),
            shown(Error::Protocol("what?".into())),
            shown(Error::Outdated),
            shown(Error::Rejected),
            explain_failure("Error: it burns".into()),
        ];
        let message = "`lib.rx` is not there: No such file or directory (os error 2)";
        for why in [None, Some(Why::Missing), Some(Why::Uncommitted)] {
            let message = message.into();
            all.push(HubError::Refused(Refusal { message, why }).to_string());
        }
        for sentence in all {
            assert!(sentence.ends_with('。'), "{sentence}");
        }
        speak(false);
    }
}
