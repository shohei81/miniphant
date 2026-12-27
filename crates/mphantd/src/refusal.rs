//! Why the hub does not do something, in words and as a kind that an app can say
//! in its own language.

use std::fmt;
use std::io::{self, ErrorKind};

use mphant_protocol::Why;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Refused(pub(crate) Why, pub(crate) String);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.1)
    }
}

impl std::error::Error for Refused {}

/// Returns with a [`Refused`]: its kind, then as `format!`.
macro_rules! refuse {
    ($why:expr, $($said:tt)*) => {
        return Err($crate::refusal::Refused($why, format!($($said)*)).into())
    };
}
pub(crate) use refuse;

impl From<anyhow::Error> for Refused {
    fn from(error: anyhow::Error) -> Self {
        Self(why(&error).unwrap_or(Why::Other), format!("{error:#}"))
    }
}

pub(crate) fn no_git() -> Refused {
    Refused(Why::NoGit, "git cannot run".into())
}

/// The kind of an error; what the system said counts where nobody named one.
pub(crate) fn why(error: &anyhow::Error) -> Option<Why> {
    if let Some(Refused(why, _)) = error.downcast_ref() {
        return Some(why.clone());
    }
    let error = error.chain().find_map(|e| e.downcast_ref::<io::Error>())?;
    match error.kind() {
        ErrorKind::NotFound | ErrorKind::NotADirectory => Some(Why::Missing),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Some(Why::Denied),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Some(Why::Full),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktree::{self, Reader};

    #[test]
    fn an_error_has_the_kind_it_was_given_or_the_systems() {
        let home = std::env::temp_dir().join(format!("mphd-refusal-{}", std::process::id()));
        let work = home.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let reader = Reader::new(&home.join("hub"), &home, true);
        let read = |path| worktree::read(&reader, work.to_str().unwrap(), path);
        for (path, kind) in [
            ("lib.rx", Why::Missing),
            ("", Why::Missing),
            ("../other", Why::Outside),
        ] {
            assert_eq!(why(&read(path).unwrap_err()), Some(kind), "{path}");
        }
        std::fs::remove_dir_all(&home).unwrap();
        // Also under what is said around it.
        let around = anyhow::Error::new(no_git()).context("There is no working tree");
        assert_eq!(why(&around), Some(Why::NoGit));
        assert_eq!(why(&anyhow::anyhow!("it burns")), None);
    }
}
