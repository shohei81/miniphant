//! The keys of the moment: the four or five that count where the keyboard is,
//! for the right end of the status line.

use super::{Content, Desk, Over};
use crate::clock::Instant;
use crate::config::Hints;
use crate::key::{self, Code, symbols};
use crate::keymap::Scope;
use crate::picker::Kind;
use crate::{MomentKey, Typing, View};

/// Commands with a word each. Where a command has several keys, the one to show
/// stands beside it.
type Words = (&'static str, &'static str, &'static str, &'static str);

const LEAVES: Words = ("terminal.leave", "", "leave", "抜ける");
const STOPS: Words = ("agent.interrupt", "", "stop", "止める");
const LINE: Words = ("line.open", "", "command", "コマンド");
const KEYS: Words = ("help.here", "", "keys", "キー");
const BACK: Words = ("read.close", "", "back", "戻る");
const OPENS: Words = ("read.open", "<CR>", "open", "開く");
const WRITES: Words = ("read.type", "", "write", "入力");
/// `<Esc>`, for who came without Vim.
const RETURNS: Words = ("read.cancel", "<Esc>", "write", "入力");
const COMMENTS: Words = ("read.quote", "", "comment", "コメント");
const SEARCHES: Words = ("read.search", "", "search", "検索");
const CANCELS: Words = ("read.cancel", "", "cancel", "取り消す");

/// The composer in Normal mode.
const COMPOSER: &[Words] = &[
    ("edit.insert", "", "write", "入力"),
    ("insert.send", "<CR>", "send", "送信"),
    ("window.up", "<C-k>", "messages", "会話"),
    LINE,
];
const SELECTING: &[Words] = &[
    ("edit.copy", "", "copy", "コピー"),
    ("edit.delete", "", "delete", "削除"),
    ("edit.change", "", "change", "変更"),
    CANCELS,
];
const MESSAGES: &[Words] = &[
    WRITES,
    ("read.copy_line", "yy", "copy", "コピー"),
    OPENS,
    COMMENTS,
    LINE,
];
/// The sidebar and the overview.
const LIST: &[Words] = &[
    BACK,
    OPENS,
    ("session.close", "dd", "end", "終了"),
    ("session.reopen", "u", "undo", "元に戻す"),
    ("agent.new", "a", "new", "新規"),
    KEYS,
];
const EMPTY: &[Words] = &[
    ("agent.new", "", "new session", "新しいセッション"),
    ("session.find", "", "sessions", "セッション"),
    LINE,
    KEYS,
];
const PICKER: &[Words] = &[
    ("pick.close", "<Esc>", "close", "閉じる"),
    ("pick.open", "<CR>", "open", "開く"),
    ("pick.open_right", "", "right", "右に"),
    ("pick.open_below", "<C-s>", "below", "下に"),
];

impl Desk {
    /// The keyboard is in a window with nothing in it.
    fn is_here_free(&self) -> bool {
        !self.sidebar.focused && self.is_free()
    }

    /// For who wants no Vim, unless its keys were used to get here.
    pub(super) fn is_plain(&self) -> bool {
        !self.config.options.vim && !self.vim_moves
    }

