//! A machine: its name, and a check of the connection to it.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use mphant_client::Route;
use mphant_client::check::{Checked, Hint};

use crate::app::App;
use crate::l10n::tr;
use crate::widgets::{self, Pill, Sheet};

pub fn rename(app: &Rc<App>, machine: &str) {
    let current = app
        .state
        .borrow()
        .machine(machine)
        .and_then(|m| m.custom_name.clone())
        .unwrap_or_default();
    let sheet = Sheet::new(
        tr("Rename machine", "マシンの名前を変更"),
        tr(
            "The name is only used in this app. Leave it empty to use the hub's name.",
            "名前はこのアプリの中だけで使います。空にするとハブの名前になります。",
        ),
        380,
    );
    let name = widgets::entry("");
    name.set_text(&current);
    sheet
        .content
        .append(&widgets::field(tr("Name", "名前"), &name, None));
    sheet.cancel(tr("Cancel", "キャンセル"));
    let button = widgets::pill(tr("Rename", "変更"), Pill::Primary);
    let (weak, dialog, id) = (Rc::downgrade(app), sheet.dialog.clone(), machine.to_owned());
    let renaming = name.clone();
    button.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.rename(&id, &renaming.text());
        }
        dialog.close();
    });
    widgets::submits(&button, &[name.upcast_ref()]);
    sheet.actions.append(&button);
    sheet.present(&app.window);
}

/// Connects to a machine once from the network this computer is on now and
/// says whether that reached the paired hub, by which route and with what
/// access, or what to check.
pub fn check(app: &Rc<App>, machine: &str) {
    let Some(name) = app.state.borrow().machine(machine).map(|m| m.name()) else {
        return;
    };
    let sheet = Sheet::new(
        &tr(
            format!("Connection to “{name}”"),
            format!("「{name}」への接続"),
        ),
        "",
        440,
    );
    // What the check found comes in after the sheet opened.
    sheet.grows(440);
    let body = widgets::vbox(12);
    sheet.content.append(&body);
    sheet.cancel(tr("Done", "閉じる"));
    let again = widgets::pill(tr("Check again", "もう一度確認"), Pill::Normal);
    sheet.actions.prepend(&again);
    // Weak: the button's own handler holds this.
    let run: Rc<dyn Fn()> = Rc::new({
        let (weak, id) = (Rc::downgrade(app), machine.to_owned());
        let (body, again) = (body.downgrade(), again.downgrade());
        move || {
            let (Some(app), Some(body), Some(again)) =
                (weak.upgrade(), body.upgrade(), again.upgrade())
            else {
                return;
            };
            while let Some(child) = body.first_child() {
                body.remove(&child);
            }
            let Some(checking) = app.check_connection(&id) else {
                body.append(&widgets::error_line(tr(
                    "There is no login for this machine to check.",
                    "このマシンに接続するためのログインがありません。",
                )));
                return;
            };
            body.append(&widgets::loading_line(tr(
                "Connecting from the network this computer is on now…",
                "このコンピュータの今のネットワークから接続しています…",
            )));
            again.set_sensitive(false);
            let (body, again, name) = (body.clone(), again.clone(), name.clone());
            glib::spawn_future_local(async move {
                let checked = checking.await;
                while let Some(child) = body.first_child() {
                    body.remove(&child);
                }
                for line in check_lines(&checked, &name) {
                    body.append(&line);
                }
                again.set_sensitive(true);
            });
        }
    });
    again.connect_clicked({
        let run = run.clone();
        move |_| run()
    });
    run();
    sheet.present(&app.window);
}

