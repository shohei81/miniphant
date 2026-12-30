//! Everything the apps can do, by name, with its keys. A name is what the
//! configuration file binds keys to, what a menu runs and what the palette
//! lists, so it stays once released; one that has to go gets a line in
//! [`RENAMED`], and keys that move one in [`OLD`].
//!
//! `docs/keys.md` tells users what each does, by mode. A test holds its tables
//! against the ones here, so a new command goes into both, and into the names of
//! the `:` line where Vim has one for it.
//!
//! The first part of a name says for which mode its keys in [`ALL`] are
//! ([`Spec::table`]): `read.*` for texts, `insert.*` for the composer, `pick.*`
//! for lists with a field, `card.*` for questions, all others for Normal, those
//! of the composer (`edit.*`) too. [`MORE`] binds them in other modes as well.
//!
//! What a sheet with buttons takes, that lets a device in or adds a machine,
//! stands on its buttons and is not in here.

use crate::key::{self, Key};

/// A command, for menus, settings and the palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandInfo {
    pub name: String,
    pub title: String,
    /// The keys that run it now, as Vim writes them, the first one the one
    /// to show.
    pub keys: Vec<String>,
    /// The same in symbols, to draw.
    pub shown: Vec<String>,
    pub icon: Option<String>,
}

/// The mode keys are for, as a section of the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Table {
    /// Wherever the keyboard is, in every terminal and whatever runs in it.
    Terminal,
    /// Where nothing else reads letters.
    Normal,
    /// In the composer.
    Insert,
    /// While something is selected.
    Visual,
    /// In a text or a conversation.
    Text,
    /// In the sidebar and the overview.
    List,
    /// In every list with a field over it.
    Picker,
    /// On a question.
    Card,
}

impl Table {
    /// In the order they are listed.
    pub const ALL: [Self; 8] = [
        Self::Normal,
        Self::Insert,
        Self::Visual,
        Self::Terminal,
        Self::Text,
        Self::List,
        Self::Picker,
        Self::Card,
    ];

    /// Its section, `[keys.normal]`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Normal => "normal",
            Self::Insert => "insert",
            Self::Visual => "visual",
            Self::Text => "text",
            Self::List => "list",
            Self::Picker => "picker",
            Self::Card => "card",
        }
    }

    /// Two sections had another name before.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "always" => Some(Self::Terminal),
            "reading" => Some(Self::Text),
            name => Self::ALL.into_iter().find(|table| table.name() == name),
        }
    }

    /// The standard keyboard has no such mode: what the user bound there waits
    /// for Vim's.
    pub fn is_vims(self) -> bool {
        matches!(self, Self::Normal | Self::Visual)
    }

    /// For the list of keys.
    pub fn title(self, japanese: bool) -> &'static str {
        let (english, title) = match self {
            Self::Terminal => (
                "Everywhere, in every terminal too",
                "どこでも（ターミナルの中でも）",
            ),
            Self::Normal => ("Normal", "ノーマル"),
            Self::Insert => ("Insert, in the composer", "インサート（入力欄）"),
            Self::Visual => (
                "Visual, while something is selected",
                "ビジュアル（選択中）",
            ),
            Self::Text => ("In a text or a conversation", "テキストと会話の中"),
            Self::List => ("In the sidebar and the overview", "サイドバーと一覧"),
            Self::Picker => ("In a list with a field", "検索つきの一覧"),
            Self::Card => ("When something is asked", "質問されたとき"),
        };
        if japanese { title } else { english }
    }
}

/// What keys do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Does {
    Command(&'static str),
    /// Lines of the command line, each begun with `:` and ended with `<CR>`,
    /// and keys between them.
    Line(String),
    /// Other keys, with their own meaning.
    Keys(Vec<Key>),
    /// The key is taken away.
    Nothing,
}

impl Does {
    /// The right side of a map. Fails with a name that no command has, or with
    /// what is no key.
    pub fn read(text: &str, leader: Key) -> Result<Self, String> {
        let trimmed = text.trim();
        let line = trimmed
            .get(..5)
            .filter(|begun| begun.eq_ignore_ascii_case("<cmd>"));
        if let Some(line) = line.and_then(|_| trimmed.get(5..)) {
            return Ok(Self::Line(format!(":{line}")));
        }
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("<nop>") {
            return Ok(Self::Nothing);
        }
        if trimmed.starts_with(':') {
            return Ok(Self::Line(trimmed.into()));
        }
        if let Some(spec) = find(trimmed) {
            return Ok(Self::Command(spec.name));
        }
        let is_name = |part: &str| {
            let mut all = part.chars();
            part.len() > 1 && all.all(|c| c.is_ascii_alphanumeric() || c == '_')
        };
        match trimmed.split_once('.') {
            Some((family, name)) if is_name(family) && is_name(name) => Err(trimmed.into()),
            _ => key::read(trimmed, Some(leader)).map(Self::Keys),
        }
    }

    /// As one writes it.
    pub fn written(&self) -> String {
        match self {
            Self::Command(name) => (*name).into(),
            Self::Line(line) => line.clone(),
            Self::Keys(keys) => key::written(keys),
            Self::Nothing => String::new(),
        }
    }
}

pub(crate) struct Spec {
    pub name: &'static str,
    /// Its default keys, in the mode of its [`Spec::table`].
    pub keys: &'static [&'static str],
    en: &'static str,
    ja: &'static str,
}

