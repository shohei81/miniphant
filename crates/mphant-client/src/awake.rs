//! What the desktop apps say of keeping their computer awake.

use mphant_protocol::{Awake, AwakeNow, AwakeWhen};

/// The setting as a row: its title, its choices and what is done about it now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwakeRow {
    pub title: String,
    /// All there are, with what they are called.
    pub choices: Vec<(AwakeWhen, String)>,
    pub detail: String,
}

impl AwakeRow {
    /// Of the computer the app runs on.
    pub fn of(awake: Awake, japanese: bool) -> Self {
        let tr = |english: &str, own: &str| if japanese { own } else { english }.to_owned();
        let title = match cfg!(target_os = "macos") {
            true => tr("Keep this Mac awake", "このMacを起こしておく"),
            false => tr("Keep this computer awake", "このパソコンを起こしておく"),
        };
        let now = match (awake.now, awake.when) {
            (AwakeNow::Free, AwakeWhen::Never) => {
                return Self {
                    title,
                    choices: choices(tr),
                    detail: tr(
                        "It sleeps as the system has it, also while an agent works",
                        "エージェントの作業中も、システムの設定どおりにスリープします",
                    ),
                };
            }
            (AwakeNow::Works, _) => tr(
                "Awake now: an agent works",
                "起きています: エージェントが作業中",
            ),
            (AwakeNow::Waits, _) => tr(
                "Awake now: an agent waits for you",
                "起きています: エージェントが回答待ち",
            ),
            (AwakeNow::PluggedIn, _) => {
                tr("Awake now: it is plugged in", "起きています: 電源に接続中")
            }
            (AwakeNow::WaitedLong, _) => tr(
                "May sleep now: an agent waited for 30 minutes on battery",
                "スリープできます: バッテリーで30分間、エージェントが回答待ち",
            ),
            (AwakeNow::Unable, _) => tr(
                "Turn off automatic suspend in the system's settings: Miniphant found no way to do it",
                "システムの設定で自動スリープをオフにしてください。Miniphantからは止められませんでした",
            ),
            (AwakeNow::Free, _) => tr(
                "May sleep now: every agent rests",
                "スリープできます: 作業中のエージェントなし",
            ),
            // It says so in a moment.
            (AwakeNow::Unknown, _) => String::new(),
        };
        let lid = tr(
            "A closed lid still puts most laptops to sleep.",
            "ふたを閉じると、多くのノートパソコンはスリープします。",
        );
        Self {
            title,
            choices: choices(tr),
            detail: match (now.as_str(), japanese) {
                ("", _) => lid,
                (now, true) => format!("{now}。{lid}"),
                (now, false) => format!("{now}. {lid}"),
            },
        }
    }
}

fn choices(tr: impl Fn(&str, &str) -> String) -> Vec<(AwakeWhen, String)> {
    vec![
        (
            AwakeWhen::Agents,
            tr("While agents work", "エージェントの作業中"),
        ),
        (AwakeWhen::PluggedIn, tr("When plugged in", "電源に接続中")),
        (AwakeWhen::Never, tr("Never", "しない")),
    ]
}
