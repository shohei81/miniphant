//! What went wrong, as a kind, and the sentence the apps say of it in their
//! language: what helps comes first.

use serde::{Deserialize, Serialize};

/// Why the hub did not do what it was told, by what helps.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Why {
    /// The file, the folder or the conversation is not there.
    Missing,
    /// The system lets the hub not read or write it.
    Denied,
    /// The machine's disk is full.
    Full,
    /// It is not in the folder of the session.
    Outside,
    /// The device may only watch.
    WatchOnly,
    /// The session has ended.
    NoSession,
    /// The agent asks something first.
    Asks,
    /// Something in the agent's own screen has to be done by hand.
    Screen,
    /// It is about to be possible.
    Soon,
    /// The conversation is open in another session.
    Open,
    /// git is not on the machine.
    NoGit,
    NoRepository,
    /// The repository has no commit to begin with.
    NoCommit,
    /// The branch cannot have this name, or is in use.
    Branch,
    /// Not everything in the working tree is committed on a branch.
    Uncommitted,
    /// Another session works in the working tree.
    Shared,
    /// The working tree is one to remove by hand.
    Kept,
    TooLarge,
    /// No program serves a page there.
    NoPage,
    /// The hub is too old for it.
    Outdated,
    /// The agent is not on the machine.
    NotInstalled {
        agent: String,
    },
    /// Its program was installed where a new shell does not find it.
    NotOnPath {
        program: String,
    },
    /// The hub can do neither for the agent.
    SetUpByHand {
        agent: String,
    },
    SignedOut {
        agent: String,
    },
    /// The agent does not say whether it is signed in, and its start could be
    /// a sign-in.
    MaybeSignedOut {
        agent: String,
    },
    /// The hub cannot list the agent's models: it knows how for another
    /// version, `lists`, than the one there is.
    NoModels {
        agent: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lists: Option<String>,
    },
    /// The agent has no such model, but some like these.
    NoSuchModel {
        agent: String,
        has: Vec<String>,
    },
    /// Which efforts there are depends on the model.
    ModelToo {
        agent: String,
    },
    /// The agent takes no other model while it runs.
    ModelAtStart {
        agent: String,
    },
    /// The agent goes on with the effort it had.
    EffortLater {
        agent: String,
    },
    /// The model has no such effort, but these, or none to choose.
    NoSuchEffort {
        model: String,
        has: Vec<String>,
    },
    /// The hub cannot go on with a conversation of the agent.
    ResumeThere {
        agent: String,
    },
    /// The user's own settings for the agent, in a variable, are no JSON.
    BadSettings {
        variable: String,
    },
    /// Of a newer hub.
    #[serde(other)]
    Other,
}

/// What went wrong between an app and a machine, by what helps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// The hub refused, for a reason it names or not.
    Refused(Option<Why>),
    /// The machine or its hub is silent, or the connection broke.
    Away,
    /// The hub does not know this device any more.
    Rejected,
    /// The hub is not the one this device was added to.
    Untrusted,
    /// The invitation was used, or is out of date.
    Used,
    /// The hub is too old for this app.
    Outdated,
    /// `ssh` has something to ask.
    SignIn,
    /// The machine hung up as this device signed in over SSH.
    HungUp,
    /// The machine shows another SSH key than before.
    HostKey,
    /// Not the name of a host.
    NoHost,
    NoHub,
    HubStopped,
    /// The machine's SSH server forwards no connections.
    ForwardingOff,
    /// Anything else, of the system or of a program.
    Other,
}