impl Spec {
    pub fn title(&self, japanese: bool) -> &'static str {
        if japanese { self.ja } else { self.en }
    }

    pub fn icon(&self) -> Option<&'static str> {
        Some(match self.name {
            "agent.new" => "plus",
            "waiting.next" | "waiting.previous" => "bell",
            "agent.chat" => "message-square",
            "agent.stop" => "circle-stop",
            "agent.commands" => "square-slash",
            "agent.attach" => "paperclip",
            "agent.dialog" => "app-window",
            "agent.steps" => "activity",
            "agent.subagents" => "bot",
            "agent.take_back" => "undo-2",
            "agent.model" => "bot",
            "agent.compact" => "gauge",
            "session.resume" => "history",
            "session.reopen" => "undo-2",
            "read.quote" => "message-square",
            "session.overview" => "list-tree",
            "session.find" => "search",
            "session.alternate" => "arrow-left-right",
            "session.next" => "arrow-down",
            "session.previous" => "arrow-up",
            "session.rename" => "pencil",
            "session.pin" => "pin",
            "session.close"
            | "session.close_tree"
            | "session.close_others"
            | "terminal.kill"
            | "window.close"
            | "tab.close" => "x",
            "terminal.new" => "square-terminal",
            "terminal.toggle" => "panel-bottom",
            "file.find" => "file-search",
            "file.grep" => "text-search",
            "file.tree" => "folder",
            "page.open" => "globe",
            "page.reload" => "refresh-cw",
            "page.back" => "arrow-left",
            "page.forward" => "arrow-right",
            "page.phone" => "smartphone",
            "diff.show" => "file-diff",
            "jump.back" => "arrow-left",
            "jump.forward" => "arrow-right",
            "line.open" => "search",
            "help.here" => "keyboard",
            "agent.interrupt" => "circle-stop",
            "app.theme" => "sun-moon",
            "window.split" => "rows-2",
            "window.vsplit" => "columns-2",
            "window.zoom" | "window.only" => "maximize-2",
            "help.commands" => "search",
            "help.keys" => "keyboard",
            "app.settings" => "settings",
            "app.keyboard" => "keyboard",
            "app.config" => "file-cog",
            "app.import" => "download",
            "app.welcome" => "play",
            "sidebar.side" => "arrow-left-right",
            "device.add" => "smartphone",
            "machine.add" => "monitor",
            "machine.doctor" => "info",
            "app.quit" => "log-out",
            name if name.starts_with("window.") => "app-window",
            name if name.starts_with("tab.") => "panels-top-left",
            name if name.starts_with("sidebar.") => "panel-left",
            _ => return None,
        })
    }

    /// It is one of several that differ by a number.
    pub fn is_counted(&self) -> bool {
        let last = self.name.rsplit('.').next();
        last.is_some_and(|last| last.parse::<u8>().is_ok())
    }

    /// It counts only where the keyboard is, and is in no list of commands.
    pub fn is_local(&self) -> bool {
        let is_text = self.name.starts_with("read.");
        let is_way = matches!(
            self.name,
            "terminal.leave" | "agent.interrupt" | "line.open"
        );
        is_text || is_way || self.table() != Table::Normal || self.edits() || self.is_group()
    }

    /// The mode its default keys are for.
    pub fn table(&self) -> Table {
        match self.name.split('.').next() {
            Some("read") => Table::Text,
            Some("insert") => Table::Insert,
            Some("pick") => Table::Picker,
            Some("card") => Table::Card,
            _ if self.name == "terminal.leave" => Table::Terminal,
            _ => Table::Normal,
        }
    }

    /// It is a command of the text field, which knows it by its first key.
    pub fn edits(&self) -> bool {
        self.name.starts_with("edit.")
    }

    fn is_group(&self) -> bool {
        self.name.starts_with("group.")
    }

    /// The keys the text field knows a command by.
    pub fn typed(&self) -> &'static str {
        match self.name {
            "edit.inside" => "i",
            "edit.around" => "a",
            "edit.other_end" => "o",
            _ => self.keys[0],
        }
    }
}

pub(crate) fn find(name: &str) -> Option<&'static Spec> {
    let renamed = RENAMED.iter().find(|(old, _)| *old == name);
    let name = renamed.map_or(name, |(_, now)| now);
    ALL.iter().find(|spec| spec.name == name)
}

/// What people call things, and the commands that may be meant, the likeliest
/// first. Ending stands before closing only where nothing else can be meant.
#[rustfmt::skip]
const WORDS: &[(&str, &[&str])] = &[
    ("kill", &["session.close", "terminal.kill", "session.close_others", "window.close", "agent.stop"]),
    ("delete", &["session.close", "session.close_tree", "window.close", "tab.close"]),
    ("close", &["window.close", "tab.close", "window.only", "session.close"]),
    ("quit", &["window.close", "app.quit", "session.close"]),
    ("end", &["session.close", "session.close_tree", "session.close_others", "terminal.kill", "app.quit"]),
    ("exit", &["window.close", "app.quit", "session.close"]),
    ("remove", &["window.close", "tab.close", "session.close", "session.close_tree"]),
    ("buffer", &["session.find", "session.overview", "session.alternate", "session.next", "session.previous", "session.close"]),
    ("back", &["jump.back", "session.alternate", "window.last"]),
    ("return", &["jump.back", "session.alternate"]),
    ("archive", &["session.close", "session.resume"]),
    ("restore", &["session.reopen", "session.resume"]),
    ("undo", &["session.reopen"]),
    ("history", &["session.resume", "jump.back"]),
    ("shell", &["terminal.new", "terminal.toggle"]),
    ("shortcuts", &["help.keys", "help.here"]),
    ("bindings", &["help.keys", "app.config"]),
    ("preferences", &["app.settings", "app.config"]),
    ("options", &["app.settings", "app.config"]),
    ("maximize", &["window.zoom", "window.only"]),
    ("fullscreen", &["window.zoom"]),
    ("worktree", &["agent.new", "session.close_tree"]),
    ("interrupt", &["agent.stop"]),
    ("cancel", &["agent.stop"]),
    ("dark", &["app.theme"]),
    ("browser", &["page.open"]),
    ("web", &["page.open"]),
    ("preview", &["page.open"]),
    ("slides", &["page.open"]),
    ("refresh", &["page.reload"]),
    ("mobile", &["page.phone"]),
    ("消す", &["window.close", "tab.close", "session.close"]),
    ("削除", &["window.close", "session.close", "session.close_tree"]),
    ("閉じる", &["window.close", "tab.close", "window.only", "session.close"]),
    ("終了", &["window.close", "session.close", "app.quit", "terminal.kill"]),
    ("終わる", &["window.close", "session.close", "app.quit", "terminal.kill"]),
    ("戻る", &["jump.back", "session.alternate", "window.last"]),
    ("元に戻す", &["session.reopen"]),
    ("止める", &["agent.stop"]),
    ("ブラウザ", &["page.open"]),
    ("プレビュー", &["page.open"]),
    ("スライド", &["page.open"]),
    ("更新", &["page.reload"]),
    ("ショートカット", &["help.keys", "help.here"]),
];

/// The commands people may mean by a word, or by its beginning.
pub(crate) fn called(word: &str) -> &'static [&'static str] {
    let is_enough = !word.is_ascii() || word.len() > 2;
    let mut all = WORDS.iter().filter(|_| is_enough);
    all.find(|(known, _)| known.starts_with(word))
        .map_or(&[], |(_, commands)| commands)
}

/// What ends sessions, or the app.
const ENDS: [&str; 5] = [
    "session.close",
    "session.close_tree",
    "session.close_others",
    "terminal.kill",
    "app.quit",
];

/// It ends something, and these words only resemble what it is called.
pub(crate) fn ends_by_chance(spec: &Spec, words: &str) -> bool {
    let is_verb = |word: &str| {
        let verb = spec.en.split(' ').next().unwrap_or_default();
        verb.eq_ignore_ascii_case(word)
            || word.chars().count() > 1 && !word.is_ascii() && spec.ja.contains(word)
            || WORDS
                .iter()
                .any(|(known, commands)| *known == word && commands.contains(&spec.name))
    };
    ENDS.contains(&spec.name) && spec.name != words && !words.split_whitespace().any(is_verb)
}

/// What the commands before the dot of their names have in common, for the
/// list of keys.
pub(crate) fn family(name: &str, japanese: bool) -> &str {
    let (english, title) = match name {
        "agent" => ("agent", "エージェント"),
        "session" => ("session", "セッション"),
        "terminal" => ("terminal", "ターミナル"),
        "file" => ("file", "ファイル"),
        "diff" => ("changes", "変更"),
        "page" => ("pages", "ページ"),
        "window" => ("window", "ウィンドウ"),
        "tab" => ("tab", "タブ"),
        "waiting" => ("waiting", "待っているセッション"),
        "jump" => ("back and forward", "戻る・進む"),
        "mark" => ("marks", "印"),
        "text" => ("text", "テキスト"),
        "hints" => ("hints", "キーの表示"),
        "line" => ("command line", "コマンドライン"),
        "sidebar" => ("sidebar", "サイドバー"),
        "help" => ("help", "ヘルプ"),
        "app" => ("app", "アプリ"),
        "device" => ("device", "デバイス"),
        "machine" => ("machine", "マシン"),
        "read" => ("reading", "読む"),
        "group" => ("groups of the overview", "一覧のグループ"),
        "insert" => ("writing", "入力"),
        "edit" => ("editing", "編集"),
        "pick" => ("choosing", "選択"),
        "card" => ("answering", "回答"),
        name => (name, name),
    };
    if japanese { title } else { english }
}

