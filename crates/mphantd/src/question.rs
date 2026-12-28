//! What a waiting agent asks, made out from its screen: the question, what
//! it is about, and the keys that answer it.
//!
//! Harnesses draw their questions differently, but alike enough: a few
//! lines saying what it is about, then choices, then perhaps a line of
//! hints. The choices are numbered (`❯ 1. Yes`, `2 (●) Yes`), a list with a
//! mark at one of them (`❯ ○ Yes`), or a `(y/n)` at the end. What stands
//! where in the lines above them, and how one goes on from answer to answer,
//! each harness has its own way, known from recorded screens.
//!
//! Of a long command or change the screen shows only a part, which is told
//! beside the question ([`Shown`]), so that all of it can be taken from the
//! agent's transcript ([`Asked::whole`]).
//!
//! A dialog with several questions is answered one after another: each step
//! reads as a question of its own, and so does each tick in a list of which
//! several can be picked, and the sending at the end.

use mphant_protocol::{Choice, ChoiceKind, Question, QuestionKind, Typing};
use sha2::{Digest, Sha256};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::transcript::Act;
use crate::typing::{AGY_PAGE_ASKS, Field, Look, agy_banner, is_agy_page};
pub(crate) use shown::{Found, Shown};

mod shown;

/// How many lines of a question's text are kept where nothing tells where
/// it begins, the nearest the choices.
const MAX_TEXT_LINES: usize = 12;

/// How far below the last choice hint lines may run.
const MAX_FOOTER_LINES: usize = 4;

/// A question as the screen has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    /// [`Question::seen`] is left empty.
    pub question: Question,
    /// What it shows of what the agent wants to do, where that can be looked
    /// for in its transcript.
    pub shown: Option<Shown>,
}

impl From<Question> for Asked {
    fn from(question: Question) -> Self {
        Self {
            question,
            shown: None,
        }
    }
}

impl Asked {
    /// About something that the screen shows as `shown`.
    fn about(mut question: Question, shown: Shown) -> Self {
        question.cut = !shown.is_whole();
        Self {
            question,
            shown: Some(shown),
        }
    }

    /// The question with all of what the agent wants to do, which is `act`.
    pub fn whole(mut self, act: &Act) -> Question {
        let question = &mut self.question;
        let (told, cut) = act.told();
        match (act, &self.shown) {
            // On the screen it stands among the lines around it.
            (Act::Change { .. }, Some(shown)) if shown.is_whole() => {}
            (Act::Command(command), Some(shown))
                if let Some((beside, all)) = shown.beside(command) =>
            {
                question.text = beside;
                question.code = Some(told);
                question.cut = cut || !all;
            }
            _ => {
                question.code = Some(told);
                question.cut = cut;
            }
        }
        // It asks whether it may, and has no room for all of its answers.
        question.cut |= question.kind != QuestionKind::Approval;
        self.question
    }

    /// Whether all of what it is about is on the screen.
    pub fn is_whole(&self) -> bool {
        self.shown.as_ref().is_some_and(Shown::is_whole)
    }

    /// Whether the agent could show more of what it is about.
    pub fn may_show_more(&self) -> bool {
        self.shown.as_ref().is_some_and(|shown| !shown.names_only())
    }

    /// The same with all of what `whole` shows. The marks are those that it has
    /// itself, where it shows its answers.
    pub fn with(mut self, whole: &Self) -> Self {
        if self.has_answers_of(whole) {
            self.question.code.clone_from(&whole.question.code);
            self.question.cut = whole.question.cut;
        } else {
            self.question = whole.question.clone();
        }
        self.shown.clone_from(&whole.shown);
        self
    }

    /// Whether it shows its answers as `whole` does: a small screen may have no
    /// room for them.
    pub fn has_answers_of(&self, whole: &Self) -> bool {
        self.question.choices.len() >= whole.question.choices.len()
    }

    /// Its answers have boxes, of which each ticks one.
    pub fn ticks(&self) -> bool {
        let mut choices = self.question.choices.iter();
        choices.any(|choice| choice.label.starts_with(['☐', '☑']))
    }

    /// As [`Self::sign`], the same whichever boxes are ticked.
    pub fn sign_unticked(&self) -> String {
        self.sign().replace('☑', "☐")
    }

    /// What tells it from another question, whatever of it is marked and
    /// however wide the screen is.
    pub fn sign(&self) -> String {
        let question = &self.question;
        let labels = question.choices.iter().map(|choice| choice.label.as_str());
        let parts = [
            question.title.as_deref(),
            Some(&question.text),
            question.code.as_deref(),
        ];
        let parts = parts.into_iter().flatten().chain(labels);
        parts.flat_map(str::split_whitespace).collect()
    }
}

/// The key with which an agent shows more of what it asks about, and what it
/// calls its keys meanwhile.
pub(crate) struct More {
    pub key: &'static str,
    /// Names the key as long as it was not pressed.
    pub shut: &'static str,
    /// Stands there once it was.
    pub open: &'static str,
    /// What brings the question back as it was.
    pub back: &'static str,
}

/// Where `agent` needs one: the others show more as soon as there is room.
pub(crate) fn more(agent: &str) -> Option<More> {
    let (key, shut, open, back) = match agent {
        "omp" => ("ctrl+o", "⌃O details", "⌃O less", "ctrl+o"),
        "opencode" => ("ctrl+f", "ctrl+f fullscreen", "ctrl+f minimize", "ctrl+f"),
        "grok" => ("ctrl+f", "Ctrl+f:expand", "Ctrl+f:collapse", "ctrl+f"),
        // There escape says no where nothing is open.
        "agy" => ("ctrl+g", "ctrl+g edit/expand", "scroll Full Command", "esc"),
        _ => return None,
    };
    Some(More {
        key,
        shut,
        open,
        back,
    })
}

/// Reads what the harness `agent` asks where it shows more of it, which was
/// `before`.
pub(crate) fn opened(agent: &str, look: &Look, field: &Field, before: &Asked) -> Option<Asked> {
    if agent != "agy" {
        return read(agent, look, field);
    }
    // A page of its own: `Full Command:` over the command and a rule, or
    // `(1–5 of 200 lines)` where it has no room.
    let Some(from) = look
        .rows
        .iter()
        .position(|row| row.trim() == "Full Command:")
    else {
        return read(agent, look, field);
    };
    let rows = &look.rows[from + 1..];
    let to = rows.iter().position(|row| rule(row))?;
    let rows: Vec<&str> = rows[..to].iter().map(String::as_str).collect();
    let part = rows.iter().any(|row| row.starts_with("  ("));
    let mut question = before.question.clone();
    question.code = Some(tidy(&rows));
    let shown = Shown::command(rows);
    Some(Asked::about(
        question,
        if part { shown.without_end() } else { shown },
    ))
}

/// Reads what the harness `agent` asks. `None` when the screen shows nothing
/// at all; a question whose choices cannot be made out has none.
pub(crate) fn read(agent: &str, look: &Look, field: &Field) -> Option<Asked> {
    let dialog = field.area.filter(|area| area.dialog);
    let mut asked = match dialog {
        Some(area) => {
            let rows = &look.rows[area.top.into()..=area.bottom.into()];
            match agent {
                "claude" => claude(look, rows),
                "omp" => omp(rows),
                "codex" => codex(rows),
                "opencode" => opencode(look, rows),
                "grok" => grok(rows),
                "pi" => pi(rows),
                "agy" => agy(rows),
                _ => anything(rows).into(),
            }
        }
        None => match agy_banner(look, field).filter(|_| agent == "agy") {
            Some(rows) => agy_subagent(&rows, field.typing),
            None => anything(&look.rows).into(),
        },
    };
    let question = &mut asked.question;
    if question.text.is_empty()
        && question.title.is_none()
        && question.code.is_none()
        && question.choices.is_empty()
    {
        return None;
    }
    // Digits would be written into the text field, too.
    if takes_words(agent, look) && dialog.is_some() && !matches!(agent, "omp" | "pi") {
        question.choices.clear();
    }
    // What cannot be looked for may be shortened, too.
    if asked.shown.is_none() && question.kind == QuestionKind::Approval {
        let mut rows = question
            .text
            .lines()
            .chain(question.code.iter().flat_map(|c| c.lines()));
        question.cut |= rows.any(|row| shown::leaves_out(row) || row.ends_with('…'));
    }
    Some(asked)
}

/// The answer that takes words of one's own was picked, and the agent takes
/// them now.
pub(crate) fn takes_words(agent: &str, look: &Look) -> bool {
    match agent {
        "claude" => {
            let end = look.end().map_or(0, |end| end + 1);
            look.rows[end.saturating_sub(3)..end]
                .iter()
                .any(|row| row.contains("enter to submit"))
        }
        // The mark on it is enough.
        "omp" => look.rows.iter().any(|row| {
            let row = unframed(row).trim_start();
            row.strip_prefix("❯ ")
                .is_some_and(|row| row.trim_start_matches(BUTTONS).starts_with("Other: "))
        }),
        "opencode" | "grok" => look.cursor.visible,
        "pi" => look.row(look.cursor.row).starts_with('>'),
        "agy" => look.cursor.visible && look.rows.iter().any(|row| row.trim() == "Your answer:"),
        _ => false,
    }
}

/// A question that is only made of `text` and `choices`.
fn asks(text: String, choices: Vec<Choice>) -> Question {
    Question {
        kind: QuestionKind::Question,
        title: None,
        text,
        code: None,
        cut: false,
        choices,
        seen: String::new(),
    }
}

/// Of a harness the rules do not know, or a screen where they cannot tell
/// what belongs to the question.
fn anything(rows: &[String]) -> Question {
    let rows: Vec<String> = rows.iter().map(|row| plain(row)).collect();
    let mut lines: Vec<&str> = rows.iter().map(|row| unframed(row)).collect();
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    let List {
        top, mut choices, ..
    } = List::of(&lines, widest(&rows));
    let start = lines[..top].iter().rposition(|line| rule(line));
    let from = top.saturating_sub(MAX_TEXT_LINES);
    let kept = tidy(&lines[start.map_or(0, |at| at + 1).max(from)..top]);
    // Where nothing tells the beginning, a short text is all there is.
    let cut = from > 0 && start.is_none_or(|at| at + 1 < from);
    if choices.iter().any(|choice| ticked(&choice.label).is_some()) {
        // How to send them is not known.
        choices.clear();
    }
    choices.retain(|choice| !choice.writes);
    let mut question = asks(kept, choices);
    approve(&mut question);
    question.cut = cut && question.kind == QuestionKind::Approval;
    question
}

