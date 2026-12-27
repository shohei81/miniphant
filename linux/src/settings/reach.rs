//! Where other machines find the hub on this computer: on the network both
//! are on, and from anywhere on the user's Tailscale network. There is nothing
//! to choose.

use std::net::IpAddr;

use crate::form::{Control, Row, Section};
use crate::hub;
use crate::l10n::tr;
use crate::localhub::Reach;

/// In a line, for the row that leads there.
pub fn detail(reach: Option<&Result<Reach, String>>) -> String {
    match reach {
        Some(Ok(reach)) if reach.tailscale.is_some() => tr(
            "From anywhere, over Tailscale",
            "どこからでも（Tailscale経由）",
        )
        .to_owned(),
        Some(Ok(reach)) if reach.ips.is_empty() => {
            tr("Connect to a network", "ネットワークに接続してください").to_owned()
        }
        Some(Ok(_)) => tr("On the same network", "同じネットワークから").to_owned(),
        Some(Err(why)) => why.clone(),
        None => String::new(),
    }
}

pub fn sections(reach: Option<&Result<Reach, String>>) -> Vec<Section> {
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
    let tailscale = match reach.tailscale {
        Some(ip) => address(
            "tailscale",
            "waypoints",
            ip,
            tr("Reached from anywhere", "どこからでも接続できます"),
        ),
        None => Row::new(
            "tailscale",
            "waypoints",
            tr("Off here", "このデバイスではオフ"),
            tr(
                "Turn it on here and on your devices to reach this computer from anywhere.",
                "このデバイスと使うデバイスの両方でオンにすると、どこからでも接続できます。",
            ),
            Control::None,
        ),
    };
    sections.push(Section::new("Tailscale", vec![tailscale]));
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
        let sections = sections(Some(&Ok(reach))).into_iter();
        let rows = sections.flat_map(|section| section.rows);
        rows.map(|row| (row.title, row.detail)).collect()
    }

    #[test]
    fn the_page_shows_every_address_and_whether_tailscale_is_on() {
        let on = |title: &str, detail: &str| (title.to_owned(), detail.to_owned());
        let home = shown(reach());
        assert_eq!(home[0], on("192.168.1.20", "studio.local"));
        assert_eq!(home[1], on("10.0.0.7", ""));
        assert_eq!(home[2].0, "Off here");
        assert_eq!(detail(Some(&Ok(reach()))), "On the same network");
        let anywhere = Reach {
            tailscale: Some("100.101.102.103".parse().unwrap()),
            ..reach()
        };
        assert!(detail(Some(&Ok(anywhere.clone()))).contains("Tailscale"));
        let row = on("100.101.102.103", "Reached from anywhere");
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
        assert_eq!(nowhere[1].0, "Off here");
        assert_eq!(nowhere.len(), 2);
    }
}
