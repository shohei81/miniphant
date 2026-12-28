//! Whether a newer Miniphant has been released. The app asks GitHub for the
//! project's releases once a day and compares versions. A Flatpak that
//! `packaging/install.sh` put here is updated by it, hub and app together; for
//! any other the release's page opens.
//!
//! Who runs a pre-release is offered newer pre-releases, too; who runs a
//! release only releases.

use std::cmp::Ordering;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;
use serde::Deserialize;

use super::App;
use crate::form::{Control, Row, Section};
use crate::l10n::tr;
use crate::{host, hub, localhub, model, widgets};

const THIS: &str = env!("CARGO_PKG_VERSION");
/// The newest first, pre-releases included.
const RELEASES: &str = "https://api.github.com/repos/shohei81/miniphant/releases?per_page=30";
/// Only a page of these is ever opened, whatever the answer says.
const PAGES: &str = "https://github.com/shohei81/miniphant/releases/";
const DAY: u64 = 24 * 60 * 60;
/// How often it is looked whether a day has passed.
const LOOK: Duration = Duration::from_secs(60 * 60);

/// Run on this computer, outside the sandbox, with the options after it.
const INSTALL: &str = r#"script="$(curl -fsSL https://shohei81.github.io/miniphant/install.sh)" &&
printf "%s\n" "$script" | sh -s -- "$@""#;

#[derive(Debug, Default)]
pub struct Updates {
    /// The app does not ask by itself.
    pub off: bool,
    /// When GitHub last answered, in seconds since the Unix epoch.
    pub checked: Option<u64>,
    news: News,
}

#[derive(Debug, Clone, Default, PartialEq)]
enum News {
    #[default]
    Unknown,
    Checking,
    /// GitHub did not answer.
    Silent,
    Current,
    Newer(Newer),
    Installing(Newer),
    /// It is there, and this is still the one before.
    Installed(Newer),
    NotInstalled(Newer),
}

#[derive(Debug, Clone, PartialEq)]
struct Newer {
    version: String,
    page: String,
    /// The installer put this app here, and does so with the newer one.
    installer: bool,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
}

impl Release {
    fn version(&self) -> &str {
        self.tag_name.strip_prefix('v').unwrap_or(&self.tag_name)
    }
}

impl Updates {
    pub fn new(off: bool, checked: Option<u64>) -> Self {
        Self {
            off,
            checked,
            news: News::Unknown,
        }
    }

    fn is_due(&self, now: u64) -> bool {
        let is_known = !matches!(self.news, News::Unknown | News::Silent | News::Current);
        // A clock that was set back does not keep it from asking.
        let since = self.checked.map(|checked| now.abs_diff(checked));
        !self.off && !is_known && since.is_none_or(|since| since >= DAY)
    }

    pub fn section(&self) -> Section {
        let check = tr("Check now", "今すぐ確認");
        let (detail, button) = match &self.news {
            News::Unknown => (
                tr(
                    "Asks GitHub for the newest version",
                    "GitHubで最新バージョンを確認します",
                )
                .to_owned(),
                Some(check),
            ),
            News::Checking => (tr("Asking GitHub", "GitHubに問い合わせ中").to_owned(), None),
            News::Silent => (
                tr(
                    "Check once more: GitHub was silent",
                    "もう一度確認してください（GitHubから応答なし）",
                )
                .to_owned(),
                Some(check),
            ),
            News::Current => (
                tr("This is the newest version", "最新バージョンです").to_owned(),
                Some(check),
            ),
            News::Newer(Newer {
                version, installer, ..
            }) => {
                if *installer {
                    let says = tr(
                        format!("Version {version} is out. Sessions go on while it is installed"),
                        format!(
                            "バージョン{version}が公開されました。更新中もセッションは続きます"
                        ),
                    );
                    (says, Some(tr("Update", "更新")))
                } else {
                    let says = tr(
                        format!("Version {version} is out, on its page at GitHub"),
                        format!("GitHubでバージョン{version}が公開されました"),
                    );
                    (says, Some(tr("Download", "ダウンロード")))
                }
            }
            News::Installing(Newer { version, .. }) => (
                tr(
                    format!("Installing version {version}, which may take some minutes"),
                    format!("バージョン{version}をインストール中（数分かかることがあります）"),
                ),
                None,
            ),
            News::Installed(Newer { version, .. }) => (
                tr(
                    format!("Quit and open Miniphant again to use version {version}"),
                    format!("Miniphantを終了して開き直すと、バージョン{version}になります"),
                ),
                Some(tr("Quit", "終了")),
            ),
            News::NotInstalled(Newer { version, .. }) => (
                tr(
                    format!(
                        "Version {version} could not be installed. :messages has what went wrong"
                    ),
                    format!(
                        "バージョン{version}をインストールできませんでした。原因は :messages で確認できます"
                    ),
                ),
                Some(tr("Try again", "もう一度")),
            ),
        };
        let mut newest = Row::new(
            "newest",
            "download",
            tr("Newest version", "最新バージョン"),
            &detail,
            button.map_or(Control::None, |button| Control::Button(button.into())),
        );
        newest.wrong = matches!(self.news, News::Silent | News::NotInstalled(_));
        let automatic = Row::new(
            "check-daily",
            "clock",
            tr("Check automatically", "自動で確認"),
            tr(
                "Asks GitHub for the newest release once a day",
                "最新リリースを毎日GitHubで確認します",
            ),
            Control::Switch(!self.off),
        );
        Section::new(tr("Updates", "アップデート"), vec![newest, automatic])
    }
}