impl Trouble {
    /// What to say of it, in English or Japanese; none when only what was said
    /// can tell.
    pub fn sentence(&self, japanese: bool) -> Option<String> {
        let (english, words) = match self {
            Self::Refused(Some(why)) => return why.sentence(japanese),
            Self::Refused(None) | Self::Other => return None,
            Self::Away => (
                "Try again once the machine answers: it is silent.",
                "マシンが応答したら、もう一度試してください。今は応答がありません。",
            ),
            Self::Rejected => (
                "Add this device on that machine again: it was removed there.",
                "相手のマシンで、このデバイスをもう一度追加してください。登録が削除されています。",
            ),
            Self::Untrusted => (
                "Check Miniphant on that machine: it shows another certificate than before.",
                "相手のマシンのMiniphantを確認してください。証明書が以前と異なります。",
            ),
            Self::Used => (
                "Make a new link there: each works once, for 10 minutes.",
                "相手のマシンで新しいリンクを作ってください。リンクは10分間、1回だけ使えます。",
            ),
            Self::Outdated => (
                "Update Miniphant on that machine: this app is newer.",
                "相手のマシンのMiniphantを更新してください。このアプリより古いバージョンです。",
            ),
            Self::SignIn => (
                "Sign in to the machine with ssh in a terminal first.",
                "先に、ターミナルのsshでマシンにサインインしてください。",
            ),
            Self::HungUp => (
                "Let your user sign in over SSH on that machine: it hung up. On a Mac: System Settings › General › Sharing › Remote Login.",
                "相手のマシンで、自分のユーザーのSSHログインを許可してください。サインイン中に切断されました。Macでは「システム設定 › 一般 › 共有 › リモートログイン」で許可できます。",
            ),
            Self::HostKey => (
                "Run ssh to that machine in a terminal: it shows another key than before.",
                "ターミナルでsshを実行して確認してください。マシンの鍵が以前と異なります。",
            ),
            Self::NoHost => (
                "Type a host as ssh takes it, e.g. studio.local.",
                "sshで使えるホスト名を入力してください（例: studio.local）。",
            ),
            Self::NoHub => (
                "Install Miniphant on that machine first.",
                "先に、相手のマシンにMiniphantをインストールしてください。",
            ),
            Self::HubStopped => (
                "Start mphd on that machine, then try again.",
                "相手のマシンでmphdを起動してから、もう一度試してください。",
            ),
            Self::ForwardingOff => (
                "Set “AllowTcpForwarding yes” in the sshd_config of that machine.",
                "相手のマシンのsshd_configで「AllowTcpForwarding yes」を設定してください。",
            ),
        };
        Some(if japanese { words } else { english }.to_owned())
    }
}

impl Why {
    /// As [`Trouble::sentence`].
    pub fn sentence(&self, japanese: bool) -> Option<String> {
        if let Some((english, words)) = self.fixed() {
            return Some(if japanese { words } else { english }.to_owned());
        }
        let both = |english: String, words: String| Some(if japanese { words } else { english });
        match self {
            Self::NotInstalled { agent } => both(
                format!("Install {agent} on that machine first."),
                format!("先に、相手のマシンに{agent}をインストールしてください。"),
            ),
            Self::NotOnPath { program } => both(
                format!("Put the folder of {program} on your PATH, then open a new shell."),
                format!("{program}のフォルダをPATHに追加してから、新しいシェルを開いてください。"),
            ),
            Self::SetUpByHand { agent } => both(
                format!("Install {agent} and sign in to it in a shell."),
                format!("{agent}のインストールとサインインは、シェルで行ってください。"),
            ),
            Self::SignedOut { agent } => both(
                format!("Sign in to {agent} first."),
                format!("先に{agent}にサインインしてください。"),
            ),
            Self::MaybeSignedOut { agent } => both(
                format!("Start {agent} in a shell to see whether it is signed in."),
                format!("シェルで{agent}を起動して、サインイン済みか確認してください。"),
            ),
            Self::NoModels {
                agent,
                version,
                lists,
            } => {
                let (mut english, mut words) = (
                    format!("Choose the model in {agent} itself."),
                    format!("モデルは{agent}の画面で選んでください。"),
                );
                if let (Some(version), Some(lists)) = (version, lists) {
                    english = format!(
                        "Choose the model in {agent} itself: here it works with {agent} {lists}, and this is {version}."
                    );
                    words += &format!(
                        "ここで選べるのは{agent} {lists}のみで、このマシンのものは{version}です。"
                    );
                }
                both(english, words)
            }
            Self::NoSuchModel { agent, has } => both(
                format!("Choose a model {agent} has, e.g. {}.", has.join(", ")),
                format!(
                    "{agent}のモデルから選んでください（例: {}）。",
                    has.join("、")
                ),
            ),
            Self::ModelToo { agent } => both(
                format!("Choose a model of {agent} too: its efforts depend on it."),
                format!("{agent}のモデルも選んでください。エフォートはモデルによって異なります。"),
            ),
            Self::ModelAtStart { agent } => both(
                format!("Choose the model when you start {agent}."),
                format!("モデルは{agent}を始めるときに選んでください。"),
            ),
            Self::EffortLater { agent } => both(
                format!("Choose the effort once {agent} runs: it begins with the one it had."),
                format!(
                    "エフォートは{agent}が起動してから選んでください。以前の設定で再開します。"
                ),
            ),
            Self::NoSuchEffort { model, has } if has.is_empty() => both(
                format!("Start {model} without an effort."),
                format!("{model}はエフォートを指定せずに始めてください。"),
            ),
            Self::NoSuchEffort { model, has } => both(
                format!("Choose an effort {model} has: {}.", has.join(", ")),
                format!(
                    "{model}のエフォートから選んでください（{}）。",
                    has.join("、")
                ),
            ),
            Self::ResumeThere { agent } => both(
                format!("Go on with this conversation in {agent} itself."),
                format!("この会話は{agent}の画面で再開してください。"),
            ),
            Self::BadSettings { variable } => both(
                format!("Make {variable} valid JSON, or take it out of your environment."),
                format!("環境変数{variable}を正しいJSONに直すか、削除してください。"),
            ),
            _ => None,
        }
    }

