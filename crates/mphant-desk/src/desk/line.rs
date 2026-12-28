//! The `:` line: Vim's names for what the app does, with their abbreviations,
//! counts and arguments, and below it all commands, by whatever people call
//! them. Nothing happens before `<CR>`.

use std::cmp::Reverse;

use super::compose::Draft;
use super::end::End;
use super::help::Listing;
use super::keys::DEEPEST;
use super::near::Near;
use super::options::Preview;
use super::overview::Group;
use super::run::{New, Where};
use super::{Content, Desk, Land, Over, label};
use crate::clock::Instant;
use crate::command::{self, Does, Spec, Table};
use crate::config::{is_command_name, needed, refused};
use crate::key::{self, Key, capped, symbols, uncapped, written};
use crate::keymap::{Origin, Scope, title};
use crate::near::distance;
use crate::picker::{Go, Kind, Line, Picker, Row, Run, clean, short};
use crate::reader::Search;
use crate::settings::{self, SettingKind, SettingValue};
use crate::{Effect, Found, PickerRow, SessionRef, StripPart, ThemeChoice, View, fuzzy, icon};

/// How many lines are remembered.
const HISTORY: usize = 100;

/// The setting `:colorscheme` is about.
const COLORS: &str = "appearance.colors";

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
    Theme,
    /// Another terminal, or a file.
    Import,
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
    bang(own("w[rite]", Takes::Nothing, "All is saved", "保存済み")),
    bang(own("wa[ll]", Takes::Nothing, "All is saved", "保存済み")),
    bang(own("up[date]", Takes::Nothing, "All is saved", "保存済み")),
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
    ex("sv[iew]", Takes::Place, "window.split"),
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
    own("colo[rscheme]", Takes::Theme, "Colours", "配色"),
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
    own("reg[isters]", Takes::Nothing, "What was copied, looked for and run last", "コピー・検索・実行した最後のもの"),
    own("mes[sages]", Takes::Nothing, "What the machines said when something went wrong", "うまくいかなかったときのマシンからの応答"),
    own("marks", Takes::Nothing, "All marks", "印の一覧"),
    own("ju[mps]", Takes::Nothing, "The places this window showed", "このウィンドウで表示した場所"),
    own("his[tory]", Takes::Nothing, "The lines of before", "以前に実行したコマンド"),
    own("res[ize]", Takes::Words, "Height of the window", "ウィンドウの高さ"),
    own("vert[ical]", Takes::Words, "The same to the right: split, resize", "左右に分割・幅を変える"),
    own("winc[md]", Takes::Words, "As the key after <C-w>", "<C-w> の後のキーと同じ"),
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
    ex("Config", Takes::Nothing, "app.config"),
    ex("Import", Takes::Import, "app.import"),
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
    /// All of a machine, after asking.
    EndEvery(Vec<SessionRef>),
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
    Import(String),
    Tell(&'static str),
    Say(String),
    Saved,
    Map(Vec<Table>, Vec<Key>, Does),
    Define(String, String),
    Undefine(String),
    List(Listing),
    /// So many characters or lines.
    Resize(bool, Option<u32>),
    /// So many more.
    Grow(bool, f64),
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
    /// So does the one of each of nine that differ by a number.
    Counted,
    /// The letters are in it somewhere.
    Letters,
}

