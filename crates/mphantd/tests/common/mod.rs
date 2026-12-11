//! What every test hub shares, so none of them reaches the user's herdr.

use std::path::{Path, PathBuf};

/// The herdr socket of a test hub whose home is `home`: a scripted herdr
/// listens there, or nothing does. Never the socket herdr itself would
/// resolve from the environment, which may be the user's live one.
pub fn herdr_socket(home: &Path) -> PathBuf {
    home.join("herdr.sock")
}

#[test]
fn a_test_hub_never_follows_the_default_herdr() {
    let home = std::env::temp_dir().join("mphant-guard");
    let socket = herdr_socket(&home);
    assert!(socket.starts_with(&home), "{}", socket.display());
    if let Ok(default) = mphantd::herdr::default_socket() {
        assert_ne!(socket, default, "a test hub would reach the user's herdr");
    }
    let real_home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(real_home) = real_home {
        assert_ne!(socket, real_home.join(".config/herdr/herdr.sock"));
    }
}