/// What the keys that start alike have in common, for the hints.
pub(crate) fn group(keys: &str, japanese: bool) -> Option<&'static str> {
    let (_, en, ja) = GROUPS.iter().find(|(prefix, ..)| *prefix == keys)?;
    Some(if japanese { ja } else { en })
}

pub(crate) fn group_icon(keys: &str) -> Option<&'static str> {
    Some(match group(keys, false)? {
        "window" => "app-window",
        "terminal" => "square-terminal",
        "find" => "search",
        "agent" => "bot",
        "changes" => "file-diff",
        "machines" => "server",
        "session" => "list-tree",
        "switches" => "settings",
        "quit" => "log-out",
        _ => "panels-top-left",
    })
}

pub(crate) const GROUPS: &[(&str, &str, &str)] = &[
    ("<leader>w", "window", "ウィンドウ"),
    ("<leader>t", "terminal", "ターミナル"),
    ("<leader>f", "find", "探す"),
    ("<leader>a", "agent", "エージェント"),
    ("<leader>g", "changes", "変更"),
    ("<leader>b", "session", "セッション"),
    ("<leader>u", "switches", "表示の切り替え"),
    ("<leader>q", "quit", "終了"),
    ("<leader>m", "machines", "マシン"),
    ("<leader><Tab>", "tab", "タブ"),
    ("<leader>wg", "tab", "タブ"),
    ("<C-w>g", "tab", "タブ"),
];

const fn spec(
    name: &'static str,
    keys: &'static [&'static str],
    en: &'static str,
    ja: &'static str,
) -> Spec {
    Spec { name, keys, en, ja }
}

