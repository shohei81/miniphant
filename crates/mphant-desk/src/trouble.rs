//! What the apps say when a hub, a connection or the system does not do what it
//! was asked: a sentence of their own, in their language, that says what helps.
//! What was said in the first place is kept for `:messages`.

use std::collections::VecDeque;
use std::sync::Mutex;

pub use mphant_protocol::{Trouble, Why};

fn words(trouble: Trouble) -> (&'static str, &'static str) {
    match trouble {
        Trouble::Refused(Some(why)) => refused(why),
        Trouble::Refused(None) | Trouble::Other => (
            ":messages has what the machine said.",
            "マシンからの応答は :messages で確認できます。",
        ),
        Trouble::Away => (
            "Try again once the machine answers: it is silent.",
            "マシンが応答したら、もう一度試してください。今は応答がありません。",
        ),
        Trouble::Rejected => (
            "Add this computer on that machine again: it was removed there.",
            "相手のマシンで、このパソコンをもう一度追加してください。登録が削除されています。",
        ),
        Trouble::Untrusted => (
            "Check Miniphant on that machine: it shows another certificate than before.",
            "相手のマシンのMiniphantを確認してください。証明書が以前と異なります。",
        ),
        Trouble::Used => (
            "Make a new link there: each works once, for 10 minutes.",
            "相手のマシンで新しいリンクを作ってください。リンクは10分間、1回だけ使えます。",
        ),
        Trouble::Outdated => (
            "Update Miniphant on that machine: this app is newer.",
            "相手のマシンのMiniphantを更新してください。このアプリより古いバージョンです。",
        ),
        Trouble::SignIn => (
            "Sign in to the machine with ssh in a terminal first.",
            "先に、ターミナルのsshでマシンにサインインしてください。",
        ),
        Trouble::HostKey => (
            "Run ssh to that machine in a terminal: it shows another key than before.",
            "ターミナルでsshを実行して確認してください。マシンの鍵が以前と異なります。",
        ),
        Trouble::NoHost => (
            "Type a host as ssh takes it, e.g. studio.local.",
            "sshで使えるホスト名を入力してください（例: studio.local）。",
        ),
        Trouble::NoHub => (
            "Install Miniphant on that machine first.",
            "先に、相手のマシンにMiniphantをインストールしてください。",
        ),
        Trouble::HubStopped => (
            "Start mphd on that machine, then try again.",
            "相手のマシンでmphdを起動してから、もう一度試してください。",
        ),
        Trouble::ForwardingOff => (
            "Set “AllowTcpForwarding yes” in the sshd_config of that machine.",
            "相手のマシンのsshd_configで「AllowTcpForwarding yes」を設定してください。",
        ),
    }
}

fn refused(why: Why) -> (&'static str, &'static str) {
    match why {
        Why::Missing => (
            "Choose another one: it is not there.",
            "別のものを選んでください。見つかりません。",
        ),
        Why::Denied => (
            "Give your account on the machine access to it.",
            "マシンで、自分のアカウントにアクセス権を付けてください。",
        ),
        Why::Full => (
            "Make room on the machine's disk, then try again.",
            "マシンのディスクを空けて、もう一度試してください。",
        ),
        Why::Outside => (
            "Choose something in the session's folder.",
            "セッションのフォルダ内のものを選んでください。",
        ),
        Why::WatchOnly => (
            "Allow control for this computer on that machine: it may only watch.",
            "相手のマシンで、このパソコンに操作を許可してください。今は閲覧のみです。",
        ),
        Why::NoSession => (
            "Choose another session, or start this one again: it has ended.",
            "別のセッションを選ぶか、もう一度始めてください。終了しています。",
        ),
        Why::Asks => (
            "Answer what it asks first.",
            "先に、エージェントの質問に回答してください。",
        ),
        Why::Screen => (
            "Go on in its own screen: it waits there.",
            "エージェントの画面で操作を続けてください。",
        ),
        Why::Soon => (
            "Try again in a moment: it is starting.",
            "起動中です。少し待ってから、もう一度試してください。",
        ),
        Why::NotInstalled => (
            "Install the agent on that machine first.",
            "先に、相手のマシンにエージェントをインストールしてください。",
        ),
        Why::Model => (
            "Choose a model and an effort from the list.",
            "モデルとエフォートを一覧から選んでください。",
        ),
        Why::Open => (
            "Go to the session that has this conversation open.",
            "この会話を開いているセッションに移動してください。",
        ),
        Why::NoGit => (
            "Install git on that machine first.",
            "先に、相手のマシンにgitをインストールしてください。",
        ),
        Why::NoRepository => (
            "Choose a folder in a git repository.",
            "gitリポジトリ内のフォルダを選んでください。",
        ),
        Why::NoCommit => (
            "Make a first commit in the repository.",
            "先に、リポジトリで最初のコミットをしてください。",
        ),
        Why::Branch => (
            "Take another branch: this one is in use, or git refuses its name.",
            "別のブランチにしてください。使用中か、使えない名前です。",
        ),
        Why::Uncommitted => (
            "Commit the changes in its working tree to a branch first.",
            "先に、作業ツリーの変更をブランチにコミットしてください。",
        ),
        Why::Shared => (
            "End the other session in this working tree first.",
            "先に、この作業ツリーで動いている別のセッションを終了してください。",
        ),
        Why::Kept => (
            "Remove this working tree with git: Miniphant leaves it alone.",
            "この作業ツリーはgitで削除してください。Miniphantの管理対象外です。",
        ),
        Why::TooLarge => (
            "Choose something smaller: this is too large to send.",
            "もっと小さいものを選んでください。大きすぎて送信できません。",
        ),
        Why::Outdated => words(Trouble::Outdated),
        Why::Other => words(Trouble::Other),
    }
}

/// How many are kept.
const KEPT: usize = 50;

/// The last one last.
static SAID: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// The sentence to show for what went wrong; keeps what was `said` of it.
pub fn explain(trouble: Trouble, said: &str, japanese: bool) -> String {
    let said = said.trim();
    if !said.is_empty() {
        let mut all = SAID.lock().expect("messages lock");
        if all.back().is_none_or(|last| last != said) {
            all.push_back(said.into());
        }
        if all.len() > KEPT {
            all.pop_front();
        }
    }
    let (english, words) = words(trouble);
    let sentence = if japanese { words } else { english };
    sentence.into()
}

/// Whether [`explain`] made this of something that is not there.
pub(crate) fn is_missing(sentence: &str) -> bool {
    let (english, japanese) = refused(Why::Missing);
    sentence == english || sentence == japanese
}

/// What was said, the last one first.
pub(crate) fn said() -> Vec<String> {
    let all = SAID.lock().expect("messages lock");
    all.iter().rev().cloned().collect()
}
