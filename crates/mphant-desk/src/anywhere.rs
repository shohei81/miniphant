//! The way to use this computer from anywhere, step by step, for somebody who
//! has never heard of Tailscale. Each step is done once the app sees it done.

/// Where a phone gets Tailscale: the page knows which store it needs.
pub const TAILSCALE: &str = "https://tailscale.com/download";
/// Where a phone gets Miniphant.
pub fn app_page(japanese: bool) -> &'static str {
    if japanese {
        "https://shohei81.github.io/miniphant/ja/#phone"
    } else {
        "https://shohei81.github.io/miniphant/#phone"
    }
}

/// Installs Tailscale as its makers say.
const INSTALL: &str = "if command -v curl >/dev/null; then curl -fsSL https://tailscale.com/install.sh; else wget -qO- https://tailscale.com/install.sh; fi | sh && ";
/// Signs in, as root where there is no `sudo`: `$1` is what to do now, as the
/// installer ends with telling the user to run this himself, and `$2` what comes next.
const SIGN_IN: &str = r#"printf "\n%s\n\n" "$1" && if [ "$(id -u)" = 0 ]; then tailscale up; else sudo tailscale up; fi && printf "\n%s\n" "$2""#;

/// What the app knows of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anywhere {
    /// Whether this computer is reached from anywhere, in a few words.
    pub state: String,
    /// What the steps are for, and what Tailscale is.
    pub about: String,
    pub steps: Vec<AnywhereStep>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnywhereStep {
    pub done: bool,
    pub title: String,
    pub detail: String,
    /// What helps with it; none when it is done, or an earlier one comes first.
    pub help: Option<AnywhereHelp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnywhereHelp {
    /// Gets Tailscale: from the App Store, on Linux in a shell with
    /// [`shell_command`].
    Install,
    /// Opens Tailscale to sign in, on Linux in a shell.
    SignIn,
    /// Lets a phone in.
    AddPhone,
    /// Shows [`TAILSCALE`] as a code.
    Code,
}

impl AnywhereHelp {
    /// What its button says; empty for a code.
    pub fn title(self, mac: bool, japanese: bool) -> String {
        let (english, words) = match self {
            Self::Install if mac => ("Get it", "入手"),
            Self::Install => ("Install", "インストール"),
            Self::SignIn if mac => ("Open Tailscale", "Tailscaleを開く"),
            Self::SignIn => ("Sign in", "サインイン"),
            Self::AddPhone => ("Add a phone", "スマートフォンを追加"),
            Self::Code => ("", ""),
        };
        if japanese { words } else { english }.into()
    }
}

/// The guide as far as it is done.
pub fn anywhere(facts: &AnywhereFacts, japanese: bool) -> Anywhere {
    let tr = |english: &str, words: &str| -> String {
        let this = if facts.mac { "Mac" } else { "computer" };
        let here = if facts.mac {
            "このMac"
        } else {
            "このパソコン"
        };
        if japanese {
            words.replace("{here}", here)
        } else {
            let said = english.replace("{here}", &format!("this {this}"));
            match said.strip_prefix('t') {
                Some(rest) => format!("T{rest}"),
                None => said,
            }
        }
    };
    let state = match &facts.came {
        Some(name) if facts.on => tr(
            "{name} reaches {here} from anywhere",
            "{name}は、どこからでも{here}につながります",
        )
        .replace("{name}", name),
        _ if facts.on => tr(
            "{here} is ready, now the phone",
            "{here}は準備完了です。次はスマートフォンです",
        ),
        _ => tr(
            "Phones reach {here} at home only",
            "スマートフォンから{here}につながるのは、自宅だけです",
        ),
    };
    let about = tr(
        "At home your devices find {here} by themselves. Elsewhere they need a private network, and Tailscale makes one. It is another company's app, with an account of its own, free for personal use.",
        "自宅では、デバイスが{here}に自動でつながります。外からつなぐには専用のネットワークが必要で、Tailscaleがそれを作ります。別の会社のアプリで、専用のアカウントが必要です。個人なら無料で使えます。",
    );
    let installed = facts.installed || facts.on;
    let came = facts.on && facts.came.is_some();
    let get = AnywhereStep {
        done: installed,
        title: tr("Get Tailscale on {here}", "{here}にTailscaleを入れる"),
        detail: match (installed, facts.mac) {
            (true, _) => String::new(),
            (_, true) => tr("From the App Store", "App Storeから"),
            _ => tr(
                "In a terminal, which asks for your password",
                "ターミナルで行います。パスワードの入力が必要です",
            ),
        },
        help: (!installed).then_some(AnywhereHelp::Install),
    };
    let sign_in = AnywhereStep {
        done: facts.on,
        title: tr("Sign in and turn it on", "サインインしてオンにする"),
        detail: match (facts.on, facts.mac) {
            (true, _) => String::new(),
            (_, true) => tr(
                "The first time, make an account there",
                "初めての場合は、アカウントを作成します",
            ),
            _ => tr(
                "Open the link the terminal shows. The first time, make an account there",
                "ターミナルに出るリンクを開きます。初めての場合は、アカウントを作成します",
            ),
        },
        help: (installed && !facts.on).then_some(AnywhereHelp::SignIn),
    };
    let phone = AnywhereStep {
        done: came,
        title: tr("The same on the phone", "スマートフォンでも同じようにする"),
        detail: match (came, facts.phone) {
            (true, _) => String::new(),
            (_, true) => tr(
                "Scan the code to get Tailscale there. Sign in with the same account, then open Miniphant",
                "コードを読み取って、Tailscaleを入れます。同じアカウントでサインインしてから、Miniphantを開きます",
            ),
            _ => tr("Connect it to {here} first", "先に{here}と接続してください"),
        },
        help: match (came, facts.phone) {
            (true, _) => None,
            (_, true) => Some(AnywhereHelp::Code),
            _ => Some(AnywhereHelp::AddPhone),
        },
    };
    Anywhere {
        state,
        about,
        steps: vec![get, sign_in, phone],
    }
}

/// What a shell on Linux runs for a step, whichever shell it is.
pub fn shell_command(help: AnywhereHelp, japanese: bool) -> Option<String> {
    let first = match help {
        AnywhereHelp::Install => INSTALL,
        AnywhereHelp::SignIn => "",
        AnywhereHelp::AddPhone | AnywhereHelp::Code => return None,
    };
    let (now, next) = if japanese {
        (
            "Tailscaleにサインインしています。下にリンクが出たら、開いてください。",
            "次はスマートフォンです。設定 › デバイス › どこからでも使う",
        )
    } else {
        (
            "Signing in to Tailscale. When a link appears below, open it.",
            "Now the phone: Settings › Devices › Use from anywhere",
        )
    };
    Some(format!("sh -c '{first}{SIGN_IN}' sh '{now}' '{next}'"))
}

/// Under the code that lets a device in: from where it reaches the machine,
/// which is this computer unless it is named.
pub fn invited_from(on_tailscale: bool, elsewhere: Option<&str>, japanese: bool) -> String {
    let (english, words) = match (on_tailscale, elsewhere) {
        (true, _) => (
            "Works at home, and from anywhere once Tailscale is on the phone too",
            "自宅で使えます。スマートフォンにもTailscaleを入れると、どこからでも使えます",
        ),
        (false, None) => (
            "Works at home, on the same network",
            "自宅で使えます（同じネットワーク）",
        ),
        (false, Some(_)) => (
            "Works on the network of {name}. For anywhere: Settings › Devices there",
            "{name}と同じネットワークで使えます。どこからでも使うには、{name}の設定 › デバイスへ",
        ),
    };
    let words = if japanese { words } else { english };
    words.replace("{name}", elsewhere.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guide(facts: &AnywhereFacts) -> (String, Vec<(bool, Option<AnywhereHelp>)>) {
        let guide = anywhere(facts, false);
        let steps = guide.steps.iter().map(|step| (step.done, step.help));
        (guide.state, steps.collect())
    }

    #[test]
    fn each_step_is_done_as_it_is_seen_done_and_the_next_one_helps() {
        use AnywhereHelp::{AddPhone, Code, Install, SignIn};
        let mut facts = AnywhereFacts {
            phone: true,
            ..AnywhereFacts::default()
        };
        let (state, steps) = guide(&facts);
        assert_eq!(state, "Phones reach this computer at home only");
        assert_eq!(
            steps,
            [(false, Some(Install)), (false, None), (false, Some(Code))]
        );
        facts.installed = true;
        let (_, steps) = guide(&facts);
        assert_eq!(steps[..2], [(true, None), (false, Some(SignIn))]);
        facts.on = true;
        let (state, steps) = guide(&facts);
        assert_eq!(state, "This computer is ready, now the phone");
        assert_eq!(steps[1..], [(true, None), (false, Some(Code))]);
        facts.came = Some("Pixel".into());
        let (state, steps) = guide(&facts);
        assert_eq!(state, "Pixel reaches this computer from anywhere");
        assert!(steps.iter().all(|step| *step == (true, None)));
        // Off again, nothing comes, whoever did before.
        facts.on = false;
        let (state, steps) = guide(&facts);
        assert_eq!(state, "Phones reach this computer at home only");
        assert!(!steps[1].0 && !steps[2].0);
        // Without a phone, that comes before its Tailscale.
        let (_, steps) = guide(&AnywhereFacts::default());
        assert_eq!(steps[2], (false, Some(AddPhone)));
    }

    #[test]
    fn a_computer_whose_tailscale_was_not_found_but_works_has_it() {
        let (_, steps) = guide(&AnywhereFacts {
            on: true,
            ..AnywhereFacts::default()
        });
        assert_eq!(steps[0], (true, None));
    }

    #[cfg(unix)]
    #[test]
    fn a_shell_reads_what_it_is_to_run() {
        for japanese in [false, true] {
            for help in [AnywhereHelp::Install, AnywhereHelp::SignIn] {
                let command = shell_command(help, japanese).unwrap();
                let quoted = command.matches('\'').count();
                assert_eq!(quoted, 6, "{command}");
                let reads = std::process::Command::new("sh")
                    .args(["-n", "-c", &command])
                    .status();
                assert!(reads.unwrap().success(), "{command}");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn signing_in_says_what_to_do_before_the_link_and_after_it() {
        use std::os::unix::fs::PermissionsExt;
        let bin = std::env::temp_dir().join(format!("mphant-sign-in-{}", std::process::id()));
        std::fs::create_dir_all(&bin).unwrap();
        for (name, does) in [
            ("sudo", "exec \"$@\""),
            ("tailscale", "echo the link"),
            // An installer that fails.
            ("curl", "echo exit 3"),
        ] {
            let file = bin.join(name);
            std::fs::write(&file, format!("#!/bin/sh\n{does}\n")).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let says = |help| {
            let ran = std::process::Command::new("sh")
                .args(["-c", &shell_command(help, false).unwrap()])
                .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
                .output()
                .unwrap();
            String::from_utf8(ran.stdout).unwrap()
        };
        let (failed, said) = (says(AnywhereHelp::Install), says(AnywhereHelp::SignIn));
        std::fs::remove_dir_all(&bin).unwrap();
        assert_eq!(failed, "", "no sign-in without Tailscale");
        let lines: Vec<_> = said.lines().filter(|line| !line.is_empty()).collect();
        assert_eq!(lines.len(), 3, "{said}");
        assert!(lines[0].starts_with("Signing in to Tailscale."), "{said}");
        assert_eq!(lines[1], "the link");
        assert!(lines[2].starts_with("Now the phone:"), "{said}");
    }

    #[test]
    fn the_apps_page_is_in_the_users_language() {
        assert!(app_page(false).ends_with("/miniphant/#phone"));
        assert!(app_page(true).ends_with("/miniphant/ja/#phone"));
    }

    #[test]
    fn the_code_says_from_where_it_works() {
        let says = |on, elsewhere| invited_from(on, elsewhere, false);
        assert!(says(true, None).contains("from anywhere"));
        assert_eq!(says(false, None), "Works at home, on the same network");
        assert!(says(false, Some("studio")).starts_with("Works on the network of studio"));
    }
}
