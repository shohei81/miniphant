//! What is run on the other side.
//!
//! `sshd` hands a command to the user's own shell, whichever that is. So a
//! command here is one line that bash, zsh, fish and dash (and tcsh) read
//! alike: it does nothing but give `/bin/sh` a fixed script, and what the
//! script is about as arguments beside it.

use std::fmt;

use mphant_protocol::login::Login;
use mphant_protocol::{DeviceKind, OLDEST_HUB};
use serde_json::Value;

/// How far signing in and joining have come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Connecting,
    /// Not told apart from connecting where the system's `ssh` does both.
    SigningIn,
    /// The machine looks for its hub, and starts it if need be.
    Joining,
}

/// Why a machine that was reached gave no login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JoinError {
    NoHub,
    Outdated,
    /// A sentence that says why.
    Failed(String),
}

impl fmt::Display for JoinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHub => f.write_str("Miniphant is not installed on that machine"),
            Self::Outdated => crate::Error::Outdated.fmt(f),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

/// Says at once, with an empty line, that the machine let us in. Then Runs
/// `$1` in `/bin/sh`, with `$2` and `$3` as its arguments, in the environment of
/// the user's login shell: there a `mphd` that Homebrew or the user put
/// somewhere is on the `PATH`. Shells that are not known to take `-l` get what
/// a plain login shell reads.
const LOGIN: &str = concat!(
    r#"echo; export MPHANT_RUN="$1" MPHANT_FOR="$2" MPHANT_KIND="$3"; "#,
    r#"case "${SHELL##*/}" in bash|zsh|fish|ksh) "#,
    r#"exec "$SHELL" -l -c 'exec /bin/sh -c "$MPHANT_RUN" sh "$MPHANT_FOR" "$MPHANT_KIND"' ;; esac; "#,
    r#"for file in /etc/profile "$HOME/.profile"; do if [ -r "$file" ]; then . "$file"; fi; done; "#,
    r#"exec /bin/sh -c "$MPHANT_RUN" sh "$MPHANT_FOR" "$MPHANT_KIND""#,
);

/// Finds the hub's program, also where installers put it and login shells may
/// not look, and gets a login for the device `$1`, of the kind `$2`.
const JOIN: &str = concat!(
    r#"unset MPHANT_RUN MPHANT_FOR MPHANT_KIND; "#,
    r#"for dir in "$HOME/.local/bin" /opt/homebrew/bin /usr/local/bin "#,
    r#""$HOME/Library/Application Support/dev.miniphant.app/bin"; do PATH="$PATH:$dir"; done; "#,
    r#"export PATH; "#,
    r#"if command -v mphd >/dev/null 2>&1; then exec mphd join --name "$1" --kind "$2"; fi; "#,
    r#"echo '{"missing": "mphd"}'"#,
);

/// Adds the line `$1` to `authorized_keys` unless it is there, on a line of
/// its own also when the file's last one has no end. A file made here has the
/// label SELinux wants.
#[cfg(feature = "ssh")]
const AUTHORIZE: &str = concat!(
    r#"umask 077; cd "$HOME" && mkdir -p .ssh && "#,
    r#"{ grep -qxF -e "$1" .ssh/authorized_keys 2>/dev/null || { "#,
    r#"{ [ -z "$(tail -c 1 .ssh/authorized_keys 2>/dev/null)" ] || echo >> .ssh/authorized_keys; } && "#,
    r#"printf "%s\n" "$1" >> .ssh/authorized_keys && "#,
    r#"{ ! command -v restorecon >/dev/null 2>&1 || restorecon -F .ssh .ssh/authorized_keys || :; }; }; }"#,
);

/// `text` as one word, whatever is in it, for any of the shells. What one of
/// them does not take as it is within quotes, fish a backslash and tcsh an
/// exclamation mark, stands outside them.
pub(crate) fn quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for c in text.chars() {
        match c {
            '\'' | '\\' | '!' => {
                quoted.push_str(r"'\");
                quoted.push(c);
                quoted.push('\'');
            }
            c => quoted.push(c),
        }
    }
    quoted.push('\'');
    quoted
}

pub(crate) fn script(script: &str, arguments: &[&str]) -> String {
    let mut line = format!("exec /bin/sh -c {} sh", quote(script));
    for argument in arguments {
        line.push(' ');
        line.push_str(&quote(argument));
    }
    line
}

