//! The `:` line: Vim's names for what the app does, with their abbreviations,
//! counts and arguments, and below it all commands, by whatever people call
//! them. Nothing happens before `<CR>`.

use std::cmp::Reverse;
use std::time::Instant;

use super::compose::Draft;
use super::end::End;
use super::help::Listing;
use super::keys::DEEPEST;
use super::overview::Group;
use super::run::{New, Where};
use super::{Desk, Land, Over, label};
use crate::command::{self, Does, Spec, Table};
use crate::config::{is_command_name, needed, refused};
use crate::key::{self, Key, written};
use crate::keymap::{Origin, title};
use crate::picker::{Go, Kind, Line, Picker, Row, Run, clean, short};
use crate::reader::Search;
use crate::settings::{self, SettingKind, SettingValue};
use crate::{Effect, Found, PickerRow, SessionRef, StripPart, View, fuzzy, icon};

/// How many lines are remembered.
const HISTORY: usize = 100;

/// What may stand behind a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Takes {
    Nothing,
    /// One session, by number or name, or `#`.
    Session,
    Sessions,
    /// A session or a file.
    Place,
    File,
    /// The name of an agent.
    Agent,
    Model,
    Setting,
    Number,
    Words,
}

/// A name of the line.
pub(super) struct Ex {
    /// What may be left off stands in brackets, as in Vim's help.
    name: &'static str,
    /// It can have a `!`.
    bang: bool,
    takes: Takes,
    /// The command it is when nothing follows.
    runs: Option<&'static str>,
    en: &'static str,
    ja: &'static str,
}

const fn ex(name: &'static str, takes: Takes, runs: &'static str) -> Ex {
    Ex {
        name,
        bang: false,
        takes,
        runs: Some(runs),
        en: "",
        ja: "",
    }
}

const fn own(name: &'static str, takes: Takes, en: &'static str, ja: &'static str) -> Ex {
    Ex {
        name,
        bang: false,
        takes,
        runs: None,
        en,
        ja,
    }
}

const fn bang(ex: Ex) -> Ex {
    Ex { bang: true, ..ex }
}

/// Vim's, then the app's own with a capital, as plugins have them.
#[rustfmt::skip]
const ALL: &[Ex] = &[
    bang(ex("q[uit]", Takes::Nothing, "window.quit")),
    bang(ex("clo[se]", Takes::Nothing, "window.quit")),
    bang(ex("wq", Takes::Nothing, "window.quit")),
    bang(ex("x[it]", Takes::Nothing, "window.quit")),
    bang(ex("exi[t]", Takes::Nothing, "window.quit")),
    bang(ex("hid[e]", Takes::Nothing, "window.quit")),
    bang(ex("on[ly]", Takes::Nothing, "window.only")),
    bang(ex("qa[ll]", Takes::Nothing, "app.quit")),
    bang(ex("quita[ll]", Takes::Nothing, "app.quit")),
    bang(ex("wqa[ll]", Takes::Nothing, "app.quit")),
    bang(ex("xa[ll]", Takes::Nothing, "app.quit")),
    bang(own("w[rite]", Takes::Nothing, "Nothing has to be saved", "保存の必要はありません")),
    bang(own("wa[ll]", Takes::Nothing, "Nothing has to be saved", "保存の必要はありません")),
    bang(own("up[date]", Takes::Nothing, "Nothing has to be saved", "保存の必要はありません")),
    bang(ex("bd[elete]", Takes::Sessions, "session.close")),
    bang(ex("bw[ipeout]", Takes::Sessions, "session.close_tree")),
    ex("b[uffer]", Takes::Session, "session.find"),
    ex("bn[ext]", Takes::Nothing, "session.next"),
    ex("bp[revious]", Takes::Nothing, "session.previous"),
    ex("bN[ext]", Takes::Nothing, "session.previous"),
    own("bf[irst]", Takes::Nothing, "First session", "最初のセッション"),
    own("br[ewind]", Takes::Nothing, "First session", "最初のセッション"),
    own("bl[ast]", Takes::Nothing, "Last session", "最後のセッション"),
    ex("ls", Takes::Nothing, "session.overview"),
    ex("buffers", Takes::Nothing, "session.overview"),
    ex("files", Takes::Nothing, "session.overview"),
    bang(ex("e[dit]", Takes::File, "read.reload")),
    ex("fin[d]", Takes::Words, "file.find"),
    ex("gr[ep]", Takes::Words, "file.grep"),
    ex("vim[grep]", Takes::Words, "file.grep"),
    ex("vs[plit]", Takes::Place, "window.vsplit"),
    ex("vne[w]", Takes::Place, "window.vsplit"),
    ex("sp[lit]", Takes::Place, "window.split"),
    ex("new", Takes::Place, "window.split"),
    ex("tabnew", Takes::Place, "tab.new"),
    ex("tabe[dit]", Takes::Place, "tab.new"),
    bang(ex("tabc[lose]", Takes::Nothing, "tab.close")),
    bang(ex("tabo[nly]", Takes::Nothing, "tab.only")),
    ex("tabn[ext]", Takes::Number, "tab.next"),
    ex("tabp[revious]", Takes::Number, "tab.previous"),
    ex("tabN[ext]", Takes::Number, "tab.previous"),
    ex("tabfir[st]", Takes::Nothing, "tab.first"),
    ex("tabr[ewind]", Takes::Nothing, "tab.first"),
    ex("tabl[ast]", Takes::Nothing, "tab.last"),
    ex("tabm[ove]", Takes::Number, "tab.move"),
    ex("tabrename", Takes::Words, "tab.rename"),
    ex("te[rminal]", Takes::Words, "terminal.new"),
    own("cope[n]", Takes::Nothing, "Sessions that wait", "待っているセッションの一覧"),
    ex("cn[ext]", Takes::Nothing, "waiting.next"),
    ex("cp[revious]", Takes::Nothing, "waiting.previous"),
    ex("cN[ext]", Takes::Nothing, "waiting.previous"),
    ex("h[elp]", Takes::Words, "help.keys"),
    own("noh[lsearch]", Takes::Nothing, "Take the marks of the search away", "検索の強調表示を消す"),
    ex("se[t]", Takes::Setting, "app.settings"),
    own("colo[rscheme]", Takes::Words, "Colours", "配色"),
    own("map", Takes::Words, "Keys of Normal and Visual", "ノーマルとビジュアルのキー"),
    own("nm[ap]", Takes::Words, "Keys of Normal", "ノーマルのキー"),
    own("vm[ap]", Takes::Words, "Keys of Visual", "ビジュアルのキー"),
    own("xm[ap]", Takes::Words, "Keys of Visual", "ビジュアルのキー"),
    own("im[ap]", Takes::Words, "Keys of Insert", "インサートのキー"),
    own("tma[p]", Takes::Words, "Keys that work in terminals too", "ターミナルでも使えるキー"),
    own("no[remap]", Takes::Words, "Keys of Normal and Visual", "ノーマルとビジュアルのキー"),
    own("nn[oremap]", Takes::Words, "Keys of Normal", "ノーマルのキー"),
    own("vn[oremap]", Takes::Words, "Keys of Visual", "ビジュアルのキー"),
    own("xn[oremap]", Takes::Words, "Keys of Visual", "ビジュアルのキー"),
    own("ino[remap]", Takes::Words, "Keys of Insert", "インサートのキー"),
    own("tno[remap]", Takes::Words, "Keys that work in terminals too", "ターミナルでも使えるキー"),
    own("unm[ap]", Takes::Words, "Take a key of Normal and Visual away", "ノーマルとビジュアルのキーを外す"),
    own("nun[map]", Takes::Words, "Take a key of Normal away", "ノーマルのキーを外す"),
    own("vu[nmap]", Takes::Words, "Take a key of Visual away", "ビジュアルのキーを外す"),
    own("xu[nmap]", Takes::Words, "Take a key of Visual away", "ビジュアルのキーを外す"),
    own("iu[nmap]", Takes::Words, "Take a key of Insert away", "インサートのキーを外す"),
    own("tunma[p]", Takes::Words, "Take a key of terminals away", "ターミナルのキーを外す"),
    bang(own("com[mand]", Takes::Words, "Commands of your own", "自分で定義したコマンド")),
    own("delc[ommand]", Takes::Words, "Take a command of your own away", "自分で定義したコマンドを消す"),
    ex("u[ndo]", Takes::Nothing, "session.reopen"),
    ex("checkh[ealth]", Takes::Nothing, "machine.doctor"),
    ex("Stop", Takes::Nothing, "agent.stop"),
    ex("Model", Takes::Model, "agent.model"),
    ex("Compact", Takes::Nothing, "agent.compact"),
    ex("Attach", Takes::File, "agent.attach"),
    ex("Chat", Takes::Nothing, "agent.chat"),
    ex("Steps", Takes::Nothing, "agent.steps"),
    ex("Subagents", Takes::Nothing, "agent.subagents"),
    ex("Diff", Takes::Nothing, "diff.show"),
    ex("Files", Takes::Nothing, "file.tree"),
    ex("New", Takes::Agent, "agent.new"),
    ex("Rename", Takes::Words, "session.rename"),
    ex("Pin", Takes::Nothing, "session.pin"),
    ex("Settings", Takes::Nothing, "app.settings"),
];