/// `Ask · Database`, or `Ask  Database ✔   Region   Submit` over several
/// questions; else what it wants to do, words about it, the command or
/// change between two dashed lines, and the question. The beginning of a long
/// one is above the screen, and `↑ 189 more lines` below the answers says so.
fn claude<'a>(look: &Look, rows: &'a [String]) -> Asked {
    let begins = rows[0].starts_with('─') || rows[0].starts_with('▔');
    let rows = &rows[usize::from(begins)..];
    let lines: Vec<&str> = rows.iter().map(String::as_str).collect();
    let List {
        top, choices, mark, ..
    } = List::of(&lines, widest(rows));
    let above = &lines[..top];
    let first = above.iter().position(|line| !line.trim().is_empty());
    let Some(first) = first else {
        return asks(String::new(), choices).into();
    };
    let head = above[first].trim();
    if let Some(title) = head.strip_prefix("Ask").filter(|_| begins) {
        let single = title.strip_prefix(" · ").map(str::to_owned);
        let mut question = asks(tidy(&above[first + 1..]), choices);
        question.title = single.or_else(|| look.tab.clone().filter(|tab| tab != "Submit"));
        // The row that sends them has no number.
        let sends = lines[top..]
            .iter()
            .map(|line| (line.trim_start_matches([' ', '❯']), line.contains('❯')))
            .find(|(row, _)| ["Submit", "Next"].contains(row));
        several(&mut question, None, |rows| {
            let (label, marked) = sends?;
            let mark = if marked { rows } else { mark.unwrap_or(0) };
            let mut keys = vec!["down".to_owned(); rows - mark];
            keys.push("enter".to_owned());
            Some((label.to_owned(), keys))
        });
        return question.into();
    }
    let mut fences = (first..top).filter(|&row| above[row].starts_with('╌'));
    let (begin, end) = match (fences.next(), fences.next_back()) {
        (Some(begin), Some(end)) => (Some(begin), end),
        (Some(end), None) => (None, end),
        (None, _) => {
            if choices.is_empty()
                && let Some(question) = keyed(above)
            {
                return question.into();
            }
            let mut question = asks(tidy(above), choices);
            approve(&mut question);
            question.cut = !begins && question.kind == QuestionKind::Approval;
            return question.into();
        }
    };
    let titled = begin.filter(|&begin| begins && begin > first);
    let words = titled.map_or(&[][..], |begin| &above[first + 1..begin]);
    // Several lines of a command stand beside a bar.
    let code = &above[begin.map_or(0, |begin| begin + 1)..end];
    let bars = code.iter().all(|line| line.starts_with(" │"));
    let bare = |line: &&'a str| line.strip_prefix(" │").filter(|_| bars).unwrap_or(line);
    let code: Vec<&str> = code.iter().map(bare).collect();
    let mut question = asks(tidy(&[words, &above[end + 1..]].concat()), choices);
    question.code = Some(tidy(&code));
    question.title = titled.map(|_| head.to_owned());
    approve(&mut question);
    // `Do you want to make this edit to old.txt?`
    let asked = above[end + 1..].iter().map(|line| line.trim());
    let asked = asked.collect::<Vec<_>>().join(" ");
    let file = ["create ", "make this edit to ", "overwrite "]
        .iter()
        .find_map(|does| {
            let (_, file) = asked.split_once("Do you want to ")?.1.split_once(does)?;
            file.trim_end().strip_suffix('?')
        });
    let shown = match file {
        Some(file) => Shown::change(file, code),
        None => Shown::command(code),
    };
    let shown = match begin {
        Some(_) => shown,
        None => shown.without_beginning(),
    };
    Asked::about(question, shown)
}

/// What has no list of answers, but keys that say below it what they do, enter
/// first: `enter to stay in auto mode · shift+tab to leave · esc to cancel`.
fn keyed(lines: &[&str]) -> Option<Question> {
    let blank = |line: &&str| line.trim().is_empty();
    let last = lines.iter().rposition(|line| !blank(line))?;
    let first = lines[..last].iter().rposition(blank)? + 1;
    let keys: Vec<&str> = lines[first..=last].iter().map(|line| line.trim()).collect();
    let choice = |part: &str| {
        let (key, does) = part.split_once(" to ")?;
        let mut choice = step(does, &[key]);
        choice.label.get_mut(..1)?.make_ascii_uppercase();
        (!key.contains(' ')).then_some(choice)
    };
    let choices: Option<Vec<Choice>> = keys.join(" ").split(" · ").map(choice).collect();
    let choices = choices.filter(|all| all.len() > 1 && all[0].keys == ["enter"])?;
    Some(asks(tidy(&lines[..first]), choices))
}

/// `Would you like to run the following command?`, words about it, and
/// `$ command` with what goes on of it below. Of a change it says only which
/// file it is of: `Destination: /work/new.txt`.
fn codex(rows: &[String]) -> Asked {
    let lines: Vec<&str> = rows.iter().map(String::as_str).collect();
    let List { top, choices, .. } = List::of(&lines, widest(rows));
    let above = &lines[..top];
    let command = above
        .iter()
        .position(|line| line.trim_start().starts_with("$ "));
    let mut question = asks(tidy(&above[..command.unwrap_or(top)]), choices);
    question.code = command.map(|at| command_of(&above[at..]));
    approve(&mut question);
    if let Some(at) = command {
        return Asked::about(question, ran(&above[at..]));
    }
    const FILE: &str = "Destination: ";
    let from = above
        .iter()
        .position(|line| line.trim_start().starts_with(FILE));
    match from {
        Some(from) => {
            let rows = above[from..].iter().map(|line| line.trim());
            let file: String = rows.take_while(|row| !row.is_empty()).collect();
            Asked::about(question, Shown::change(&file[FILE.len()..], []))
        }
        None => question.into(),
    }
}

/// `$ command`, of which the rows below are the rest.
fn command_of(rows: &[&str]) -> String {
    let command = tidy(rows);
    command.strip_prefix("$ ").unwrap_or(&command).to_owned()
}

/// The same, to look for it.
fn ran(rows: &[&str]) -> Shown {
    let first = rows[0].trim_start();
    let first = first.strip_prefix("$ ").unwrap_or(first);
    Shown::command([first].into_iter().chain(rows[1..].iter().copied()))
}

/// A box with a title: `Allow tool: bash` over `Command: rm`, or `Ask` over
/// the questions, those that are not up yet or answered in two rows each. Of
/// what a tool is given it shows a row, `Path: a.txt · Content: one …`.
fn omp(rows: &[String]) -> Asked {
    let end = rows
        .iter()
        .skip(1)
        .position(|row| row.starts_with(['╰', '├']));
    let rows = &rows[..end.map_or(rows.len(), |end| end + 1)];
    let title = rows[0].trim_matches(['╭', '─', '╮', ' ']);
    let mut lines: Vec<&str> = rows[1..].iter().map(|row| unframed(row)).collect();
    // Eight rows of a long one, beside a bar that says how far down one is.
    let scrolls = lines.iter().any(|line| line.ends_with(" █"));
    if scrolls {
        for line in &mut lines {
            *line = line.strip_suffix([' ', '█', '│']).unwrap_or(line);
            *line = line.trim_end();
        }
    }
    // Other questions may stand below the one that is up.
    let blank = |line: &&str| line.trim().is_empty();
    let marked = lines
        .iter()
        .position(|line| line.trim_start().starts_with('❯'));
    let up = marked.map_or(0, |at| {
        lines[at..].iter().take_while(|line| !blank(line)).count()
    });
    let up = marked.map_or(lines.len(), |at| at + up);
    let list = List::of(&lines[..up], widest(rows));
    let List {
        top,
        choices,
        mark,
        end,
    } = list;
    if !title.starts_with("Ask") {
        let all = tidy(&lines[..top]);
        let command = all.strip_prefix("Command: ");
        let about = command.unwrap_or(&all);
        let mut question = asks(String::new(), choices);
        question.title = Some(title.to_owned());
        question.code = Some(about.to_owned()).filter(|about| !about.is_empty());
        approve(&mut question);
        let shown = match (command, title.strip_prefix("Allow tool: ")) {
            (Some(command), _) => Shown::command(command.lines()),
            (None, Some(tool)) if !about.is_empty() => {
                let value = |part| str::split_once(part, ": ").map_or(part, |(_, value)| value);
                Shown::tool(tool, about.split(" · ").map(value))
            }
            _ => return question.into(),
        };
        let shown = if scrolls { shown.without_end() } else { shown };
        return Asked::about(question, shown);
    }
    if choices.is_empty() {
        let sends = lines.iter().position(|line| line.trim() == "❯ Submit");
        let above = &lines[..sends.unwrap_or(lines.len())];
        let choices = sends.map(|_| step("Submit", &["enter"]));
        return asks(answered(above), choices.into_iter().collect()).into();
    }
    let begin = lines[..top].iter().rposition(|line| line.trim().is_empty());
    let mut question = asks(tidy(&lines[begin.map_or(0, |at| at + 1)..top]), choices);
    for choice in &mut question.choices {
        if let Some((label, detail)) = choice.label.split_once(" — ") {
            choice.detail = Some(detail.to_owned());
            choice.label = label.to_owned();
        }
        if choice.writes {
            // It is written where the mark stands.
            choice.keys.pop();
        }
    }
    // What follows the list: another question, or only the end.
    let more = lines[end..]
        .iter()
        .any(|line| line.trim_start().starts_with(['○', '✓']));
    several(&mut question, Some("space"), |rows| {
        let mark = mark.unwrap_or(0);
        let mut keys = vec!["down".to_owned(); rows - mark];
        if more {
            return Some(("Next".to_owned(), keys));
        }
        keys.push("enter".to_owned());
        Some(("Submit".to_owned(), keys))
    });
    question.into()
}

/// omp's questions once each has its answer: `✓ Which database?` and below
/// it `Postgres — The…   ✓ SQLite — Simpler`.
fn answered(rows: &[&str]) -> String {
    let mut text = String::new();
    for row in rows
        .iter()
        .map(|row| row.trim())
        .filter(|row| !row.is_empty())
    {
        if row.ends_with(['?', ':']) || text.is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(row.trim_start_matches(['✓', '○', ' ']));
            continue;
        }
        for answer in row
            .split("   ")
            .filter_map(|part| part.trim().strip_prefix("✓ "))
        {
            text.push(' ');
            text.push_str(answer);
        }
    }
    text
}

/// Beside a bar: `△ Permission required`, what it is about and a command or
/// a change; or a question, under `Database   Region   Confirm` when there
/// are several, and at the end `Review`. Of a command or change it shows seven
/// rows, and not that there are more; all of it on the whole screen.
fn opencode(look: &Look, rows: &[String]) -> Asked {
    const MOST: usize = 7;
    let mut rows: Vec<String> = rows.iter().map(|row| unbarred(row).to_owned()).collect();
    let across = across(look, &mut rows);
    let lines: Vec<&str> = rows.iter().map(String::as_str).collect();
    let List {
        top, mut choices, ..
    } = List::of(&lines, widest(&rows));
    if across {
        for key in choices.iter_mut().flat_map(|choice| &mut choice.keys) {
            match key.as_str() {
                "down" => "right".clone_into(key),
                "up" => "left".clone_into(key),
                _ => {}
            }
        }
    }
    let above = &lines[..top];
    let first = above.iter().position(|line| !line.trim().is_empty());
    let Some(first) = first else {
        return asks(String::new(), choices).into();
    };
    let head = above[first].trim();
    if let Some(title) = head.strip_prefix("△ ") {
        let what = (first + 1..top).find(|&row| !lines[row].trim().is_empty());
        let after = what.map_or(top, |what| what + 1);
        let what = what.map_or("", |what| lines[what].trim());
        let sign = |c: char| !c.is_alphanumeric();
        // A bar at the right says how far down one is.
        let rows = above[after..].iter();
        let rows: Vec<&str> = rows
            .map(|row| row.trim_end_matches(['▀', '█', '▄']).trim_end())
            .collect();
        let rest = tidy(&rows);
        let file = what.trim_start_matches(sign).strip_prefix("Edit ");
        let edits = file.is_some();
        let mut question = asks(what.trim_start_matches(sign).to_owned(), choices);
        question.title = Some(title.to_owned());
        if rest.starts_with("$ ") || edits && !rest.is_empty() {
            question.code = Some(command_of(&rows));
        } else if !rest.is_empty() {
            question.text = format!("{}\n{rest}", question.text);
        }
        approve(&mut question);
        let from = rows.iter().position(|row| !row.is_empty());
        let rows = &rows[from.unwrap_or(rows.len())..];
        let shown = match file {
            Some(file) => Shown::change(file, rows.iter().copied()),
            None if rest.starts_with("$ ") => ran(rows),
            None => return question.into(),
        };
        let last = rows.iter().rposition(|row| !row.is_empty());
        let ends = match look.rows.iter().any(|row| row.contains("ctrl+f minimize")) {
            // Two rows are left below it in any case.
            true => last.is_some_and(|last| rows.len() - last > 3),
            false => last.is_some_and(|last| last + 1 < MOST),
        };
        let shown = if ends { shown } else { shown.without_end() };
        return Asked::about(question, shown);
    }
    let tabs: Vec<&str> = match head.ends_with("   Confirm") {
        true => head
            .split("  ")
            .map(str::trim)
            .filter(|tab| !tab.is_empty())
            .collect(),
        false => Vec::new(),
    };
    let above = if tabs.is_empty() {
        above
    } else {
        &above[first + 1..]
    };
    let text = tidy(above);
    if let Some(answers) = text.strip_prefix("Review").filter(|_| choices.is_empty()) {
        // The hints below are all that says how to go on.
        let hints = answers.rfind("⇆ tab").unwrap_or(answers.len());
        let choices = vec![step("Submit", &["enter"]), step("Dismiss", &["esc"])];
        let mut question = asks(answers[..hints].trim().replace("\n\n", "\n"), choices);
        question.title = Some("Review".to_owned());
        return question.into();
    }
    let mut question = asks(text, choices);
    question.title = look.tab.clone().filter(|_| !tabs.is_empty());
    let next = tabs
        .iter()
        .position(|tab| Some(*tab) == question.title.as_deref())
        .and_then(|at| tabs.get(at + 1));
    several(&mut question, None, |_| {
        Some(((*next?).to_owned(), vec!["tab".to_owned()]))
    });
    question.into()
}

