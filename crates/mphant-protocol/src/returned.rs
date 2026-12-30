//! What the user is told once the sessions of a machine are back that ended with
//! the process that held them ([`crate::ServerMessage::Notice`]): made in one place
//! for the hub, which says it in English, and for the apps, in their language.

use serde::{Deserialize, Serialize};

/// The most names one sentence has, and the letters one of them.
const NAMED: usize = 5;
const NAME: usize = 40;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Returned {
    /// The computer is a Mac.
    #[serde(default)]
    pub mac: bool,
    /// The computer was restarted. Else only what held the sessions ended, as when
    /// the user logs out.
    #[serde(default)]
    pub restarted: bool,
    /// How many sessions are back.
    #[serde(default)]
    pub back: u32,
    /// The names of those that were at work or had a question open.
    #[serde(default)]
    pub cut: Vec<String>,
    #[serde(default)]
    pub lost: Vec<NotBack>,
}

/// A session that did not come back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotBack {
    pub name: String,
    pub why: NotBackWhy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NotBackWhy {
    /// Its folder is gone.
    Folder {
        path: String,
    },
    /// Its agent has not got the conversation any more.
    Conversation {
        agent: String,
    },
    NotInstalled {
        agent: String,
    },
    /// Signed out, its agent would open a browser.
    SignedOut {
        agent: String,
    },
    /// Another session has its conversation open.
    Open {
        session: String,
    },
    /// Its agent ended at once. The session is there, with what that said.
    Screen {
        agent: String,
    },
    /// All sessions ended while it was opened.
    Blamed,
    /// All sessions ended again soon after they were back.
    Again,
    /// For another reason, or for one of a newer hub's.
    #[serde(other)]
    Other,
}

impl NotBackWhy {
    /// What is said of `names`, which all have this reason.
    fn sentence(&self, names: &str, one: bool, japanese: bool) -> String {
        let is = if one { "is" } else { "are" };
        let stays = if one { "stays" } else { "stay" };
        match (self, japanese) {
            (Self::Folder { path }, false) => {
                format!("{names} {is} not back: the folder {path} is gone.")
            }
            (Self::Folder { path }, true) => {
                format!("{names}は開いていません。フォルダ {path} がありません。")
            }
            (Self::Conversation { agent }, false) => {
                format!("{names} {is} not back: {agent} has the conversation no more.")
            }
            (Self::Conversation { agent }, true) => {
                format!("{names}は開いていません。{agent}に会話が残っていません。")
            }
            (Self::NotInstalled { agent }, false) => {
                format!("Install {agent} to go on with {names}.")
            }
            (Self::NotInstalled { agent }, true) => {
                format!("{names}を続けるには、{agent}をインストールしてください。")
            }
            (Self::SignedOut { agent }, false) => {
                format!("Sign in to {agent} to go on with {names}.")
            }
            (Self::SignedOut { agent }, true) => {
                format!("{names}を続けるには、{agent}にサインインしてください。")
            }
            (Self::Open { session }, false) => {
                format!("The conversation of {names} is open in session {session}.")
            }
            (Self::Open { session }, true) => {
                format!("{names}の会話はセッション{session}で開いています。")
            }
            (Self::Screen { agent }, false) => {
                format!("Look into {names}: {agent} ended as it started.")
            }
            (Self::Screen { agent }, true) => {
                format!("{names}を確認してください。{agent}が起動直後に終了しました。")
            }
            (Self::Blamed, false) => {
                format!("{names} {stays} closed: all sessions ended as it was opened.")
            }
            (Self::Blamed, true) => {
                format!("{names}は閉じたままです。開いたときに、すべてのセッションが終了しました。")
            }
            (Self::Again, false) => {
                format!("{names} {stays} closed: all sessions ended again soon after.")
            }
            (Self::Again, true) => {
                format!("{names}は閉じたままです。開き直した直後に、すべて終了しました。")
            }
            (Self::Other, false) => format!("{names} {is} not back."),
            (Self::Other, true) => format!("{names}は開いていません。"),
        }
    }
}

