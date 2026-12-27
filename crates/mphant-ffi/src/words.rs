//! What an app shows when something went wrong. The macOS app gets a sentence in
//! its language, made in one place with the one on Linux; the phones what the hub
//! said.

use mphant_client::{Error, Refusal};

use crate::hub::HubError;

#[cfg(feature = "desktop")]
mod desktop {
    use std::sync::atomic::{AtomicBool, Ordering};

    use mphant_desk::trouble::{Trouble, explain};

    use crate::hub::HubError;

    static JAPANESE: AtomicBool = AtomicBool::new(false);

    /// The app's language: [`crate::Desk::set_japanese`].
    pub fn speak(japanese: bool) {
        JAPANESE.store(japanese, Ordering::Relaxed);
    }

    pub fn of(trouble: Trouble, said: &str) -> String {
        explain(trouble, said, JAPANESE.load(Ordering::Relaxed))
    }

    pub fn of_failure(error: &HubError) -> String {
        let trouble = match error {
            HubError::Unreachable { .. } | HubError::Closed { .. } => Trouble::Away,
            HubError::Untrusted { .. } => Trouble::Untrusted,
            HubError::Rejected | HubError::InvalidLogin { .. } => Trouble::Rejected,
            HubError::Outdated => Trouble::Outdated,
            HubError::Protocol { .. } => Trouble::Other,
            HubError::Refused(refusal) => Trouble::Refused(refusal.why),
        };
        of(trouble, &error.said())
    }

    /// The sentence for what the system or a program said, which is kept for
    /// `:messages`.
    #[uniffi::export]
    pub fn explain_failure(said: String) -> String {
        of(Trouble::Other, &said)
    }
}

#[cfg(feature = "desktop")]
pub(crate) use desktop::speak;

pub(crate) fn error(error: &Error) -> String {
    #[cfg(feature = "desktop")]
    return desktop::of(error.trouble(), &error.to_string());
    #[cfg(not(feature = "desktop"))]
    error.to_string()
}

pub(crate) fn failure(error: &HubError) -> String {
    #[cfg(feature = "desktop")]
    return desktop::of_failure(error);
    #[cfg(not(feature = "desktop"))]
    error.said()
}

pub(crate) fn refusal(refusal: &Refusal) -> String {
    #[cfg(feature = "desktop")]
    return desktop::of(
        mphant_desk::trouble::Trouble::Refused(refusal.why),
        &refusal.message,
    );
    #[cfg(not(feature = "desktop"))]
    refusal.message.clone()
}

/// Of anything else that was said.
#[cfg(feature = "desktop")]
pub(crate) fn other(said: String) -> String {
    refusal(&said.into())
}

#[cfg(all(test, feature = "desktop"))]
mod tests {
    use mphant_desk::trouble::Why;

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
            desktop::explain_failure("Error: it burns".into()),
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