/// The row with choices side by side, `Allow once   Reject`, becomes a list
/// like any other. Hints may follow, further to the right.
fn across(look: &Look, rows: &mut Vec<String>) -> bool {
    let Some(chosen) = look.chosen.as_deref() else {
        return false;
    };
    let hint = |part: &&str| {
        let starts = |key: &&str| part.starts_with(*key);
        ["ctrl+", "⇆", "enter "].iter().any(starts)
    };
    for at in (rows.len().saturating_sub(4)..rows.len()).rev() {
        let parts = rows[at].split("  ").map(str::trim);
        let choices = parts.filter(|part| !part.is_empty());
        let choices: Vec<&str> = choices.take_while(|part| !hint(part)).collect();
        if choices.len() < 2 || !choices.contains(&chosen) {
            continue;
        }
        let mut list = vec![String::new()];
        for choice in choices {
            let mark = if choice == chosen { '❯' } else { ' ' };
            list.push(format!("{mark} {choice}"));
        }
        list.push(String::new());
        rows.splice(at..=at, list);
        return true;
    }
    false
}

/// Beside a bar: `›  Remove a folder` over the command, `│ rm -rf·` and
/// `┆ gone` where it goes on, with a dot for the blank it was cut at, and `…` or
/// `… 197 more rows` for those that have no room; or a question.
fn grok(rows: &[String]) -> Asked {
    let bars = rows
        .iter()
        .take_while(|row| row.trim_start().starts_with('┃'));
    let rows: Vec<String> = bars.map(|row| unbarred(row).to_owned()).collect();
    let lines: Vec<&str> = rows.iter().map(String::as_str).collect();
    let List { top, choices, .. } = List::of(&lines, widest(&rows));
    let mut text = Vec::new();
    let mut code = String::new();
    for &line in &lines[..top] {
        let row = line.trim_start();
        if let Some(command) = row.strip_prefix("│ ") {
            if !code.is_empty() {
                code.push('\n');
            }
            code.push_str(command);
        } else if let Some(more) = row.strip_prefix("┆ ") {
            if let Some(cut) = code.strip_suffix('·') {
                code.truncate(cut.len());
                code.push(' ');
            }
            code.push_str(more);
        } else if shown::leaves_out(row) && !code.is_empty() {
            code.truncate(code.trim_end_matches('·').len());
            code.push_str("\n…");
        } else if !row.starts_with("←/→ ") {
            text.push(row.strip_prefix("›  ").unwrap_or(line.trim_start()));
        }
    }
    let mut question = asks(tidy(&text), choices);
    if !code.is_empty() {
        let shown = Shown::command(code.lines());
        question.code = Some(code);
        approve(&mut question);
        return Asked::about(question, shown);
    }
    let sends = |hint: &str| lines.iter().any(|line| line.ends_with(hint));
    several(&mut question, None, |_| {
        let label = if sends("Enter:submit") {
            "Submit"
        } else {
            "Next"
        };
        Some((label.to_owned(), vec!["enter".to_owned()]))
    });
    question.into()
}

/// What the keys do that a dialog of pi's names in its last row, from the
/// rule above it: `↑↓ navigate  enter select  escape/ctrl+c cancel`. And the
/// rows of the dialog above that row. A low screen has no room for the rule
/// below it, only for the row with the folder.
fn pi_keys(rows: &[String]) -> (Vec<String>, &[String]) {
    let lower = rows.iter().rposition(|row| rule(row));
    let lower = lower.filter(|&row| row > 0).unwrap_or(rows.len() - 1);
    let last = rows[..lower].iter().rposition(|row| !row.is_empty());
    let last = last.map_or(0, |last| last + 1);
    let first = rows[..last].iter().rposition(String::is_empty);
    let first = first.map_or(last, |blank| blank + 1);
    let keys: Vec<&str> = rows[first..last].iter().map(|row| row.trim()).collect();
    let keys = keys.join(" ");
    let does = |key: &str| key.rsplit(' ').next().unwrap_or_default().to_owned();
    (keys.split("  ").map(does).collect(), &rows[..first])
}

/// Whether a dialog of pi's is one in which a program asks the user: an
/// extension, or pi itself before it reads what a folder brings. The user's
/// own pickers name other keys.
pub(crate) fn pi_asks(rows: &[String]) -> bool {
    let (keys, _) = pi_keys(rows);
    let has = |does: &str| keys.iter().any(|key| key == does);
    has("cancel") && (has("select") || has("submit")) || pi_goes_on(rows)
}

/// Whether what a program asks in pi is longer than the screen, which shows
/// how it begins, but neither answers nor keys. What the user opened lists its
/// rows as far as there is room.
fn pi_goes_on(rows: &[String]) -> bool {
    let words = |row: &String| row.is_empty() || row.starts_with(' ');
    let last = rows.len() - 1;
    // Below it there may be the row with the folder.
    let folder = rows[last].starts_with(['/', '~']);
    let inner = &rows[1..rows.len() - usize::from(folder && last > 0)];
    rule(&rows[0])
        && inner.last().is_some_and(|row| !row.is_empty())
        && inner.iter().all(words)
        && !inner.iter().any(|row| row.starts_with(" → "))
}

/// What is asked, and below it a list with an arrow at one of its rows, or a
/// line to write in. A command that it is about stands among the words.
fn pi(rows: &[String]) -> Asked {
    if pi_goes_on(rows) {
        let words = rows[1..].iter().map(String::as_str);
        let words: Vec<&str> = words.filter(|row| !row.starts_with(['/', '~'])).collect();
        let question = asks(tidy(&words), Vec::new());
        return Asked::about(question, Shown::words(words).without_end());
    }
    let (keys, rows) = pi_keys(rows);
    let lines: Vec<&str> = rows.iter().skip(1).map(String::as_str).collect();
    let above = |to: usize| {
        let text = tidy(&lines[..to]);
        // It may count the seconds that are left.
        let timed = text.strip_suffix("s)").and_then(|text| {
            let (text, seconds) = text.rsplit_once(" (")?;
            seconds.parse::<u32>().is_ok().then(|| text.to_owned())
        });
        timed.unwrap_or(text)
    };
    let writes = |line: &&str| line.starts_with('>');
    if !keys.iter().any(|key| key == "select") {
        let line = lines.iter().rposition(writes);
        // Several lines are written in the terminal.
        let choice = line.map(|_| Choice {
            writes: true,
            ..step("Answer in words", &[])
        });
        let to = line.unwrap_or(lines.len());
        return asks(above(to), choice.into_iter().collect()).into();
    }
    let marked = |line: &&str| line.starts_with(" → ");
    let Some(at) = lines.iter().rposition(marked) else {
        return asks(above(lines.len()), Vec::new()).into();
    };
    let shown = |line: &&&str| !line.is_empty();
    let top = at - lines[..at].iter().rev().take_while(shown).count();
    let end = at + lines[at..].iter().take_while(shown).count();

    let mut choices: Vec<Choice> = Vec::new();
    let mut mark = 0;
    // Which one is marked, of how many: `  (7/12)`.
    let mut counted = None;
    for line in &lines[top..end] {
        let count = line
            .strip_prefix("  (")
            .and_then(|rest| rest.strip_suffix(')'));
        if let Some((now, all)) = count.and_then(|count| count.split_once('/')) {
            counted = now.parse::<usize>().ok().zip(all.parse::<usize>().ok());
        } else if let Some(label) = line.strip_prefix(" → ").or(line.strip_prefix("   ")) {
            if marked(line) {
                mark = choices.len();
            }
            choices.push(step(label.trim(), &[]));
        } else if let Some(choice) = choices.last_mut() {
            // The rest of one that has no room in a row.
            choice.label.push(' ');
            choice.label.push_str(line.trim());
        }
    }
    let rows = choices.len();
    for (row, choice) in choices.iter_mut().enumerate() {
        let arrow = if row < mark { "up" } else { "down" };
        choice.keys = vec![arrow.to_owned(); row.abs_diff(mark)];
        choice.keys.push("enter".to_owned());
    }
    let mut question = asks(above(top), choices);
    approve(&mut question);
    if let Some((now, all)) = counted {
        // Those that do not show come up when the arrow goes there.
        let before = now.saturating_sub(mark + 1);
        if before > 0 {
            question
                .choices
                .push(step("Earlier answers", &vec!["up"; mark + 1]));
        }
        if before + rows < all {
            question
                .choices
                .push(step("More answers", &vec!["down"; rows - mark]));
        }
    }
    match question.kind {
        QuestionKind::Approval => {
            let words = question.text.clone();
            Asked::about(question, Shown::words(words.lines()))
        }
        QuestionKind::Question => question.into(),
    }
}

/// What a subagent of Antigravity's asks above the text field, where a key
/// allows it and another leads to its page, on which it can be refused. In
/// Insert mode the field takes both keys itself. Of a long command the
/// beginning may have scrolled away.
fn agy_subagent(rows: &[&str], typing: Typing) -> Asked {
    let head = rows.iter().position(|row| rule(row));
    let head = head.filter(|&at| rows[..at].concat().contains(" needs approval for "));
    let text = head.map_or(String::new(), |at| tidy(&rows[..at]).replace('\n', " "));
    let what = &rows[head.map_or(0, |at| at + 1)..rows.len() - 1];
    let mut asked = agy_wants(&text, what);
    if head.is_none() {
        asked.shown = asked.shown.map(Shown::without_beginning);
        asked.question.cut = true;
    }
    let leaves = (typing == Typing::Insert).then_some("esc");
    let keys = |key| leaves.into_iter().chain([key]).collect::<Vec<_>>();
    let question = &mut asked.question;
    question.kind = QuestionKind::Approval;
    question.choices.push(Choice {
        kind: ChoiceKind::Allow,
        ..step("Approve", &keys("ctrl+k"))
    });
    if rows[rows.len() - 1].contains("alt+j manage") {
        question.choices.push(step("Manage", &keys("alt+j")));
    }
    asked
}

/// `text`, about a command, or a change of which only the file is told:
/// `Write: /work/a.txt`.
fn agy_wants(text: &str, rows: &[&str]) -> Asked {
    let what: String = rows.iter().map(|row| row.trim()).collect();
    if let Some(file) = what.strip_prefix("Write: ") {
        let question = asks(format!("{text}\n{what}"), Vec::new());
        return Asked::about(question, Shown::change(file, []));
    }
    let mut question = asks(text.to_owned(), Vec::new());
    question.code = Some(tidy(rows)).filter(|code| !code.is_empty());
    Asked::about(question, Shown::command(rows.iter().copied()))
}