pub(crate) fn join(device: &str, kind: DeviceKind) -> String {
    let kind = match kind {
        DeviceKind::Phone => "phone",
        DeviceKind::Tablet => "tablet",
        DeviceKind::Computer => "computer",
    };
    script(LOGIN, &[JOIN, device, kind])
}

#[cfg(feature = "ssh")]
pub(crate) fn authorize(line: &str) -> String {
    script(AUTHORIZE, &[line.trim()])
}

/// What a command printed, and how it ended.
#[derive(Debug, Default)]
pub(crate) struct Output {
    pub status: Option<u32>,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    /// What it said went wrong, on one line.
    pub fn complaint(&self) -> String {
        [&self.stderr, &self.stdout]
            .into_iter()
            .find_map(|text| text.lines().rev().find(|line| !line.trim().is_empty()))
            .map_or_else(
                || "it did not say why".into(),
                |line| line.trim().to_owned(),
            )
    }
}

/// A login on the machine's hub.
#[derive(Clone, PartialEq, Eq)]
pub struct Joined {
    /// With the hub's address as its own machine reaches it.
    pub login: Login,
    /// The version of Miniphant there.
    pub version: String,
    /// What the machine is called.
    pub machine: String,
}

impl fmt::Debug for Joined {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Joined({}, {})", self.machine, self.version)
    }
}