/// As the page of keys has them.
#[cfg(test)]
pub(super) fn names() -> impl Iterator<Item = &'static str> {
    ALL.iter().map(|ex| ex.name)
}

impl Ex {
    /// All of its name.
    fn full(&self) -> String {
        self.name.replace(['[', ']'], "")
    }

    /// `typed` is its name, or enough of it.
    fn is(&self, typed: &str) -> bool {
        match self.name.split_once('[') {
            Some((least, _)) => typed.starts_with(least) && self.full().starts_with(typed),
            None => self.name == typed,
        }
    }

    fn is_own(&self) -> bool {
        self.name.starts_with(|c: char| c.is_ascii_uppercase())
    }

    fn title(&self, japanese: bool) -> &'static str {
        match self.runs.and_then(command::find) {
            Some(spec) => spec.title(japanese),
            None if japanese => self.ja,
            None => self.en,
        }
    }

    fn find(typed: &str) -> Option<&'static Self> {
        let is_begun = |ex: &&Self| ex.is_own() && ex.name.starts_with(typed);
        let mut begun = ALL.iter().filter(is_begun);
        let only = begun.next().filter(|_| begun.next().is_none());
        ALL.iter()
            .find(|ex| ex.is(typed))
            .or(only.filter(|_| !typed.is_empty()))
    }

    /// The first name of a command.
    fn of(command: &str) -> Option<&'static Self> {
        ALL.iter().find(|ex| ex.runs == Some(command))
    }
}

/// A line taken apart: `3bn`, `bd! 4 5`, `b#`.
#[derive(Debug, PartialEq, Eq)]
struct Typed<'a> {
    count: Option<u32>,
    name: &'a str,
    bang: bool,
    rest: &'a str,
    /// The name is over, and what follows is typed.
    goes_on: bool,
}

fn typed(line: &str) -> Typed<'_> {
    let line = line.trim_start_matches([':', ' ']);
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (count, after) = line.split_at(digits);
    let is_letter = |c: char| c.is_ascii_alphabetic();
    let end = after.find(|c| !is_letter(c)).unwrap_or(after.len());
    let (name, rest) = after.split_at(end);
    let (bang, rest) = match rest.strip_prefix('!') {
        Some(rest) if !name.is_empty() => (true, rest),
        _ => (false, rest),
    };
    Typed {
        count: count.parse().ok(),
        name,
        bang,
        rest: rest.trim(),
        goes_on: !rest.is_empty(),
    }
}