/// The page of a subagent of Antigravity's: what it was told, and then what it
/// asks, with the tool and the answers further to the right. A long one goes on
/// below `(1–27 of 64 lines)`. Once it is answered, escape leads back.
fn agy_page(rows: &[String]) -> Asked {
    let who = rows[0].trim_start().trim_start_matches("main › ");
    let lines: Vec<&str> = rows.iter().map(String::as_str).collect();
    let from = lines.iter().position(|line| *line == AGY_PAGE_ASKS);
    let from = from.map_or(lines.len(), |at| at + 1);
    let ends = |line: &&str| line.starts_with("  ─") || line.starts_with("  (");
    let to = lines[from..].iter().position(ends);
    let to = to.map_or(lines.len(), |len| from + len);
    let goes_on = lines.get(to).is_none_or(|line| !line.starts_with("  ─"));
    let (tool, about) = match lines[from..to].split_first() {
        Some((tool, about)) => (tool.trim_start_matches(['>', ' ']), about),
        None => ("", &[][..]),
    };
    let list = List::of(about, widest(rows));
    let text = match tool {
        "" => who.to_owned(),
        tool => format!("{who} needs approval for {tool}"),
    };
    let mut asked = agy_wants(&text, &about[..list.top]);
    if goes_on {
        asked.shown = asked.shown.map(Shown::without_end);
        asked.question.cut = true;
    }
    let question = &mut asked.question;
    question.choices = list.choices;
    if lines.iter().any(|line| line.contains("a respond")) {
        question.choices = vec![step("Respond", &["a"])];
    }
    approve(question);
    question.kind = QuestionKind::Approval;
    for choice in &mut question.choices {
        if choice.kind != ChoiceKind::Pick {
            choice.keys.push("esc".to_owned());
        }
    }
    asked
}

/// A title and a rule below it: `Command`, `Pending edit` or `Question`, then
/// what it is about, the choices, the keys that work there, and the last row of
/// the screen. What it asks before it starts has neither title nor rule, and on
/// a low screen they are above it. Of a long command it shows a few rows and
/// `⋯ (196 lines hidden)`, or `...` where a long line goes on.
fn agy(rows: &[String]) -> Asked {
    if is_agy_page(rows) {
        return agy_page(rows);
    }
    let titled = rows.get(1).is_some_and(|row| rule(row));
    let (title, rest) = match titled {
        // While it is drawn, the rule may be all there is so far.
        true => {
            let rest = rows.get(2..rows.len() - 1);
            (Some(rows[0].as_str()), rest.unwrap_or_default())
        }
        // Below its logo.
        false => {
            let first = rows
                .iter()
                .position(|row| row.contains(char::is_alphabetic));
            (None, &rows[first.unwrap_or(0)..])
        }
    };
    // Its first pages have a list or a box to tick, and buttons to go on: they
    // are answered in the terminal.
    if title.is_none()
        && rest
            .iter()
            .any(|row| row.contains("[Next]") || row.contains("[Done]"))
    {
        return asks(rest[0].trim().to_owned(), Vec::new()).into();
    }
    let mut shown: Vec<String> = Vec::with_capacity(rest.len());
    for row in rest {
        match (row.strip_prefix("> "), shown.last_mut()) {
            (Some(row), _) => shown.push(format!("❯ {row}")),
            // What a choice has no room for goes on at the very left.
            (_, Some(choice))
                if row.starts_with(|c: char| !c.is_whitespace())
                    && line_choices(choice).is_some() =>
            {
                choice.push(' ');
                choice.push_str(row);
            }
            _ => shown.push(row.clone()),
        }
    }
    let lines: Vec<&str> = shown.iter().map(String::as_str).collect();
    let List {
        top, choices, mark, ..
    } = List::of(&lines, widest(rows));
    let above = &lines[..top];
    let mut question = asks(tidy(above), choices);
    if title == Some("Question") {
        // `Question 1/2: Which database?`
        if let Some((number, text)) = question.text.split_once(": ") {
            question.title = (!number.ends_with(" 1/1")).then(|| number.to_owned());
            question.text = text.to_owned();
        }
        for choice in &mut question.choices {
            choice.writes = choice.label.starts_with("Write-in");
        }
        // `space Toggle · enter Submit All · esc Skip`
        let keys = lines[top..].iter().flat_map(|line| line.split(" · "));
        let sends = keys
            .filter_map(|key| key.trim().strip_prefix("enter "))
            .next();
        several(&mut question, None, |rows| {
            // Where one's own words are marked, it would ask for them.
            let writes = mark == Some(rows - 1);
            let keys = writes.then_some("up").into_iter().chain(["enter"]);
            Some((sends?.to_owned(), keys.map(str::to_owned).collect()))
        });
        return question.into();
    }
    question.title = title.map(str::to_owned);
    let find = |words: &str| above.iter().rposition(|line| line.starts_with(words));
    if let Some(to) = find("Run this command?") {
        let from = find("Requesting permission for:").map(|row| row + 1);
        let command = &above[from.unwrap_or(0)..to];
        // What a long line has no room for goes on at the very left.
        question.code = Some(tidy(command).trim_start().to_owned());
        question.text = tidy(&above[to..]);
        approve(&mut question);
        let last = command.iter().rposition(|line| !line.trim().is_empty());
        let goes_on = last.and_then(|last| Some((last, command[last].strip_suffix("...")?)));
        let shown = match goes_on {
            Some((last, row)) => {
                let rows = command[..last].iter().copied().chain([row]);
                Shown::command(rows).without_end()
            }
            None => Shown::command(command.iter().copied()),
        };
        return Asked::about(
            question,
            match from {
                Some(_) => shown,
                None => shown.without_beginning(),
            },
        );
    }
    // `/work/a.txt  +2 -1` over the lines, which have numbers.
    let numbered = |line: &&str| {
        let line = line.trim_start();
        let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
        rest.len() < line.len() && rest.starts_with("  ")
    };
    let blank = |line: &&str| line.trim().is_empty();
    if let Some(from) = above.iter().position(numbered)
        && let Some(file) = above[..from].iter().rposition(|line| !blank(line))
    {
        let to = above[from..]
            .iter()
            .position(|line| blank(line) || line.starts_with("Reason: "));
        let to = to.map_or(top, |len| from + len);
        // A hint stands in between.
        let hint = |line: &&str| blank(line) || line.contains(" to auto-approve ");
        let below = above[to..].iter().copied().skip_while(hint);
        let text: Vec<&str> = above[..from].iter().copied().chain(below).collect();
        question.code = Some(tidy(&above[from..to]));
        question.text = tidy(&text);
        approve(&mut question);
        let file = above[file].split("  ").next().unwrap_or_default();
        return Asked::about(
            question,
            Shown::change(file, above[from..to].iter().copied()),
        );
    }
    approve(&mut question);
    question.into()
}

/// The row without the bar in front of it.
fn unbarred(row: &str) -> &str {
    let inner = row.trim_start();
    inner.strip_prefix('┃').unwrap_or(row).trim_end()
}

/// A step that is no answer itself.
fn step(label: &str, keys: &[&str]) -> Choice {
    Choice {
        label: label.to_owned(),
        detail: None,
        kind: ChoiceKind::Pick,
        keys: keys.iter().map(|&key| key.to_owned()).collect(),
        writes: false,
    }
}

/// What a label with a box says without it, and whether the box is ticked.
fn ticked(label: &str) -> Option<(&str, bool)> {
    const BOXES: &[(&str, bool)] = &[
        ("[ ] ", false),
        ("[x] ", true),
        ("[✓] ", true),
        ("[✔] ", true),
        ("☐ ", false),
        ("☑ ", true),
    ];
    let mut boxes = BOXES.iter();
    boxes.find_map(|(sign, ticked)| Some((label.strip_prefix(sign)?, *ticked)))
}

/// A list of which several can be picked: each choice ticks one, with the
/// key `tick` where it has none of its own, and what `sends` them, told how
/// many rows the list has, is the last.
fn several(
    question: &mut Question,
    tick: Option<&str>,
    sends: impl FnOnce(usize) -> Option<(String, Vec<String>)>,
) {
    let choices = &mut question.choices;
    if !choices.iter().any(|choice| ticked(&choice.label).is_some()) {
        return;
    }
    let sends = sends(choices.len());
    // Words of one's own have a box of their own, and are left to the
    // agent's dialog here.
    choices.retain(|choice| !choice.writes);
    for choice in choices.iter_mut() {
        if let Some((label, ticked)) = ticked(&choice.label) {
            let sign = if ticked { '☑' } else { '☐' };
            choice.label = format!("{sign} {label}");
        }
        if let (Some(tick), Some(last)) = (tick, choice.keys.last_mut()) {
            tick.clone_into(last);
        }
    }
    match sends {
        Some((label, keys)) => choices.push(Choice {
            keys,
            ..step(&label, &[])
        }),
        // Ticked for nothing.
        None => choices.clear(),
    }
}

/// Makes `question` an approval if its answers are those of one.
fn approve(question: &mut Question) {
    let kinds: Vec<ChoiceKind> = question
        .choices
        .iter()
        .map(|choice| kind(&choice.label))
        .collect();
    let has = |kind| kinds.contains(&kind);
    if has(ChoiceKind::Pick)
        || !has(ChoiceKind::Deny)
        || !(has(ChoiceKind::Allow) || has(ChoiceKind::AllowMore))
    {
        return;
    }
    question.kind = QuestionKind::Approval;
    for (choice, kind) in question.choices.iter_mut().zip(kinds) {
        choice.kind = kind;
    }
}

/// What an answer to an approval does, by its words.
fn kind(label: &str) -> ChoiceKind {
    const MORE: &[&str] = &[
        "always",
        "don't ask again",
        "do not ask again",
        "for this session",
        "during this session",
        "for the session",
        "auto mode",
        "accept edits",
        "auto-approve",
    ];
    let label = label.to_lowercase().replace('’', "'");
    let first = label.split(|c: char| !c.is_alphanumeric()).next();
    match first.unwrap_or_default() {
        "no" | "deny" | "reject" | "never" | "decline" | "don" | "do" => ChoiceKind::Deny,
        _ if MORE.iter().any(|more| label.contains(more)) => ChoiceKind::AllowMore,
        "yes" | "allow" | "approve" | "accept" | "proceed" | "trust" => ChoiceKind::Allow,
        _ => ChoiceKind::Pick,
    }
}

/// The row without escape sequences, so stray ones cannot break a choice:
/// CSI (`ESC [ ... letter`), OSC (`ESC ] ... BEL` or `ESC \`), and the rest
/// of the two-character escapes.
fn plain(screen: &str) -> String {
    let mut out = String::with_capacity(screen.len());
    let mut chars = screen.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.peek() {
            Some('[') => {
                chars.next();
                for n in chars.by_ref() {
                    if ('@'..='~').contains(&n) {
                        break;
                    }
                }
            }
            Some(']') => {
                chars.next();
                while let Some(n) = chars.next() {
                    if n == '\u{7}' {
                        break;
                    }
                    if n == '\u{1b}' {
                        if chars.peek() == Some(&'\\') {
                            chars.next();
                        }
                        break;
                    }
                }
            }
            // A two-character escape, e.g. `ESC ( B`.
            Some(_) => {
                chars.next();
            }
            None => {}
        }
    }
    out
}

/// The line without the edges of a box drawn around it.
fn unframed(line: &str) -> &str {
    let line = line.trim_end();
    let inner = line.trim_start();
    let line = if inner.starts_with(['│', '┃', '║']) {
        inner
    } else {
        line
    };
    let line = line.trim_start_matches(['│', '┃', '║', '▌', '▐']);
    line.trim_end_matches(['│', '┃', '║', '▌', '▐']).trim_end()
}