/// What `mphd join` said, among whatever the shell's start-up files print.
pub(crate) fn joined(output: &Output) -> Result<Joined, JoinError> {
    let said = output.stdout.lines().rev().find_map(|line| {
        let said: Value = serde_json::from_str(line.trim()).ok()?;
        said.is_object().then_some(said)
    });
    let Some(said) = said else {
        // One from before there was `join`.
        return Err(if output.stderr.contains("usage: mphd") {
            JoinError::Outdated
        } else {
            JoinError::Failed(format!(
                "the machine could not start Miniphant: {}",
                output.complaint()
            ))
        });
    };
    let text = |key: &str| said[key].as_str().map(str::to_owned);
    if said.get("missing").is_some() {
        return Err(JoinError::NoHub);
    }
    if let Some(problem) = text("problem") {
        return Err(JoinError::Failed(problem));
    }
    if said["protocol"]
        .as_u64()
        .is_some_and(|p| p < u64::from(OLDEST_HUB))
    {
        return Err(JoinError::Outdated);
    }
    let missing = || JoinError::Failed("the machine's Miniphant gave another answer".into());
    Ok(Joined {
        login: text("login")
            .and_then(|login| login.parse().ok())
            .ok_or_else(missing)?,
        version: text("version").unwrap_or_default(),
        machine: text("machine").unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use super::*;

    /// The shells of this machine that a user may have.
    fn shells() -> Vec<String> {
        let mut shells: Vec<String> = ["bash", "zsh", "dash", "fish", "tcsh"]
            .into_iter()
            .flat_map(|name| {
                ["/bin", "/usr/bin", "/opt/homebrew/bin"].map(|dir| format!("{dir}/{name}"))
            })
            .filter(|shell| Path::new(shell).exists())
            .collect();
        // For one that is not installed.
        shells.extend(std::env::var("MPHANT_TEST_SHELL"));
        assert!(!shells.is_empty());
        shells
    }

    /// Runs a command as `sshd` does, for a user whose home is `home`.
    fn run(shell: &str, home: &Path, command: &str) -> Output {
        let output = Command::new(shell)
            .args(["-c", command])
            .env_clear()
            .env("HOME", home)
            .env("SHELL", shell)
            .env("PATH", "/usr/bin:/bin")
            .current_dir("/")
            .output()
            .unwrap();
        Output {
            status: output.status.code().map(|code| code as u32),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }

    fn home(test: &str) -> std::path::PathBuf {
        let home = std::env::temp_dir().join(format!("mphant-ssh-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        home
    }

    const ODD: &str = r#"it's \ a "$HOME" `id` \\ !! %s日本 'phone'"#;

    #[test]
    fn an_argument_arrives_as_it_is_in_every_shell() {
        let home = home("quote");
        for shell in shells() {
            let shown = run(&shell, &home, &script(r#"printf "%s" "$1""#, &[ODD]));
            assert_eq!(shown.stdout, ODD, "{shell}: {}", shown.stderr);
        }
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_hub_is_found_through_the_login_shell_and_where_installers_put_it() {
        use std::os::unix::fs::PermissionsExt;

        for shell in shells() {
            let home = home("login");
            // What a user's own start-up files say, on standard output too.
            let greeting = "echo '{\"welcome\": 1}'\nPATH=\"$HOME/own bin:$PATH\"\nexport PATH\n";
            for file in [".profile", ".zprofile"] {
                std::fs::write(home.join(file), greeting).unwrap();
            }
            std::fs::create_dir_all(home.join(".config/fish")).unwrap();
            std::fs::write(
                home.join(".config/fish/config.fish"),
                "echo '{\"welcome\": 1}'\nset -gx PATH \"$HOME/own bin\" $PATH\n",
            )
            .unwrap();
            assert_eq!(
                joined(&run(&shell, &home, &join(ODD, DeviceKind::Tablet))),
                Err(JoinError::NoHub),
                "{shell}"
            );

            // The one on the user's PATH goes before the installer's.
            for (dir, version) in [(".local/bin", "installed"), ("own bin", "own")] {
                std::fs::create_dir_all(home.join(dir)).unwrap();
                let mphd = home.join(dir).join("mphd");
                let login = "mphant://127.0.0.1:4747/mph1.".to_owned()
                    + &"ab".repeat(32)
                    + "."
                    + &"cd".repeat(32);
                let answer = format!(
                    "#!/bin/sh\nprintf '%s' \"$3\" > \"$HOME/name\"\n\
                     echo \"{{\\\"login\\\": \\\"{login}\\\", \\\"version\\\": \\\"{version}\\\", \
                     \\\"protocol\\\": {OLDEST_HUB}, \\\"machine\\\": \\\"$1 $2 $4 $5 ${{MPHANT_RUN-}}\\\"}}\"\n"
                );
                std::fs::write(&mphd, answer).unwrap();
                std::fs::set_permissions(&mphd, std::fs::Permissions::from_mode(0o755)).unwrap();
                let output = run(&shell, &home, &join(ODD, DeviceKind::Tablet));
                let said = joined(&output).unwrap_or_else(|e| panic!("{shell}: {e} {output:?}"));
                assert_eq!(said.machine, "join --name --kind tablet ", "{shell}");
                assert_eq!(said.version, version, "{shell}");
                assert_eq!(std::fs::read_to_string(home.join("name")).unwrap(), ODD);
            }
            std::fs::remove_dir_all(home).unwrap();
        }
    }

    #[cfg(feature = "ssh")]
    #[test]
    fn a_key_is_let_in_once_and_on_a_line_of_its_own() {
        for shell in shells() {
            let home = home("authorize");
            let file = home.join(".ssh/authorized_keys");
            let key = "ssh-ed25519 AAAA Shohei's phone";
            for _ in 0..2 {
                let output = run(&shell, &home, &authorize(key));
                assert_eq!(output.status, Some(0), "{shell}: {output:?}");
                assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{key}\n"));
            }
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&file), mode(&home.join(".ssh"))), (0o600, 0o700));

            // As an editor may leave it.
            std::fs::write(&file, "ssh-rsa BBBB laptop").unwrap();
            run(&shell, &home, &authorize(key));
            let both = format!("ssh-rsa BBBB laptop\n{key}\n");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), both, "{shell}");
            // What a person runs does the same in any shell.
            let output = run(
                &shell,
                &home,
                &crate::ssh::authorize_command("ssh-rsa CCCC it's"),
            );
            assert_eq!(output.status, Some(0), "{shell}: {output:?}");
            let kept = std::fs::read_to_string(&file).unwrap();
            assert!(kept.ends_with("\nssh-rsa CCCC it's\n"), "{shell}: {kept}");
            std::fs::remove_dir_all(home).unwrap();
        }
    }

    #[test]
    fn what_the_machine_says_is_told_apart() {
        let said = |stdout: &str, stderr: &str| {
            joined(&Output {
                status: Some(1),
                stdout: stdout.into(),
                stderr: stderr.into(),
            })
            .unwrap_err()
        };
        assert_eq!(said("", "usage: mphd [command]\n"), JoinError::Outdated);
        assert_eq!(said("{\"protocol\": 16}", ""), JoinError::Outdated);
        assert_eq!(
            said("motd\n{\"problem\": \"No room.\"}\nbye\n", ""),
            JoinError::Failed("No room.".into())
        );
        let JoinError::Failed(why) = said("", "zsh: exec format error: mphd\n") else {
            panic!("not told");
        };
        assert!(why.ends_with("exec format error: mphd"), "{why}");
    }
}
