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
//! A dialog with several questions is answered one after another: each step
//! reads as a question of its own, and so does each tick in a list of which
//! several can be picked, and the sending at the end.

use mphant_protocol::{Choice, ChoiceKind, Question, QuestionKind};
use sha2::{Digest, Sha256};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::typing::{Field, Look};

/// How many lines of a question's text are kept where nothing tells where
/// it begins, the nearest the choices.
const MAX_TEXT_LINES: usize = 12;

/// How far below the last choice hint lines may run.
const MAX_FOOTER_LINES: usize = 4;

/// Reads what the harness `agent` asks. `None` when the screen shows nothing
/// at all; a question whose choices cannot be made out has none.
pub(crate) fn read(agent: &str, look: &Look, field: &Field) -> Option<Question> {
    let dialog = field.area.filter(|area| area.dialog);
    let mut question = match dialog {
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
                _ => anything(rows),
            }
        }
        None => anything(&look.rows),
    };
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
    question.seen = fingerprint(&question);
    Some(question)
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
    let start = start.map_or(0, |at| at + 1);
    let kept = tidy(&lines[start.max(top.saturating_sub(MAX_TEXT_LINES))..top]);
    if choices.iter().any(|choice| ticked(&choice.label).is_some()) {
        // How to send them is not known.
        choices.clear();
    }
    choices.retain(|choice| !choice.writes);
    let mut question = asks(kept, choices);
    approve(&mut question);
    question
}

/// `Ask · Database`, or `Ask  Database ✔   Region   Submit` over several
/// questions; else what it wants to do, words about it, the command or
/// change between two dashed lines, and the question.
fn claude(look: &Look, rows: &[String]) -> Question {
    let lines: Vec<&str> = rows[1..].iter().map(String::as_str).collect();
    let List {
        top, choices, mark, ..
    } = List::of(&lines, widest(rows));
    let above = &lines[..top];
    let first = above.iter().position(|line| !line.trim().is_empty());
    let Some(first) = first else {
        return asks(String::new(), choices);
    };
    let head = above[first].trim();
    if let Some(title) = head.strip_prefix("Ask") {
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
        return question;
    }
    let mut fences = (first..top).filter(|&row| above[row].starts_with('╌'));
    let mut question = match (fences.next(), fences.next()) {
        (Some(begin), Some(end)) => {
            let mut text: Vec<&str> = above[first + 1..begin].to_vec();
            text.extend(&above[end + 1..]);
            let mut question = asks(tidy(&text), choices);
            question.code = Some(tidy(&above[begin + 1..end]));
            question.title = Some(head.to_owned());
            question
        }
        _ => asks(tidy(above), choices),
    };
    approve(&mut question);
    question
}

/// `Would you like to run the following command?`, words about it, and
/// `$ command` with what goes on of it below.
fn codex(rows: &[String]) -> Question {
    let lines: Vec<&str> = rows.iter().map(String::as_str).collect();
    let List { top, choices, .. } = List::of(&lines, widest(rows));
    let above = &lines[..top];
    let command = above
        .iter()
        .position(|line| line.trim_start().starts_with("$ "));
    let mut question = asks(tidy(&above[..command.unwrap_or(top)]), choices);
    question.code = command.map(|at| command_of(&above[at..]));
    approve(&mut question);
    question
}

/// `$ command`, of which the rows below are the rest.
fn command_of(rows: &[&str]) -> String {
    let command = tidy(rows);
    command.strip_prefix("$ ").unwrap_or(&command).to_owned()
}

