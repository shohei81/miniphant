//! Everything the apps can do, by name. A name is what the configuration
//! file binds keys to, what a menu runs and what the palette lists, so it
//! stays once released.
//!
//! | name | default keys (`<C-w>` ones also after `<leader>w`) |
//! | --- | --- |
//! | `window.left` `.down` `.up` `.right` | `<C-w>h` `j` `k` `l` |
//! | `window.next` `window.previous` `window.last` | `<C-w>w` `<C-w>W` `<C-w>p` |
//! | `window.split` `window.vsplit` | `<C-w>s` `<C-w>v` |
//! | `window.close` `window.only` | `<C-w>c` and `<C-w>q`, `<C-w>o` |
//! | `window.move_left` `_down` `_up` `_right` | `<C-w>H` `J` `K` `L` |
//! | `window.wider` `.narrower` `.taller` `.shorter` | `<C-w>>` `<` `+` `-` |
//! | `window.equal` `window.zoom` `window.to_tab` | `<C-w>=` `<C-w>z` `<C-w>T` |
//! | `tab.new` `tab.close` | `<leader><Tab><Tab>` `<leader><Tab>d` |
//! | `tab.next` `tab.previous` | `<C-w>gt` `<C-w>gT`, `<leader><Tab>]` `[` |
//! | `tab.1` … `tab.9` | `<leader>1` … `<leader>9` |
//! | `agent.new` | `<leader>an` |
//! | `agent.waiting`: the next session that waits | `<leader>aa` |
//! | `agent.chat`: conversation or terminal | `<leader>ac` |
//! | `agent.stop` `agent.commands` | `<leader>as` `<leader>a/` |
//! | `agent.attach` `agent.dialog`: its own screen | `<leader>af` `<leader>ap` |
//! | `agent.steps`: all it did | `<leader>ax` |
//! | `agent.subagents`: those it started, as a tree | `<leader>at` |
//! | `agent.take_back`: a message that waits for its machine | `<leader>ae` |
//! | `agent.model`: another model, effort or agent | `<leader>am` |
//! | `agent.compact`: writes the command that shortens its context | `<leader>az` |
//! | `session.overview`: all of them, in groups | `<leader>ao` |
//! | `session.find` `session.last` | `<leader>fb` `<leader>al` |
//! | `session.resume`: an earlier conversation | `<leader>fr` |
//! | `session.reopen`: what ended last | `<leader>au` |
//! | `session.next` `session.previous` | `<leader>]` `<leader>[` |
//! | `session.rename` `session.close` | `<leader>ar` `<leader>ak` |
//! | `session.pin`: before the others of its machine, or no longer | `<leader>aP` |
//! | `terminal.new` `terminal.toggle` `terminal.kill` | `<leader>tn` `<leader>tt` `<leader>tk` |
//! | `file.find` `file.grep` `file.tree` | `<leader>ff` `<leader>fg` `<leader>e` |
//! | `diff.show` | `<leader>gd` |
//! | `sidebar.toggle` `sidebar.focus` `sidebar.side` | `<leader>b` `<leader>s` and none |
//! | `help.commands` `help.keys` | `<leader>fc` `<leader>?` |
//! | `device.add`: lets a phone or computer in | `<leader>md` |
//! | `machine.add`: adds one to this app | `<leader>ma` |
//! | `machine.doctor`: what may be wrong with it | `<leader>mi` |
//! | `app.settings` `app.config` `app.welcome` `app.quit` | `<leader>,` and none for the rest |
//! | `read.*`: what moves through a text, see [`crate::reader`] | Vim's |
//!
//! Where nothing else reads letters, that is in a text, the messages, the
//! sidebar and the composer's Normal mode, `H` and `L` go to the previous and
//! the next tab ([`READING`]). The sidebar has keys of its own for what one does
//! with a session ([`SIDEBAR`]).
//!
//! What the names leave open:
//!
//! - After `<C-w>` a letter works with `Ctrl` still held, as in Vim, except
//!   `<C-w><C-c>`, which gives up. A number between it and the last key
//!   counts: `<C-w>10>`. Before `<C-w>` it does so only where no agent reads
//!   it.
//! - `window.split` and `window.vsplit` show the same text once more; beside
//!   a session they open an empty window.
//! - `window.left` in the leftmost window goes to the sidebar when it is
//!   open, `window.right` in the rightmost one where it stands at the right. In a conversation `window.up` and `window.down` first move
//!   between the messages and the terminal below them.
//! - `window.next` with a number goes to the window of that number,
//!   `tab.next` to the tab.
//! - `file.*`, `diff.show` and `<CR>` on a file open in the focused window.
//!   Over a session, `q` goes back to it; elsewhere it closes the window.
//! - `session.*` and `terminal.kill` are about the session under the
//!   cursor while the sidebar or the overview has the keyboard.
//! - `session.overview` opens in the focused window, or goes to where it is
//!   open already. It has the sidebar's keys; `1` to `5` list one group
//!   alone, the same again or `<Esc>` all of them.
//! - `session.close` and `terminal.kill` ask while the session works; the
//!   same command again within five seconds ends it. What ended comes back with
//!   `session.reopen`, first what the window says has ended there, then the
//!   last one: an agent goes on with its conversation, a shell starts anew in
//!   its folder.
//! - `session.find` lists the sessions there are and below them the earlier
//!   conversations of all agents, `session.resume` those alone.
//! - `agent.model` lists the models of the agent here, then the efforts of the
//!   one taken. `<C-a>` lists the other agents: one of them starts in the same
//!   folder with the conversation so far as a file.
//! - `terminal.new` opens below, or in the focused window when it is empty.
//!   From an empty window it starts, as `agent.new` does, in the folder of
//!   the session the user was in last.
//!   `terminal.toggle` shows and hides one shell for each session, below
//!   it; from an agent `terminal.kill` ends that one.
//! - `agent.chat` is remembered for the session.
//! - `agent.commands` opens the offers in the composer, `agent.attach` lets
//!   the user choose files for it. `agent.dialog` shows the agent's own
//!   terminal over the conversation until `<Esc>` twice in a row, a click
//!   beside it, or the command again. `agent.steps` shows its steps alone,
//!   the newest last; `q` goes back.
//!
//! # Connecting
//!
//! - The sheet of `device.add` shows a code: `c` copies its link, `w`
//!   switches between typing and only watching, `n` makes a new code, `r`
//!   opens the settings for how this machine is reached, `<Esc>` closes it and takes the code
//!   back. Once a device has come, the sheet says who, and asks whether it
//!   gets the other machines too: `<CR>` gives them, `<Esc>` does not.
//! - The picker of `machine.add` lists machines nearby, hosts of the SSH
//!   configuration and *Paste a link*; a link can also be typed or pasted
//!   into its field. While it connects `<Esc>` gives up. Once the other side
//!   has allowed it, `<CR>` says that both screens show the same digits; `b`
//!   says so too and lets the other machine in to this computer, if it asks
//!   for that. `<CR>` also opens a terminal where SSH needs one, installs
//!   Miniphant where there is none, and tries again after a failure.
//! - When another machine wants in, a card says so over everything: `y`
//!   allows it, `b` allows both ways where that is on offer, `n` refuses. Its
//!   answers have numbers too, as have the two of the picker.
//! - What lets somebody in takes a key or a click only after half a second on
//!   show, and the card no key while the user types, so that nothing is
//!   allowed that was not seen.
//!
//! # The composer
//!
//! The app's own field under a conversation; these keys are not in the
//! configuration.
//!
//! - *Insert*: `<CR>` sends, also with `Ctrl` or `Cmd`, `<S-CR>`, `<A-CR>` and
//!   `<C-j>` begin a line, `<C-w>` and `<C-u>` delete. `/` in the empty field
//!   offers the agent's commands, `@` files: `<C-j>`, `<C-k>`, `<C-n>`, `<C-p>`
//!   and the arrows choose, `<Tab>` writes the chosen one out, `<CR>` does too
//!   or runs a command. Without offers `<C-p>`, `<Up>`, `<C-n>` and `<Down>` go
//!   through what was sent before, from the first or the last line. `<C-c>`
//!   empties the field, or stops the agent when it is empty. `<S-Tab>` and
//!   chords a text field does not use, such as `<C-o>`, `<C-t>`, `<C-r>`,
//!   `<C-g>` and `<A-p>`, go to the agent.
//! - *Normal* and *Visual*: `h j k l w b e W B E 0 ^ $ gg G f F t T ; , { }`
//!   with numbers; `d c y` with them, doubled, and with the objects `w W p`,
//!   the three quotes and all brackets after `i` or `a`; `x X s S r ~ J D C Y
//!   p P u <C-r> .`, `v V o`, `i a I A
//!   o O`. `<CR>` sends, `j` and `k` past the text go through what was sent,
//!   `<C-d> <C-u> <C-f> <C-b>` scroll the messages, `/ ? n N` search them.
//!   `<Esc>` with nothing under way stops a working agent.
//! - With `[agents] vim = false` there is no Normal mode: `<Esc>` closes the
//!   offers, else stops a working agent, else goes to the messages, where the
//!   app's keys work and `i` comes back.
//! - A question's answer that takes the user's own words opens a field for
//!   them: `<CR>` answers, `<Esc>` goes back.
//! - A question: `1` to `9` answer, `j` `k` and the arrows choose, `<CR>`
//!   answers, `<Tab>` shows the agent's own dialog. For half a second after
//!   typing it takes no key, so that text does not answer it.
//!
//! # The picker
//!
//! `<CR>` opens in the focused window, `<C-v>` to the right, `<C-x>` below,
//! `<C-t>` in a new tab. `<C-j>`, `<C-k>`, `<C-n>`, `<C-p>` and the arrows
//! choose, `<C-w>` takes the last word away, `<Esc>` and `<C-c>` close it.
//! Among sessions `<C-d>` ends the chosen one, and the list stays. In the one
//! for a new agent:
//!
//! - `<C-a>` lists the agents, `<C-o>` the models, `<C-e>` the efforts and,
//!   where there are several, `<C-r>` the machines. The same key again goes
//!   to the next, `<CR>` takes one, `<Esc>` none; both lead back to the
//!   folder. What is taken holds for whatever folder is chosen then.
//! - Else a folder starts with what it ran last, or with what was started
//!   last; a model and an effort are remembered for each agent. The machine
//!   is that of the focused session.
//! - An agent that is not installed or signed in is set up by `<CR>`, in a
//!   terminal.
//! - Words are looked for in the folders the machine knows. What has a `/`
//!   or is `~` is a path, from the session's folder when it does not start
//!   at `/` or `~`: `<Tab>` completes one folder, `<C-w>` goes one up.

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