    /// The way back comes first; the app leaves out from the end what it has no
    /// room for.
    pub(super) fn moment(&self) -> Vec<MomentKey> {
        let is_away = self.sidebar.focused || self.way_back(self.layout.focus()).is_some();
        let shows = match self.config.options.hints {
            Hints::Always => true,
            // The way out of a program is shown all the same.
            Hints::Away => is_away || matches!(self.typing_shown(), Some(Typing::Program)),
            Hints::Off => false,
        };
        if !shows {
            return Vec::new();
        }
        match &self.over {
            Some(Over::Picker(picker)) => return self.picker_keys(&picker.kind),
            Some(Over::Prompt(_)) => {
                let ends = [
                    ("pick.close", "<Esc>", "cancel", "取り消す"),
                    ("pick.open", "<CR>", "done", "決定"),
                ];
                return self.keys_for(Scope::Picker, &ends);
            }
            // They have their keys on their buttons.
            Some(_) => return Vec::new(),
            None => {}
        }
        let scope = self.scope_here();
        let mut keys = match scope {
            Scope::Terminal => self.terminal_keys(),
            Scope::Agent => {
                let mut keys =
                    self.keys_for(scope, &[("window.next", "<C-w>w", "window", "ウィンドウ")]);
                let writes = MomentKey::fixed("i", self.tr("write", "入力"));
                keys.insert(0, writes);
                keys
            }
            Scope::Insert => self.insert_keys(),
            Scope::Composer => self.keys_for(scope, COMPOSER),
            Scope::ComposerVisual => self.keys_for(scope, SELECTING),
            Scope::Card => self.card_keys(),
            Scope::List if self.is_here_free() => {
                let mut keys = if self.is_plain() {
                    self.keys_for(scope, &EMPTY[..2])
                } else {
                    self.keys_for(scope, EMPTY)
                };
                if self.pane().was.is_some() {
                    let again = ("session.reopen", "u", "open again", "開き直す");
                    keys.splice(0..0, self.keys_for(scope, &[again]));
                }
                keys
            }
            Scope::List => self.keys_for(scope, LIST),
            Scope::ListSelecting => {
                let ends = [("session.close", "d", "end", "終了"), CANCELS];
                self.keys_for(scope, &ends)
            }
            Scope::Selecting => {
                let copies = ("read.copy", "", "copy", "コピー");
                self.keys_for(scope, &[copies, COMMENTS, CANCELS])
            }
            Scope::Reading if self.reads_text() => self.text_keys(),
            Scope::Reading if self.is_chat(self.pane()) && self.is_plain() => {
                self.keys_for(scope, &[RETURNS, OPENS, COMMENTS])
            }
            Scope::Reading if self.is_chat(self.pane()) => self.keys_for(scope, MESSAGES),
            Scope::Reading if self.is_plain() => {
                self.keys_for(scope, &[BACK, OPENS, COMMENTS, KEYS])
            }
            Scope::Reading => {
                let copies = ("read.copy_line", "yy", "copy", "コピー");
                self.keys_for(scope, &[BACK, OPENS, copies, COMMENTS, KEYS])
            }
            Scope::Picker => Vec::new(),
        };
        let stops = matches!(scope, Scope::Composer) || scope == Scope::Reading;
        if stops && self.may_stop(self.pane()) && !self.sidebar.focused {
            let stop = self.keys_for(scope, &[STOPS]);
            let after = keys.iter().take_while(|key| key.back).count();
            keys.splice(after..after, stop);
        }
        let is_beside = !self.sidebar.focused && self.keeps_field(self.pane());
        if is_beside && matches!(scope, Scope::Insert | Scope::Composer) {
            let command = self.leads_to_card();
            keys.retain(|key| key.command != command);
            let leads = (command, "<Esc>", "answer the question", "質問に回答");
            keys.splice(0..0, self.keys_for(scope, &[leads]));
        } else if !self.sidebar.focused && self.notice(self.pane()).is_some() {
            let opens = ("card.dialog", "", "its screen", "エージェントの画面");
            keys.splice(0..0, self.keys_for(Scope::Card, &[opens]));
        }
        let is_calm = matches!(scope, Scope::Reading | Scope::List) && !is_away;
        if matches!(scope, Scope::Composer | Scope::Agent) || is_calm && self.is_plain() {
            let menu = symbols(&[self.config.leader], self.mac);
            keys.push(MomentKey::fixed(&menu, self.tr("menu", "メニュー")));
        }
        keys
    }

    /// Those of the commands that have a key there.
    fn keys_for(&self, scope: Scope, words: &[Words]) -> Vec<MomentKey> {
        let one = |(command, keys, english, japanese): &Words| {
            let wanted = key::parse(keys).filter(|keys| {
                let hit = self.keymap.look(scope, keys);
                hit.command() == Some(*command)
            });
            let keys = wanted.or_else(|| Some(self.keymap.key_of(scope, command)?.to_vec()))?;
            Some(MomentKey {
                shown: symbols(&keys, self.mac),
                text: self.tr(english, japanese).into(),
                command: (*command).into(),
                back: matches!(*command, "read.close" | "terminal.leave" | "pick.close"),
            })
        };
        words.iter().filter_map(one).collect()
    }

    /// In a terminal that takes what is typed.
    fn terminal_keys(&self) -> Vec<MomentKey> {
        let mut keys = self.keys_for(Scope::Terminal, &[LEAVES]);
        let has_normal = match self.typing_shown() {
            Some(Typing::Shell) => self.config.options.shell_esc,
            Some(Typing::Insert) => true,
            _ => false,
        };
        if has_normal {
            let esc = symbols(&[Code::Esc.into()], self.mac);
            let text = if self.config.options.vim {
                self.tr("normal", "ノーマル")
            } else {
                self.tr("read", "読む")
            };
            let mut esc = MomentKey::fixed(&esc, text);
            esc.back = true;
            keys = vec![esc];
        }
        keys
    }

    fn insert_keys(&self) -> Vec<MomentKey> {
        let pane = self.pane();
        let is_empty = self.is_draft_empty();
        let send = ("insert.send", "<CR>", "send", "送信");
        let leave = ("insert.leave", "<Esc>", "normal", "ノーマル");
        let mut keys = Vec::new();
        if !self.config.options.vim && !self.writes_own(pane) {
            return self.plain_insert_keys(is_empty);
        }
        if is_empty && self.may_stop(pane) {
            keys = self.keys_for(Scope::Insert, &[("insert.clear", "", "stop", "止める")]);
        }
        if self.writes_own(pane) {
            let answers = ("insert.send", "<CR>", "answer", "回答");
            let back = ("insert.leave", "<Esc>", "back", "戻る");
            return self.keys_for(Scope::Insert, &[back, answers]);
        }
        keys.extend(self.keys_for(Scope::Insert, &[send, leave]));
        if is_empty {
            keys.push(MomentKey::fixed("/", self.tr("commands", "コマンド")));
        }
        keys.push(MomentKey::fixed("@", self.tr("files", "ファイル")));
        keys
    }