impl Returned {
    /// The title of the notice and what it says.
    pub fn sentences(&self, japanese: bool) -> (String, String) {
        let title = match (self.restarted, self.mac, japanese) {
            (true, true, false) => "This Mac was restarted",
            (true, false, false) => "This computer was restarted",
            (false, true, false) => "The sessions on this Mac were cut off",
            (false, false, false) => "The sessions on this computer were cut off",
            (true, true, true) => "このMacが再起動しました",
            (true, false, true) => "このパソコンが再起動しました",
            (false, true, true) => "このMacのセッションが中断されました",
            (false, false, true) => "このパソコンのセッションが中断されました",
        };
        let mut said = Vec::new();
        let cut: Vec<&str> = self.cut.iter().map(String::as_str).collect();
        let named = names(&cut, japanese);
        let were = if cut.len() == 1 { "was" } else { "were" };
        match (self.back, japanese) {
            (0, false) if !cut.is_empty() => said.push(format!("{named} {were} at work.")),
            (0, _) if cut.is_empty() => {}
            (0, _) => said.push(format!("{named}は作業中でした。")),
            (back, false) => {
                let mut text = match back {
                    1 => "1 session is back".to_owned(),
                    _ => format!("{back} sessions are back"),
                };
                if !cut.is_empty() {
                    text += &format!("; {named} {were} at work");
                }
                said.push(text + ".");
            }
            (back, true) => {
                let mut text = format!("{back}件のセッションが戻りました。");
                if !cut.is_empty() {
                    text += &format!("{named}は作業中でした。");
                }
                said.push(text);
            }
        }
        let mut rest: Vec<&NotBack> = self.lost.iter().collect();
        while let Some(first) = rest.first().copied() {
            let (same, others) = rest.into_iter().partition(|lost| lost.why == first.why);
            rest = others;
            let same: Vec<&str> = Vec::from_iter(same.iter().map(|lost: &&NotBack| &*lost.name));
            let names = names(&same, japanese);
            said.push(first.why.sentence(&names, same.len() == 1, japanese));
        }
        let waits = |lost: &NotBack| {
            !matches!(
                lost.why,
                NotBackWhy::Conversation { .. }
                    | NotBackWhy::Open { .. }
                    | NotBackWhy::Screen { .. }
            )
        };
        if self.lost.iter().any(waits) {
            let way = match japanese {
                false => "What was said is in Earlier conversations.",
                true => "それまでの会話は「以前の会話」から開けます。",
            };
            said.push(way.to_owned());
        }
        let between = if japanese { "" } else { " " };
        (title.to_owned(), said.join(between))
    }
}

/// `miniphant, notes and web`, or the first of them with how many more there are.
fn names(all: &[&str], japanese: bool) -> String {
    let short = |name: &&str| match name.char_indices().nth(NAME) {
        Some((end, _)) => format!("{}…", &name[..end]),
        None => (*name).to_owned(),
    };
    let more = all.len().saturating_sub(NAMED);
    let shown: Vec<String> = all.iter().take(NAMED).map(short).collect();
    match (&shown[..], japanese) {
        (_, false) if more > 0 => format!("{} and {more} more", shown.join(", ")),
        (_, true) if more > 0 => format!("{}ほか{more}件", shown.join("、")),
        ([first, last], true) => format!("{first}と{last}"),
        (_, true) => shown.join("、"),
        ([before @ .., last], false) if !before.is_empty() => {
            format!("{} and {last}", before.join(", "))
        }
        _ => shown.concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn returned(back: u32, cut: &[&str], lost: Vec<(&str, NotBackWhy)>) -> Returned {
        let lost = lost.into_iter().map(|(name, why)| NotBack {
            name: name.to_owned(),
            why,
        });
        Returned {
            mac: true,
            restarted: true,
            back,
            cut: cut.iter().map(|name| (*name).to_owned()).collect(),
            lost: lost.collect(),
        }
    }

    #[test]
    fn a_restart_is_told_in_both_languages_with_who_was_at_work() {
        let five = returned(5, &["miniphant", "notes"], Vec::new());
        assert_eq!(
            five.sentences(false),
            (
                "This Mac was restarted".to_owned(),
                "5 sessions are back; miniphant and notes were at work.".to_owned()
            )
        );
        assert_eq!(
            five.sentences(true),
            (
                "このMacが再起動しました".to_owned(),
                "5件のセッションが戻りました。miniphantとnotesは作業中でした。".to_owned()
            )
        );
        let one = returned(1, &["miniphant"], Vec::new()).sentences(false).1;
        assert_eq!(one, "1 session is back; miniphant was at work.");
    }

    #[test]
    fn what_is_not_back_is_named_with_the_reason_once_for_all_that_share_it() {
        let folder = |path: &str| NotBackWhy::Folder { path: path.into() };
        let some = returned(
            2,
            &[],
            vec![
                ("web", NotBackWhy::Again),
                ("notes", folder("/Volumes/Work/notes")),
                ("api", NotBackWhy::Again),
            ],
        );
        assert_eq!(
            some.sentences(false).1,
            "2 sessions are back. web and api stay closed: all sessions ended again soon after. \
             notes is not back: the folder /Volumes/Work/notes is gone. \
             What was said is in Earlier conversations."
        );
        let said = some.sentences(true).1;
        assert!(said.contains("webとapiは閉じたままです。"), "{said}");
        assert!(said.ends_with("「以前の会話」から開けます。"), "{said}");
    }

    #[test]
    fn many_long_names_stay_a_short_sentence() {
        let long = "x".repeat(300);
        let all = [long.as_str(); 60];
        let some = returned(60, &all, Vec::new());
        for japanese in [false, true] {
            let said = some.sentences(japanese).1;
            assert!(said.chars().count() < 300, "{said}");
            assert!(said.contains("55"), "{said}");
        }
    }

    #[test]
    fn a_reason_of_a_newer_hub_still_names_the_session() {
        let read: NotBack =
            serde_json::from_str(r#"{"name":"web","why":{"kind":"struck","by":"lightning"}}"#)
                .unwrap();
        assert_eq!(read.why, NotBackWhy::Other);
        let said = returned(0, &[], vec![("web", read.why)]).sentences(false).1;
        assert!(said.starts_with("web is not back."), "{said}");
    }
}