/// A line of nothing but rule or box-corner characters, or the upper edge of
/// a box with its title in it.
fn rule(line: &str) -> bool {
    let line = line.trim();
    if line.starts_with("╭─") && line.ends_with("─╮") {
        return true;
    }
    line.chars().count() >= 3
        && line.chars().all(|c| {
            matches!(
                c,
                '─' | '━' | '═' | '╌' | '┄' | '-' | '_' | '╭' | '╮' | '╰' | '╯'
            ) || matches!(c, '┌' | '┐' | '└' | '┘' | '╔' | '╗' | '╚' | '╝' | ' ')
        })
}

/// The choices of one line: `1. Yes`, several apart by two spaces or more,
/// after a cursor mark on the chosen one. `None` unless the line starts
/// with one.
fn line_choices(line: &str) -> Option<Vec<(u32, String)>> {
    let rest = line
        .trim_start()
        .trim_start_matches(['❯', '›', '>', '▶', '→', '●', '○', '◯', '◉', '*'])
        .trim_start();
    let mut found = Vec::new();
    let mut rest = rest;
    loop {
        let (number, after) = choice_number(rest)?;
        // The label runs to the next choice set apart on the same line.
        let mut end = after.len();
        let mut next = None;
        let bytes = after.as_bytes();
        let mut i = 0;
        while i + 1 < bytes.len() {
            if bytes[i] == b' ' && bytes[i + 1] == b' ' {
                let gap = after[i..].trim_start();
                let gap = gap
                    .trim_start_matches(['❯', '›', '>', '▶', '→', '●', '○', '◯', '◉', '*'])
                    .trim_start();
                if choice_number(gap).is_some() {
                    end = i;
                    next = Some(gap);
                    break;
                }
            }
            i += 1;
        }
        let label = after[..end].trim();
        if label.is_empty() {
            return None;
        }
        found.push((number, label.to_owned()));
        match next {
            Some(gap) => rest = gap,
            None => return Some(found),
        }
    }
}

/// `3. ` or `3) ` at the start: the number, and what follows the space.
fn choice_number(text: &str) -> Option<(u32, &str)> {
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    if !(1..=2).contains(&digits) {
        return None;
    }
    let number: u32 = text[..digits].parse().ok()?;
    let after = text[digits..]
        .strip_prefix(". ")
        .or_else(|| text[digits..].strip_prefix(") "))?;
    Some((number, after))
}

/// The rounds in front of what can be picked.
const BUTTONS: &[char] = &['○', '◯', '●', '◉', ' '];

/// The choices a screen shows.
struct List {
    /// The line where they start, and the one behind them.
    top: usize,
    end: usize,
    choices: Vec<Choice>,
    /// The one that a sign marks.
    mark: Option<usize>,
}

impl List {
    /// Those in `lines`, of a screen whose longest row has `widest` cells;
    /// none at the end where there are none.
    fn of(lines: &[&str], widest: usize) -> Self {
        let mut list = numbered(lines, widest)
            .or_else(|| radios(lines, widest))
            .or_else(|| marked(lines, widest))
            .or_else(|| yes_no(lines))
            .unwrap_or(Self {
                top: lines.len(),
                end: lines.len(),
                choices: Vec::new(),
                mark: None,
            });
        for choice in &mut list.choices {
            finish(choice);
        }
        // Its key is a letter, and only this one is known to be a key.
        let digits = |choice: &Choice| choice.keys[0] != "z" || choice.writes;
        list.choices.retain(digits);
        list
    }
}

/// Takes from a label the key that stands behind it, `Yes, proceed (y)`, and
/// sees whether it asks for words of one's own.
fn finish(choice: &mut Choice) {
    const OWN_WORDS: &[&str] = &["Type something", "Type your ", "Other: type", "Other (type"];
    let bare = ticked(&choice.label).map_or(&*choice.label, |(label, _)| label);
    choice.writes = OWN_WORDS.iter().any(|words| bare.starts_with(words));
    if choice.writes && bare.starts_with("Other") {
        choice.label = "Other".to_owned();
    }
    let hint = choice.label.strip_suffix(')').and_then(|label| {
        let (label, key) = label.rsplit_once(" (")?;
        let key = key.trim_start_matches("shift+").trim_start_matches("ctrl+");
        (key.len() == 1 || matches!(key, "esc" | "tab")).then_some(label.len())
    });
    if let Some(end) = hint {
        choice.label.truncate(end);
    }
}

/// Numbered choices near the end: in order.
/// Lines under a choice indented further belong to it, as a description.
fn numbered(lines: &[&str], widest: usize) -> Option<List> {
    let last = last_choice(lines, |line| line_choices(line).is_some())?;
    let mut top = last;
    let choices = |row: usize| {
        let found = line_choices(lines[row])?;
        let one = found.len() == 1;
        let marked = lines[row].trim_start().starts_with(['❯', '›', '>', '▶']);
        let choice = |(number, label): (u32, &str)| {
            let mut choice = step(label, &[&number.to_string()]);
            if one {
                explain(&mut choice, lines, row, indent(lines[row]) + 2, widest);
            }
            (number, choice, one && marked)
        };
        let found = found
            .iter()
            .map(|(number, label)| (*number, label.as_str()));
        Some(found.map(choice).collect::<Vec<_>>())
    };
    let mut found = choices(last)?;
    let mut at = last;
    while at > 0 {
        at -= 1;
        let line = lines[at];
        if line.trim().is_empty() {
            // Blank lines may sit between choices or under a description.
            continue;
        }
        if let Some(mut more) = choices(at) {
            more.append(&mut found);
            found = more;
            top = at;
        } else if indent(line) > indent(lines[top]) + 2 {
            // It belongs to the choice above it, not to the question.
            continue;
        } else {
            break;
        }
    }
    let in_order = found
        .iter()
        .enumerate()
        .all(|(i, (number, ..))| *number as usize == i + 1);
    if !in_order {
        return None;
    }
    let deep = |line: &&&str| !line.trim().is_empty() && indent(line) > indent(lines[last]) + 2;
    let end = last + 1 + lines[last + 1..].iter().take_while(deep).count();
    Some(List {
        top,
        end,
        mark: found.iter().position(|(.., marked)| *marked),
        choices: found.into_iter().map(|(_, choice, _)| choice).collect(),
    })
}

/// The longest of `rows`, in cells.
fn widest(rows: &[String]) -> usize {
    rows.iter().map(|row| row.width()).max().unwrap_or(0)
}

