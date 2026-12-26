//! How the hub on this computer is reached: directly, and through which
//! relay where that does not work. Which one another machine uses is set
//! there.

use crate::form::{Control, Row, Section};
use crate::l10n::tr;
use crate::localhub::{Choice, Relay};

/// In a line, for the row that leads there.
pub fn detail(relay: Option<&Result<Relay, String>>) -> String {
    match relay {
        Some(Ok(relay)) => match relay.choice {
            Choice::Public => tr(
                "Directly, else through the public relay",
                "直接、または公開の中継経由",
            ),
            Choice::Own => tr(
                "Directly, else through your own relay",
                "直接、または自分の中継経由",
            ),
            Choice::Off => tr("Only directly", "直接のみ"),
        }
        .to_owned(),
        Some(Err(why)) => why.clone(),
        None => String::new(),
    }
}

/// The three choices; `picked` is chosen but needs an address first.
pub fn sections(relay: Option<&Result<Relay, String>>, picked: Option<Choice>) -> Vec<Section> {
    let relay = match relay {
        Some(Ok(relay)) => relay,
        Some(Err(why)) => {
            let row = Row {
                wrong: true,
                ..Row::new(
                    "problem",
                    "circle-alert",
                    tr("The hub did not answer", "ハブが応答しません"),
                    why,
                    Control::None,
                )
            };
            return vec![Section::new(tr("Relay", "中継"), vec![row])];
        }
        None => return Vec::new(),
    };
    let chosen = picked.unwrap_or(relay.choice);
    let row = |id, choice, title, detail| {
        let control = match choice {
            Choice::Own if chosen == choice => Control::Relay {
                url: match relay.choice {
                    Choice::Own => relay.url.clone().unwrap_or_default(),
                    _ => String::new(),
                },
                has_token: relay.token,
            },
            _ => Control::Radio(chosen == choice),
        };
        Row::new(id, "waypoints", title, detail, control)
    };
    let rows = vec![
        row(
            "relay:public",
            Choice::Public,
            tr("Public relay", "公開の中継"),
            tr(
                "Free, run by n0. It sees the addresses of your devices, when they talk and how much, never what.",
                "無料。n0が運営しています。デバイスのアドレスと、通信の時刻と量は見えますが、中身は見えません。",
            ),
        ),
        row(
            "relay:own",
            Choice::Own,
            tr("My own relay", "自分の中継"),
            tr(
                "Only this one is used, and no public service is asked for the way",
                "この中継だけを使い、公開サービスには問い合わせません",
            ),
        ),
        row(
            "relay:off",
            Choice::Off,
            tr("No relay", "中継を使わない"),
            tr(
                "Only direct ways. From some networks your devices will not reach this computer.",
                "直接の接続だけを使います。ネットワークによっては、このパソコンにつながりません。",
            ),
        ),
    ];
    let note = match &relay.problem {
        Some(problem) => problem.clone(),
        None if looks_for_relay(relay) => tr("Connecting…", "接続中…").to_owned(),
        None => String::new(),
    };
    vec![Section {
        note,
        ..Section::new(tr("Relay", "中継"), rows)
    }]
}

pub fn choice(id: &str) -> Option<Choice> {
    Some(match id {
        "relay:public" => Choice::Public,
        "relay:own" => Choice::Own,
        "relay:off" => Choice::Off,
        _ => return None,
    })
}

/// The hub is not connected to its relay yet, and nothing is wrong so far.
pub fn looks_for_relay(relay: &Relay) -> bool {
    relay.connected == Some(false) && relay.problem.is_none()
}