impl Desk {
    /// `:`, and the list of all commands.
    pub(super) fn open_line(&mut self, all: bool, out: &mut Vec<Effect>) {
        let line = Line {
            all,
            ..Line::default()
        };
        self.open_picker(Kind::Line(line), out);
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
        if line.all {
            return false;
        }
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
            Some(Go::No(_)) => match picker.rows.get(1).map(|row| &row.go) {
                Some(Go::Line(line) | Go::Fill(line)) => Some(line.clone()),
                Some(Go::Command(name)) => {
                    Some(Ex::of(name).map_or_else(|| (*name).into(), Ex::full))
                }
                _ => None,
            },
            Some(Go::Line(line) | Go::Fill(line)) => Some(line.clone()),
            Some(Go::Command(_)) if matches!(&picker.kind, Kind::Line(line) if line.all) => {
                Some(picker.rows[picker.chosen].shown.text.clone())
            }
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
        if let Some(all) = line.trim_start_matches(':').strip_prefix('%') {
            return self.read_every(all.trim());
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
                (false, _) => Err(self.stands_alone(name)),
            };
        }
        let Some(ex) = Ex::find(name) else {
            return Err(self.no_such(line));
        };
        if bang && !ex.bang {
            let text = self.tr("Write “{}” without !", "「{}」は!なしで入力してください");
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
            Takes::Nothing if !rest.is_empty() => Err(self.stands_alone(&full)),
            Takes::Nothing => Ok(match &*full {
                "write" | "wall" | "update" => Order::Saved,
                "bfirst" | "brewind" => Order::Ends { last: false },
                "blast" => Order::Ends { last: true },
                "copen" => Order::Waiting,
                "nohlsearch" => Order::NoMarks,
                "registers" => Order::List(Listing::Registers),
                "messages" => Order::List(Listing::Messages),
                "marks" => Order::List(Listing::Marks),
                "jumps" => Order::List(Listing::Jumps(Vec::new())),
                "history" => Order::List(Listing::History),
                _ => run(count).expect("the others are commands"),
            }),
            Takes::Session | Takes::File if is_one => Ok(Order::Run("session.alternate", None)),
            Takes::Place if is_one => match self.before_this() {
                Some(session) => Ok(Order::Go(session, place_of(&full))),
                None => Err(self.no_session()),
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
            Takes::Words if full == "vertical" => self.read_vertical(rest),
            Takes::Words if full == "resize" => match &numbered {
                Some(number) => self.read_size(false, number),
                None => self.read_size(false, rest),
            },
            Takes::Words if full == "wincmd" => {
                let leader = self.config.leader;
                let after = key::read(rest, Some(leader)).unwrap_or_default();
                let keys = [&[Key::ctrl('w')], &after[..]].concat();
                match self.keymap.look(Scope::Reading, &keys).command() {
                    Some(command) => Ok(Order::Run(command, count)),
                    None => {
                        let text = self.tr(
                            ":help <C-w> lists the keys after <C-w>; “{}” is free",
                            "<C-w> の後のキーは :help <C-w> にあります。「{}」は未使用です",
                        );
                        Err(text.replace("{}", rest))
                    }
                }
            }
            Takes::Words if ex.runs.is_none() => self.read_definition(&full, rest),
            Takes::Theme if rest.is_empty() => Ok(Order::Tell(COLORS)),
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
            Takes::Agent => self.agent_named(rest).map(Order::New),
            Takes::Model => self.model_named(rest),
            Takes::Setting => self.read_setting(rest),
            Takes::Theme => self.read_setting(&format!("{COLORS}={rest}")),
            Takes::Import => self.read_import(rest).map(Order::Import),
            Takes::Number => match rest.parse::<u32>() {
                Ok(number) if number as usize > self.layout.tab_count() => Err(self.last_tab()),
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
                "help" => Order::Help(self.help_named(rest)?),
                "tabrename" => Order::NameTab(rest.into()),
                _ => Order::NameSession(rest.into()),
            }),
        }
    }

    /// `:%bd`: every session of the machine here.
    fn read_every(&self, line: &str) -> Result<Order, String> {
        let Typed {
            name, bang, rest, ..
        } = typed(line);
        let full = Ex::find(name).map(Ex::full);
        let tree = full.as_deref() == Some("bwipeout");
        if !(tree || full.as_deref() == Some("bdelete")) || !rest.is_empty() {
            return Err(self.no_such(line));
        }
        let here = self.session_near().ok_or_else(|| self.no_session())?;
        let all = self.sessions();
        let all = all.map(|(machine, info)| SessionRef::of(machine, info));
        let sessions = all.filter(|one| one.machine == here.machine).collect();
        Ok(if bang {
            Order::End {
                sessions,
                force: true,
                tree,
            }
        } else {
            Order::EndEvery(sessions)
        })
    }

    /// `:vert sp x`, `:vert res 80`.
    fn read_vertical(&self, line: &str) -> Result<Order, String> {
        let Typed {
            count, name, rest, ..
        } = typed(line);
        if Ex::find(name).is_some_and(|ex| ex.full() == "resize") {
            let count = count.map(|count| count.to_string());
            return self.read_size(true, count.as_deref().unwrap_or(rest));
        }
        Ok(match self.read_line(line)? {
            Order::Run("window.split", count) => Order::Run("window.vsplit", count),
            Order::Go(session, Where::Below) => Order::Go(session, Where::Right),
            Order::Open(view, line, Where::Below) => Order::Open(view, line, Where::Right),
            order @ (Order::Run("window.vsplit", _)
            | Order::Go(_, Where::Right)
            | Order::Open(_, _, Where::Right)) => order,
            _ => {
                let text = self.tr(
                    "“vertical” takes a split or resize",
                    "「vertical」の後には分割か resize を書いてください",
                );
                return Err(text.into());
            }
        })
    }

    /// `20`, `+5`, `-5`, or nothing for all there is.
    fn read_size(&self, wide: bool, wanted: &str) -> Result<Order, String> {
        let number = |digits: &str| digits.trim().parse::<u16>().ok();
        let order = match (wanted, wanted.split_at_checked(1)) {
            ("", _) => Some(Order::Resize(wide, None)),
            (_, Some(("+", by))) => number(by).map(|by| Order::Grow(wide, by.into())),
            (_, Some(("-", by))) => number(by).map(|by| Order::Grow(wide, -f64::from(by))),
            (to, _) => number(to).map(|to| Order::Resize(wide, Some(to.into()))),
        };
        order.ok_or_else(|| {
            let text = self.tr("“{}” takes a number", "「{}」の後には番号を書いてください");
            text.replace("{}", "resize")
        })
    }

    /// An agent by its name or title, or by how only one of them begins. Before
    /// its machine has told, what was typed.
    fn agent_named(&self, wanted: &str) -> Result<String, String> {
        let near = self.near();
        let options = near.and_then(|near| self.start_options.get(&near.machine));
        let Some(options) = options.filter(|options| !options.harnesses.is_empty()) else {
            return Ok(wanted.into());
        };
        let name = wanted.to_lowercase();
        let all = || {
            let all = options.harnesses.iter();
            all.map(|one| (&one.name, one.title.to_lowercase()))
        };
        let exact = all().find(|(one, title)| **one == name || *title == name);
        let mut begun =
            all().filter(|(one, title)| one.starts_with(&name) || title.starts_with(&name));
        let only = begun.next().filter(|_| begun.next().is_none());
        exact.or(only).map(|(one, _)| one.clone()).ok_or_else(|| {
            let near = self.similar(&name, all().map(|(one, _)| one.clone()));
            near.unwrap_or_else(|| {
                let there: Vec<&str> = all().map(|(one, _)| &**one).collect();
                let text = self.tr("Take one of {}", "次のどれかを入力してください: {}");
                text.replace("{}", &there.join(self.tr(", ", "、")))
            })
        })
    }

    /// A model the agent here has, if it has told of them.
    fn model_named(&self, wanted: &str) -> Result<Order, String> {
        let order = Ok(Order::Model(wanted.into()));
        let harness = self.session_here().and_then(|session| {
            let agent = self.info(&session)?.agent.as_deref()?;
            self.harness_of(&session.machine, agent)
        });
        let Some(harness) = harness.filter(|harness| !harness.models.is_empty()) else {
            return order;
        };
        let words = wanted.to_lowercase();
        let mut models = harness.models.iter();
        let is_there = models.any(|model| {
            let text = format!("{} {}", model.title, model.id).to_lowercase();
            words.split_whitespace().all(|word| text.contains(word))
        });
        if is_there {
            return order;
        }
        // `opsu` is near to `Opus 5`.
        let words = harness.models.iter().flat_map(|model| {
            let first = model.title.split_whitespace().next().map(Into::into);
            [Some(model.title.clone()), first].into_iter().flatten()
        });
        Err(self.similar(wanted, words).unwrap_or_else(|| {
            self.tr(
                ":Model lists the models of this agent",
                ":Model でこのエージェントのモデルを一覧できます",
            )
            .into()
        }))
    }

    /// What to look for in the list of keys. `:q` is the line there that has
    /// its name.
    fn help_named(&self, wanted: &str) -> Result<String, String> {
        if let Some(name) = wanted.strip_prefix(':').filter(|name| !name.is_empty()) {
            let ex = Ex::find(name).ok_or_else(|| self.no_such(name))?;
            return Ok(format!(":{}", ex.name));
        }
        if self.is_in_help(wanted) {
            return Ok(wanted.into());
        }
        let text = self.tr(":help lists every key", "すべてのキーは :help にあります");
        Err(text.into())
    }

    /// The names of the line, for the list of keys.
    pub(super) fn line_names(&self) -> impl Iterator<Item = (String, String, String)> {
        let japanese = self.japanese;
        ALL.iter().map(move |ex| {
            let runs = ex.runs.unwrap_or_default();
            let title = ex.title(japanese);
            (format!(":{}", ex.name), title.into(), runs.into())
        })
    }

    /// Asks whether a name most like this one was meant. None when there is none.
    pub(super) fn similar(
        &self,
        wanted: &str,
        names: impl Iterator<Item = String>,
    ) -> Option<String> {
        let wanted = wanted.to_lowercase();
        let length = wanted.chars().count();
        let mut near: Vec<(usize, String)> = names
            .filter_map(|name| {
                let other = name.to_lowercase();
                let bare = other.trim_start_matches(':');
                let far = distance(&wanted, bare);
                let longest = bare.chars().count().max(length);
                let rank = if length > 1 && bare.starts_with(&wanted) {
                    0
                } else if far * 2 < longest && far <= 1 + longest / 6 {
                    far
                } else {
                    return None;
                };
                Some((rank, name))
            })
            .collect();
        near.sort_by_key(|(rank, _)| *rank);
        // Only those that are as near as the nearest.
        let nearest = near.first().map(|(rank, _)| *rank);
        near.retain(|(rank, _)| Some(*rank) == nearest);
        let mut names: Vec<String> = Vec::new();
        for (_, name) in near {
            // `:tabNext` is said by `:tabnext` already.
            let is_said = names.iter().any(|other| other.eq_ignore_ascii_case(&name));
            if !is_said && names.len() < 3 {
                names.push(name);
            }
        }
        let last = names.pop()?;
        Some(match (&names[..], self.japanese) {
            ([], false) => format!("Did you mean {last}?"),
            (others, false) => format!("Did you mean {} or {last}?", others.join(", ")),
            ([], true) => format!("{last} のことですか？"),
            (others, true) => format!("{}、{last} のことですか？", others.join("、")),
        })
    }

    fn stands_alone(&self, name: &str) -> String {
        self.tr("Write “{}” alone", "「{}」だけを入力してください")
            .replace("{}", name)
    }

    /// The maps and one's own commands.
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
            "command" if rest.is_empty() => Ok(Order::List(Listing::Commands)),
            "command" if !is_command_name(first) => {
                let text = self.tr(
                    "“{}” must begin with a capital and have letters alone",
                    "「{}」は大文字で始まる英字だけの名前にしてください",
                );
                Err(text.replace("{}", first))
            }
            "command" if then.is_empty() => match self.own_command(first) {
                Some(line) => Ok(Order::Say(format!("{first}  {line}"))),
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
            _ if rest.is_empty() => Ok(Order::List(Listing::Maps(tables))),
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
            let text = self.tr(
                "Write “{}” as in <C-w>v or <F5>",
                "「{}」は <C-w>v や <F5> のように書いてください",
            );
            text.replace("{}", &piece)
        })?;
        let does = match then {
            _ if is_away => Does::Nothing,
            "" => return Ok(Order::Say(self.told_map(&tables, &keys))),
            then => Does::read(then, leader).map_err(|name| {
                let names = command::ALL.iter().map(|spec| spec.name.into());
                let near = self.similar(&name, names);
                near.unwrap_or_else(|| self.no_such(&name))
            })?,
        };
        for table in &tables {
            let map = (*table, keys.clone(), does.clone());
            let all = [&self.config.keys[..], &self.mapped].concat();
            if let Some(command) = needed(&all, &map) {
                let text = self.tr(
                    "Before {keys} can change, give another key to: {}",
                    "{keys} を変えるには、先に「{}」へ別のキーを割り当ててください",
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
                .tr("{} is free", "{} は未使用です")
                .replace("{}", &written(keys)),
        }
    }

    pub(super) fn origin(&self, from: Origin) -> &'static str {
        match from {
            Origin::Default | Origin::Before => self.tr("default", "デフォルト"),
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
        self.tr(
            "Choose a session first: :ls lists them",
            "先にセッションを選んでください。一覧は :ls です",
        )
        .into()
    }

    /// The nearest that is a command, or where they are.
    pub(super) fn no_such(&self, line: &str) -> String {
        let name = typed(line).name;
        // `:Q` is `:q` with a finger still on Shift.
        let near = match Ex::find(&name.to_lowercase()).map(Ex::full) {
            Some(full) => self.similar(&full, std::iter::once(format!(":{full}"))),
            None => {
                let near = || self.similar(name, ALL.iter().map(|ex| format!(":{}", ex.full())));
                self.said_by(name).or_else(near)
            }
        };
        near.unwrap_or_else(|| self.nowhere().into())
    }

    fn nowhere(&self) -> &'static str {
        self.tr(
            ":help lists every command",
            "すべてのコマンドは :help で確認できます",
        )
    }

    /// The name in the line for what other editors call so.
    fn said_by(&self, name: &str) -> Option<String> {
        let command = command::called(&name.to_lowercase()).first()?;
        let name = Ex::of(command)?.full();
        let title = command::find(command)?.title(self.japanese);
        let text = self.tr(
            "Did you mean :{} ({title})?",
            ":{}（{title}）のことですか？",
        );
        Some(text.replace("{}", &name).replace("{title}", title))
    }

    /// Nothing is called as this line, but rows below it may be meant.
    fn leads_below(&self) -> String {
        let keys = self.keymap.key_of(Scope::Picker, "pick.next");
        let keys = keys.map_or_else(String::new, |keys| capped(&symbols(keys, self.signs())));
        self.tr("{} chooses one of these", "{} で選べます")
            .replace("{}", &keys)
    }

    /// The session the user was in before the one here.
    fn before_this(&self) -> Option<SessionRef> {
        let here = self.session_here();
        let mut recent = self.recent.iter();
        let is_other =
            |session: &&SessionRef| Some(*session) != here.as_ref() && self.info(session).is_some();
        recent.find(is_other).cloned()
    }

    /// By its number, or by its name, on the machine of the session here before
    /// others.
    fn session_named(&self, wanted: &str) -> Result<SessionRef, String> {
        if wanted.chars().all(|c| c.is_ascii_digit()) {
            return self.session_numbered(wanted.parse().unwrap_or_default());
        }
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
        let name = wanted.to_lowercase();
        let fits: [&dyn Fn(&str) -> bool; 3] = [
            &|other| other == name,
            &|other| other.starts_with(&name),
            &|other| other.contains(&name),
        ];
        let mut several = Vec::new();
        for fits in fits {
            let fitting = all.iter().filter(|(_, other)| fits(other));
            let found: Vec<_> = fitting.map(|(one, _)| one).collect();
            if several.is_empty() && found.len() > 1 {
                several = found.iter().map(|one| self.number_of(one)).collect();
            }
            if let Some(session) = near(found) {
                return Ok(session);
            }
        }
        let near = || self.similar(&name, all.iter().map(|(_, name)| name.clone()));
        let text = if !several.is_empty() {
            let text = self.tr(
                "Several sessions are called “{}”, take a number: ",
                "「{}」という名前のセッションが複数あります。番号で指定してください：",
            );
            format!("{text}{}", several.join(", "))
        } else if let Some(near) = near() {
            near
        } else {
            self.tr(
                ":ls lists the sessions with their names",
                "セッションの名前は :ls で確認できます",
            )
            .into()
        };
        Err(text.replace("{}", wanted))
    }

    pub(super) fn session_numbered(&self, number: u32) -> Result<SessionRef, String> {
        let session = self.numbers.session(number);
        let session = session.filter(|session| self.info(session).is_some());
        session.cloned().ok_or_else(|| {
            let text = self.tr(
                ":ls lists the sessions with their numbers",
                "セッションの番号は :ls で確認できます",
            );
            text.into()
        })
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
            let names = settings::keys().filter_map(|key| key.rsplit('.').next());
            let near = self.similar(name, names.map(Into::into));
            return Err(near.unwrap_or_else(|| self.lists_settings()));
        };
        if asks.is_some() {
            return Ok(Order::Tell(key));
        }
        if let Some(value) = value {
            let wanted = value;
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
            if let Err(problem) = self.with_setting(key, &value) {
                let names: Vec<String> = match now.kind {
                    SettingKind::Choice { choices } => {
                        choices.into_iter().map(|one| one.value).collect()
                    }
                    SettingKind::Theme { choices } => {
                        choices.into_iter().map(|one| one.value).collect()
                    }
                    _ => Vec::new(),
                };
                let near = self.similar(wanted, names.into_iter());
                return Err(near.unwrap_or_else(|| problem.trim_end_matches(['.', '。']).into()));
            }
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
                    "Write “{}=” and a value",
                    "「{}=」に続けて値を書いてください",
                );
                return Err(text.replace("{}", key));
            }
        };
        Ok(Order::Set(key, value))
    }

    /// The whole app wears the theme that `:colorscheme` would give it, while one
    /// goes through them, and its own again once the line is left.
    pub(super) fn try_colors(&mut self, out: &mut Vec<Effect>) {
        let line = match &self.over {
            Some(Over::Picker(picker)) => match picker.rows.get(picker.chosen) {
                Some(Row {
                    go: Go::Line(line), ..
                }) => Some(line),
                _ => None,
            },
            _ => None,
        };
        let names_one =
            |line: &&String| Ex::find(typed(line).name).is_some_and(|ex| ex.takes == Takes::Theme);
        let wanted = line
            .filter(names_one)
            .and_then(|line| match self.read_line(line) {
                Ok(Order::Set(COLORS, value)) => Some(value),
                _ => None,
            });
        let now = self.preview.as_ref().filter(|preview| preview.in_line);
        if wanted.as_ref() == now.map(Preview::value) {
            return;
        }
        match wanted {
            Some(value) => self.try_out(COLORS, value, true),
            None => self.preview = None,
        }
        out.push(Effect::Dress);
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

    /// `<CR>`. A line runs as it stands when it begins with a command, else it
    /// stays, and what is wrong is said. A row below it runs only once the user
    /// went there. The list of commands takes its first row.
    pub(super) fn enter_line(&mut self, mut picker: Box<Picker>, out: &mut Vec<Effect>) {
        let Kind::Line(line) = &mut picker.kind else {
            return;
        };
        self.near_files = std::mem::take(&mut line.near);
        let (all, moved) = (line.all, line.moved);
        let query = picker.query.trim().to_string();
        let row = picker.rows.get(picker.chosen);
        let row = row.filter(|row| moved || all && !row.shown.quiet);
        let is_row = all || query.is_empty() || moved && picker.chosen > 0;
        let go = match row {
            _ if !is_row => Go::Line(query),
            Some(row) => row.go.clone(),
            None if query.is_empty() => {
                self.find_since = None;
                return;
            }
            None => Go::No(self.no_such(&query)),
        };
        match go {
            Go::Fill(line) => {
                self.query(&mut picker, line, out);
                self.over = Some(Over::Picker(picker));
            }
            Go::Line(line) if self.goes_on_with(&line, out) => {
                self.find_since = None;
                self.remember_line(&line);
            }
            Go::Line(line) => match self.read_line(&line) {
                Ok(order) => {
                    self.find_since = None;
                    self.remember_line(&line);
                    self.obey_as(&line, order, out);
                }
                Err(problem) => {
                    // The first row says what leads on from here.
                    let first = picker.rows.first().map(|row| &row.go);
                    let problem = match first {
                        Some(Go::No(said)) => said.clone(),
                        _ => problem,
                    };
                    self.over = Some(Over::Picker(picker));
                    self.say(&problem, true);
                }
            },
            Go::Command(name) => {
                self.find_since = None;
                self.remember_line(&Ex::of(name).map_or_else(|| name.into(), Ex::full));
                self.execute(name, None, out);
            }
            Go::No(problem) => {
                self.over = Some(Over::Picker(picker));
                self.say(&problem, true);
            }
            _ => {}
        }
    }

    /// What was said of a line goes with it.
    pub(super) fn leave_line(&mut self, picker: &Picker) {
        if matches!(picker.kind, Kind::Line(_)) {
            self.forget_error();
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
            Ok(order) => self.obey_as(line, order, out),
            Err(problem) => self.say(&problem, true),
        }
    }

    /// What waits for a machine is the line, not a command in it.
    fn obey_as(&mut self, line: &str, order: Order, out: &mut Vec<Effect>) {
        let before = self.running_line.replace(line.into());
        self.obey(order, out);
        self.running_line = before;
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
        self.forget_error();
        match order {
            Order::Run(command, count) => self.execute(command, count, out),
            Order::Map(tables, keys, does) => {
                for table in tables {
                    self.mapped.push((table, keys.clone(), does.clone()));
                }
                self.map_keys();
            }
            Order::List(listing) => {
                let listing = match listing {
                    Listing::Jumps(_) => Listing::Jumps(self.told_jumps()),
                    listing => listing,
                };
                self.list_keys(listing);
            }
            Order::EndEvery(sessions) => self.ask_ending(sessions),
            Order::Resize(wide, to) => self.layout.resize(wide, to),
            Order::Grow(wide, by) => self.layout.grow(wide, by),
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
            // It cannot stand in two windows side by side.
            Order::Go(session, place)
                if place != Where::Tab
                    && !self.sidebar.focused
                    && matches!(&self.pane().content, Content::Session(here) if *here == session) =>
            {
                let name = self.info(&session).map_or_else(String::new, label);
                let name = format!("{}  {name}", self.number_of(&session));
                let text = self.tr("{} is on show here", "{}はここに表示されています");
                self.say(&text.replace("{}", &name), false);
            }
            Order::Go(session, place) => self.go_to_session(session, place, out),
            Order::Open(view, line, place) => {
                let sessions = self.sessions().map(|(_, info)| info.name.clone());
                let sessions: Vec<String> = sessions.collect();
                let files = std::mem::take(&mut self.near_files).into_iter();
                let near = files.chain(sessions).collect();
                self.try_view(view, line.map(Land::at), place, near, out);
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
            Order::Import(wanted) => self.import_this(wanted, out),
            Order::Tell(key) => self.tell_setting(key),
            Order::Say(text) => self.say(&text, false),
            Order::Saved => {
                let text = self.tr(
                    "All is saved: what you write stays with its session",
                    "保存済みです。書いた内容はセッションに残ります",
                );
                self.say(text, false);
            }
        }
    }

    /// `:New claude`: this agent in the folder here, or the panel with what was
    /// typed.
    fn start_named(&mut self, wanted: &str, out: &mut Vec<Effect>) {
        let Some(Near { machine, session }) = self.start_near(out) else {
            return;
        };
        let options = self.start_options.get(&machine);
        let name = wanted.to_lowercase();
        let harness = options.and_then(|options| {
            let mut all = options.harnesses.iter();
            all.find(|one| one.name == name || one.title.to_lowercase() == name)
        });
        let ready = harness.filter(|one| one.state == crate::HarnessState::Ready);
        let (Some(harness), Some(_)) = (ready, session.as_ref()) else {
            self.pick_start(out);
            return self.type_in(wanted, out);
        };
        let run = Run {
            harness: harness.name.clone(),
            ..Run::default()
        };
        let cwd = self.folder_of(session.as_ref(), &machine);
        let new = New {
            machine,
            cwd,
            run: Some(run),
            ..New::default()
        };
        if let Some(window) = self.window_for(Where::Here) {
            self.start(window, new, out);
        }
    }

    /// A shell that runs a command as soon as it is there.
    fn run_in_shell(&mut self, command: String, out: &mut Vec<Effect>) {
        let before = self.starts.len();
        self.execute("terminal.new", None, out);
        self.new_shell_runs(before, command);
    }

    /// The same on a certain machine.
    pub(super) fn run_in_shell_on(
        &mut self,
        machine: String,
        command: String,
        out: &mut Vec<Effect>,
    ) {
        let before = self.starts.len();
        self.new_terminal_on(machine, out);
        self.new_shell_runs(before, command);
    }

    fn new_shell_runs(&mut self, before: usize, command: String) {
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
        matches!(&self.over, Some(Over::Picker(picker))
            if matches!(&picker.kind, Kind::Line(line) if !line.all))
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

    /// All commands, or those that `query` may mean, by their titles.
    pub(super) fn command_rows(&self, query: &str) -> Vec<Row> {
        if query.trim().is_empty() {
            let all = command::ALL.iter().filter(|spec| self.is_listed(spec));
            return all
                .map(|spec| self.command_row(spec, Vec::new(), false))
                .collect();
        }
        self.meant(query, None)
    }

    /// The line itself, or why it is none, then what may complete it and the
    /// commands it may mean.
    pub(super) fn line_rows(&self, query: &str) -> Vec<Row> {
        let query = query.trim_start_matches([':', ' ']);
        if query.is_empty() {
            return self.command_rows(query);
        }
        let read = self.read_line(query);
        let problem = read.as_ref().err().cloned();
        let order = read.ok();
        let mut rows = Vec::new();
        let runs = match &order {
            Some(Order::Run(command, _)) => Some(*command),
            _ => None,
        };
        if let Some(order) = &order {
            rows.push(self.order_row(order, query));
        }
        let meant = self.meant(query, runs);
        let problem = problem.map(|problem| {
            if problem == self.nowhere() && !meant.is_empty() {
                self.leads_below()
            } else {
                problem
            }
        });
        rows.extend(problem.map(|problem| Row {
            shown: PickerRow {
                text: uncapped(&problem).0,
                prose: true,
                quiet: true,
                ..PickerRow::default()
            },
            go: Go::No(problem),
        }));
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
        rows.extend(meant);
        rows
    }

    /// The commands that `query` may mean, but the one it is already.
    fn meant(&self, query: &str, runs: Option<&str>) -> Vec<Row> {
        let words = query.trim().to_lowercase();
        let called = command::called(&words);
        let mut rows: Vec<((Fit, i32), Row)> = command::ALL
            .iter()
            .filter(|spec| Some(spec.name) != runs && self.is_listed(spec))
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
                    if spec.is_counted() {
                        Fit::Counted
                    } else {
                        Fit::Title
                    }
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
        for ex in ALL.iter().filter(|ex| ex.runs.is_none() && self.is_vim()) {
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
        // What ends something is not what stands first by chance.
        let by_chance = |row: &Row| match row.go {
            Go::Command(name) => {
                command::find(name).is_some_and(|spec| command::ends_by_chance(spec, &words))
            }
            _ => false,
        };
        match rows.iter().position(|(_, row)| !by_chance(row)) {
            Some(0) | None => {}
            Some(at) => rows[..=at].rotate_right(1),
        }
        if let Some((_, first)) = rows.first_mut()
            && by_chance(first)
        {
            first.shown.quiet = true;
        }
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// Whether the list of all commands has it. On the standard keyboard that is
    /// not what only its keys make sense of, but what has no other place.
    fn is_listed(&self, spec: &Spec) -> bool {
        if self.is_vim() {
            return !spec.is_local();
        }
        let is_vims = matches!(spec.name, "mark.set" | "mark.go" | "help.here");
        spec.name == "read.search" || !spec.is_local() && !is_vims
    }

    /// A command with its key at the right, else with its name in the line.
    fn command_row(&self, spec: &Spec, matched: Vec<u32>, quiet: bool) -> Row {
        Row {
            shown: PickerRow {
                text: self.told_title(&Does::Command(spec.name)),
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

    /// Its name in the line, for one without a key. Only who has Vim's keyboard
    /// has that line.
    pub(super) fn line_for(&self, command: &str) -> String {
        if !self.is_vim() {
            return String::new();
        }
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
            Some(info) => {
                let name = self.with_machine(session, &label(info));
                format!("{}  {name}", self.number_of(session))
            }
            None => self.number_of(session),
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
            Order::EndEvery(sessions) => {
                let names: Vec<_> = sessions.iter().map(named).collect();
                (with("session.close", &names.join(", ")), Some("x"))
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
            Order::Import(what) => (with("app.import", what), icon_of("app.import")),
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
            Order::Say(text) => (text.clone(), Some("info")),
            Order::NoMarks
            | Order::Waiting
            | Order::Ends { .. }
            | Order::Saved
            | Order::List(_)
            | Order::Resize(..)
            | Order::Grow(..) => {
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
            Takes::Theme => self.theme_completions(name, rest),
            Takes::Import => {
                let found = self.import_rows(rest).into_iter();
                let named = found.filter(|row| matches!(row.go, Go::Import(_)));
                let line = |row: Row| Row {
                    go: Go::Line(format!("{name} {}", row.shown.text)),
                    ..row
                };
                named.map(line).collect()
            }
            Takes::Agent => {
                let near = self.near();
                let options = near.and_then(|near| self.start_options.get(&near.machine));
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
                let session = SessionRef::of(machine, info);
                let number = self.number_of(&session);
                let text = format!("{number}  {}", label(info));
                let found = fuzzy::find(last, &text)?;
                let folder = info.cwd.as_deref();
                let folder = folder.map(|cwd| short(cwd, self.home(&machine.id)));
                let row = Row {
                    shown: PickerRow {
                        text,
                        detail: folder.unwrap_or_default(),
                        matched: found.at,
                        status: Some(info.status),
                        icon: Some(icon::agent(info.agent.as_deref())),
                        ..PickerRow::default()
                    },
                    go: Go::Line(format!("{name} {before}{number}")),
                };
                Some(((number != last, Reverse(found.score)), row))
            })
            .collect();
        rows.sort_by_key(|(order, _)| *order);
        rows.into_iter().map(|(_, row)| row).collect()
    }

    fn theme_completions(&self, name: &str, rest: &str) -> Vec<Row> {
        let Some(SettingKind::Theme { choices }) = self.setting(COLORS).map(|now| now.kind) else {
            return Vec::new();
        };
        let one = |choice: ThemeChoice| {
            let found = fuzzy::find(rest, &choice.name)?;
            let sides = match (&choice.light, &choice.dark) {
                (None, _) => self.tr("Dark only", "ダークのみ"),
                (_, None) => self.tr("Light only", "ライトのみ"),
                _ => "",
            };
            Some(Row {
                shown: PickerRow {
                    text: choice.name,
                    detail: sides.into(),
                    matched: found.at,
                    icon: Some("palette".into()),
                    ..PickerRow::default()
                },
                go: Go::Line(format!("{name} {}", choice.value)),
            })
        };
        choices.into_iter().filter_map(one).collect()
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

    /// What `:Import` completes is looked for once it is typed.
    pub(super) fn imports_for_line(&self, query: &str) -> bool {
        let ex = Ex::find(typed(query).name);
        self.imports.is_none() && ex.is_some_and(|ex| ex.takes == Takes::Import)
    }

    /// It is known by now.
    pub(super) fn list_line_again(&mut self) {
        if let Some(Over::Picker(picker)) = &self.over
            && let Kind::Line(line) = &picker.kind
            && !line.all
            && Ex::find(typed(&picker.query).name).is_some_and(|ex| ex.takes == Takes::Import)
        {
            let rows = self.line_rows(&picker.query);
            if let Some(Over::Picker(picker)) = &mut self.over {
                picker.rows = rows;
            }
        }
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
        "split" | "new" | "sview" => Where::Below,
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