/// A box with a title: `Allow tool: bash` over `Command: rm`, or `Ask` over
/// the questions, those that are not up yet or answered in two rows each.
fn omp(rows: &[String]) -> Question {
    let end = rows
        .iter()
        .skip(1)
        .position(|row| row.starts_with(['╰', '├']));
    let rows = &rows[..end.map_or(rows.len(), |end| end + 1)];
    let title = rows[0].trim_matches(['╭', '─', '╮', ' ']);
    let lines: Vec<&str> = rows[1..].iter().map(|row| unframed(row)).collect();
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
        let about = tidy(&lines[..top]);
        let about = about.strip_prefix("Command: ").unwrap_or(&about);
        let mut question = asks(String::new(), choices);
        question.title = Some(title.to_owned());
        question.code = Some(about.to_owned()).filter(|about| !about.is_empty());
        approve(&mut question);
        return question;
    }
    if choices.is_empty() {
        let sends = lines.iter().position(|line| line.trim() == "❯ Submit");
        let above = &lines[..sends.unwrap_or(lines.len())];
        let choices = sends.map(|_| step("Submit", &["enter"]));
        return asks(answered(above), choices.into_iter().collect());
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
    question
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
/// are several, and at the end `Review`.
fn opencode(look: &Look, rows: &[String]) -> Question {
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
        return asks(String::new(), choices);
    };
    let head = above[first].trim();
    if let Some(title) = head.strip_prefix("△ ") {
        let what = (first + 1..top).find(|&row| !lines[row].trim().is_empty());
        let after = what.map_or(top, |what| what + 1);
        let what = what.map_or("", |what| lines[what].trim());
        let sign = |c: char| !c.is_alphanumeric();
        let rest = tidy(&above[after..]);
        let edits = what.trim_start_matches(sign).starts_with("Edit ");
        let mut question = asks(what.trim_start_matches(sign).to_owned(), choices);
        question.title = Some(title.to_owned());
        if rest.starts_with("$ ") || edits && !rest.is_empty() {
            question.code = Some(command_of(&above[after..]));
        } else if !rest.is_empty() {
            question.text = format!("{}\n{rest}", question.text);
        }
        approve(&mut question);
        return question;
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
        return question;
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
    question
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
/// `┆ gone` where it goes on, with a dot for the blank it was cut at; or a
/// question.
fn grok(rows: &[String]) -> Question {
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
        } else if !row.starts_with("←/→ ") {
            text.push(row.strip_prefix("›  ").unwrap_or(line.trim_start()));
        }
    }
    let mut question = asks(tidy(&text), choices);
    if !code.is_empty() {
        question.code = Some(code);
        approve(&mut question);
        return question;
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
    question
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
    has("cancel") && (has("select") || has("submit"))
}

/// What is asked, and below it a list with an arrow at one of its rows, or a
/// line to write in.
fn pi(rows: &[String]) -> Question {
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
        return asks(above(to), choice.into_iter().collect());
    }
    let marked = |line: &&str| line.starts_with(" → ");
    let Some(at) = lines.iter().rposition(marked) else {
        return asks(above(lines.len()), Vec::new());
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
    question
}

/// A title and a rule below it: `Command`, `Pending edit` or `Question`, then
/// what it is about, the choices, the keys that work there, and the last row of
/// the screen. What it asks before it starts has neither title nor rule.
fn agy(rows: &[String]) -> Question {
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
        return asks(rest[0].trim().to_owned(), Vec::new());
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
        return question;
    }
    // The command is indented, and a change stands between the file and a hint.
    let quoted = |line: &&str| line.starts_with("   ");
    let edits = title == Some("Pending edit");
    let hint = above
        .iter()
        .position(|line| line.contains(" to auto-approve "));
    let code = match (above.iter().position(quoted), hint) {
        (_, Some(hint)) if edits => {
            let file = above[..hint]
                .iter()
                .position(|line| !line.trim().is_empty());
            file.map(|file| (file + 1, hint))
        }
        (Some(from), _) if title.is_none_or(|title| title == "Command") => {
            let to = above[from..].iter().position(|line| !quoted(line));
            Some((from, to.map_or(top, |len| from + len)))
        }
        _ => None,
    };
    if let Some((from, to)) = code {
        let after = if edits { to + 1 } else { to };
        question.code = Some(tidy(&above[from..to]));
        // What stands above a command only says that it asks.
        let file = if edits { from } else { 0 };
        let text = [&above[..file], &above[after..]].concat();
        question.text = tidy(&text);
    }
    question.title = title.map(str::to_owned);
    approve(&mut question);
    question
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
    let last = lines
        .iter()
        .rposition(|l| line_choices(l).is_some())
        .filter(|&at| lines.len() - 1 - at <= MAX_FOOTER_LINES)?;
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

/// Adds to the `choice` in `row` what the lines below it say of it, those
/// that are indented by more than `column`: the rest of its label where that
/// did not fit, else what it means.
fn explain(choice: &mut Choice, lines: &[&str], row: usize, column: usize, widest: usize) {
    // What agents leave blank at the right, at most.
    const MARGIN: usize = 8;
    let wide = |c: Option<char>| c.is_some_and(|c| c.width() == Some(2));
    let deep = |line: &&&str| !line.trim().is_empty() && indent(line) > column;
    let full = lines[row].width();
    for (at, line) in lines[row + 1..].iter().take_while(deep).enumerate() {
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
    let last = lines
        .iter()
        .rposition(|line| button(line).is_some())
        .filter(|&at| lines.len() - 1 - at <= MAX_FOOTER_LINES)?;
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

/// Stands for a question as shown, the same for the same text and choices.
/// The keys count: in a list picked from with arrows they change with its
/// mark, and the old ones would pick another answer.
fn fingerprint(question: &Question) -> String {
    let mut hash = Sha256::new();
    let mut part = |text: &str| {
        hash.update(text.as_bytes());
        hash.update([0]);
    };
    part(question.title.as_deref().unwrap_or_default());
    part(&question.text);
    part(question.code.as_deref().unwrap_or_default());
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

    /// A question as a line each: kind, title, text, code, then the choices
    /// as `kind label | detail: keys`.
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
        for choice in &question.choices {
            let detail = choice.detail.iter().map(|detail| format!(" | {detail}"));
            let detail: String = detail.collect();
            let writes = if choice.writes { " + words" } else { "" };
            let (kind, label, keys) = (choice.kind, &choice.label, choice.keys.join(" "));
            told.push(format!("{kind:?} {label}{detail}: {keys}{writes}"));
        }
        told
    }

    fn recorded(name: &str) -> Question {
        let look = screens::one(name);
        let agent = screens::agent(name);
        let field = typing::read(agent, &look, screens::vim(name));
        read(agent, &look, &field).unwrap()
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
            read("pi", look, &field).unwrap()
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
            told(&read("agy", look, &field).unwrap())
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
        // The title has no room.
        reads(
            "agy-low-permission",
            &[
                "Approval",
                "text Run this command?",
                "code touch made.txt",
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
        let told = told(&read("agy", &look, &field).unwrap());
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
            let told = told(&read("opencode", &look, &field).unwrap());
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
        read("gemini", &look, &Field::default())
    }

    fn keys(question: &Question) -> Vec<(&str, &str)> {
        question
            .choices
            .iter()
            .map(|c| (c.keys[0].as_str(), c.label.as_str()))
            .collect()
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