#[rustfmt::skip]
pub(crate) const ALL: &[Spec] = &[
    spec("agent.new", &["<leader>an", "<leader>bn"], "New session", "新しいセッション"),
    spec("agent.chat", &["<leader>ac"], "Conversation or terminal", "会話とターミナルを切り替え"),
    spec("agent.stop", &["<leader>as"], "Stop agent", "エージェントを止める"),
    spec("agent.interrupt", &[], "Stop the agent, or what is begun", "エージェントか入力中の操作を止める"),
    spec("agent.next_mode", &[], "The agent's next mode, as Shift-Tab in it", "エージェントのモードを切り替え（Shift-Tab）"),
    spec("agent.commands", &["<leader>a/"], "Agent's commands", "エージェントのコマンド"),
    spec("agent.attach", &["<leader>af"], "Attach files", "ファイルを添付"),
    spec("agent.dialog", &["<leader>ap"], "Agent's own screen", "エージェントの画面を開く"),
    spec("agent.steps", &["<leader>ax"], "Everything the agent did", "エージェントの実行内容"),
    spec("agent.subagents", &["<leader>at"], "Subagents", "サブエージェント"),
    spec("agent.take_back", &["<leader>ae"], "Put a message that waits back to edit it", "送信待ちのメッセージを入力欄に戻す"),
    spec("agent.model", &["<leader>am"], "Change model, effort or agent", "モデル・エフォート・エージェントを変える"),
    spec("agent.compact", &["<leader>az"], "Shorten the agent's context", "エージェントのコンテキストを短くする"),
    spec("waiting.next", &["<leader>aa"], "Next session that waits", "待っている次のセッション"),
    spec("waiting.previous", &[], "Previous session that waits", "待っている前のセッション"),
    spec("session.overview", &["<leader>bl"], "Overview of all sessions", "全セッションの一覧"),
    spec("session.find", &["<leader>fb"], "Find session", "セッションを探す"),
    spec("session.alternate", &["<leader>bb"], "The session before", "直前のセッション"),
    spec("session.next", &["<leader>b]"], "Next session", "次のセッション"),
    spec("session.previous", &["<leader>b["], "Previous session", "前のセッション"),
    spec("session.rename", &["<leader>br"], "Rename session", "セッションの名前を変える"),
    spec("session.pin", &["<leader>bp"], "Pin or unpin session", "セッションをピン留め・解除"),
    spec("session.close", &["<leader>bd"], "End session", "セッションを終了"),
    spec("session.close_tree", &["<leader>bw"], "End session and remove its working tree", "セッションを終了してワークツリーも削除"),
    spec("session.close_others", &["<leader>bo"], "End the other sessions at rest", "休止中のほかのセッションを終了"),
    spec("session.reopen", &["<leader>bu"], "Open what ended last again", "最後に終了したものを開き直す"),
    spec("session.resume", &["<leader>fr"], "Earlier conversations", "以前の会話"),
    spec("terminal.new", &["<leader>tn"], "New terminal", "新しいターミナル"),
    spec("terminal.toggle", &["<leader>tt"], "Show or hide terminal", "ターミナルを表示・隠す"),
    spec("terminal.kill", &["<leader>tk"], "End terminal", "ターミナルを終了"),
    spec("terminal.leave", &["<C-\\><C-n>"], "To the app's Normal mode, from any program", "プログラムからアプリのノーマルモードへ"),
    spec("file.find", &["<leader>ff", "<leader><Space>"], "Find file", "ファイルを探す"),
    spec("file.grep", &["<leader>fg", "<leader>/"], "Find text in files", "ファイルの中を検索"),
    spec("file.tree", &["<leader>e"], "Files", "ファイル一覧"),
    spec("diff.show", &["<leader>gd"], "Changes", "変更を表示"),
    spec("page.open", &["<leader>o"], "Open a page", "ページを開く"),
    spec("page.reload", &[], "Reload the page", "ページを再読み込み"),
    spec("page.back", &[], "Back in the page", "ページを戻る"),
    spec("page.forward", &[], "Forward in the page", "ページを進む"),
    spec("page.phone", &[], "The page as on a phone, or wide", "ページをスマホの幅で表示・戻す"),
    spec("window.left", &["<C-w>h"], "Go left", "左へ"),
    spec("window.down", &["<C-w>j"], "Go down", "下へ"),
    spec("window.up", &["<C-w>k"], "Go up", "上へ"),
    spec("window.right", &["<C-w>l"], "Go right", "右へ"),
    spec("window.top", &["<C-w>t"], "First window", "最初のウィンドウ"),
    spec("window.bottom", &["<C-w>b"], "Last window of the tab", "最後のウィンドウ"),
    spec("window.next", &["<C-w>w"], "Next window", "次のウィンドウ"),
    spec("window.previous", &["<C-w>W"], "Previous window", "前のウィンドウ"),
    spec("window.last", &["<C-w>p"], "The window before", "直前のウィンドウ"),
    spec("window.split", &["<C-w>s", "<leader>-"], "Split below", "下に分割"),
    spec("window.vsplit", &["<C-w>v", "<leader>|"], "Split right", "右に分割"),
    spec("window.split_alternate", &["<C-w>^"], "Split with the session before", "直前のセッションと分割"),
    spec("window.new", &["<C-w>n"], "New empty window", "空のウィンドウを開く"),
    spec("window.close", &["<C-w>c", "<C-w>q", "<leader>wd"], "Close window", "ウィンドウを閉じる"),
    spec("window.quit", &["ZZ", "ZQ"], "Back from here, or close window", "前の画面に戻る・ウィンドウを閉じる"),
    spec("window.only", &["<C-w>o"], "Close other windows", "ほかのウィンドウを閉じる"),
    spec("window.exchange", &["<C-w>x"], "Swap with the next window", "次のウィンドウと入れ替え"),
    spec("window.rotate_down", &["<C-w>r"], "Rotate windows onwards", "ウィンドウを順に回す"),
    spec("window.rotate_up", &["<C-w>R"], "Rotate windows back", "ウィンドウを逆に回す"),
    spec("window.move_left", &["<C-w>H"], "Move to the left edge", "左端へ移す"),
    spec("window.move_down", &["<C-w>J"], "Move to the bottom", "下端へ移す"),
    spec("window.move_up", &["<C-w>K"], "Move to the top", "上端へ移す"),
    spec("window.move_right", &["<C-w>L"], "Move to the right edge", "右端へ移す"),
    spec("window.wider", &["<C-w>>"], "Wider", "幅を広げる"),
    spec("window.narrower", &["<C-w><lt>"], "Narrower", "幅を狭める"),
    spec("window.taller", &["<C-w>+"], "Taller", "高くする"),
    spec("window.shorter", &["<C-w>-"], "Shorter", "低くする"),
    spec("window.equal", &["<C-w>="], "Same size for all", "大きさを揃える"),
    spec("window.tallest", &["<C-w>_"], "As tall as can be", "高さを最大に"),
    spec("window.widest", &["<C-w>|"], "As wide as can be", "幅を最大に"),
    spec("window.zoom", &["<C-w>z"], "This window alone, or all", "このウィンドウだけ表示・戻す"),
    spec("window.to_tab", &["<C-w>T"], "Move to a new tab", "新しいタブへ移す"),
    spec("tab.new", &["<leader><Tab><Tab>"], "New tab", "新しいタブ"),
    spec("tab.close", &["<leader><Tab>d"], "Close tab", "タブを閉じる"),
    spec("tab.next", &["<C-w>gt", "<leader><Tab>]"], "Next tab", "次のタブ"),
    spec("tab.previous", &["<C-w>gT", "<leader><Tab>["], "Previous tab", "前のタブ"),
    spec("tab.first", &["<leader><Tab>f"], "First tab", "最初のタブ"),
    spec("tab.last", &["<leader><Tab>l"], "Last tab", "最後のタブ"),
    spec("tab.only", &["<leader><Tab>o"], "Close other tabs", "ほかのタブを閉じる"),
    spec("tab.rename", &["<leader><Tab>r"], "Rename tab", "タブの名前を変える"),
    spec("tab.move", &[], "Move tab to the end", "タブを最後へ移す"),
    spec("tab.1", &["<leader>1"], "Tab 1", "タブ1"),
    spec("tab.2", &["<leader>2"], "Tab 2", "タブ2"),
    spec("tab.3", &["<leader>3"], "Tab 3", "タブ3"),
    spec("tab.4", &["<leader>4"], "Tab 4", "タブ4"),
    spec("tab.5", &["<leader>5"], "Tab 5", "タブ5"),
    spec("tab.6", &["<leader>6"], "Tab 6", "タブ6"),
    spec("tab.7", &["<leader>7"], "Tab 7", "タブ7"),
    spec("tab.8", &["<leader>8"], "Tab 8", "タブ8"),
    spec("tab.9", &["<leader>9"], "Tab 9", "タブ9"),
    spec("jump.back", &[], "Back to where you were", "前の場所に戻る"),
    spec("jump.forward", &[], "Forward again", "次の場所に進む"),
    spec("mark.set", &[], "Mark this place with a letter", "この場所に印を付ける"),
    spec("mark.go", &[], "Go to a mark", "印を付けた場所へ"),
    spec("sidebar.toggle", &["<leader>ub"], "Show or hide sidebar", "サイドバーを表示・隠す"),
    spec("sidebar.focus", &["<leader>s"], "Go to sidebar", "サイドバーへ"),
    spec("sidebar.side", &[], "Move the sidebar to the other side", "サイドバーを反対側に移す"),
    spec("hints.toggle", &["<leader>uh"], "Show or hide the keys of the moment", "使えるキーを表示・隠す"),
    spec("text.wrap", &["<leader>uw"], "Wrap long lines, or not", "長い行の折り返しを切り替え"),
    spec("text.numbers", &["<leader>ul"], "Show or hide line numbers", "行番号を表示・隠す"),
    spec("app.theme", &["<leader>ut"], "Light, dark or as the system", "ライト・ダーク・自動を切り替え"),
    spec("line.open", &[], "Command line", "コマンドライン"),
    spec("help.commands", &["<leader>fc"], "All commands", "すべてのコマンド"),
    spec("help.keys", &["<leader>?"], "All keys", "すべてのキー"),
    spec("help.here", &[], "Keys of this place", "ここで使えるキー"),
    spec("app.keyboard", &[], "Change keyboard: standard or Vim", "キー操作を切り替え（標準・Vim）"),
    spec("app.settings", &["<leader>,"], "Settings", "設定"),
    spec("app.config", &[], "Edit configuration file", "設定ファイルを編集"),
    spec("app.import", &[], "Import from another terminal", "ほかのターミナルから取り込む"),
    spec("app.welcome", &[], "First start", "初期設定"),
    spec("device.add", &["<leader>md"], "Add a phone or computer", "スマートフォンやパソコンを追加"),
    spec("machine.add", &["<leader>ma"], "Add a machine", "マシンを追加"),
    spec("machine.doctor", &["<leader>mi"], "Diagnostics", "診断"),
    spec("app.quit", &["<leader>qq"], "Quit Miniphant", "Miniphantを終了"),
    spec("read.left", &["h", "<Left>"], "Left", "左へ"),
    spec("read.down", &["j", "<Down>"], "Down", "下へ"),
    spec("read.up", &["k", "<Up>"], "Up", "上へ"),
    spec("read.right", &["l", "<Right>"], "Right", "右へ"),
    spec("read.word", &["w"], "Next word", "次の単語"),
    spec("read.word_back", &["b"], "Previous word", "前の単語"),
    spec("read.word_end", &["e"], "End of word", "単語の終わり"),
    spec("read.line_start", &["0", "<Home>"], "Start of line", "行の先頭"),
    spec("read.line_text", &["^"], "First character of line", "行の最初の文字"),
    spec("read.line_end", &["$", "<End>"], "End of line", "行の終わり"),
    spec("read.top", &["gg"], "First line", "先頭へ"),
    spec("read.bottom", &["G"], "Last line", "末尾へ"),
    spec("read.half_down", &["<C-d>"], "Half a page down", "半ページ下へ"),
    spec("read.half_up", &["<C-u>"], "Half a page up", "半ページ上へ"),
    spec("read.page_down", &["<C-f>", "<PageDown>"], "Page down", "1ページ下へ"),
    spec("read.page_up", &["<C-b>", "<PageUp>"], "Page up", "1ページ上へ"),
    spec("read.next_paragraph", &["}"], "Next paragraph, or what you said next", "次の段落・自分の発言"),
    spec("read.previous_paragraph", &["{"], "Previous paragraph, or what you said before", "前の段落・自分の発言"),
    spec("read.next_message", &["]]"], "Next message or file", "次のメッセージ・ファイル"),
    spec("read.previous_message", &["[["], "Previous message or file", "前のメッセージ・ファイル"),
    spec("read.next_change", &["]c"], "Next change", "次の変更"),
    spec("read.previous_change", &["[c"], "Previous change", "前の変更"),
    spec("read.search", &["/"], "Search", "検索"),
    spec("read.search_back", &["?"], "Search backwards", "上へ検索"),
    spec("read.next_match", &["n"], "Next match", "次の一致"),
    spec("read.previous_match", &["N"], "Previous match", "前の一致"),
    spec("read.search_word", &["*"], "Search this word", "この単語を検索"),
    spec("read.select", &["v"], "Select characters", "文字単位で選択"),
    spec("read.select_lines", &["V"], "Select lines", "行単位で選択"),
    spec("read.extend_left", &[], "Select to the left", "左へ選択を広げる"),
    spec("read.extend_down", &[], "Select downwards", "下へ選択を広げる"),
    spec("read.extend_up", &[], "Select upwards", "上へ選択を広げる"),
    spec("read.extend_right", &[], "Select to the right", "右へ選択を広げる"),
    spec("read.copy", &["y"], "Copy", "コピー"),
    spec("read.copy_line", &["yy", "Y"], "Copy line or message", "行・メッセージをコピー"),
    spec("read.copy_all", &["C"], "Copy the whole text", "テキスト全体をコピー"),
    spec("read.copy_code", &["yc"], "Copy code block", "コードブロックをコピー"),
    spec("read.toggle_fold", &["za"], "Fold or unfold", "折りたたみを切り替え"),
    spec("read.unfold", &["zo"], "Unfold", "開く"),
    spec("read.fold", &["zc"], "Fold", "折りたたむ"),
    spec("read.unfold_all", &["zR"], "Unfold all", "すべて開く"),
    spec("read.fold_all", &["zM"], "Fold all", "すべて折りたたむ"),
    spec("read.open", &["<CR>", "gf"], "Open", "開く"),
    spec("read.follow", &["gd"], "Go to the subagent or the file of a step", "ステップのサブエージェント・ファイルへ"),
    spec("read.link", &["gx"], "Open the link", "リンクを開く"),
    spec("read.peek", &["K"], "What is under the cursor", "カーソル位置の詳細"),
    spec("read.open_right", &["<C-v>"], "Open to the right", "右に開く"),
    spec("read.open_below", &["<C-x>"], "Open below", "下に開く"),
    spec("read.open_tab", &["<C-t>"], "Open in a new tab", "新しいタブで開く"),
    spec("read.parent", &["-"], "Folder above", "上のフォルダ"),
    spec("read.reload", &["r"], "Load again", "読み直す"),
    spec("read.close", &["q"], "Close", "閉じる"),
    spec("read.quote", &["c"], "Quote to the agent", "エージェントに引用"),
    spec("read.type", &["i", "a"], "Write", "入力する"),
    spec("read.cancel", &[], "Take back what is begun", "途中の操作を取り消す"),
    spec("group.1", &[], "Only those that wait for you", "待っているものだけ"),
    spec("group.2", &[], "Only those at work", "作業中のものだけ"),
    spec("group.3", &[], "Only those with subagents at work", "サブエージェントが作業中のものだけ"),
    spec("group.4", &[], "Only those that finished", "完了したものだけ"),
    spec("group.5", &[], "Only those at rest", "休止中のものだけ"),
    spec("group.next", &[], "Next group, then all", "次のグループ、最後にすべて"),
    spec("insert.send", &["<CR>", "<C-CR>", "<D-CR>"], "Send", "送信"),
    spec("insert.newline", &["<S-CR>", "<A-CR>", "<C-j>"], "New line", "改行"),
    spec("insert.leave", &["<Esc>"], "To Normal mode", "ノーマルモードへ"),
    spec("insert.delete_word", &["<C-w>"], "Delete the word before", "前の単語を削除"),
    spec("insert.delete_line", &["<C-u>"], "Delete to the start of the line", "行頭まで削除"),
    spec("insert.clear", &["<C-c>"], "Empty the field, or stop the agent", "入力欄を空に・エージェントを止める"),
    spec("insert.earlier", &["<C-p>", "<Up>"], "What you sent before", "前に送ったもの"),
    spec("insert.later", &["<C-n>", "<Down>"], "What you sent after that", "その次に送ったもの"),
    spec("insert.complete", &["<Tab>"], "Write out the chosen offer", "候補を入力"),
    spec("edit.left", &["h", "<Left>", "<BS>"], "Left", "左へ"),
    spec("edit.down", &["j", "<Down>"], "Down, or what you sent after", "下へ・次に送ったもの"),
    spec("edit.up", &["k", "<Up>"], "Up, or what you sent before", "上へ・前に送ったもの"),
    spec("edit.right", &["l", "<Right>", "<Space>"], "Right", "右へ"),
    spec("edit.word", &["w"], "Next word", "次の単語"),
    spec("edit.word_back", &["b"], "Previous word", "前の単語"),
    spec("edit.word_end", &["e"], "End of word", "単語の終わり"),
    spec("edit.big_word", &["W"], "Next word, by spaces", "次の単語（空白区切り）"),
    spec("edit.big_word_back", &["B"], "Previous word, by spaces", "前の単語（空白区切り）"),
    spec("edit.big_word_end", &["E"], "End of word, by spaces", "単語の終わり（空白区切り）"),
    spec("edit.line_start", &["0", "<Home>"], "Start of line", "行の先頭"),
    spec("edit.line_text", &["^"], "First character of line", "行の最初の文字"),
    spec("edit.line_end", &["$", "<End>"], "End of line", "行の終わり"),
    spec("edit.top", &["gg"], "First line", "先頭へ"),
    spec("edit.bottom", &["G"], "Last line", "末尾へ"),
    spec("edit.next_paragraph", &["}"], "Next paragraph", "次の段落"),
    spec("edit.previous_paragraph", &["{"], "Previous paragraph", "前の段落"),
    spec("edit.find", &["f"], "To the next … of the line", "行内の次の文字へ"),
    spec("edit.find_back", &["F"], "To the last … before", "行内の前の文字へ"),
    spec("edit.till", &["t"], "Before the next … of the line", "行内の次の文字の手前へ"),
    spec("edit.till_back", &["T"], "After the last … before", "行内の前の文字の直後へ"),
    spec("edit.find_again", &[";"], "The same again", "同じ検索をもう一度"),
    spec("edit.find_reverse", &[","], "The same the other way", "同じ検索を逆向きに"),
    spec("edit.delete", &["d"], "Delete …", "削除…"),
    spec("edit.change", &["c"], "Change …", "変更…"),
    spec("edit.copy", &["y"], "Copy …", "コピー…"),
    spec("edit.delete_end", &["D"], "Delete to the end of the line", "行末まで削除"),
    spec("edit.change_end", &["C"], "Change to the end of the line", "行末まで変更"),
    spec("edit.copy_line", &["Y"], "Copy the line", "行をコピー"),
    spec("edit.delete_char", &["x", "<Del>"], "Delete the character", "文字を削除"),
    spec("edit.delete_before", &["X"], "Delete the character before", "前の文字を削除"),
    spec("edit.substitute", &["s"], "Change the character", "文字を変更"),
    spec("edit.substitute_line", &["S"], "Change the line", "行を変更"),
    spec("edit.replace", &["r"], "Replace the character with …", "文字を置き換え…"),
    spec("edit.case", &["~"], "Upper or lower case", "大文字・小文字を切り替え"),
    spec("edit.join", &["J"], "Join lines", "行をつなげる"),
    spec("edit.put", &["p"], "Put what was taken behind", "後ろに貼り付け"),
    spec("edit.put_before", &["P"], "Put what was taken before", "前に貼り付け"),
    spec("edit.undo", &["u"], "Undo", "元に戻す"),
    spec("edit.redo", &["<C-r>"], "Redo", "やり直す"),
    spec("edit.again", &["."], "The last change again", "直前の変更を繰り返す"),
    spec("edit.select", &["v"], "Select characters", "文字単位で選択"),
    spec("edit.select_lines", &["V"], "Select lines", "行単位で選択"),
    spec("edit.insert", &["i"], "Write here", "ここに入力"),
    spec("edit.append", &["a"], "Write behind", "次の文字から入力"),
    spec("edit.insert_line", &["I"], "Write at the start of the line", "行頭に入力"),
    spec("edit.append_line", &["A"], "Write at the end of the line", "行末に入力"),
    spec("edit.open_below", &["o"], "Write on a new line below", "下に行を足して入力"),
    spec("edit.open_above", &["O"], "Write on a new line above", "上に行を足して入力"),
    spec("edit.inside", &[], "Select inside …", "内側を選択…"),
    spec("edit.around", &[], "Select around …", "全体を選択…"),
    spec("edit.other_end", &[], "To the other end of the selection", "選択範囲の反対の端へ"),
    spec("pick.next", &["<C-n>", "<C-j>", "<Down>"], "Next row", "次の行"),
    spec("pick.previous", &["<C-p>", "<C-k>", "<Up>"], "Previous row", "前の行"),
    spec("pick.half_down", &["<C-d>"], "Half a page down", "半ページ下へ"),
    spec("pick.half_up", &["<C-u>"], "Half a page up", "半ページ上へ"),
    spec("pick.open", &["<CR>"], "Take it", "決定"),
    spec("pick.open_right", &["<C-v>"], "Open to the right", "右に開く"),
    spec("pick.open_below", &["<C-s>", "<C-x>"], "Open below", "下に開く"),
    spec("pick.open_tab", &["<C-t>"], "Open in a new tab", "新しいタブで開く"),
    spec("pick.end", &["<C-x>"], "End the session", "セッションを終了"),
    spec("pick.complete", &["<Tab>"], "Write it out", "補完"),
    spec("pick.delete_word", &["<C-w>"], "Delete the last word or folder", "最後の単語・フォルダを削除"),
    spec("pick.agent", &["<C-a>"], "Choose the agent", "エージェントを選ぶ"),
    spec("pick.model", &["<C-o>"], "Choose the model", "モデルを選ぶ"),
    spec("pick.effort", &["<C-e>"], "Choose the effort", "エフォートを選ぶ"),
    spec("pick.machine", &["<C-r>"], "Choose the machine", "マシンを選ぶ"),
    spec("pick.worktree", &["<C-g>"], "A working tree of its own, or not", "専用のワークツリーを使う・使わない"),
    spec("pick.branch", &["<C-b>"], "Name its branch", "ブランチの名前を付ける"),
    spec("pick.close", &["<Esc>", "<C-c>"], "Close", "閉じる"),
    spec("card.1", &["1"], "Answer 1", "回答1"),
    spec("card.2", &["2"], "Answer 2", "回答2"),
    spec("card.3", &["3"], "Answer 3", "回答3"),
    spec("card.4", &["4"], "Answer 4", "回答4"),
    spec("card.5", &["5"], "Answer 5", "回答5"),
    spec("card.6", &["6"], "Answer 6", "回答6"),
    spec("card.7", &["7"], "Answer 7", "回答7"),
    spec("card.8", &["8"], "Answer 8", "回答8"),
    spec("card.9", &["9"], "Answer 9", "回答9"),
    spec("card.next", &["j", "<Down>", "<C-n>"], "Next answer", "次の回答"),
    spec("card.previous", &["k", "<Up>", "<C-p>"], "Previous answer", "前の回答"),
    spec("card.half_down", &["<C-d>", "<PageDown>"], "Half a page down, in a long one", "長い内容を半ページ下へ"),
    spec("card.half_up", &["<C-u>", "<PageUp>"], "Half a page up, in a long one", "長い内容を半ページ上へ"),
    spec("card.answer", &["<CR>"], "Give the chosen answer", "選んだ回答を送る"),
    spec("card.dialog", &["<Tab>"], "The agent's own dialog", "エージェントの画面で答える"),
    spec("card.yes", &["y"], "Yes, to what concerns your devices", "はい（デバイスについての質問）"),
    spec("card.no", &["n"], "No, to what concerns your devices", "いいえ（デバイスについての質問）"),
    spec("card.both", &["b"], "Yes, both ways", "はい、双方向で"),
    spec("card.own", &["m"], "It is one of mine", "自分のデバイスです"),
    spec("card.leave", &["<Esc>", "<C-c>"], "Answer later, where that is possible", "あとで答える（閉じられる場合）"),
];