/// The first of `lines`, as far as they are indented by more than `column`: what
/// goes on of the choice above them.
fn deeper<'a>(lines: &'a [&'a str], column: usize) -> impl Iterator<Item = &'a str> {
    let deep = move |line: &&str| !line.trim().is_empty() && indent(line) > column;
    lines.iter().copied().take_while(deep)
}

/// The last of `lines` that `is` a choice, if no more than hints stand below what
/// goes on of it.
fn last_choice(lines: &[&str], is: impl Fn(&str) -> bool) -> Option<usize> {
    let last = lines.iter().rposition(|line| is(line))?;
    let below = &lines[last + 1..];
    let hints = below.len() - deeper(below, indent(lines[last]) + 2).count();
    (hints <= MAX_FOOTER_LINES).then_some(last)
}

/// Adds to the `choice` in `row` what the lines below it say of it, those
/// that are indented by more than `column`: the rest of its label where that
/// did not fit, else what it means.
fn explain(choice: &mut Choice, lines: &[&str], row: usize, column: usize, widest: usize) {
    // What agents leave blank at the right, at most.
    const MARGIN: usize = 8;
    let wide = |c: Option<char>| c.is_some_and(|c| c.width() == Some(2));
    let full = lines[row].width();
    for (at, line) in deeper(&lines[row + 1..], column).enumerate() {
        let more = line.trim();
        let word = more.split(' ').next().unwrap_or_default().width();
        if at == 0 && full + 1 + word + MARGIN <= widest {
            choice.detail = Some(more.to_owned());
            continue;
        }
        let text = choice.detail.as_mut().unwrap_or(&mut choice.label);
        if !(wide(text.chars().next_back()) && wide(more.chars().next())) {
            text.push(' ');
        }
        text.push_str(more);
    }
}

/// Choices with a key and a button or a box each, `2 (●) Yes`: those with a
/// digit for a key. Lines indented further belong to the choice above.
fn radios(lines: &[&str], widest: usize) -> Option<List> {
    let button = |line: &str| {
        let line = line.trim_start();
        let (key, rest) = line.split_once(' ')?;
        let rest = rest.trim_start();
        let round = ["(●) ", "(○) "]
            .iter()
            .find_map(|button| rest.strip_prefix(button));
        let label = round.or_else(|| ticked(rest).map(|_| rest))?;
        Some((key.to_owned(), label.trim().to_owned()))
    };
    let last = last_choice(lines, |line| button(line).is_some())?;
    let mut top = last;
    for at in (0..last).rev() {
        if button(lines[at]).is_some() {
            top = at;
        } else if indent(lines[at]) <= indent(lines[top]) + 2 {
            break;
        }
    }
    let choices: Vec<Choice> = (top..=last)
        .filter_map(|row| Some((row, button(lines[row])?)))
        .filter(|(_, (key, _))| key == "z" || key.len() == 1 && key.as_bytes()[0].is_ascii_digit())
        .map(|(row, (key, label))| {
            let mut choice = step(&label, &[&key]);
            explain(&mut choice, lines, row, indent(lines[row]) + 2, widest);
            choice
        })
        .collect();
    (choices.len() > 1).then_some(List {
        top,
        end: last + 1,
        choices,
        mark: None,
    })
}

/// A list with a mark at one of its lines and no keys for them: the arrows
/// move the mark, and enter picks.
fn marked(lines: &[&str], widest: usize) -> Option<List> {
    const MARKS: &[char] = &['❯', '›', '▶', '→'];
    // Where a line's words start, past the mark or the blanks in its place.
    let words = |line: &str| {
        let marked = line.trim_start().starts_with(MARKS);
        let blank = |c: char| c.is_whitespace() || marked && MARKS.contains(&c);
        (line.chars().take_while(|&c| blank(c)).count(), marked)
    };
    let at = lines.iter().rposition(|line| words(line).1)?;
    let (column, _) = words(lines[at]);
    let blank = |line: &str| line.trim().is_empty();
    // Lines indented further go on with the choice above them.
    let belongs = |line: &&&str| !blank(line) && words(line).0 >= column;
    let top = at - lines[..at].iter().rev().take_while(belongs).count();
    let end = at + lines[at..].iter().take_while(belongs).count();
    if lines.len() - end > MAX_FOOTER_LINES {
        return None;
    }
    let mut choices: Vec<Choice> = Vec::new();
    let mut mark = 0;
    for (row, line) in lines[top..end].iter().enumerate() {
        if words(line).0 > column {
            continue;
        }
        if top + row == at {
            mark = choices.len();
        }
        let label: String = line.chars().skip(column).collect();
        let mut choice = step(label.trim_start_matches(BUTTONS).trim(), &[]);
        explain(&mut choice, lines, top + row, column, widest);
        choices.push(choice);
    }
    if choices.len() < 2 {
        return None;
    }
    for (row, choice) in choices.iter_mut().enumerate() {
        let arrow = if row < mark { "up" } else { "down" };
        choice.keys = vec![arrow.to_owned(); row.abs_diff(mark)];
        choice.keys.push("enter".to_owned());
    }
    Some(List {
        top,
        end,
        choices,
        mark: Some(mark),
    })
}

fn indent(line: &str) -> usize {
    line.chars().take_while(|c| c.is_whitespace()).count()
}

/// A `(y/n)` or `[Y/n]` question on one of the last lines: everything up to
/// and with that line is the question.
fn yes_no(lines: &[&str]) -> Option<List> {
    let from = lines.len().saturating_sub(MAX_FOOTER_LINES + 1);
    let at = (from..lines.len()).rev().find(|&i| {
        let line = lines[i].to_ascii_lowercase();
        ["(y/n)", "[y/n]", "(yes/no)", "[yes/no]"]
            .iter()
            .any(|asks| line.contains(asks))
    })?;
    Some(List {
        top: at + 1,
        end: at + 1,
        choices: vec![step("Yes", &["y"]), step("No", &["n"])],
        mark: None,
    })
}

/// `lines` without blank ones at either end or their common indent.
fn tidy(lines: &[&str]) -> String {
    let blank = |line: &&str| line.trim().is_empty();
    let Some(first) = lines.iter().position(|line| !blank(line)) else {
        return String::new();
    };
    let last = lines.iter().rposition(|line| !blank(line)).unwrap_or(first);
    let kept = &lines[first..=last];
    let indents = kept
        .iter()
        .filter(|line| !blank(line))
        .map(|line| indent(line));
    let common = indents.min().unwrap_or(0);
    let mut text = String::new();
    let mut gap = false;
    for line in kept {
        if blank(line) {
            gap = true;
            continue;
        }
        if !text.is_empty() {
            text.push_str(if gap { "\n\n" } else { "\n" });
        }
        gap = false;
        text.extend(line.chars().skip(common));
        text.truncate(text.trim_end().len());
    }
    text
}

/// Stands for a question as a device is told it, the same for the same text and
/// choices of the question `number` of its session. The keys count: in a list
/// picked from with arrows they change with its mark, and the old ones would
/// pick another answer. What another size of the terminal changes does not: how
/// it is wrapped, the words above a command, and whether a change, which is then
/// `step`, is told as the screen has it.
pub(crate) fn fingerprint(question: &Question, number: u64, step: Option<&str>) -> String {
    let mut hash = Sha256::new();
    hash.update(number.to_le_bytes());
    let mut part = |text: &str| {
        for word in text.split_whitespace() {
            hash.update(word.as_bytes());
        }
        hash.update([0]);
    };
    let approves = question.kind == QuestionKind::Approval;
    match step.or(question.code.as_deref()) {
        Some(what) if approves => part(what),
        code => {
            part(question.title.as_deref().unwrap_or_default());
            part(&question.text);
            part(code.unwrap_or_default());
        }
    }
    for choice in &question.choices {
        choice.keys.iter().for_each(|key| part(key));
        part(&choice.label);
    }
    let hash = hash.finalize();
    hash[..16].iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::typing::{self, screens};

    /// A question as a line each: kind, title, text, code, that it is cut, then
    /// the choices as `kind label | detail: keys`.
    fn told(question: &Question) -> Vec<String> {
        let mut told = vec![format!("{:?}", question.kind)];
        told.extend(question.title.iter().map(|title| format!("title {title}")));
        told.push(format!("text {}", question.text.replace('\n', " / ")));
        told.extend(
            question
                .code
                .iter()
                .map(|code| format!("code {}", code.replace('\n', " / "))),
        );
        told.extend(question.cut.then(|| "cut".to_owned()));
        for choice in &question.choices {
            let detail = choice.detail.iter().map(|detail| format!(" | {detail}"));
            let detail: String = detail.collect();
            let writes = if choice.writes { " + words" } else { "" };
            let (kind, label, keys) = (choice.kind, &choice.label, choice.keys.join(" "));
            told.push(format!("{kind:?} {label}{detail}: {keys}{writes}"));
        }
        told
    }

    fn asks_of(name: &str) -> Asked {
        let look = screens::one(name);
        let agent = screens::agent(name);
        let field = typing::read(agent, &look, screens::vim(name));
        read(agent, &look, &field).unwrap()
    }

    /// As a device is told it.
    fn sealed(asked: Asked) -> Question {
        let seen = fingerprint(&asked.question, 1, None);
        Question {
            seen,
            ..asked.question
        }
    }

    fn recorded(name: &str) -> Question {
        sealed(asks_of(name))
    }

    #[test]
    fn with_room_an_agent_shows_all_of_a_long_command() {
        for (name, last) in [
            ("claude", 40),
            ("codex", 40),
            ("omp", 6),
            ("opencode", 40),
            ("grok", 40),
            ("agy", 40),
            ("pi", 40),
        ] {
            let low = asks_of(&format!("{name}-low-long-permission"));
            assert!(!low.is_whole() && low.question.cut, "{name}");
            let page = if name == "agy" {
                "editor"
            } else {
                "permission"
            };
            let tall = format!("{name}-tall-{page}");
            let look = screens::one(&tall);
            let field = typing::read(name, &look, screens::vim(&tall));
            let whole = opened(name, &look, &field, &low).unwrap();
            assert!(whole.is_whole() && !whole.question.cut, "{name}");
            let rows = (2..=last).map(|n| format!("echo step {n} of the build\n"));
            let command = format!("rm -rf precious\n{}cargo build", rows.collect::<String>());
            let same = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
            let question = low.with(&whole).question;
            assert!(!question.cut && question.choices.len() > 1, "{name}");
            match question.code {
                Some(code) => assert_eq!(code, command, "{name}"),
                None => assert!(same(&question.text).contains(&same(&command)), "{name}"),
            }
        }
    }

    #[test]
    fn a_question_stays_the_same_at_another_width() {
        let command = Act::Command((1..200).map(|n| format!("echo {n}\n")).collect());
        let seen = |name: &str| {
            let question = asks_of(name).whole(&command);
            assert_eq!(question.kind, QuestionKind::Approval, "{name}");
            assert_eq!(question.choices.len(), 4, "{name}");
            fingerprint(&question, 1, None)
        };
        let wide = seen("claude-low-long-permission");
        assert_eq!(wide, seen("claude-narrow-long-permission"));
        let short = asks_of("claude-narrow-short-permission");
        assert!(short.is_whole() && short.question.kind == QuestionKind::Approval);
        // It has no room for no, so its agent has to show more.
        let codex = asks_of("codex-narrow-long-permission");
        assert_eq!(codex.question.choices.len(), 2);
        assert!(codex.clone().whole(&command).cut);
        let whole = asks_of("codex-tall-permission");
        assert_eq!(codex.with(&whole), whole);
    }

    #[test]
    fn what_a_program_asks_in_pi_is_told_from_a_list_the_user_opened() {
        let database = [
            "Question",
            "text Which database?",
            "Pick Postgres: enter",
            "Pick SQLite: down enter",
            "Pick None of them, and a word on why that is so: down down enter",
        ];
        for name in [
            "pi-full-question",
            "pi-regular-question",
            "pi-narrow-question",
            "pi-low-question",
        ] {
            assert_eq!(told(&recorded(name)), database, "{name}");
        }
        let command = [
            "Approval",
            "text Dangerous command: /  /   touch made.txt /  / Allow?",
            "Allow Yes: enter",
            "Deny No: down enter",
        ];
        for name in [
            "pi-full-permission",
            "pi-regular-permission",
            "pi-narrow-permission",
        ] {
            assert_eq!(told(&recorded(name)), command, "{name}");
        }
        assert_eq!(
            told(&recorded("pi-full-confirm-question"))[1],
            "text Clear it? / All messages will be deleted."
        );
        let trust = told(&recorded("pi-full-trust"));
        assert_eq!(trust[0], "Approval");
        assert!(trust[1].starts_with("text Trust project folder? / /private/tmp/"));
        assert_eq!(trust[4], "Allow Trust (this session only): down down enter");
        assert_eq!(trust[5], "Deny Do not trust: down down down enter");

        // Words are written where the cursor is, those of several lines in
        // the terminal.
        let words = [
            "Question",
            "text What is it called?",
            "Pick Answer in words:  + words",
        ];
        for name in ["pi-full-writes-question", "pi-roomy-writes-question"] {
            assert_eq!(told(&recorded(name)), words, "{name}");
            assert!(takes_words("pi", &screens::one(name)));
        }
        let several = told(&recorded("pi-full-edits-question"));
        assert_eq!(several.len(), 2, "{several:?}");
        for name in ["settings", "models", "resume", "tree", "fork"] {
            let look = screens::one(&format!("pi-full-{name}"));
            let area = typing::read("pi", &look, false).area.unwrap();
            assert!(!pi_asks(&look.rows[area.top.into()..]), "{name}");
        }
    }

    #[test]
    fn of_a_long_list_in_pi_the_rest_can_be_reached_and_its_seconds_do_not_count() {
        let mut look = screens::one("pi-full-question");
        let row = |look: &Look, word: &str| {
            let mut rows = look.rows.iter();
            rows.position(|row| row.contains(word)).unwrap()
        };
        let postgres = row(&look, "Postgres");
        look.rows[postgres] = "   Postgres".to_owned();
        look.rows[postgres + 1] = " → SQLite".to_owned();
        look.rows.insert(postgres + 3, "  (4/9)".to_owned());
        let asked = |look: &Look| {
            let field = typing::read("pi", look, false);
            sealed(read("pi", look, &field).unwrap())
        };
        let list = asked(&look);
        assert_eq!(
            told(&list)[2..],
            [
                "Pick Postgres: up enter",
                "Pick SQLite: enter",
                "Pick None of them, and a word on why that is so: down enter",
                "Pick Earlier answers: up up",
                "Pick More answers: down down",
            ]
        );
        let title = row(&look, "Which database?");
        look.rows[title] = " Which database? (12s)".to_owned();
        assert_eq!(asked(&look).seen, list.seen);
    }

    #[test]
    fn a_question_of_antigravitys_tells_what_is_drawn_of_it_so_far() {
        let asked = |look: &Look| {
            let field = typing::read("agy", look, false);
            told(&read("agy", look, &field).unwrap().question)
        };
        let row = |look: &Look, word: &str| {
            let mut rows = look.rows.iter();
            rows.position(|row| row.contains(word)).unwrap()
        };
        let mut look = screens::one("agy-main-permission");
        let title = row(&look, "Command");
        look.rows.truncate(title + 2);
        look.cursor.row = title + 1;
        assert_eq!(asked(&look), ["Question", "title Command", "text "]);
        // The file that is to be changed is not there yet.
        let mut look = screens::one("agy-main-edit-permission");
        let title = row(&look, "Pending edit");
        let hint = row(&look, " to auto-approve ");
        look.rows.drain(title + 2..hint);
        assert_eq!(
            asked(&look),
            [
                "Approval",
                "title Pending edit",
                "text   shift+tab to auto-approve file edits / Accept this file edit?",
                "Allow Yes, accept this change: 1",
                "Deny No, reject this change: 2",
            ]
        );
    }

    #[test]
    fn antigravity_asks_below_a_title() {
        let approves = |name: &str| {
            reads(
                name,
                &[
                    "Approval",
                    "title Command",
                    "text Run this command?",
                    "code touch made.txt",
                    "Allow Yes, run command: 1",
                    "AllowMore Yes, and always allow in this conversation for commands that start with 'touch': 2",
                    "AllowMore Yes, and always allow for commands that start with 'touch' (Persist to settings.json): 3",
                    "Deny No, cancel: 4",
                ],
            );
        };
        for look in ["main", "full", "narrow", "own"] {
            approves(&format!("agy-{look}-permission"));
        }
        // The title has no room, so there may be more of the command, too.
        reads(
            "agy-low-permission",
            &[
                "Approval",
                "text Run this command?",
                "code touch made.txt",
                "cut",
                "Allow Yes, run command: 1",
                "AllowMore Yes, and always allow in this conversation for commands that start with 'touch': 2",
                "AllowMore Yes, and always allow for commands that start with 'touch' (Persist to settings.json): 3",
                "Deny No, cancel: 4",
            ],
        );
        reads(
            "agy-main-edit-permission",
            &[
                "Approval",
                "title Pending edit",
                "text /private/var/tmp/mph-recorded-agy.txt  +2 -1 / Accept this file edit?",
                "code 1  -  one / 1  +  one / 2  +  two",
                "Allow Yes, accept this change: 1",
                "Deny No, reject this change: 2",
            ],
        );
        for look in ["main", "full", "narrow"] {
            reads(
                &format!("agy-{look}-question"),
                &[
                    "Question",
                    "text Which database?",
                    "Pick Postgres: 1",
                    "Pick SQLite: 2",
                    "Pick Write-in...: 3 + words",
                ],
            );
        }
        reads(
            "agy-main-first-question",
            &[
                "Question",
                "title Question 1/2",
                "text Which database?",
                "Pick Postgres: 1",
                "Pick SQLite: 2",
                "Pick Write-in...: 3 + words",
            ],
        );
        reads(
            "agy-main-several-question",
            &[
                "Question",
                "title Question 2/2",
                "text Which regions?",
                "Pick ☐ Tokyo: 1",
                "Pick ☑ Oregon: 2",
                "Pick Submit All: enter",
            ],
        );
        // Enter would ask for words where the mark is.
        let mut look = screens::one("agy-main-several-question");
        for row in &mut look.rows {
            *row = row.replace("> 2. ", "  2. ").replace("  3. ", "> 3. ");
        }
        let field = typing::read("agy", &look, false);
        let told = told(&read("agy", &look, &field).unwrap().question);
        assert_eq!(told.last().unwrap(), "Pick Submit All: up enter");
        reads(
            "agy-first-trust",
            &[
                "Approval",
                "text Accessing workspace: /  / /private/tmp/mph-recorded-agy/work /  / Do you trust the contents of this project? /  / Antigravity CLI requires permission to read, edit, and execute files here.",
                "Allow Yes, I trust this folder: enter",
                "Deny No, exit: down enter",
            ],
        );
        reads(
            "agy-first-login-question",
            &[
                "Question",
                "text Welcome to the Antigravity CLI. You are currently not signed in. /  / Select login method:",
                "Pick Continue with Google: 1",
                "Pick Use enterprise SSO: 2",
            ],
        );
        reads(
            "agy-first-colors-question",
            &["Question", "text Welcome to Antigravity CLI!"],
        );
    }

    #[test]
    fn what_a_subagent_of_antigravitys_asks_is_allowed_above_the_field_and_refused_on_its_page() {
        let asks = "text self: Tester needs approval for Bash";
        let command = ["Approval", asks, "code touch made.txt"];
        let told = |answers: &[&'static str]| [&command, answers].concat();
        let banner = ["Allow Approve: ctrl+k", "Pick Manage: alt+j"];
        reads("agy-main-subagent-permission", &told(&banner));
        // In Insert mode the text field takes the keys.
        let insert = ["Allow Approve: esc ctrl+k", "Pick Manage: esc alt+j"];
        reads("agy-vim-subagent-permission", &told(&insert));
        let page = ["Allow Yes, approve: 1 esc", "Deny No, deny: 2 esc"];
        for look in ["main", "narrow"] {
            let name = format!("agy-{look}-subagent-page-permission");
            reads(&name, &told(&page));
        }
        reads(
            "agy-main-subagent-left-permission",
            &told(&["Pick Respond: a"]),
        );
        reads(
            "agy-main-subagent-edit-permission",
            &[
                "Approval",
                "text self: Tester needs approval for Edit / Write: /private/var/tmp/mph-recorded-agy.txt",
                "cut",
                banner[0],
                banner[1],
            ],
        );
        // The rest is taken from the transcript, or shown with more room.
        let low = asks_of("agy-low-subagent-long-permission");
        assert!(low.question.cut && low.may_show_more());
        let steps = (2..=40).map(|n| format!("echo step {n} of the build\n"));
        let command = format!("rm -rf precious\n{}cargo build", steps.collect::<String>());
        let whole = low.whole(&Act::Command(command.clone()));
        assert_eq!(whole.code, Some(command));
        assert!(!whole.cut && whole.choices.len() == 2);
    }

    #[test]
    fn a_long_question_on_the_page_of_a_subagent_goes_on_below_it() {
        let mut look = screens::one("agy-main-subagent-page-permission");
        let row = |look: &Look, word: &str| {
            let mut rows = look.rows.iter();
            rows.position(|row| row.contains(word)).unwrap()
        };
        let asked = |look: &Look| {
            let field = typing::read("agy", look, false);
            told(&read("agy", look, &field).unwrap().question)
        };
        let (first, last) = (row(&look, "Yes, approve"), row(&look, "↑/↓ navigate"));
        let part = "  (1–19 of 64 lines)".to_owned();
        look.rows.splice(first..last, [part.clone()]);
        let text = "text self: Tester needs approval for Bash";
        assert_eq!(
            asked(&look),
            ["Approval", text, "code touch made.txt", "cut"]
        );
        // On a low screen nothing of it shows, but what the keys do.
        let (first, last) = (row(&look, "⚠ Approval"), row(&look, "(1–19"));
        look.rows.drain(first..last);
        assert_eq!(asked(&look), ["Approval", "text self: Tester", "cut"]);
        let field = typing::read("agy", &look, false);
        assert!(typing::agy_asks(&look, &field));
    }

    #[track_caller]
    fn reads(name: &str, expected: &[&str]) {
        assert_eq!(told(&recorded(name)), expected, "{name}");
    }

    #[test]
    fn an_approval_says_what_it_is_the_command_and_what_each_answer_does() {
        for name in ["claude-permission", "claude-narrow-permission"] {
            reads(
                name,
                &[
                    "Approval",
                    "title Bash command",
                    if name.contains("narrow") {
                        "text Make a file / Do you want to proceed?"
                    } else {
                        "text Make a file /  / Do you want to proceed?"
                    },
                    "code touch /tmp/mph-ht/work/made.txt",
                    "Allow Yes: 1",
                    "AllowMore Yes, and always allow access to /tmp/mph-ht/work from this project: 2",
                    "AllowMore Yes, and switch to auto mode · auto mode handles these prompts for you: 3",
                    "Deny No: 4",
                ],
            );
        }
        reads(
            "claude-edit-permission",
            &[
                "Approval",
                "title Create file",
                "text new.txt /  / Do you want to create new.txt?",
                "code 1 one / 2 two",
                "Allow Yes: 1",
                "AllowMore Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session: 2",
                "Deny No: 3",
            ],
        );
        for name in ["codex-permission", "codex-narrow-permission"] {
            let codex = recorded(name);
            assert_eq!(codex.kind, QuestionKind::Approval, "{name}");
            assert!(codex.text.contains("Reason: Make a file?") && !codex.text.contains('$'));
            assert_eq!(
                codex.code.as_deref(),
                Some("touch /tmp/mph-ht/work/made.txt")
            );
            let kinds: Vec<_> = codex.choices.iter().map(|choice| choice.kind).collect();
            let expected = [ChoiceKind::Allow, ChoiceKind::AllowMore, ChoiceKind::Deny];
            assert_eq!(kinds, expected, "{name}");
            assert_eq!(codex.choices[0].label, "Yes, proceed");
        }
        reads(
            "codex-update-question",
            &[
                "Question",
                "text Update available · 0.178.0 → 0.180.0 / Release notes: https://github.com/openai/codex/releases/latest",
                "Pick Update now (runs `sh -c 's=$(curl -fsSL https://chatgpt.com/codex/install.sh) && CODEX_NON_INTERACTIVE=1 eval \"$s\"'`): 1",
                "Pick Skip: 2",
                "Pick Skip until next version: 3",
            ],
        );
        for (name, command) in [
            ("omp-permission", "code touch /tmp/mph-ht/work/made.txt"),
            (
                "omp-narrow-permission",
                "code touch /tmp/mph-ht/work/made.txt",
            ),
            ("omp-nerd-permission", "code touch made.txt"),
            ("omp-ascii-permission", "code touch made.txt"),
            ("omp-fullscreen-permission", "code touch made.txt"),
        ] {
            reads(
                name,
                &[
                    "Approval",
                    "title Allow tool: bash",
                    "text ",
                    command,
                    "Allow Approve: enter",
                    "AllowMore Approve bash for this session: down enter",
                    "Deny Deny: down down enter",
                ],
            );
        }
        reads(
            "opencode-permission",
            &[
                "Approval",
                "title Permission required",
                "text Access external directory /tmp/mph-ht/work / Patterns /  / - /tmp/mph-ht/work/*",
                "Allow Allow once: enter",
                "AllowMore Allow always: right enter",
                "Deny Reject: right right enter",
            ],
        );
        reads(
            "opencode-edit-permission",
            &[
                "Approval",
                "title Permission required",
                "text Edit new.txt",
                "code 1 + one / 2 + two",
                "Allow Allow once: enter",
                "AllowMore Allow always: right enter",
                "Deny Reject: right right enter",
            ],
        );
        for name in ["grok-permission", "grok-vim-permission"] {
            reads(
                name,
                &[
                    "Approval",
                    "text Remove a folder",
                    "code rm -rf /private/tmp/mph-ht/work2/gone && curl -s http://127.0.0.1:8099/x",
                    "Allow Yes, proceed: 2",
                    "Deny No, reject (type to add feedback): 3",
                    "Deny Never allow: rm -rf: 4",
                ],
            );
        }
        let narrow = recorded("grok-narrow-vim-permission");
        assert_eq!(narrow.code, recorded("grok-permission").code);
        reads(
            "claude-trust",
            &[
                "Approval",
                "text Trust this folder? /  / /private/tmp/mph-ht/work2 /  / Files here can run code without asking. Learn more: https://code.claude.com/docs/en/permissions",
                "Deny No, exit: enter",
                "Allow Yes, I trust this folder: down enter",
            ],
        );
    }

    #[test]
    fn claude_code_asks_whether_to_stay_in_an_auto_mode_that_checks_nothing() {
        let stay = "Pick Stay in auto mode: enter";
        let leave = "Pick Leave for accept edits mode and stop: shift+tab";
        for (name, answers) in [
            (
                "claude-unchecked-question",
                &[stay, leave, "Pick Cancel: esc"][..],
            ),
            // The last row has no room, and then no row with an answer has.
            ("claude-narrow-unchecked-question", &[stay, leave]),
            ("claude-low-unchecked-question", &[]),
        ] {
            let told = told(&recorded(name));
            assert_eq!(told[0], "Question", "{name}");
            let title = "text Auto mode can't check actions in this";
            assert!(told[1].starts_with(title), "{name}: {told:?}");
            assert!(!told[1].contains("shift+tab"), "{name}: {told:?}");
            assert_eq!(told[2..], *answers, "{name}");
        }
    }

    #[test]
    fn a_question_has_its_answers_explained_and_one_for_words_of_ones_own() {
        for name in ["claude-question", "claude-narrow-question"] {
            reads(
                name,
                &[
                    "Question",
                    "title Database",
                    "text Which database?",
                    "Pick Postgres | The one in production: 1",
                    "Pick SQLite | Simpler: 2",
                    "Pick Type something else: 3 + words",
                ],
            );
        }
        for name in ["opencode-question", "opencode-narrow-question"] {
            reads(
                name,
                &[
                    "Question",
                    "text Which database?",
                    "Pick Postgres | The one in production: 1",
                    "Pick SQLite | Simpler: 2",
                    "Pick Type your own answer: 3 + words",
                ],
            );
        }
        for name in [
            "omp-question",
            "omp-narrow-question",
            "omp-nerd-question",
            "omp-ascii-question",
            "omp-fullscreen-question",
        ] {
            reads(
                name,
                &[
                    "Question",
                    "text Which database?",
                    "Pick Postgres | The one in production: enter",
                    "Pick SQLite | Simpler: down enter",
                    "Pick Other: down down + words",
                ],
            );
        }
        reads(
            "grok-question",
            &[
                "Question",
                "text Which database?",
                "Pick Postgres: 1",
                "Pick SQLite: 2",
                "Pick Type your answer here: z + words",
            ],
        );
    }

    #[test]
    fn several_questions_come_one_after_another_and_then_are_sent() {
        for (name, title) in [
            ("claude-first-question", "title Database"),
            ("opencode-first-question", "title Database"),
        ] {
            let told = told(&recorded(name));
            assert_eq!(told[1..3], [title, "text Which database?"], "{name}");
        }
        for (name, own) in [
            ("claude-second-question", "Type something else"),
            ("opencode-second-question", "Type your own answer"),
        ] {
            reads(
                name,
                &[
                    "Question",
                    "title Region",
                    "text Which region?",
                    "Pick Tokyo (Recommended) | Close to the users: 1",
                    "Pick Oregon | Cheaper: 2",
                    &format!("Pick {own}: 3 + words"),
                ],
            );
        }
        reads(
            "claude-submit-question",
            &[
                "Question",
                "text Database:  SQLite / Region:    Osaka please",
                "Pick Submit answers: 1",
                "Pick Cancel: 2",
            ],
        );
        reads(
            "opencode-submit-question",
            &[
                "Question",
                "title Review",
                "text Database: SQLite / Region: Osaka please",
                "Pick Submit: enter",
                "Pick Dismiss: esc",
            ],
        );
        // The others stand above and below it.
        for (name, text, first) in [
            (
                "omp-first-question",
                "text Which database?",
                "Pick Postgres | The one in production: enter",
            ),
            (
                "omp-second-question",
                "text Which region?",
                "Pick Tokyo (Recommended) | Close to the users: enter",
            ),
        ] {
            let told = told(&recorded(name));
            assert_eq!(told[1..3], [text, first], "{name}");
            assert_eq!(told.len(), 5, "{name}: {told:?}");
        }
        let omp = told(&recorded("omp-submit-question"));
        assert_eq!(omp.last().unwrap(), "Pick Submit: enter");
        assert!(omp[1].starts_with("text Which database? SQLite — Simpler / Which region?"));
        let seen = |name: &str| recorded(name).seen;
        assert_ne!(seen("omp-first-question"), seen("omp-second-question"));
    }

    #[test]
    fn several_answers_are_ticked_one_by_one_and_then_sent() {
        reads(
            "claude-several-question",
            &[
                "Question",
                "title Database",
                "text Which database?",
                "Pick ☐ Postgres | The one in production: 1",
                "Pick ☐ SQLite | Simpler: 2",
                "Pick Submit: down down down enter",
            ],
        );
        reads(
            "omp-several-question",
            &[
                "Question",
                "text Which database?",
                "Pick ☐ Postgres | The one in production: space",
                "Pick ☐ SQLite | Simpler: down space",
                "Pick Submit: down down down enter",
            ],
        );
        reads(
            "opencode-several-question",
            &[
                "Question",
                "title Database",
                "text Which database? (select all that apply)",
                "Pick ☐ Postgres | The one in production: 1",
                "Pick ☐ SQLite | Simpler: 2",
                "Pick Confirm: tab",
            ],
        );
        reads(
            "grok-several-question",
            &[
                "Question",
                "text Which database?",
                "Pick ☐ Postgres: 1",
                "Pick ☐ SQLite: 2",
                "Pick Submit: enter",
            ],
        );
    }

    #[test]
    fn while_an_agent_takes_words_no_key_is_an_answer() {
        for name in [
            "claude-writes-question",
            "opencode-writes-question",
            "grok-writes-question",
            "agy-main-writes-question",
        ] {
            assert!(
                takes_words(screens::agent(name), &screens::one(name)),
                "{name}"
            );
            assert_eq!(recorded(name).choices, [], "{name}");
        }
        for (name, look) in screens::all() {
            if name.ends_with("question") && !name.contains("writes") {
                assert!(!takes_words(screens::agent(&name), &look), "{name}");
            }
        }
    }

    #[test]
    fn the_answers_side_by_side_are_known_by_the_chosen_one() {
        // In a window of 98 columns the hints stand close to the choices.
        let mut look = screens::one("opencode-permission");
        let once = |row: &String| row.contains("Allow once");
        let row = look.rows.iter().position(once).unwrap();
        for close in [
            "  ┃   Allow once   Allow always   Reject  ctrl+f fullscreen  ⇆ select  enter confirm",
            "  ┃   Allow once   Allow always   Reject   ⇆ select  enter confirm",
        ] {
            look.rows[row] = close.to_owned();
            look.chosen = Some("Allow always".to_owned());
            let field = typing::read("opencode", &look, false);
            let told = told(&read("opencode", &look, &field).unwrap().question);
            let answers = [
                "Allow Allow once: left enter",
                "AllowMore Allow always: enter",
                "Deny Reject: right enter",
            ];
            assert_eq!(told[told.len() - 3..], answers);
        }
    }

    // ── Agents without rules of their own ──────────────────────────────

    fn asked(screen: &str) -> Option<Question> {
        let look = Look {
            rows: screen.lines().map(str::to_owned).collect(),
            ..screens::one("claude-insert")
        };
        read("gemini", &look, &Field::default()).map(sealed)
    }

    fn keys(question: &Question) -> Vec<(&str, &str)> {
        question
            .choices
            .iter()
            .map(|c| (c.keys[0].as_str(), c.label.as_str()))
            .collect()
    }

    #[test]
    fn the_last_answer_may_take_several_rows_of_a_narrow_screen() {
        let screen = " && cargo build\n╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌\n\n Do you want to\n proceed?\n \
            ❯ 1. Yes\n   2. Yes, and do not\n      ask again for:\n      rm -rf target/\n   \
            3. No, and tell\n      Claude what to\n      do differently\n\n \
            ↑ 101 more lines\n esc to cancel";
        let mut look = screens::one("claude-narrow-long-permission");
        look.rows = screen.lines().map(str::to_owned).collect();
        look.cursor.row = 5;
        let field = typing::read("claude", &look, false);
        let question = read("claude", &look, &field).unwrap().question;
        assert_eq!(question.kind, QuestionKind::Approval);
        assert_eq!(question.code.as_deref(), Some("&& cargo build"));
        assert_eq!(
            keys(&question),
            [
                ("1", "Yes"),
                ("2", "Yes, and do not ask again for: rm -rf target/"),
                ("3", "No, and tell Claude what to do differently")
            ]
        );
    }

    #[test]
    fn choices_on_one_line_follow_the_command_they_are_about() {
        let screen = "● The release build needs a clean target directory.\n\n\
            ────────────────────────────────────────\n \
            Allow codex to run this command?\n\n   \
            rm -rf target/ && cargo build --release\n\n \
            › 1. Yes   2. Yes, and do not ask again   3. No\n\n \
            press enter to confirm or esc to cancel\n\n";
        let question = asked(screen).unwrap();
        assert_eq!(
            question.text,
            "Allow codex to run this command?\n\n  rm -rf target/ && cargo build --release"
        );
        assert_eq!(
            keys(&question),
            [
                ("1", "Yes"),
                ("2", "Yes, and do not ask again"),
                ("3", "No")
            ]
        );
    }

    #[test]
    fn a_boxed_question_lists_its_choices_a_line_each() {
        let screen = "\
╭──────────────────────────────────────────────╮
│ Bash command                                 │
│                                              │
│   rm -rf target                              │
│   Remove the build directory                 │
│                                              │
│ Do you want to proceed?                      │
│ ❯ 1. Yes                                     │
│   2. Yes, and don't ask again for rm commands │
│   3. No, and tell Claude what to do (esc)    │
╰──────────────────────────────────────────────╯
";
        let question = asked(screen).unwrap();
        assert_eq!(
            question.text,
            "Bash command\n\n  rm -rf target\n  Remove the build directory\n\nDo you want to proceed?"
        );
        assert_eq!(
            keys(&question),
            [
                ("1", "Yes"),
                ("2", "Yes, and don't ask again for rm commands"),
                ("3", "No, and tell Claude what to do"),
            ]
        );
    }

    #[test]
    fn descriptions_under_choices_are_not_the_question() {
        let screen = "\
──────────
 Which database?

 ❯ 1. Postgres
      The one in production
   2. SQLite
      Simpler

 Enter to select · Esc to cancel
";
        let question = asked(screen).unwrap();
        assert_eq!(question.text, "Which database?");
        assert_eq!(keys(&question), [("1", "Postgres"), ("2", "SQLite"),]);
    }

    #[test]
    fn a_choice_that_goes_on_in_the_next_line_is_one() {
        let screen = "\
────────────────────────────────────────────────
 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and always allow access to
      /tmp/mph-ht/work from this project
   3. Yes, and switch to auto mode · auto
      mode handles these prompts for you
   4. No
";
        let question = asked(screen).unwrap();
        assert_eq!(
            keys(&question)[1..3],
            [
                (
                    "2",
                    "Yes, and always allow access to /tmp/mph-ht/work from this project"
                ),
                (
                    "3",
                    "Yes, and switch to auto mode · auto mode handles these prompts for you"
                ),
            ]
        );
        let japanese = "──────────────────────────────\n どれ？\n ❯ 1. とても長い答え\n      がここにある\n   2. 短い\n      説明\n";
        assert_eq!(
            keys(&asked(japanese).unwrap()),
            [("1", "とても長い答えがここにある"), ("2", "短い")]
        );
        assert_eq!(
            asked(japanese).unwrap().choices[1].detail.as_deref(),
            Some("説明")
        );
    }

    #[test]
    fn a_yes_no_question_offers_y_and_n() {
        let question = asked("Installing.\nOverwrite config.toml? (y/N) [y/n]\n").unwrap();
        assert_eq!(
            question.text,
            "Installing.\nOverwrite config.toml? (y/N) [y/n]"
        );
        assert_eq!(keys(&question), [("y", "Yes"), ("n", "No")]);
    }

    #[test]
    fn a_screen_without_choices_keeps_its_end() {
        let question = asked("a\nb\n─────\nPress any key\n\n").unwrap();
        assert_eq!(question.text, "Press any key");
        assert!(question.choices.is_empty());
        assert_eq!(asked(" \n\n"), None);
    }

    #[test]
    fn a_numbered_list_in_the_conversation_is_no_choice() {
        // Far above the end, and not counted from 1.
        let screen = "Steps:\n2. build\n3. test\n\n\n\n\n\n❯ ";
        assert!(asked(screen).unwrap().choices.is_empty());
    }

    #[test]
    fn the_same_question_is_seen_the_same_and_a_changed_one_not() {
        let asks = |command: &str| {
            asked(&format!("Run this?\n  {command}\n❯ 1. Yes\n  2. No\n"))
                .unwrap()
                .seen
        };
        assert_eq!(asks("ls"), asks("ls"));
        assert_ne!(asks("ls"), asks("rm -rf /"));
        // Where the cursor is says nothing of which question it is.
        let moved = asked("Run this?\n  ls\n  1. Yes\n❯ 2. No\n").unwrap().seen;
        assert_eq!(moved, asks("ls"));
    }

    #[test]
    fn escape_sequences_do_not_hide_the_choices() {
        let screen = "Allow?\n\u{1b}[32m\u{1b}[1m❯ 1\u{1b}[0m. Yes\n  2. No\n";
        let question = asked(screen).unwrap();
        assert_eq!(question.text, "Allow?");
        assert_eq!(keys(&question), [("1", "Yes"), ("2", "No")]);
    }

    #[test]
    fn ten_choices_with_blank_lines_and_descriptions_are_read() {
        let mut screen = String::from("Pick one.\n");
        for n in 1..=10 {
            screen.push_str(&format!("\n{n}. Choice {n}\n   more about {n}\n"));
        }
        let question = asked(&screen).unwrap();
        assert_eq!(question.text, "Pick one.");
        let numbers: Vec<_> = keys(&question).into_iter().map(|(key, _)| key).collect();
        assert_eq!(numbers, ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"]);
    }
}