    /// Without Vim `<Esc>` stops the agent, and at rest leads to the messages.
    fn plain_insert_keys(&self, is_empty: bool) -> Vec<MomentKey> {
        let works = self.may_stop(self.pane());
        let esc = if self.has_offers() {
            ("insert.leave", "<Esc>", "close", "閉じる")
        } else if works {
            ("insert.leave", "<Esc>", "stop", "止める")
        } else {
            ("insert.leave", "<Esc>", "messages", "会話")
        };
        let send = ("insert.send", "<CR>", "send", "送信");
        let mut words = if works {
            vec![esc, send]
        } else {
            vec![send, esc]
        };
        if !is_empty {
            words.push(("insert.clear", "", "clear", "消去"));
        }
        let mut keys = self.keys_for(Scope::Insert, &words);
        if is_empty {
            keys.push(MomentKey::fixed("/", self.tr("commands", "コマンド")));
        }
        keys.push(MomentKey::fixed("@", self.tr("files", "ファイル")));
        keys
    }

    fn text_keys(&self) -> Vec<MomentKey> {
        let pane = self.pane();
        if self.rests(pane) {
            if self.is_plain() {
                return self.keys_for(Scope::Reading, &[WRITES, SEARCHES, KEYS]);
            }
            let copies = ("read.copy_line", "yy", "copy", "コピー");
            return self.keys_for(Scope::Reading, &[WRITES, copies, SEARCHES, KEYS]);
        }
        let mut words = vec![BACK];
        let line = pane.text.as_ref().and_then(|text| text.line());
        if line.is_some_and(|line| line.target.is_some()) {
            words.push(OPENS);
        }
        let is_own = matches!(
            pane.content,
            Content::Text(View::Help | View::Diagnosis { .. } | View::Subagents { .. })
        );
        if !is_own {
            words.push(COMMENTS);
        }
        words.extend([SEARCHES, KEYS]);
        self.keys_for(Scope::Reading, &words)
    }

    /// What the card shows, and nothing for a moment after another key.
    fn card_keys(&self) -> Vec<MomentKey> {
        if self
            .card_until()
            .is_some_and(|until| until > Instant::now())
        {
            return Vec::new();
        }
        let question = self.question_shown(self.pane());
        let count = question.map_or(0, |question| question.choices.len());
        let number = |digit: usize| {
            let command = format!("card.{digit}");
            let keys = self.keymap.key_of(Scope::Card, &command);
            keys.map(|keys| symbols(keys, self.mac))
        };
        let mut keys = Vec::new();
        if let (Some(first), Some(last)) = (number(1), number(count.clamp(1, 9))) {
            let shown = if count > 1 {
                format!("{first}…{last}")
            } else {
                first
            };
            keys.push(MomentKey::fixed(&shown, self.tr("answer", "回答")));
        }
        let is_whole = self
            .card(self.pane())
            .is_some_and(|question| question.whole);
        keys.extend(self.keys_for(
            Scope::Card,
            &[
                (
                    "card.next",
                    if self.is_plain() { "<Down>" } else { "j" },
                    "next",
                    "次の回答",
                ),
                if is_whole {
                    ("card.answer", "<CR>", "show all", "全体を表示")
                } else if self.reads_on(self.pane()) {
                    ("card.answer", "<CR>", "read on", "続きを読む")
                } else {
                    ("card.answer", "<CR>", "give it", "決定")
                },
                ("card.dialog", "", "its dialog", "エージェントの画面"),
                ("window.up", "<C-k>", "messages", "会話"),
            ],
        ));
        keys
    }

    fn picker_keys(&self, kind: &Kind) -> Vec<MomentKey> {
        let words: &[Words] = match kind {
            Kind::Line(_) => &[
                ("pick.close", "<Esc>", "close", "閉じる"),
                ("pick.open", "<CR>", "run", "実行"),
                ("pick.complete", "", "complete", "補完"),
                ("pick.next", "", "next", "次"),
            ],
            Kind::Sessions => &[
                ("pick.close", "<Esc>", "close", "閉じる"),
                ("pick.open", "<CR>", "open", "開く"),
                ("pick.end", "", "end", "終了"),
                ("pick.open_right", "", "right", "右に"),
                ("pick.open_below", "<C-s>", "below", "下に"),
            ],
            Kind::Import => &[
                ("pick.close", "<Esc>", "close", "閉じる"),
                ("pick.open", "<CR>", "open", "開く"),
            ],
            _ => PICKER,
        };
        self.keys_for(Scope::Picker, words)
    }
}

impl MomentKey {
    /// Of what is no command of the desk's.
    fn fixed(shown: &str, text: &str) -> Self {
        Self {
            shown: shown.into(),
            text: text.into(),
            command: String::new(),
            back: false,
        }
    }
}