/// More default keys, by the mode they are for: those of [`ALL`] are for the
/// mode its family belongs to.
#[rustfmt::skip]
pub(crate) const MORE: &[(Table, &[(&str, &str)])] = &[
    // Where nothing else reads letters: in the composer's Normal mode, in texts
    // and messages, and in lists.
    (Table::Normal, &[
        (":", "line.open"),
        ("g?", "help.here"),
        ("H", "tab.previous"),
        ("L", "tab.next"),
        ("gt", "tab.next"),
        ("gT", "tab.previous"),
        ("]t", "tab.next"),
        ("[t", "tab.previous"),
        ("]b", "session.next"),
        ("[b", "session.previous"),
        ("]q", "waiting.next"),
        ("[q", "waiting.previous"),
        ("<C-^>", "session.alternate"),
        ("<C-6>", "session.alternate"),
        ("<C-o>", "jump.back"),
        ("<A-Left>", "jump.back"),
        ("<C-i>", "jump.forward"),
        ("<Tab>", "jump.forward"),
        ("<A-Right>", "jump.forward"),
        ("m", "mark.set"),
        ("'", "mark.go"),
        ("`", "mark.go"),
        ("<C-h>", "window.left"),
        ("<C-j>", "window.down"),
        ("<C-k>", "window.up"),
        ("<C-l>", "window.right"),
        ("<C-Left>", "window.narrower"),
        ("<C-Right>", "window.wider"),
        ("<C-Up>", "window.taller"),
        ("<C-Down>", "window.shorter"),
        ("<Esc>", "read.cancel"),
        ("<C-c>", "agent.interrupt"),
        // These read the messages over the composer.
        ("<C-d>", "read.half_down"),
        ("<C-u>", "read.half_up"),
        ("<C-f>", "read.page_down"),
        ("<PageDown>", "read.page_down"),
        ("<C-b>", "read.page_up"),
        ("<PageUp>", "read.page_up"),
        ("/", "read.search"),
        ("?", "read.search_back"),
        ("n", "read.next_match"),
        ("N", "read.previous_match"),
        ("<CR>", "insert.send"),
        ("<C-CR>", "insert.send"),
        ("<D-CR>", "insert.send"),
        ("<S-Tab>", "agent.next_mode"),
    ]),
    (Table::Insert, &[("<S-Tab>", "agent.next_mode")]),
    // Only in a page.
    (Table::Text, &[("p", "page.phone")]),
    (Table::Visual, &[
        ("i", "edit.inside"),
        ("a", "edit.around"),
        ("o", "edit.other_end"),
        ("d", "session.close"),
    ]),
    (Table::List, &[
        ("<CR>", "read.open"),
        ("l", "read.open"),
        ("<Right>", "read.open"),
        ("o", "read.open"),
        ("a", "agent.new"),
        ("r", "session.rename"),
        ("p", "session.pin"),
        ("dd", "session.close"),
        ("x", "session.close"),
        ("u", "session.reopen"),
        ("g1", "group.1"),
        ("g2", "group.2"),
        ("g3", "group.3"),
        ("g4", "group.4"),
        ("g5", "group.5"),
        ("f", "group.next"),
        ("q", "read.close"),
    ]),
];