pub(crate) struct Spec {
    pub name: &'static str,
    /// Its default keys: in a text for `read.*`, else while the app's keys
    /// work.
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
            "diff.show" => "file-diff",
            "jump.back" => "arrow-left",
            "jump.forward" => "arrow-right",
            "line.open" => "search",
            "help.here" => "keyboard",
            "app.theme" => "sun-moon",
            "window.split" => "rows-2",
            "window.vsplit" => "columns-2",
            "window.zoom" | "window.only" => "maximize-2",
            "help.commands" => "search",
            "help.keys" => "keyboard",
            "app.settings" => "settings",
            "app.config" => "file-cog",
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

    /// It counts only where the keyboard is, and is in no list of commands.
    pub fn is_local(&self) -> bool {
        self.reads()
    }

    /// It moves through a text or does something with it.
    pub fn reads(&self) -> bool {
        self.name.starts_with("read.")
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
    ("消す", &["window.close", "tab.close", "session.close"]),
    ("削除", &["window.close", "session.close", "session.close_tree"]),
    ("閉じる", &["window.close", "tab.close", "window.only", "session.close"]),
    ("終了", &["app.quit", "window.close", "session.close", "terminal.kill"]),
    ("戻る", &["jump.back", "session.alternate", "window.last"]),
    ("元に戻す", &["session.reopen"]),
    ("止める", &["agent.stop"]),
    ("ショートカット", &["help.keys", "help.here"]),
];

/// The commands people may mean by a word, or by its beginning.
pub(crate) fn called(word: &str) -> &'static [&'static str] {
    let is_enough = !word.is_ascii() || word.len() > 2;
    let mut all = WORDS.iter().filter(|_| is_enough);
    all.find(|(known, _)| known.starts_with(word))
        .map_or(&[], |(_, commands)| commands)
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
    spec("file.find", &["<leader>ff", "<leader><Space>"], "Find file", "ファイルを探す"),
    spec("file.grep", &["<leader>fg", "<leader>/"], "Find text in files", "ファイルの中を検索"),
    spec("file.tree", &["<leader>e"], "Files", "ファイル一覧"),
    spec("diff.show", &["<leader>gd"], "Changes", "変更を表示"),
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
    spec("app.settings", &["<leader>,"], "Settings", "設定"),
    spec("app.config", &[], "Edit configuration file", "設定ファイルを編集"),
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
    spec("read.group", &["f"], "Next group of the overview", "一覧の次のグループ"),
    spec("read.reload", &["r"], "Load again", "読み直す"),
    spec("read.close", &["q"], "Close", "閉じる"),
    spec("read.quote", &["c"], "Quote to the agent", "エージェントに引用"),
    spec("read.type", &["i", "a"], "Back to the terminal", "ターミナルに戻る"),
];

