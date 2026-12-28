//! From where the user's devices reach this computer, the steps to have them do
//! it from anywhere, and below them the addresses.

use std::net::IpAddr;
use std::rc::Rc;

use mphant_desk::anywhere::{
    self, Anywhere, AnywhereFacts, AnywhereHelp, TAILSCALE, anywhere, shell_command,
};
use mphant_protocol::DeviceKind;

use crate::app::App;
use crate::form::{Control, Row, Section};
use crate::hub;
use crate::l10n::{japanese, tr};
use crate::localhub::Reach;

pub fn title() -> &'static str {
    tr("Use from anywhere", "どこからでも使う")
}

/// The guide as far as it is done on this computer.
fn guide(app: &App) -> Anywhere {
    let state = app.state.borrow();
    let own = state.machines.iter().find(|machine| machine.is_local());
    let phones = own
        .and_then(|own| own.devices.as_ref())
        .into_iter()
        .flatten();
    let phones = phones.filter(|d| matches!(d.kind, DeviceKind::Phone | DeviceKind::Tablet));
    let came = phones.clone().max_by_key(|phone| phone.from_anywhere);
    let came = came.filter(|phone| phone.from_anywhere.is_some());
    let reach = state
        .here
        .reach
        .as_ref()
        .and_then(|reach| reach.as_ref().ok());
    let facts = AnywhereFacts {
        mac: false,
        installed: state.here.tailscale,
        on: reach.is_some_and(|reach| reach.tailscale.is_some()),
        phone: phones.count() > 0,
        came: came.map(|phone| phone.name.clone()),
    };
    anywhere(&facts, japanese())
}

/// In a line, for the row that leads there.
pub fn detail(app: &App) -> String {
    match &app.state.borrow().here.reach {
        Some(Ok(reach)) if reach.ips.is_empty() && reach.tailscale.is_none() => {
            tr("Connect to a network", "ネットワークに接続してください").to_owned()
        }
        Some(Ok(_)) => guide(app).state,
        Some(Err(why)) => why.clone(),
        None => String::new(),
    }
}

/// What stands over the steps.
pub fn about() -> String {
    anywhere(&AnywhereFacts::default(), japanese()).about
}

pub fn sections(app: &App) -> Vec<Section> {
    let state = app.state.borrow();
    let mut sections = addresses(state.here.reach.as_ref());
    if matches!(state.here.reach, Some(Ok(_))) {
        // What is wrong stands first.
        let wrong = sections.first().and_then(|section| section.rows.first());
        let at = usize::from(wrong.is_some_and(|row| row.wrong));
        sections.insert(at, steps(guide(app)));
    }
    sections
}

fn steps(guide: Anywhere) -> Section {
    let rows = guide.steps.into_iter().enumerate().map(|(at, step)| {
        let (id, control) = match step.help {
            None => ("", Control::None),
            Some(AnywhereHelp::Code) => ("code", Control::Code(TAILSCALE)),
            Some(help) => (
                match help {
                    AnywhereHelp::Install => "install",
                    AnywhereHelp::SignIn => "sign-in",
                    _ => "phone",
                },
                Control::Button(help.title(false, japanese())),
            ),
        };
        let icon = if step.done { "circle-check" } else { "circle" };
        Row::new(
            &format!("step:{id}:{at}"),
            icon,
            &step.title,
            &step.detail,
            control,
        )
    });
    Section::new(&guide.state, rows.collect())
}

/// Does what the button of a step says.
pub fn help(app: &Rc<App>, step: &str) {
    let help = match step.split(':').next().unwrap_or_default() {
        "install" => AnywhereHelp::Install,
        "sign-in" => AnywhereHelp::SignIn,
        "phone" => {
            app.close_settings();
            return app.add_phone_for_guide();
        }
        _ => return,
    };
    let command = shell_command(help, japanese()).expect("a shell does this");
    if app.run_here(command) {
        app.close_settings();
    } else {
        crate::widgets::open_link(anywhere::TAILSCALE, None);
    }
}