/// On a Mac also these, wherever the keyboard is.
#[rustfmt::skip]
pub(crate) const MAC: &[(&str, &str)] = &[
    ("<D-n>", "agent.new"),
    ("<D-A-n>", "terminal.new"),
    ("<D-t>", "tab.new"),
    ("<D-S-t>", "session.reopen"),
    ("<D-w>", "window.close"),
    ("<D-S-w>", "tab.close"),
    ("<D-d>", "window.vsplit"),
    ("<D-S-d>", "window.split"),
    ("<D-[>", "jump.back"),
    ("<D-]>", "jump.forward"),
    ("<D-A-Left>", "window.left"),
    ("<D-A-Right>", "window.right"),
    ("<D-S-CR>", "window.zoom"),
    ("<D-C-=>", "window.equal"),
    ("<D-C-Left>", "window.narrower"),
    ("<D-C-Right>", "window.wider"),
    ("<D-C-Up>", "window.shorter"),
    ("<D-C-Down>", "window.taller"),
    ("<D-{>", "tab.previous"),
    ("<D-}>", "tab.next"),
    ("<D-k>", "session.find"),
    ("<D-j>", "waiting.next"),
    ("<D-A-Up>", "session.previous"),
    ("<D-A-Down>", "session.next"),
    ("<D-p>", "file.find"),
    ("<D-S-f>", "file.grep"),
    ("<D-S-g>", "diff.show"),
    ("<D-o>", "page.open"),
    ("<D-r>", "page.reload"),
    ("<D-C-r>", "page.phone"),
    ("<D-e>", "agent.chat"),
    ("<D-C-s>", "sidebar.toggle"),
    ("<D-S-p>", "help.commands"),
    ("<D-,>", "app.settings"),
];