impl App {
    /// Asks now and once a day, unless the user turned it off.
    pub(super) fn watch_updates(self: &Rc<Self>) {
        self.check_if_due();
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(LOOK, move || match weak.upgrade() {
            Some(app) => {
                app.check_if_due();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
    }

    fn check_if_due(self: &Rc<Self>) {
        if self.state.borrow().updates.is_due(model::now()) {
            self.check_for_update();
        }
    }

    fn check_for_update(self: &Rc<Self>) {
        self.set_news(News::Checking);
        self.with_hub(ask, |app, found| {
            let news = match found {
                Some(newer) => {
                    app.state.borrow_mut().updates.checked = Some(model::now());
                    app.save();
                    newer.map_or(News::Current, News::Newer)
                }
                None => News::Silent,
            };
            app.set_news(news);
        });
    }

    pub fn check_daily(self: &Rc<Self>, on: bool) {
        self.state.borrow_mut().updates.off = !on;
        self.save();
        self.changed();
        self.check_if_due();
    }

    /// Does what the button beside the newest version says.
    pub fn go_on_updating(self: &Rc<Self>) {
        let news = self.state.borrow().updates.news.clone();
        match news {
            News::Checking | News::Installing(_) => {}
            News::Unknown | News::Silent | News::Current => self.check_for_update(),
            News::Newer(newer) if !newer.installer => {
                widgets::open_link(&newer.page, Some(self.window.upcast_ref()));
            }
            News::Newer(newer) | News::NotInstalled(newer) => {
                self.set_news(News::Installing(newer.clone()));
                let version = newer.version.clone();
                self.with_hub(
                    move || install(&version),
                    |app, done| {
                        app.set_news(if done {
                            News::Installed(newer)
                        } else {
                            News::NotInstalled(newer)
                        });
                    },
                );
            }
            News::Installed(_) => self.run("app.quit"),
        }
    }

    fn set_news(self: &Rc<Self>, news: News) {
        self.state.borrow_mut().updates.news = news;
        self.changed();
    }
}

/// The release to offer, if there is one; none at all without an answer. The
/// Flatpak's runtime has a curl.
fn ask() -> Option<Option<Newer>> {
    let output = Command::new("curl")
        .args(["-fsSL", "--max-time", "30"])
        .args(["-H", "Accept: application/vnd.github+json", RELEASES])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let releases: Vec<Release> = serde_json::from_slice(&output.stdout).ok()?;
    let newer = offer(&releases, THIS).map(|release| Newer {
        version: release.version().to_owned(),
        page: release.html_url.clone(),
        installer: is_installers(),
    });
    Some(newer)
}

/// Whether `packaging/install.sh` put this app here: it is a Flatpak, and the
/// hub is where that one puts it.
fn is_installers() -> bool {
    host::sandboxed() && localhub::mphd() == Some(glib::home_dir().join(".local/bin/mphd"))
}

/// Updates the app and the hub, which goes on being started at login or not.
fn install(version: &str) -> bool {
    let service = match localhub::at_login() {
        Some(true) => "--service",
        _ => "--no-service",
    };
    let output = host::command(Path::new("sh"))
        .args(["-c", INSTALL, "sh", "--app", service, "--version", version])
        .stdin(Stdio::null())
        .output();
    match output {
        Ok(output) if output.status.success() => true,
        Ok(output) => {
            hub::other(String::from_utf8_lossy(&output.stderr).trim());
            false
        }
        Err(e) => {
            hub::system(&e);
            false
        }
    }
}

/// The newest release worth offering to who runs `current`.
fn offer<'a>(releases: &'a [Release], current: &str) -> Option<&'a Release> {
    let mine = releases.iter().find(|release| release.version() == current);
    let on_prerelease = current.contains('-') || mine.is_some_and(|mine| mine.prerelease);
    releases
        .iter()
        .filter(|release| !release.draft && (on_prerelease || !release.prerelease))
        .filter(|release| release.html_url.starts_with(PAGES))
        .filter(|release| compare(release.version(), current).is_gt())
        .max_by(|a, b| compare(a.version(), b.version()))
}

/// Part by part, as numbers. A version with a suffix (`0.2.0-beta.2`) comes
/// before the same one without.
fn compare(a: &str, b: &str) -> Ordering {
    let split = |version: &str| {
        let (numbers, suffix) = match version.split_once('-') {
            Some((numbers, suffix)) => (numbers, Some(suffix)),
            None => (version, None),
        };
        let parts = |text: &str| -> Vec<(u64, String)> {
            let parts = text.split(['.', '-']);
            parts
                .map(|part| (part.parse().unwrap_or(0), part.to_owned()))
                .collect()
        };
        let numbers: Vec<u64> = parts(numbers).into_iter().map(|(n, _)| n).collect();
        (numbers, suffix.is_none(), parts(suffix.unwrap_or_default()))
    };
    split(a).cmp(&split(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str, prerelease: bool) -> Release {
        Release {
            tag_name: format!("v{version}"),
            html_url: format!("{PAGES}tag/v{version}"),
            prerelease,
            draft: false,
        }
    }

    #[test]
    fn only_a_newer_release_of_the_users_kind_is_offered() {
        let mut releases = vec![
            release("0.10.0", true),
            release("0.9.1", false),
            release("0.9.0", false),
            release("0.8.0", true),
        ];
        let offered = |releases: &[Release], current| {
            offer(releases, current).map(|release| release.version().to_owned())
        };
        assert_eq!(offered(&releases, "0.9.0").as_deref(), Some("0.9.1"));
        assert_eq!(offered(&releases, "0.9.1"), None);
        assert_eq!(offered(&releases, "0.8.0").as_deref(), Some("0.10.0"));
        assert_eq!(offered(&releases, "0.10.0-rc.2").as_deref(), Some("0.10.0"));
        assert_eq!(offered(&releases, "0.11.0"), None);
        releases[0].html_url = "https://example.com/releases/".into();
        assert_eq!(offered(&releases, "0.8.0").as_deref(), Some("0.9.1"));
    }

    #[test]
    fn versions_compare_as_numbers() {
        for (older, newer) in [
            ("0.1.9", "0.1.10"),
            ("0.2.0-beta.2", "0.2.0-beta.10"),
            ("0.2.0-beta.10", "0.2.0-rc.1"),
            ("0.2.0-rc.1", "0.2.0"),
        ] {
            assert_eq!(compare(older, newer), Ordering::Less, "{older} {newer}");
        }
    }

    #[test]
    fn it_asks_once_a_day_unless_it_is_off() {
        let mut updates = Updates::new(false, None);
        assert!(updates.is_due(5 * DAY));
        updates.checked = Some(5 * DAY);
        assert!(!updates.is_due(5 * DAY + 60) && updates.is_due(6 * DAY));
        updates.off = true;
        assert!(!updates.is_due(6 * DAY));
    }
}