    /// Those that say the same of everything.
    fn fixed(&self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            Self::Missing => (
                "Choose another one: it is not there.",
                "別のものを選んでください。見つかりません。",
            ),
            Self::Denied => (
                "Give your account on the machine access to it.",
                "マシンで、自分のアカウントにアクセス権を付けてください。",
            ),
            Self::Full => (
                "Make room on the machine's disk, then try again.",
                "マシンのディスクを空けて、もう一度試してください。",
            ),
            Self::Outside => (
                "Choose something in the session's folder.",
                "セッションのフォルダ内のものを選んでください。",
            ),
            Self::WatchOnly => (
                "Allow control for this device on that machine: it may only watch.",
                "相手のマシンで、このデバイスに操作を許可してください。今は閲覧のみです。",
            ),
            Self::NoSession => (
                "Choose another session, or start this one again: it has ended.",
                "別のセッションを選ぶか、もう一度始めてください。終了しています。",
            ),
            Self::Asks => (
                "Answer what it asks first.",
                "先に、エージェントの質問に回答してください。",
            ),
            Self::Screen => (
                "Go on in its own screen: it waits there.",
                "エージェントの画面で操作を続けてください。",
            ),
            Self::Soon => (
                "Try again in a moment: it is starting.",
                "起動中です。少し待ってから、もう一度試してください。",
            ),
            Self::Open => (
                "Go to the session that has this conversation open.",
                "この会話を開いているセッションに移動してください。",
            ),
            Self::NoGit => (
                "Install git on that machine first.",
                "先に、相手のマシンにgitをインストールしてください。",
            ),
            Self::NoRepository => (
                "Choose a folder in a git repository.",
                "gitリポジトリ内のフォルダを選んでください。",
            ),
            Self::NoCommit => (
                "Make a first commit in the repository.",
                "先に、リポジトリで最初のコミットをしてください。",
            ),
            Self::Branch => (
                "Take another branch: this one is in use, or git refuses its name.",
                "別のブランチにしてください。使用中か、使えない名前です。",
            ),
            Self::Uncommitted => (
                "Commit the changes in its working tree to a branch first.",
                "先に、作業ツリーの変更をブランチにコミットしてください。",
            ),
            Self::Shared => (
                "End the other session in this working tree first.",
                "先に、この作業ツリーで動いている別のセッションを終了してください。",
            ),
            Self::Kept => (
                "Remove this working tree with git: Miniphant leaves it alone.",
                "この作業ツリーはgitで削除してください。Miniphantの管理対象外です。",
            ),
            Self::TooLarge => (
                "Choose something smaller: this is too large to send.",
                "もっと小さいものを選んでください。大きすぎて送信できません。",
            ),
            Self::NoPage => (
                "Start its server again: nothing answers at this address.",
                "サーバーをもう一度起動してください。このアドレスには応答がありません。",
            ),
            Self::Outdated => (
                "Update Miniphant on that machine: this app is newer.",
                "相手のマシンのMiniphantを更新してください。このアプリより古いバージョンです。",
            ),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_crosses_with_what_its_sentence_needs() {
        let why = Why::NoModels {
            agent: "opencode".into(),
            version: Some("2.0.3".into()),
            lists: Some("1".into()),
        };
        let json = serde_json::to_string(&why).unwrap();
        assert_eq!(serde_json::from_str::<Why>(&json).unwrap(), why);
        for (japanese, start) in [(false, "Choose the model in"), (true, "モデルはopencodeの")]
        {
            let said = why.sentence(japanese).unwrap();
            assert!(said.starts_with(start) && said.contains("2.0.3"), "{said}");
        }
        // One of a newer hub is only told in its words.
        let newer: Why = serde_json::from_str(r#"{"kind":"eclipse","sun":1}"#).unwrap();
        assert_eq!((newer.sentence(true), newer), (None, Why::Other));
    }
}