/// More default keys of commands that are not `read.*`, for where nothing else
/// reads letters: in a text, the messages, the sidebar and the composer's
/// Normal mode.
#[rustfmt::skip]
pub(crate) const READING: &[(&str, &str)] = &[
    (":", "line.open"),
    ("g?", "help.here"),
    ("H", "tab.previous"),
    ("L", "tab.next"),
    ("gT", "tab.previous"),
    ("gt", "tab.next"),
    ("[t", "tab.previous"),
    ("]t", "tab.next"),
    ("[b", "session.previous"),
    ("]b", "session.next"),
    ("[q", "waiting.previous"),
    ("]q", "waiting.next"),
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
    ("ZZ", "window.close"),
    ("ZQ", "window.close"),
    ("<C-h>", "window.left"),
    ("<C-j>", "window.down"),
    ("<C-k>", "window.up"),
    ("<C-l>", "window.right"),
    ("<C-Left>", "window.narrower"),
    ("<C-Right>", "window.wider"),
    ("<C-Up>", "window.taller"),
    ("<C-Down>", "window.shorter"),
];

/// The same in the sidebar and the overview alone, where they come before all others.
pub(crate) const SIDEBAR: &[(&str, &str)] = &[
    ("l", "read.open"),
    ("<Right>", "read.open"),
    ("o", "read.open"),
    ("a", "agent.new"),
    ("r", "session.rename"),
    ("p", "session.pin"),
    ("dd", "session.close"),
    ("x", "session.close"),
    ("u", "session.reopen"),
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

/// Names that commands had before.
const RENAMED: &[(&str, &str)] = &[
    ("session.last", "session.alternate"),
    ("agent.waiting", "waiting.next"),
];