/// What a line does, with all it names found.
#[derive(Debug, Clone, PartialEq)]
enum Order {
    Run(&'static str, Option<u32>),
    End {
        sessions: Vec<SessionRef>,
        force: bool,
        tree: bool,
    },
    Go(SessionRef, Where),
    Open(View, Option<u32>, Where),
    Find {
        text: bool,
        query: String,
    },
    New(String),
    Shell(String),
    Model(String),
    Attach(String),
    NameSession(String),
    NameTab(String),
    MoveTab(u32),
    Help(String),
    Line(Option<u32>),
    NoMarks,
    Waiting,
    Ends {
        last: bool,
    },
    Set(&'static str, SettingValue),
    Tell(&'static str),
    Saved,
    Map(Vec<Table>, Vec<Key>, Does),
    /// The list of the maps of these modes.
    Maps(Vec<Table>),
    Define(String, String),
    Undefine(String),
    /// The list of one's own commands.
    Commands,
    /// Lines and keys that a command of one's own stands for.
    Text(String),
}

/// How well a command fits what was typed, the best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    /// People call it so.
    Word(usize),
    /// The words of its title begin so, or its name does.
    Title,
    /// The letters are in it somewhere: shown, and not run by `<CR>` alone.
    Letters,
}

impl Desk {
    /// `:`, and the list of all commands.
    pub(super) fn open_line(&mut self, out: &mut Vec<Effect>) {
        self.open_picker(Kind::Line(Line::default()), out);
    }

    // ── What is typed ──────────────────────────────────────────────────

    /// `<Up>`, `<Down>` and the keys like them: through the lines of before
    /// from an empty one, else through the rows.
    pub(super) fn walk_lines(
        &mut self,
        picker: &mut Picker,
        up: bool,
        out: &mut Vec<Effect>,
    ) -> bool {
        let Kind::Line(line) = &picker.kind else {
            return false;
        };
        let is_old = line.back > 0;
        if !(is_old || up && picker.query.is_empty() && picker.chosen == 0) {
            return false;
        }
        let back = if up {
            (line.back + 1).min(self.history.len())
        } else {
            line.back - 1
        };
        let query = match back {
            0 => String::new(),
            back => self.history[self.history.len() - back].clone(),
        };
        self.query(picker, query, out);
        if let Kind::Line(line) = &mut picker.kind {
            line.back = back;
        }
        true
    }

    /// `<Tab>`: what the chosen row is, written out.
    pub(super) fn complete_line(&mut self, picker: &mut Picker, out: &mut Vec<Effect>) {
        let written = match picker.rows.get(picker.chosen).map(|row| &row.go) {
            Some(Go::Line(line)) if *line == picker.query => {
                // The line itself: its name in full, or what is next.
                let Typed {
                    name, bang, rest, ..
                } = typed(line);
                let full = Ex::find(name).map(Ex::full);
                match (full, picker.rows.get(1).map(|row| &row.go)) {
                    (Some(full), _) if rest.is_empty() && full != name => {
                        let bang = if bang { "!" } else { "" };
                        Some(format!("{full}{bang}"))
                    }
                    (_, Some(Go::Line(next))) => Some(next.clone()),
                    _ => None,
                }
            }
            Some(Go::Line(line) | Go::Fill(line)) => Some(line.clone()),
            Some(Go::Command(name)) => {
                Some(Ex::of(name).map_or_else(|| (*name).into(), |ex| ex.full()))
            }
            _ => None,
        };
        if let Some(written) = written {
            self.query(picker, written, out);
        }
    }

    // ── What it means ──────────────────────────────────────────────────

    fn read_line(&self, line: &str) -> Result<Order, String> {
        let line = line.trim();
        if let Some(command) = line.trim_start_matches(':').strip_prefix('!') {
            return match command.trim() {
                "" => Err(self
                    .tr("! needs a command", "!には続けてコマンドが必要です")
                    .into()),
                command => Ok(Order::Shell(command.into())),
            };
        }
        if line.trim_start_matches(':') == "$" {
            return Ok(Order::Line(None));
        }
        let own = line.trim_start_matches(|c: char| c.is_ascii_digit());
        if let Some(spec) = command::find(own.trim_start()) {
            let count = line[..line.len() - own.len()].parse().ok();
            return Ok(Order::Run(spec.name, count));
        }
        let Typed {
            count,
            name,
            bang,
            rest,
            ..
        } = typed(line);
        if name.is_empty() && rest.is_empty() && count.is_some() {
            return Ok(Order::Line(count));
        }
        if let Some(text) = self.own_command(name) {
            return match (text.contains("<args>"), rest) {
                (true, rest) => Ok(Order::Text(text.replace("<args>", rest))),
                (false, "") => Ok(Order::Text(text.into())),
                (false, _) => {
                    let text = self.tr("“{}” takes nothing more", "「{}」の後には何も書けません");
                    Err(text.replace("{}", name))
                }
            };
        }
        let Some(ex) = Ex::find(name) else {
            return Err(self.no_such(line));
        };
        if bang && !ex.bang {
            let text = self.tr("“{}” takes no !", "「{}」に!は付けられません");
            return Err(text.replace("{}", &ex.full()));
        }
        let run = |count| ex.runs.map(|command| Order::Run(command, count));
        let full = ex.full();
        // `:3b` and `:b3`, `:3bd` and `:bd3`.
        let numbered = count
            .filter(|_| rest.is_empty())
            .map(|count| count.to_string());
        let rest = match (&numbered, ex.takes) {
            (Some(number), Takes::Session | Takes::Sessions | Takes::Number) => number,
            _ => rest,
        };
        let is_one = matches!(rest, "#");
        match ex.takes {
            Takes::Nothing if !rest.is_empty() => {
                let text = self.tr("“{}” takes nothing more", "「{}」の後には何も書けません");
                Err(text.replace("{}", &full))
            }
            Takes::Nothing => Ok(match &*full {
                "write" | "wall" | "update" => Order::Saved,
                "bfirst" | "brewind" => Order::Ends { last: false },
                "blast" => Order::Ends { last: true },
                "copen" => Order::Waiting,
                "nohlsearch" => Order::NoMarks,
                _ => run(count).expect("the others are commands"),
            }),
            Takes::Session | Takes::File if is_one => Ok(Order::Run("session.alternate", None)),
            Takes::Place if is_one => match self.before_this() {
                Some(session) => Ok(Order::Go(session, place_of(&full))),
                None => Err(self
                    .tr(
                        "There is no session before this one",
                        "前のセッションはありません",
                    )
                    .into()),
            },
            Takes::Sessions => {
                let tree = full == "bwipeout";
                let sessions = if rest.is_empty() {
                    if !bang {
                        return Ok(run(None).expect("it is a command"));
                    }
                    vec![self.session_here().ok_or_else(|| self.no_session())?]
                } else {
                    self.sessions_named(rest)?
                };
                Ok(Order::End {
                    sessions,
                    force: bang,
                    tree,
                })
            }
            Takes::Words if ex.runs.is_none() => self.read_definition(&full, rest),
            _ if rest.is_empty() => Ok(run(count).expect("the others are commands")),
            Takes::Session => Ok(Order::Go(self.session_named(rest)?, Where::Here)),
            Takes::Place => {
                let place = place_of(&full);
                match self.session_named(rest) {
                    Ok(session) => Ok(Order::Go(session, place)),
                    // A number is never meant for a file.
                    Err(problem) if rest.parse::<u32>().is_ok() => Err(problem),
                    Err(_) => self.file_named(rest, place),
                }
            }
            Takes::File if full == "Attach" => {
                self.session_here().ok_or_else(|| self.no_session())?;
                Ok(Order::Attach(rest.into()))
            }
            Takes::File => self.file_named(rest, Where::Here),
            Takes::Agent => Ok(Order::New(rest.into())),
            Takes::Model => Ok(Order::Model(rest.into())),
            Takes::Setting => self.read_setting(rest),
            Takes::Number => match rest.parse() {
                Ok(number) if full == "tabmove" => Ok(Order::MoveTab(number)),
                Ok(number) => Ok(run(Some(number)).expect("it is a command")),
                Err(_) => {
                    let text = self.tr("“{}” takes a number", "「{}」の後には番号を書いてください");
                    Err(text.replace("{}", &full))
                }
            },
            Takes::Words => Ok(match &*full {
                "find" => Order::Find {
                    text: false,
                    query: rest.into(),
                },
                "grep" | "vimgrep" => Order::Find {
                    text: true,
                    query: rest.into(),
                },
                "terminal" => Order::Shell(rest.into()),
                "help" => Order::Help(rest.into()),
                "tabrename" => Order::NameTab(rest.into()),
                _ => Order::NameSession(rest.into()),
            }),
        }
    }

    /// The maps, the colours and one's own commands.
    fn read_definition(&self, name: &str, rest: &str) -> Result<Order, String> {
        let tables = match name {
            "map" | "noremap" | "unmap" => vec![Table::Normal, Table::Visual],
            name if name.starts_with('n') => vec![Table::Normal],
            name if name.starts_with(['v', 'x']) => vec![Table::Visual],
            name if name.starts_with('i') => vec![Table::Insert],
            _ => vec![Table::Terminal],
        };
        let (first, then) = rest
            .split_once(char::is_whitespace)
            .map_or((rest, ""), |(first, then)| (first, then.trim()));
        match name {
            "colorscheme" => {
                let now = "appearance.colors";
                Ok(match rest {
                    "" => Order::Tell(now),
                    rest => Order::Set(now, SettingValue::Text(rest.into())),
                })
            }
            "command" if rest.is_empty() => Ok(Order::Commands),
            "command" if !is_command_name(first) => {
                let text = self.tr(
                    "“{}” must begin with a capital and have letters alone",
                    "「{}」は大文字で始まる英字だけの名前にしてください",
                );
                Err(text.replace("{}", first))
            }
            "command" if then.is_empty() => match self.own_command(first) {
                Some(line) => Err(format!("{first}  {line}")),
                None => Err(self.no_such(first)),
            },
            "command" => {
                let is_line = then.starts_with([':', '<']);
                let line = if is_line {
                    then.into()
                } else {
                    format!(":{then}")
                };
                Ok(Order::Define(first.into(), line))
            }
            "delcommand" if self.own_command(first).is_some() => Ok(Order::Undefine(first.into())),
            "delcommand" => Err(self.no_such(first)),
            _ if rest.is_empty() => Ok(Order::Maps(tables)),
            _ => self.read_map(tables, first, then, name.contains("unmap")),
        }
    }

    fn read_map(
        &self,
        tables: Vec<Table>,
        first: &str,
        then: &str,
        is_away: bool,
    ) -> Result<Order, String> {
        let leader = self.config.leader;
        let keys = key::read(first, Some(leader)).map_err(|piece| {
            let text = self.tr("“{}” is not a key", "「{}」というキーはありません");
            text.replace("{}", &piece)
        })?;
        let does = match then {
            _ if is_away => Does::Nothing,
            "" => return Err(self.told_map(&tables, &keys)),
            then => Does::read(then, leader).map_err(|name| self.no_such(&name))?,
        };
        for table in &tables {
            let map = (*table, keys.clone(), does.clone());
            let all = [&self.config.keys[..], &self.mapped].concat();
            if let Some(command) = needed(&all, &map) {
                let text = self.tr(
                    "{keys} stays, or no key would be left for: {}",
                    "{keys} は変更できません。「{}」のキーがなくなります",
                );
                let what = command::find(command).map_or("", |spec| spec.title(self.japanese));
                return Err(text.replace("{keys}", first).replace("{}", what));
            }
            if let Some(problem) = refused(*table, &keys).filter(|_| !is_away) {
                let (english, japanese) = problem.words();
                let gap = if self.japanese { "" } else { " " };
                return Err(format!("{first}{gap}{}", self.tr(english, japanese)));
            }
        }
        Ok(Order::Map(tables, keys, does))
    }

    /// What keys do now, and where that comes from.
    fn told_map(&self, tables: &[Table], keys: &[Key]) -> String {
        let all = self.keymap.tables().iter();
        let mut all = all
            .filter(|(table, _)| tables.contains(table))
            .flat_map(|(_, binds)| binds);
        match all.find(|bind| bind.keys == keys) {
            Some(bind) => {
                let from = self.origin(bind.from);
                format!("{}  {}  ({from})", written(keys), bind.does.written())
            }
            None => self
                .tr("{} does nothing there", "{} には何も割り当てられていません")
                .replace("{}", &written(keys)),
        }
    }

    pub(super) fn origin(&self, from: Origin) -> &'static str {
        match from {
            Origin::Default | Origin::Before => self.tr("default", "デフォルト"),
            Origin::Terminal => self.tr("terminal's configuration", "ターミナルの設定"),
            Origin::File => self.tr("configuration file", "設定ファイル"),
            Origin::Line => self.tr("this run", "今回のみ"),
        }
    }

    /// What was defined last counts.
    fn own_command(&self, name: &str) -> Option<&str> {
        let mut all = self.own_commands();
        let own = all.find(|(own, _)| *own == name)?;
        Some(own.1)
    }

    pub(super) fn own_commands(&self) -> impl Iterator<Item = (&str, &str)> {
        let all = self.commanded.iter().chain(&self.config.commands);
        all.map(|(name, line)| (&**name, &**line))
    }

    fn no_session(&self) -> String {
        self.tr("There is no session here", "ここにセッションはありません")
            .into()
    }

    /// What is no command, and the nearest that is one.
    fn no_such(&self, line: &str) -> String {
        let text = self.tr(
            "There is no command “{}”",
            "「{}」というコマンドはありません",
        );
        let text = text.replace("{}", line.trim_start_matches([':', ' ']));
        let name = typed(line).name;
        let near = ALL.iter().map(|ex| {
            let full = ex.full();
            (distance(name, &full), full)
        });
        let nearest = near.min_by_key(|(far, _)| *far);
        match nearest.filter(|(far, full)| *far <= full.len().max(name.len()) / 2) {
            Some((_, full)) if self.japanese => format!("{text}。近いのは :{full}"),
            Some((_, full)) => format!("{text}. The nearest is :{full}"),
            None => text,
        }
    }

    /// The session the user was in before the one here.
    fn before_this(&self) -> Option<SessionRef> {
        let here = self.session_here();
        let mut recent = self.recent.iter();
        let is_other =
            |session: &&SessionRef| Some(*session) != here.as_ref() && self.info(session).is_some();
        recent.find(is_other).cloned()
    }

    /// By its number, on the machine of the session here before others, or by
    /// its name.
    fn session_named(&self, wanted: &str) -> Result<SessionRef, String> {
        let here = self.session_near().map(|session| session.machine);
        let all: Vec<(SessionRef, String)> = self
            .sessions()
            .map(|(machine, info)| (SessionRef::of(machine, info), info.name.to_lowercase()))
            .collect();
        let near = |found: Vec<&SessionRef>| {
            let mut beside = found
                .iter()
                .filter(|one| Some(&one.machine) == here.as_ref());
            let first = beside.next().copied();
            match (&found[..], first, beside.next()) {
                ([only], ..) => Some((*only).clone()),
                (_, Some(first), None) => Some(first.clone()),
                _ => None,
            }
        };
        if wanted.chars().all(|c| c.is_ascii_digit()) {
            let of_number = all.iter().filter(|(one, _)| one.session == wanted);
            let found: Vec<_> = of_number.map(|(one, _)| one).collect();
            let text = self.tr("There is no session {}", "番号{}のセッションはありません");
            return near(found).ok_or_else(|| text.replace("{}", wanted));
        }
        let name = wanted.to_lowercase();
        let fits: [&dyn Fn(&str) -> bool; 3] = [
            &|other| other == name,
            &|other| other.starts_with(&name),
            &|other| other.contains(&name),
        ];
        let mut several = false;
        for fits in fits {
            let fitting = all.iter().filter(|(_, other)| fits(other));
            let found: Vec<_> = fitting.map(|(one, _)| one).collect();
            several |= found.len() > 1;
            if let Some(session) = near(found) {
                return Ok(session);
            }
        }
        let text = if several {
            self.tr(
                "Several sessions are called “{}”: take a number",
                "「{}」という名前のセッションが複数あります。番号で指定してください",
            )
        } else {
            self.tr(
                "No session is called “{}”",
                "「{}」という名前のセッションはありません",
            )
        };
        Err(text.replace("{}", wanted))
    }

    /// `3 4`, or one name, which may have spaces in it.
    fn sessions_named(&self, wanted: &str) -> Result<Vec<SessionRef>, String> {
        if let Ok(session) = self.session_named(wanted) {
            return Ok(vec![session]);
        }
        let mut sessions = Vec::new();
        for one in wanted.split_whitespace() {
            let session = match one {
                "#" => self.before_this().ok_or_else(|| self.no_session())?,
                one => self.session_named(one)?,
            };
            if !sessions.contains(&session) {
                sessions.push(session);
            }
        }
        Ok(sessions)
    }

    /// `src/main.rs`, or `src/main.rs:12`, in the folder of the session here.
    fn file_named(&self, wanted: &str, place: Where) -> Result<Order, String> {
        let session = self.session_near().ok_or_else(|| self.no_session())?;
        let (path, line) = match wanted.rsplit_once(':') {
            Some((path, line)) if !path.is_empty() && line.parse::<u32>().is_ok() => {
                (path, line.parse().ok())
            }
            _ => (wanted, None),
        };
        let cwd = self.info(&session).and_then(|info| info.cwd.as_deref());
        let home = self.home(&session.machine);
        let full = match path.strip_prefix("~/") {
            Some(below) => format!("{home}/{below}"),
            None => path.into(),
        };
        let below = cwd.and_then(|cwd| full.strip_prefix(cwd)?.strip_prefix('/'));
        let path = match below {
            Some(below) => below.to_string(),
            None if full.starts_with('/') => full,
            None => clean(&full).trim_start_matches('/').into(),
        };
        let view = if wanted.ends_with('/') || path.is_empty() {
            View::Files { session, path }
        } else {
            View::File { session, path }
        };
        Ok(Order::Open(view, line, place))
    }

    // ── Settings ───────────────────────────────────────────────────────

    /// `wrap`, `nowrap`, `wrap!`, `wrap?`, `theme=dark`.
    fn read_setting(&self, wanted: &str) -> Result<Order, String> {
        let (name, value) = match wanted.split_once(['=', ':']) {
            Some((name, value)) => (name.trim(), Some(value.trim())),
            None => (wanted.trim(), None),
        };
        let asks = name.strip_suffix(['?', '&']);
        let turns = name.strip_suffix('!').or_else(|| name.strip_prefix("inv"));
        let (key, on) = if let Some(name) = asks {
            (setting(name), None)
        } else if let Some(name) = turns.filter(|name| setting(name).is_some()) {
            (setting(name), None)
        } else if let Some(key) = setting(name) {
            (Some(key), Some(true))
        } else {
            (name.strip_prefix("no").and_then(setting), Some(false))
        };
        let now = key.and_then(|key| Some((key, self.setting(key)?)));
        let Some((key, now)) = now else {
            let text = self.tr("There is no setting “{}”", "「{}」という設定はありません");
            return Err(text.replace("{}", name));
        };
        if asks.is_some() {
            return Ok(Order::Tell(key));
        }
        if let Some(value) = value {
            let text = SettingValue::Text(value.trim_matches('"').into());
            let value = match (&now.kind, value) {
                (_, "") => SettingValue::Nothing,
                (SettingKind::Switch, "true" | "on" | "1") => SettingValue::Bool(true),
                (SettingKind::Switch, "false" | "off" | "0") => SettingValue::Bool(false),
                (SettingKind::Slider { .. } | SettingKind::Number { .. }, value) => {
                    value.parse().map_or(text, SettingValue::Number)
                }
                _ => text,
            };
            return Ok(Order::Set(key, value));
        }
        let value = match (&now.kind, &now.value, on) {
            (SettingKind::Switch, _, Some(on)) => SettingValue::Bool(on),
            (SettingKind::Switch, SettingValue::Bool(is_on), None) => SettingValue::Bool(!is_on),
            // It has a value for on and one for off.
            _ if key == "hints" => {
                let is_on = now.value != SettingValue::Text("off".into());
                let turns_on = on.unwrap_or(!is_on);
                SettingValue::Text(if turns_on { "always" } else { "off" }.into())
            }
            (_, _, Some(true)) => return Ok(Order::Tell(key)),
            _ => {
                let text = self.tr(
                    "“{}” is no switch",
                    "「{}」はオン・オフの設定ではありません",
                );
                return Err(text.replace("{}", key));
            }
        };
        Ok(Order::Set(key, value))
    }

    /// The switches under `<leader>u`.
    pub(super) fn turn_setting(&mut self, wanted: &str, out: &mut Vec<Effect>) {
        match self.read_setting(wanted) {
            Ok(order) => self.obey(order, out),
            Err(problem) => self.say(&problem, true),
        }
    }

    pub(super) fn turn_theme(&mut self, out: &mut Vec<Effect>) {
        const KEY: &str = "appearance.theme";
        let next = self.setting(KEY).and_then(|now| now.stepped(1));
        if let Some(theme) = next {
            self.obey(Order::Set(KEY, theme), out);
        }
    }

    fn tell_setting(&mut self, key: &str) {
        if let Some(setting) = self.setting(key) {
            let text = format!("{key} = {}", setting.shown);
            self.say(&text, false);
        }
    }

    // ── Doing it ───────────────────────────────────────────────────────

    /// `<CR>` on a line that was typed: the chosen row, unless that only
    /// happens to have the letters in it.
    pub(super) fn enter_line(&mut self, mut picker: Box<Picker>, out: &mut Vec<Effect>) {
        let Kind::Line(line) = &picker.kind else {
            return;
        };
        self.find_since = None;
        let query = picker.query.trim().to_string();
        let is_chosen = line.moved;
        let row = picker.rows.get(picker.chosen);
        let row = row.filter(|row| is_chosen || !query.is_empty() && !row.shown.quiet);
        let Some(go) = row.map(|row| row.go.clone()) else {
            if !query.is_empty() {
                self.remember_line(&query);
                let problem = self.read_line(&query).err();
                self.say(&problem.unwrap_or_else(|| self.no_such(&query)), true);
            }
            return;
        };
        match go {
            Go::Fill(line) => {
                self.query(&mut picker, line, out);
                self.over = Some(Over::Picker(picker));
            }
            Go::Line(line) => {
                self.remember_line(&line);
                self.obey_line(&line, out);
            }
            Go::Command(name) => {
                self.remember_line(&Ex::of(name).map_or_else(|| name.into(), Ex::full));
                self.execute(name, None, out);
            }
            _ => {}
        }
    }

    fn remember_line(&mut self, line: &str) {
        self.history.retain(|other| other != line);
        self.history.push(line.into());
        if self.history.len() > HISTORY {
            self.history.remove(0);
        }
    }

    /// Runs a line as it stands, or says what is wrong with it.
    pub(super) fn obey_line(&mut self, line: &str, out: &mut Vec<Effect>) {
        match self.read_line(line) {
            Ok(order) => self.obey(order, out),
            Err(problem) => self.say(&problem, true),
        }
    }

    /// Lines, each begun with `:` and ended with `<CR>`, and keys between them.
    pub(super) fn obey_text(&mut self, text: &str, out: &mut Vec<Effect>) {
        if self.deep >= DEEPEST {
            let text = self.tr(
                "Too many maps and commands stand for each other",
                "マップやコマンドが互いを呼び出し続けています",
            );
            return self.say(text, true);
        }
        self.deep += 1;
        let mut rest = text;
        while !rest.is_empty() {
            let end = rest.to_ascii_lowercase().find("<cr>");
            let (piece, after) = match end {
                Some(end) => rest.split_at(end + "<cr>".len()),
                None => (rest, ""),
            };
            if let Some(line) = piece.trim_start().strip_prefix(':') {
                let line = &line[..line.len() - end.map_or(0, |_| "<cr>".len())];
                // What the line before opened is filled by this one.
                self.over.take_if(|over| matches!(over, Over::Picker(_)));
                self.obey_line(line, out);
            } else if let Ok(keys) = key::read(piece, Some(self.config.leader)) {
                self.feed(&keys, out);
            }
            rest = after;
        }
        self.deep -= 1;
    }

    fn obey(&mut self, order: Order, out: &mut Vec<Effect>) {
        match order {
            Order::Run(command, count) => self.execute(command, count, out),
            Order::Map(tables, keys, does) => {
                for table in tables {
                    self.mapped.push((table, keys.clone(), does.clone()));
                }
                self.map_keys();
            }
            Order::Maps(tables) => self.list_keys(Listing::Maps(tables)),
            Order::Commands => self.list_keys(Listing::Commands),
            Order::Define(name, line) => {
                self.commanded.retain(|(other, _)| *other != name);
                self.commanded.push((name, line));
            }
            Order::Undefine(name) => {
                self.commanded.retain(|(other, _)| *other != name);
                self.config.commands.retain(|(other, _)| *other != name);
            }
            Order::Text(text) => self.obey_text(&text, out),
            Order::End {
                sessions,
                force,
                tree,
            } => self.end_all(sessions, End { force, tree }, out),
            Order::Go(session, place) => self.go_to_session(session, place, out),
            Order::Open(view, line, place) => {
                self.open_view(view, line.map(Land::at), place, out);
            }
            Order::Find { text, query } => {
                if let Some(session) = self.some_session() {
                    self.pick_file(session, text, out);
                    self.type_in(&query, out);
                }
            }
            Order::New(wanted) => self.start_named(&wanted, out),
            Order::Shell(command) => self.run_in_shell(command, out),
            Order::Model(wanted) => {
                self.pick_change(StripPart::Model, out);
                self.type_in(&wanted, out);
            }
            Order::Attach(path) => self.attach_named(&path),
            Order::NameSession(name) => {
                if let Some(session) = self.some_session() {
                    let name = Some(name);
                    out.push(Effect::Rename { session, name });
                }
            }
            Order::NameTab(name) => self.name_tab(&name),
            Order::MoveTab(to) => self.move_tab(to as usize),
            Order::Help(word) => self.help_with(&word, out),
            Order::Line(number) => self.execute("read.bottom", number, out),
            Order::NoMarks => self.marks = false,
            Order::Waiting => self.show_waiting(out),
            Order::Ends { last } => {
                let session = {
                    let mut all = self.sessions();
                    let end = if last { all.last() } else { all.next() };
                    end.map(|(machine, info)| SessionRef::of(machine, info))
                };
                if let Some(session) = session {
                    self.go_to_session(session, Where::Here, out);
                }
            }
            Order::Set(key, value) => {
                let before = out.len();
                self.write_setting(key, &value, out);
                if out.len() > before {
                    self.tell_setting(key);
                }
            }
            Order::Tell(key) => self.tell_setting(key),
            Order::Saved => {
                let text = self.tr(
                    "There is nothing to save: what you write stays with its session",
                    "保存の必要はありません。書いた内容はセッションに残ります",
                );
                self.say(text, false);
            }
        }
    }

    /// `:New claude`: this agent in the folder here, or the panel with what was
    /// typed.
    fn start_named(&mut self, wanted: &str, out: &mut Vec<Effect>) {
        let near = self.session_near();
        let Some(machine) = self.start_machine(near.as_ref()) else {
            return;
        };
        let options = self.start_options.get(&machine);
        let name = wanted.to_lowercase();
        let harness = options.and_then(|options| {
            let mut all = options.harnesses.iter();
            all.find(|one| one.name == name || one.title.to_lowercase() == name)
        });
        let ready = harness.filter(|one| one.state == crate::HarnessState::Ready);
        let (Some(harness), Some(_)) = (ready, near.as_ref()) else {
            self.pick_start(out);
            return self.type_in(wanted, out);
        };
        let run = Run {
            harness: harness.name.clone(),
            ..Run::default()
        };
        let cwd = self.folder_of(near.as_ref(), &machine);
        let new = New {
            machine,
            cwd,
            run: Some(run),
            ..New::default()
        };
        let window = self.layout.focus();
        self.start(window, new, out);
    }

    /// A shell that runs a command as soon as it is there.
    fn run_in_shell(&mut self, command: String, out: &mut Vec<Effect>) {
        let before = self.starts.len();
        self.execute("terminal.new", None, out);
        if self.starts.len() > before
            && let Some(start) = self.starts.last_mut()
        {
            start.draft = None;
            start.runs = Some(command);
        }
    }

    /// Has a shell run what it was opened for, once its machine lists it.
    pub(super) fn run_errands(&mut self, out: &mut Vec<Effect>) {
        let errands = std::mem::take(&mut self.errands);
        for (session, text) in errands {
            if self.info(&session).is_some() {
                out.push(Effect::Send { session, text });
            } else if self.fresh.contains(&session) {
                self.errands.push((session, text));
            }
        }
    }

    /// The `:` line is open.
    pub(super) fn in_line(&self) -> bool {
        matches!(&self.over, Some(Over::Picker(picker)) if matches!(picker.kind, Kind::Line(_)))
    }

    fn attach_named(&mut self, path: &str) {
        let window = self.layout.focus();
        let Some(number) = self.draft_mut(window).map(|draft: &mut Draft| draft.number) else {
            return self.only_in_conversations();
        };
        let session = self.session_here();
        let cwd = session
            .as_ref()
            .and_then(|session| self.info(session)?.cwd.clone());
        let home = session.map_or("~", |session| self.home(&session.machine));
        let full = match (path.strip_prefix("~/"), cwd) {
            (Some(below), _) => format!("{home}/{below}"),
            (None, Some(cwd)) if !path.starts_with('/') => clean(&format!("{cwd}/{path}")),
            _ => path.into(),
        };
        let name = full.rsplit('/').next().unwrap_or(&full).to_string();
        self.attach_named_file(number, name, full);
    }

    /// The list of keys, where this word stands.
    fn help_with(&mut self, word: &str, out: &mut Vec<Effect>) {
        self.execute("help.keys", None, out);
        self.marks = true;
        self.search = Some(Search::new(word.into(), false, false));
        if !self.next_match(false, 1, out) {
            self.not_found();
        }
    }

    fn show_waiting(&mut self, out: &mut Vec<Effect>) {
        self.show_overview(out);
        if self.group != Some(Group::Waiting) {
            self.show_group(Some(Group::Waiting));
        }
    }

    // ── The rows ───────────────────────────────────────────────────────

    /// The line itself, when it is one, then what may complete it, or the
    /// commands it may mean.
    pub(super) fn line_rows(&self, query: &str) -> Vec<Row> {
        let query = query.trim_start_matches([':', ' ']);
        if query.is_empty() {
            let all = command::ALL.iter().filter(|spec| !spec.is_local());
            return all
                .map(|spec| self.command_row(spec, Vec::new(), false))
                .collect();
        }
        let words = query.trim().to_lowercase();
        let is_title = |title: &str| title.to_lowercase() == words;
        let called = command::ALL
            .iter()
            .filter(|spec| !spec.is_local())
            .find(|spec| is_title(spec.title(false)) || is_title(spec.title(true)));
        let order = match called {
            Some(_) => None,
            None => self.read_line(query).ok(),
        };
        let mut rows = Vec::new();
        let runs = match &order {
            Some(Order::Run(command, _)) => Some(*command),
            _ => None,
        };
        if let Some(order) = &order {
            rows.push(self.order_row(order, query));
        }
        let Typed {
            name,
            goes_on,
            rest,
            bang,
            ..
        } = typed(query);
        let ex = Ex::find(name).filter(|_| goes_on);
        let completed = ex.map(|ex| {
            let bang = if bang { "!" } else { "" };
            self.completions(ex, &format!("{name}{bang}"), rest)
        });
        let is_new = |row: &Row| match &row.go {
            Go::Line(line) => order.is_none() || self.read_line(line).ok() != order,
            _ => true,
        };
        rows.extend(completed.into_iter().flatten().filter(is_new));
        rows.extend(self.meant(query, runs));
        rows
    }

    /// The commands that `query` may mean, but the one it is already.
    fn meant(&self, query: &str, runs: Option<&str>) -> Vec<Row> {
        let words = query.trim().to_lowercase();
        let called = command::called(&words);
        let mut rows: Vec<((Fit, i32), Row)> = command::ALL
            .iter()
            .filter(|spec| !spec.is_local() && Some(spec.name) != runs)
            .filter_map(|spec| {
                let title = spec.title(self.japanese);
                let other = spec.title(!self.japanese);
                let here = fuzzy::find(query, title);
                let found = [other, spec.name].map(|text| fuzzy::find(query, text));
                let score = here.iter().chain(found.iter().flatten());
                let score = score.map(|found| found.score).max();
                let vim = ALL.iter().any(|ex| {
                    ex.runs == Some(spec.name) && ex.full().to_lowercase().starts_with(&words)
                });
                let place = called.iter().position(|name| *name == spec.name);
                let fit = if let Some(place) = place {
                    Fit::Word(place)
                } else if vim
                    || spec.name.starts_with(&words)
                    || begins(&words, title)
                    || begins(&words, other)
                {
                    Fit::Title
                } else {
                    score?;
                    Fit::Letters
                };
                let matched = here.map(|found| found.at).unwrap_or_default();
                let row = self.command_row(spec, matched, fit == Fit::Letters);
                Some(((fit, -score.unwrap_or_default()), row))
            })
            .collect();
        // Names that are no commands of their own.
        for ex in ALL.iter().filter(|ex| ex.runs.is_none()) {
            let full = ex.full();
            let is_same = typed(query).name == full || !full.starts_with(&*words);
            if !is_same {
                let row = Row {
                    shown: PickerRow {
                        text: ex.title(self.japanese).into(),
                        detail: format!(":{full}"),
                        ..PickerRow::default()
                    },
                    go: Go::Line(full),
                };
                rows.push(((Fit::Title, 0), row));
            }
        }
        for (name, line) in self.own_commands() {
            if name.to_lowercase().starts_with(&words) && typed(query).name != name {
                let row = Row {
                    shown: PickerRow {
                        text: name.into(),
                        detail: line.into(),
                        icon: Some("square-slash".into()),
                        ..PickerRow::default()
                    },
                    go: Go::Line(name.into()),
                };
                rows.push(((Fit::Title, 0), row));
            }
        }
        rows.sort_by_key(|(order, _)| *order);
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// A command with its key at the right, else with its name in the line.
    fn command_row(&self, spec: &Spec, matched: Vec<u32>, quiet: bool) -> Row {
        Row {
            shown: PickerRow {
                text: spec.title(self.japanese).into(),
                detail: self.line_for(spec.name),
                keys: self.keys_of(spec.name).unwrap_or_default(),
                matched,
                icon: spec.icon().map(Into::into),
                quiet,
                ..PickerRow::default()
            },
            go: Go::Command(spec.name),
        }
    }

    /// Its name in the line, for one without a key.
    fn line_for(&self, command: &str) -> String {
        let has_none = self.keymap.bound(command).is_empty();
        let ex = Ex::of(command).filter(|_| has_none);
        ex.map_or_else(String::new, |ex| format!(":{}", ex.full()))
    }

    /// What the line does as it stands.
    fn order_row(&self, order: &Order, query: &str) -> Row {
        let of =
            |command: &str| command::find(command).map_or("", |spec| spec.title(self.japanese));
        let icon_of = |command: &str| command::find(command).and_then(Spec::icon);
        let named = |session: &SessionRef| match self.info(session) {
            Some(info) => format!("{}  {}", info.id, label(info)),
            None => session.session.clone(),
        };
        let place = |place: &Where, what: String| match place {
            Where::Here => what,
            Where::Right => format!("{what}  {}", self.tr("to the right", "右に")),
            Where::Below => format!("{what}  {}", self.tr("below", "下に")),
            Where::Tab => format!("{what}  {}", self.tr("in a new tab", "新しいタブに")),
        };
        let with = |command: &str, what: &str| format!("{}: {what}", of(command));
        let (text, icon) = match order {
            Order::Run(command, count) => {
                let text = match count {
                    Some(count) => format!("{}  {count}", of(command)),
                    None => of(command).into(),
                };
                (text, icon_of(command))
            }
            Order::End { sessions, tree, .. } => {
                let command = if *tree {
                    "session.close_tree"
                } else {
                    "session.close"
                };
                let names: Vec<_> = sessions.iter().map(named).collect();
                (with(command, &names.join(", ")), icon_of(command))
            }
            Order::Go(session, to) => (place(to, named(session)), Some("arrow-right")),
            Order::Open(View::File { path, .. } | View::Files { path, .. }, line, to) => {
                let line = line.map_or_else(String::new, |line| format!(":{line}"));
                (place(to, format!("{path}{line}")), Some(icon::file(path)))
            }
            Order::Open(..) => (String::new(), None),
            Order::Find { text, query } => {
                let command = if *text { "file.grep" } else { "file.find" };
                (with(command, query), icon_of(command))
            }
            Order::New(what) => (with("agent.new", what), icon_of("agent.new")),
            Order::Shell(what) => (with("terminal.new", what), icon_of("terminal.new")),
            Order::Model(what) => (with("agent.model", what), icon_of("agent.model")),
            Order::Attach(what) => (with("agent.attach", what), icon_of("agent.attach")),
            Order::NameSession(what) => (with("session.rename", what), icon_of("session.rename")),
            Order::NameTab(what) => (with("tab.rename", what), icon_of("tab.rename")),
            Order::MoveTab(to) => (with("tab.move", &to.to_string()), icon_of("tab.move")),
            Order::Help(what) => (with("help.keys", what), icon_of("help.keys")),
            Order::Line(Some(number)) => {
                let text = self.tr("Go to line {}", "{}行目へ");
                (text.replace("{}", &number.to_string()), Some("arrow-down"))
            }
            Order::Line(None) => (of("read.bottom").into(), Some("arrow-down")),
            Order::Set(key, value) => {
                let value = value.written().unwrap_or_else(|| "\"\"".into());
                (format!("{key} = {value}"), Some("settings"))
            }
            Order::Tell(key) => {
                let now = self.setting(key).map(|now| now.shown);
                (
                    format!("{key} = {}", now.unwrap_or_default()),
                    Some("settings"),
                )
            }
            Order::Map(_, keys, does) => {
                let does = title(does, self.japanese);
                (format!("{}  {does}", written(keys)), Some("keyboard"))
            }
            Order::Define(name, line) => (format!(":{name}  {line}"), Some("square-slash")),
            Order::Undefine(name) => (format!(":{name}"), Some("x")),
            Order::Text(text) => (text.clone(), Some("square-slash")),
            Order::NoMarks
            | Order::Waiting
            | Order::Ends { .. }
            | Order::Saved
            | Order::Maps(_)
            | Order::Commands => {
                let ex = Ex::find(typed(query).name);
                (ex.map_or("", |ex| ex.title(self.japanese)).into(), None)
            }
        };
        let (detail, keys) = match order {
            Order::Run(command, _) => (self.line_for(command), self.keys_of(command)),
            _ => (String::new(), None),
        };
        Row {
            shown: PickerRow {
                text,
                detail,
                keys: keys.unwrap_or_default(),
                icon: icon.map(Into::into),
                ..PickerRow::default()
            },
            go: Go::Line(query.into()),
        }
    }

    /// What may stand behind a name.
    fn completions(&self, ex: &Ex, name: &str, rest: &str) -> Vec<Row> {
        match ex.takes {
            Takes::Session | Takes::Sessions | Takes::Place => self.session_completions(name, rest),
            Takes::Setting => self.setting_completions(name, rest),
            Takes::Agent => {
                let near = self.session_near();
                let near = near.as_ref().map(|session| &session.machine);
                let mut machines = self.machines.iter();
                let machine = near.or_else(|| Some(&machines.find(|one| one.connected)?.id));
                let options = machine.and_then(|machine| self.start_options.get(machine));
                let all = options.into_iter().flat_map(|options| &options.harnesses);
                all.filter(|one| one.name.starts_with(&rest.to_lowercase()))
                    .map(|one| Row {
                        shown: PickerRow {
                            text: one.title.clone(),
                            icon: Some(icon::agent(Some(&one.name))),
                            ..PickerRow::default()
                        },
                        go: Go::Line(format!("{name} {}", one.name)),
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    fn session_completions(&self, name: &str, rest: &str) -> Vec<Row> {
        // Of several the last one is being typed.
        let (before, last) = match rest.rsplit_once(' ') {
            Some((before, last)) if self.sessions_named(before).is_ok() => {
                (format!("{before} "), last)
            }
            _ => (String::new(), rest),
        };
        let mut rows: Vec<_> = self
            .sessions()
            .filter_map(|(machine, info)| {
                let text = format!("{}  {}", info.id, label(info));
                let found = fuzzy::find(last, &text)?;
                let folder = info.cwd.as_deref();
                let folder = folder.map(|cwd| short(cwd, self.home(&machine.id)));
                let session = SessionRef::of(machine, info);
                // The number alone may lead to another machine.
                let is_clear = self.session_named(&info.id).as_ref() == Ok(&session);
                let by = if is_clear { &info.id } else { &info.name };
                let row = Row {
                    shown: PickerRow {
                        text,
                        detail: folder.unwrap_or_default(),
                        matched: found.at,
                        status: Some(info.status),
                        icon: Some(icon::agent(info.agent.as_deref())),
                        ..PickerRow::default()
                    },
                    go: Go::Line(format!("{name} {before}{by}")),
                };
                Some(((info.id != last, Reverse(found.score)), row))
            })
            .collect();
        rows.sort_by_key(|(order, _)| *order);
        rows.into_iter().map(|(_, row)| row).collect()
    }

    fn setting_completions(&self, name: &str, rest: &str) -> Vec<Row> {
        let row = |text: String, detail: String, line: String| Row {
            shown: PickerRow {
                text,
                detail,
                icon: Some("settings".into()),
                ..PickerRow::default()
            },
            go: Go::Line(format!("{name} {line}")),
        };
        if let Some((key, begun)) = rest.split_once('=') {
            let now = setting(key.trim()).and_then(|key| self.setting(key));
            let choices: Vec<(String, String)> = match now.map(|now| now.kind) {
                Some(SettingKind::Choice { choices }) => choices
                    .into_iter()
                    .map(|choice| (choice.value, choice.title))
                    .collect(),
                Some(SettingKind::Theme { choices }) => choices
                    .into_iter()
                    .map(|choice| (choice.value, choice.name))
                    .collect(),
                Some(SettingKind::Switch) => ["true", "false"]
                    .map(|value| (value.to_string(), String::new()))
                    .into(),
                _ => Vec::new(),
            };
            let begun = begun.trim().to_lowercase();
            return choices
                .into_iter()
                .filter(|(value, _)| value.to_lowercase().starts_with(&begun))
                .map(|(value, title)| row(value.clone(), title, format!("{key}={value}")))
                .collect();
        }
        // One stands on two pages.
        let mut keys: Vec<_> = settings::keys().filter(|key| key.contains(rest)).collect();
        keys.sort_unstable();
        keys.dedup();
        keys.into_iter()
            .filter_map(|key| {
                let now = self.setting(key)?;
                let line = match now.kind {
                    SettingKind::Switch => key.to_string(),
                    _ => format!("{key}="),
                };
                let detail = format!("{key} = {}", now.shown);
                let mut row = row(now.title, detail, line.clone());
                if line.ends_with('=') {
                    row.go = Go::Fill(format!("{name} {line}"));
                }
                Some(row)
            })
            .collect()
    }

    // ── Files ──────────────────────────────────────────────────────────

    /// The session in whose folder a file for this line is looked for, and what
    /// is typed of its path.
    fn file_in_line<'a>(&self, query: &'a str) -> Option<(SessionRef, &'a str)> {
        let Typed {
            name,
            goes_on,
            rest,
            ..
        } = typed(query);
        let ex = Ex::find(name).filter(|_| goes_on)?;
        let takes = matches!(ex.takes, Takes::File | Takes::Place);
        Some((self.session_near().filter(|_| takes)?, rest))
    }

    /// When a line changed that may name a file.
    pub(super) fn line_changed(&mut self, query: &str) {
        self.asks += 1;
        let finds = self.file_in_line(query).is_some();
        self.find_since = finds.then(Instant::now);
    }

    pub(super) fn find_for_line(&mut self, out: &mut Vec<Effect>) {
        let Some(Over::Picker(picker)) = &self.over else {
            return;
        };
        let found = self.file_in_line(&picker.query);
        let found = found.map(|(session, query)| (session, query.to_string()));
        if let Some((session, query)) = found {
            self.asks += 1;
            out.push(Effect::Find {
                ask: self.asks,
                session,
                text: false,
                query,
            });
        }
    }

    /// They stand below what the line is and the sessions it may mean, and
    /// above the commands.
    pub(super) fn files_for_line(&self, query: &str, found: Vec<Found>) -> Vec<Row> {
        let Typed {
            name, rest, bang, ..
        } = typed(query);
        let bang = if bang { "!" } else { "" };
        let mut rows = self.line_rows(query);
        let at = rows.iter().position(|row| matches!(row.go, Go::Command(_)));
        let files = found.into_iter().map(|Found { path, .. }| Row {
            shown: PickerRow {
                matched: fuzzy::find(rest, &path)
                    .map(|found| found.at)
                    .unwrap_or_default(),
                icon: Some(icon::file(&path).into()),
                text: path.clone(),
                ..PickerRow::default()
            },
            go: Go::Line(format!("{name}{bang} {path}")),
        });
        let at = at.unwrap_or(rows.len());
        rows.splice(at..at, files);
        rows
    }
}

/// Where a line that opens something has it.
fn place_of(name: &str) -> Where {
    match name {
        "split" | "new" => Where::Below,
        "vsplit" | "vnew" => Where::Right,
        _ => Where::Tab,
    }
}

/// A setting by its name in the file, the last part of that, or what Vim calls
/// it.
fn setting(name: &str) -> Option<&'static str> {
    let name = match name {
        "nu" | "number" => "text.numbers",
        "tm" | "timeoutlen" => "hint_ms",
        "bg" | "background" => "appearance.theme",
        "colorscheme" => "appearance.colors",
        "mapleader" => "leader",
        "gfn" | "guifont" => "appearance.font",
        name => name,
    };
    let is_last = |key: &&str| key.rsplit('.').next() == Some(name);
    settings::keys()
        .find(|key| *key == name)
        .or_else(|| settings::keys().find(is_last))
}

/// Every word typed begins one of the title, or stands in it where there are
/// no spaces between words.
fn begins(words: &str, title: &str) -> bool {
    let title = title.to_lowercase();
    words.split_whitespace().all(|word| {
        if word.is_ascii() {
            let mut all = title.split(|c: char| !c.is_alphanumeric());
            all.any(|other| other.starts_with(word))
        } else {
            title.contains(word)
        }
    })
}

/// How many letters are to be added, taken away or changed.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (at, c) in a.chars().enumerate() {
        let mut before = at;
        row[0] = at + 1;
        for (column, other) in b.iter().enumerate() {
            let changed = before + usize::from(c != *other);
            before = row[column + 1];
            row[column + 1] = changed.min(before + 1).min(row[column] + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_taken_apart_as_in_vim() {
        let read = |line| {
            let Typed {
                count,
                name,
                bang,
                rest,
                ..
            } = typed(line);
            (count, name, bang, rest)
        };
        assert_eq!(read("bd! 3 4"), (None, "bd", true, "3 4"));
        assert_eq!(read("3bn"), (Some(3), "bn", false, ""));
        assert_eq!(read("b#"), (None, "b", false, "#"));
        assert_eq!(read(":b3"), (None, "b", false, "3"));
        assert_eq!(read("12"), (Some(12), "", false, ""));
        assert_eq!(read("vs  api server "), (None, "vs", false, "api server"));
    }

    #[test]
    fn names_have_the_abbreviations_of_vim() {
        for (typed, full) in [
            ("q", "quit"),
            ("qui", "quit"),
            ("quit", "quit"),
            ("qa", "qall"),
            ("clo", "close"),
            ("b", "buffer"),
            ("bd", "bdelete"),
            ("bN", "bNext"),
            ("sp", "split"),
            ("vs", "vsplit"),
            ("tabn", "tabnext"),
            ("tabm", "tabmove"),
            ("te", "terminal"),
            ("Com", "Compact"),
            ("Stop", "Stop"),
            ("Files", "Files"),
        ] {
            let found = Ex::find(typed).map(Ex::full);
            assert_eq!(found.as_deref(), Some(full), "{typed}");
        }
        for typed in ["quitt", "bx", "S", "", "stop", "taba"] {
            assert!(Ex::find(typed).is_none(), "{typed}");
        }
    }

    #[test]
    fn every_name_runs_a_command_there_is() {
        for ex in ALL {
            let known = ex.runs.is_none_or(|name| command::find(name).is_some());
            assert!(known, "{}", ex.name);
            assert!(!ex.title(false).is_empty() && !ex.title(true).is_empty());
        }
    }
}