fn check_lines(checked: &Checked, name: &str) -> Vec<gtk::Widget> {
    let wrapped =
        |text: &str, classes: &[&str]| widgets::text(text, classes).upcast::<gtk::Widget>();
    match checked {
        Checked::Reached { route, control } => {
            let route = match route {
                Route::Local => tr("On this computer", "このパソコンの中"),
                Route::Peer { relayed: false } => tr("Direct", "直接"),
                Route::Peer { relayed: true } => tr("Through a relay", "中継経由"),
                Route::Ssh => "SSH",
            };
            let access = if *control {
                tr(
                    "This computer may type in its sessions and start them.",
                    "このパソコンからセッションを操作し、新しく始められます。",
                )
            } else {
                tr(
                    "This computer may only watch.",
                    "このパソコンからは表示だけができます。",
                )
            };
            vec![
                wrapped(
                    &tr(
                        format!("Reached {name}: the same hub this computer was added to."),
                        format!("{name}につながりました。追加したときと同じハブです。"),
                    ),
                    &["body"],
                ),
                widgets::field(
                    tr("How it is reached", "接続方法"),
                    &widgets::text(route, &["body"]),
                    None,
                )
                .upcast(),
                widgets::field(
                    tr("In the sessions", "セッションでできること"),
                    &widgets::text(access, &["body"]),
                    None,
                )
                .upcast(),
            ]
        }
        Checked::Unreached(unreached) => {
            let hints = unreached.hints();
            let mut lines = if let [hint @ (Hint::Revoked | Hint::Outdated)] = hints[..] {
                vec![widgets::error_line(&hint_text(hint, name)).upcast()]
            } else {
                let mut lines: Vec<gtk::Widget> = vec![
                    widgets::error_line(&tr(
                        format!("Could not reach {name}. Check:"),
                        format!("{name}につながりませんでした。次を確認してください:"),
                    ))
                    .upcast(),
                ];
                lines.extend(
                    hints
                        .iter()
                        .map(|hint| wrapped(&format!("• {}", hint_text(*hint, name)), &["body"])),
                );
                lines
            };
            lines.push(wrapped(&unreached.detail, &["detail"]));
            lines
        }
    }
}

/// What to check, for one hint of a failed check. None says to trust another
/// certificate.
fn hint_text(hint: Hint, name: &str) -> String {
    let (english, japanese) = match hint {
        Hint::Revoked => (
            format!("{name} does not let this computer in any more: it was removed there in Settings › Devices."),
            format!("{name}はこのパソコンの接続を受け付けません。そのマシンの設定 › デバイスで削除されています。"),
        ),
        Hint::Outdated => (
            format!("Miniphant on {name} is too old for this app. Update it there."),
            format!("{name}のMiniphantが古すぎます。そのマシンで更新してください。"),
        ),
        Hint::OtherHub => (
            "Who answers in its place. It is not the hub this computer was added to, and nothing was sent to it.".to_owned(),
            "応答している相手。追加したときのハブではないため、何も送っていません。".to_owned(),
        ),
        Hint::HubAwake => (
            format!("That {name} is awake and its hub is running."),
            format!("{name}がスリープしておらず、ハブが動いていること。"),
        ),
        Hint::NoRelay => (
            format!("The relay of {name}. It uses none, so only its own network leads to it: choose one there in Settings › Relay."),
            format!("{name}の中継。使わない設定のため、同じネットワークからしかつながりません。そのマシンの設定 › 中継で選べます。"),
        ),
        Hint::Offline => (
            "That this computer is online, on a network that lets it out.".to_owned(),
            "このパソコンがインターネットにつながっていること。".to_owned(),
        ),
        Hint::RelayReachable => (
            format!("That the relay of {name} is up and reachable from this network."),
            format!("{name}の中継が動いていて、このネットワークから届くこと。"),
        ),
        Hint::NotAdmitted => (
            format!("The token of the relay. It does not let this computer in: set it on {name} in Settings › Relay."),
            format!("中継のトークン。中継がこのパソコンを通していません。{name}の設定 › 中継で設定してください。"),
        ),
    };
    tr(english, japanese)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_failed_check_says_never_asks_to_add_again_or_to_trust_another_certificate() {
        for hint in [
            Hint::Revoked,
            Hint::Outdated,
            Hint::OtherHub,
            Hint::HubAwake,
            Hint::NoRelay,
            Hint::Offline,
            Hint::RelayReachable,
            Hint::NotAdmitted,
        ] {
            let text = hint_text(hint, "studio").to_lowercase();
            for advice in ["add it again", "pair", "certificate", "turn off", "disable"] {
                assert!(!text.contains(advice), "{hint:?}: {text}");
            }
        }
    }
}