/// What a key of the standard keyboard does where that is less than what the
/// command does with Vim's.
#[rustfmt::skip]
const STANDARD_TITLES: &[(&str, &str, &str)] = &[
    ("insert.leave", "Close the offers, or stop the agent", "候補を閉じる・エージェントを止める"),
    ("read.cancel", "Back, one step", "1つ戻る"),
    ("card.leave", "To the text field, or back to the question", "入力欄へ・質問へ戻る"),
    ("agent.next_mode", "The agent's next mode", "エージェントの次のモード"),
];

pub(crate) fn standard_title(command: &str, japanese: bool) -> Option<&'static str> {
    let own = STANDARD_TITLES.iter().find(|(name, ..)| *name == command);
    match own {
        Some((_, _, own)) if japanese => Some(own),
        Some((_, own, _)) => Some(own),
        None => find(command).map(|spec| spec.title(japanese)),
    }
}

/// A command, its keys on a Mac, and those elsewhere.
type Twofold = (&'static str, &'static str, &'static str);

/// The standard keyboard, in place of all the defaults above: a command with
/// its keys on a Mac and elsewhere. Letters are text, so none is bound but on
/// questions about devices, which stand over everything. What works everywhere
/// has ⌘ on a Mac and mostly Ctrl and Shift elsewhere, as in terminals there:
/// Ctrl and a letter is a program's. GNOME takes Ctrl, Alt and an arrow for its
/// workspaces, so there is another way to the windows.
#[rustfmt::skip]
pub(crate) const STANDARD: &[(Table, &[Twofold])] = &[
    (Table::Terminal, &[
        ("agent.new", "<D-n>", "<C-S-n>"),
        ("terminal.new", "<D-A-n>", "<C-A-n>"),
        ("session.find", "<D-k>", "<C-S-k>"),
        ("waiting.next", "<D-j>", "<C-S-j>"),
        ("session.reopen", "<D-S-t>", "<C-A-z>"),
        ("help.commands", "<D-S-p>", "<C-S-p>"),
        ("read.search", "<D-f>", "<C-S-f>"),
        ("file.find", "<D-p>", "<C-A-p>"),
        ("file.grep", "<D-S-f>", "<C-A-f>"),
        ("diff.show", "<D-S-g>", "<C-S-g>"),
        ("page.open", "<D-o>", "<C-A-o>"),
        ("page.reload", "<D-r>", "<C-S-r>"),
        ("page.phone", "<D-C-r>", "<C-A-r>"),
        ("agent.chat", "<D-e>", "<C-A-e>"),
        ("sidebar.toggle", "<D-C-s>", "<C-S-b>"),
        ("tab.new", "<D-t>", "<C-S-t>"),
        ("tab.next", "<D-}> <C-Tab>", "<C-Tab> <C-PageDown>"),
        ("tab.previous", "<D-{> <C-S-Tab>", "<C-S-Tab> <C-PageUp>"),
        ("tab.close", "<D-S-w>", ""),
        ("tab.1", "<D-1>", "<A-1>"),
        ("tab.2", "<D-2>", "<A-2>"),
        ("tab.3", "<D-3>", "<A-3>"),
        ("tab.4", "<D-4>", "<A-4>"),
        ("tab.5", "<D-5>", "<A-5>"),
        ("tab.6", "<D-6>", "<A-6>"),
        ("tab.7", "<D-7>", "<A-7>"),
        ("tab.8", "<D-8>", "<A-8>"),
        ("tab.9", "<D-9>", "<A-9>"),
        ("window.vsplit", "<D-d>", "<C-S-o>"),
        ("window.split", "<D-S-d>", "<C-S-e>"),
        ("window.close", "<D-w>", "<C-S-w>"),
        ("window.left", "<D-A-Left>", "<A-S-Left> <C-A-Left>"),
        ("window.right", "<D-A-Right>", "<A-S-Right> <C-A-Right>"),
        ("window.up", "<D-A-Up>", "<A-S-Up> <C-A-Up>"),
        ("window.down", "<D-A-Down>", "<A-S-Down> <C-A-Down>"),
        ("window.zoom", "<D-S-CR>", "<C-S-CR>"),
        ("window.equal", "<D-C-=>", ""),
        ("window.narrower", "<D-C-Left>", ""),
        ("window.wider", "<D-C-Right>", ""),
        ("window.shorter", "<D-C-Up>", ""),
        ("window.taller", "<D-C-Down>", ""),
        ("jump.back", "<D-[>", ""),
        ("jump.forward", "<D-]>", ""),
        ("help.keys", "<F1>", "<F1>"),
        ("app.settings", "<D-,>", "<C-,>"),
        ("app.quit", "", "<C-S-q>"),
    ]),
    (Table::Insert, &[
        ("insert.send", "<CR> <D-CR>", "<CR> <C-CR>"),
        ("insert.newline", "<S-CR> <A-CR> <C-j>", "<S-CR> <A-CR> <C-j>"),
        ("insert.leave", "<Esc>", "<Esc>"),
        ("insert.clear", "<C-c>", "<C-c>"),
        ("insert.earlier", "<Up> <C-p>", "<Up> <C-p>"),
        ("insert.later", "<Down> <C-n>", "<Down> <C-n>"),
        ("insert.complete", "<Tab>", "<Tab>"),
        ("insert.delete_word", "<C-w>", "<C-w>"),
        ("insert.delete_line", "<C-u>", "<C-u>"),
        ("agent.next_mode", "<S-Tab>", "<S-Tab>"),
        ("read.page_up", "<PageUp>", "<PageUp>"),
        ("read.page_down", "<PageDown>", "<PageDown>"),
        ("read.next_match", "<F3> <D-g>", "<F3>"),
        ("read.previous_match", "<S-F3>", "<S-F3>"),
    ]),
    (Table::Text, &[
        ("read.left", "<Left>", "<Left>"),
        ("read.down", "<Down>", "<Down>"),
        ("read.up", "<Up>", "<Up>"),
        ("read.right", "<Right>", "<Right>"),
        ("read.extend_left", "<S-Left>", "<S-Left>"),
        ("read.extend_down", "<S-Down>", "<S-Down>"),
        ("read.extend_up", "<S-Up>", "<S-Up>"),
        ("read.extend_right", "<S-Right>", "<S-Right>"),
        ("read.word", "<A-Right>", "<C-Right>"),
        ("read.word_back", "<A-Left>", "<C-Left>"),
        ("read.line_start", "<Home> <D-Left>", "<Home>"),
        ("read.line_end", "<End> <D-Right>", "<End>"),
        ("read.top", "<D-Up>", "<C-Home>"),
        ("read.bottom", "<D-Down>", "<C-End>"),
        ("read.page_up", "<PageUp>", "<PageUp>"),
        ("read.page_down", "<PageDown>", "<PageDown>"),
        ("read.next_match", "<F3> <D-g>", "<F3>"),
        ("read.previous_match", "<S-F3>", "<S-F3>"),
        ("read.copy", "<D-c>", "<C-c> <C-S-c>"),
        ("read.quote", "<D-A-m>", "<C-A-m>"),
        ("read.open", "<CR>", "<CR>"),
        ("read.open_right", "<D-CR>", "<C-CR>"),
        ("read.parent", "<BS>", "<BS>"),
        ("read.reload", "<F5>", "<F5>"),
        ("read.cancel", "<Esc>", "<Esc>"),
        ("jump.back", "", "<A-Left>"),
        ("jump.forward", "", "<A-Right>"),
    ]),
    (Table::List, &[
        ("session.rename", "<F2>", "<F2>"),
        ("session.close", "<Del> <D-BS>", "<Del>"),
    ]),
    (Table::Picker, &[
        ("pick.next", "<Down> <C-n>", "<Down> <C-n>"),
        ("pick.previous", "<Up> <C-p>", "<Up> <C-p>"),
        ("pick.half_down", "<PageDown>", "<PageDown>"),
        ("pick.half_up", "<PageUp>", "<PageUp>"),
        ("pick.open", "<CR>", "<CR>"),
        ("pick.open_right", "<D-CR>", "<C-CR>"),
        ("pick.complete", "<Tab>", "<Tab>"),
        ("pick.delete_word", "<C-w>", "<C-w>"),
        ("pick.agent", "<C-a>", "<A-a>"),
        ("pick.model", "<C-o>", "<A-m>"),
        ("pick.effort", "<C-e>", "<A-e>"),
        ("pick.machine", "<C-r>", "<A-c>"),
        ("pick.worktree", "<C-g>", "<A-w>"),
        ("pick.branch", "<C-b>", "<A-b>"),
        ("pick.close", "<Esc> <C-c>", "<Esc>"),
    ]),
    (Table::Card, &[
        ("card.1", "1", "1"),
        ("card.2", "2", "2"),
        ("card.3", "3", "3"),
        ("card.4", "4", "4"),
        ("card.5", "5", "5"),
        ("card.6", "6", "6"),
        ("card.7", "7", "7"),
        ("card.8", "8", "8"),
        ("card.9", "9", "9"),
        ("card.next", "<Down>", "<Down>"),
        ("card.previous", "<Up>", "<Up>"),
        ("card.half_down", "<PageDown>", "<PageDown>"),
        ("card.half_up", "<PageUp>", "<PageUp>"),
        ("card.answer", "<CR>", "<CR>"),
        ("card.dialog", "<Tab>", "<Tab>"),
        ("card.yes", "y", "y"),
        ("card.no", "n", "n"),
        ("card.both", "b", "b"),
        ("card.own", "m", "m"),
        ("card.leave", "<Esc>", "<Esc>"),
    ]),
];

/// From a terminal, too, where the user wants them there.
pub(crate) const WINDOW_KEYS: &[(&str, &str)] = &[
    ("<C-h>", "window.left"),
    ("<C-j>", "window.down"),
    ("<C-k>", "window.up"),
    ("<C-l>", "window.right"),
];

/// Keys that were the defaults before. They go on where nothing else has taken
/// them, and stand in no list.
pub(crate) const OLD: &[(&str, &str)] = &[
    ("<leader>ak", "session.close"),
    ("<leader>ar", "session.rename"),
    ("<leader>aP", "session.pin"),
    ("<leader>au", "session.reopen"),
    ("<leader>al", "session.alternate"),
    ("<leader>ao", "session.overview"),
    ("<leader>]", "session.next"),
    ("<leader>[", "session.previous"),
];

/// What must stay possible, whatever the user takes away.
pub(crate) const NEEDED: &[(Table, &str, &str)] = &[
    (Table::Normal, "<Esc>", "read.cancel"),
    (Table::Insert, "<Esc>", "insert.leave"),
    (Table::Terminal, "<C-\\><C-n>", "terminal.leave"),
    (Table::Picker, "<Esc>", "pick.close"),
    (Table::Card, "<Esc>", "card.leave"),
];

/// Names that commands had before.
const RENAMED: &[(&str, &str)] = &[
    ("session.last", "session.alternate"),
    ("agent.waiting", "waiting.next"),
];