fn addresses(reach: Option<&Result<Reach, String>>) -> Vec<Section> {
    let wrong = |title: &str, detail: &str| {
        let row = Row {
            wrong: true,
            ..Row::new("problem", "circle-alert", title, detail, Control::None)
        };
        Section::new("", vec![row])
    };
    let reach = match reach {
        Some(Ok(reach)) => reach,
        Some(Err(why)) => {
            let title = tr("The hub did not answer", "ハブが応答しません");
            return vec![wrong(title, why)];
        }
        None => return Vec::new(),
    };
    let address = |id: &str, icon, ip: IpAddr, detail: &str| {
        let port = reach.port;
        let port = tr(format!("Port {port}"), format!("ポート {port}"));
        Row::new(id, icon, &ip.to_string(), detail, Control::Says(port))
    };
    let mut sections = Vec::new();
    if let Some(warning) = &reach.warning {
        let alone = reach.ips.is_empty() && reach.tailscale.is_none();
        let title = if alone {
            tr(
                "Connect to a network, or turn Tailscale on",
                "ネットワークに接続するか、Tailscaleをオンにしてください",
            )
        } else {
            tr(
                "Let mphd through the firewall",
                "ファイアウォールでmphdの受信を許可してください",
            )
        };
        hub::other(format!("{}: {}", warning.problem, warning.hint));
        let why = tr(
            "Other machines do not reach this one",
            "ほかのマシンから接続できません",
        );
        sections.push(wrong(title, why));
    }
    if !reach.ips.is_empty() {
        let rows = reach.ips.iter().enumerate().map(|(index, ip)| {
            // The name leads to all of them.
            let name = reach.name.as_deref().filter(|_| index == 0);
            address(
                &format!("ip:{index}"),
                "globe",
                *ip,
                name.unwrap_or_default(),
            )
        });
        let title = tr("On this network", "このネットワーク");
        sections.push(Section::new(title, rows.collect()));
    }
    if let Some(ip) = reach.tailscale {
        let row = address("tailscale", "waypoints", ip, "");
        sections.push(Section::new("Tailscale", vec![row]));
    }
    sections
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::localhub::Warning;

    fn reach() -> Reach {
        Reach {
            port: 4748,
            name: Some("studio.local".into()),
            ips: vec!["192.168.1.20".parse().unwrap(), "10.0.0.7".parse().unwrap()],
            tailscale: None,
            warning: None,
        }
    }

    /// The titles and the second lines of all rows.
    fn shown(reach: Reach) -> Vec<(String, String)> {
        let sections = addresses(Some(&Ok(reach))).into_iter();
        let rows = sections.flat_map(|section| section.rows);
        rows.map(|row| (row.title, row.detail)).collect()
    }

    #[test]
    fn the_page_shows_every_address() {
        let on = |title: &str, detail: &str| (title.to_owned(), detail.to_owned());
        let home = shown(reach());
        assert_eq!(home[0], on("192.168.1.20", "studio.local"));
        assert_eq!(home[1], on("10.0.0.7", ""));
        assert_eq!(home.len(), 2);
        let anywhere = Reach {
            tailscale: Some("100.101.102.103".parse().unwrap()),
            ..reach()
        };
        let row = on("100.101.102.103", "");
        assert_eq!(shown(anywhere).last(), Some(&row));
    }

    #[test]
    fn what_is_wrong_stands_first() {
        let nowhere = shown(Reach {
            ips: Vec::new(),
            warning: Some(Warning {
                problem: "this machine is on no network".into(),
                hint: "connect it to a network".into(),
            }),
            ..reach()
        });
        assert_eq!(nowhere[0].0, "Connect to a network, or turn Tailscale on");
        assert_eq!(nowhere.len(), 1);
    }
}
