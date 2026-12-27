//! A conversation as a text that another agent goes on from.

use std::fmt::Write;
use std::time::{Duration, UNIX_EPOCH};

use anyhow::Result;
use jiff::ZonedDateTime;
use mphant_protocol::{ChatMessage, MAX_WRITTEN_BYTES, Role, Step, StepKind};

use super::find::locate;
use super::messages::Transcript;
use super::reader::{Follow, Read};
use super::{Reference, Roots};

/// Reads the whole conversation and writes it down, with the agent called
/// `title`. None when there is none yet. Blocks.
pub(crate) fn markdown(
    reference: &Reference,
    roots: &Roots,
    title: &str,
) -> Result<Option<String>> {
    let cwd = reference.cwd.as_deref();
    let source = reference
        .session
        .as_ref()
        .and_then(|session| locate(roots, session, cwd));
    let Some(source) = source else {
        return Ok(None);
    };
    let mut follow = Follow::new(source);
    let mut transcript = Transcript::whole(cwd);
    loop {
        if follow.read(&mut transcript)? == Read::Again {
            follow = follow.again();
            transcript = Transcript::whole(cwd);
        } else if !follow.is_behind() {
            break;
        }
    }
    let messages = transcript.last(usize::MAX);
    let said = |message: &ChatMessage| matches!(message.role, Role::User | Role::Agent);
    if !messages.iter().any(said) {
        return Ok(None);
    }
    Ok(Some(write(&messages, title, cwd, MAX_WRITTEN_BYTES)))
}

/// What one or several messages are in the text, and who says it.
struct Block {
    user: bool,
    /// A line of a list, which has no blank line before the next.
    step: bool,
    text: String,
}

fn write(messages: &[ChatMessage], title: &str, cwd: Option<&str>, most: usize) -> String {
    let mut head = format!("# A conversation with {title}\n\n");
    if let Some(cwd) = cwd {
        let _ = writeln!(head, "- Folder: {cwd}");
    }
    let began = messages.first().map_or(0, |message| message.at);
    let ended = messages.last().map_or(0, |message| message.at);
    let _ = writeln!(head, "- Date: {} to {}", date(began), date(ended));
    head.push_str(
        "\nWhat was said is here in full, and what the agent did as a line for each step, without what came of it.\n",
    );
    let blocks = blocks(messages);
    let headings = [format!("\n## {title}\n"), "\n## User\n".to_owned()];
    let heading = |block: &Block| headings[usize::from(block.user)].as_str();
    // As if each had a heading of its own, which is never too little.
    let size = |block: &Block| block.text.len() + heading(block).len() + 2;

    let mut text = head;
    if text.len() + blocks.iter().map(size).sum::<usize>() <= most {
        put(&mut text, &blocks, heading);
        return text;
    }
    const LEFT_OUT: &str =
        "\n---\n\n*A part of the conversation is left out here, as it is too long.*\n\n---\n";
    let first = blocks.iter().position(|block| block.user);
    if let Some(first) = first {
        let block = &blocks[first];
        let begun = Block {
            text: start(&block.text, most / 2).to_owned(),
            ..*block
        };
        put(&mut text, &[begun], heading);
    }
    text.push_str(LEFT_OUT);
    let mut room = most.saturating_sub(text.len());
    let rest = &blocks[first.map_or(0, |first| first + 1)..];
    let mut from = rest.len();
    while from > 0 && size(&rest[from - 1]) <= room {
        from -= 1;
        room -= size(&rest[from]);
    }
    if from == rest.len()
        && let Some(last) = rest.last()
    {
        // Not even the last one has room: its end.
        let room = room.saturating_sub(heading(last).len() + 2);
        let end = Block {
            text: end(&last.text, room).to_owned(),
            ..*last
        };
        put(&mut text, &[end], heading);
    }
    put(&mut text, &rest[from..], heading);
    text
}

fn put<'a>(text: &mut String, blocks: &[Block], heading: impl Fn(&Block) -> &'a str) {
    let mut before: Option<&Block> = None;
    for block in blocks {
        if before.is_none_or(|before| before.user != block.user) {
            text.push_str(heading(block));
            text.push('\n');
        } else if !(block.step && before.is_some_and(|before| before.step)) {
            text.push('\n');
        }
        text.push_str(&block.text);
        text.push('\n');
        before = Some(block);
    }
}

/// The begin of `text`, at most `most` bytes.
fn start(text: &str, most: usize) -> &str {
    &text[..text.floor_char_boundary(most)]
}

fn end(text: &str, most: usize) -> &str {
    &text[text.ceil_char_boundary(text.len().saturating_sub(most))..]
}

fn date(at: i64) -> String {
    let at = UNIX_EPOCH + Duration::from_secs(at.unsigned_abs());
    ZonedDateTime::try_from(at)
        .map(|at| at.strftime("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn blocks(messages: &[ChatMessage]) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    // Steps that are the same again are one line.
    let mut times = 1;
    let mut last = String::new();
    for message in messages {
        let step = !matches!(message.role, Role::User | Role::Agent);
        let text = match message.role {
            Role::User | Role::Agent => said(message),
            Role::Action => match &message.step {
                Some(step) => line(step, message.failed),
                None => format!("- {}", message.text),
            },
            Role::Stopped => "- Stopped by the user".to_owned(),
            Role::Problem => format!("- Error: {}", message.text.replace('\n', " ")),
        };
        if text.is_empty() {
            continue;
        }
        if step && text == last {
            times += 1;
            let block = blocks.last_mut().expect("the same came before");
            block.text = format!("{text} (×{times})");
            continue;
        }
        times = 1;
        last = if step { text.clone() } else { String::new() };
        blocks.push(Block {
            user: message.role == Role::User,
            step,
            text,
        });
    }
    blocks
}

fn said(message: &ChatMessage) -> String {
    let mut text = message.text.trim().to_owned();
    for file in &message.files {
        if !text.is_empty() {
            text.push('\n');
        }
        let _ = write!(text, "- File: {}", file.path);
    }
    text
}

/// `- Edit src/lib.rs +7 −4`
fn line(step: &Step, failed: bool) -> String {
    let kind = match step.kind {
        StepKind::Run => "Run",
        StepKind::Read => "Read",
        StepKind::Edit => "Edit",
        StepKind::Search => "Search",
        StepKind::Web => "Web",
        StepKind::Agent => "Agent",
        StepKind::Plan => "Plan",
        StepKind::Ask => "Ask",
        StepKind::Compact => "Compact",
        StepKind::Tool => &step.title,
    };
    let mut line = format!("- {kind}");
    if let Some(target) = &step.target {
        let _ = write!(line, " {target}");
    }
    if let (Some(added), Some(removed)) = (step.added, step.removed) {
        let _ = write!(line, " +{added} −{removed}");
    }
    if failed {
        line.push_str(" (failed)");
    }
    line
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::find::reference;
    use super::super::tests::{fixture, scratch};
    use super::*;

    fn message(role: Role, text: &str) -> ChatMessage {
        ChatMessage {
            seq: 0,
            at: 1_798_000_000,
            role,
            text: text.to_owned(),
            done: true,
            failed: false,
            step: None,
            files: Vec::new(),
        }
    }

    fn step(kind: StepKind, target: &str, failed: bool) -> ChatMessage {
        let edits = kind == StepKind::Edit && !failed;
        ChatMessage {
            failed,
            step: Some(Step {
                kind,
                title: "tool".to_owned(),
                target: Some(target.to_owned()),
                added: edits.then_some(7),
                removed: edits.then_some(4),
                took_ms: Some(9),
                subagents: Vec::new(),
            }),
            ..message(Role::Action, "tool: something")
        }
    }

    #[test]
    fn who_said_what_stands_in_order_and_each_step_in_a_line() {
        let messages = [
            message(Role::User, "Fix it"),
            message(Role::Agent, "I look."),
            step(StepKind::Run, "cargo test", true),
            step(StepKind::Run, "cargo test", true),
            step(StepKind::Edit, "src/lib.rs", false),
            message(Role::Agent, "Fixed.\n\nAll of it."),
            message(Role::User, "Thanks"),
            message(Role::Stopped, "Stopped."),
        ];
        let text = write(&messages, "Codex", Some("/work"), MAX_WRITTEN_BYTES);
        let (head, body) = text.split_once("\n## ").unwrap();
        assert!(head.starts_with("# A conversation with Codex\n\n- Folder: /work\n- Date: 20"));
        assert_eq!(
            body,
            "User\n\nFix it\n\n## Codex\n\nI look.\n\n- Run cargo test (failed) (×2)\n\
             - Edit src/lib.rs +7 −4\n\nFixed.\n\nAll of it.\n\n## User\n\nThanks\n\n\
             ## Codex\n\n- Stopped by the user\n"
        );
    }

    #[test]
    fn of_a_long_one_the_first_message_and_the_end_stay() {
        let mut messages = vec![message(Role::User, "The first of all")];
        for n in 0..200 {
            messages.push(message(
                Role::Agent,
                &format!("answer {n} é {}", "x".repeat(50)),
            ));
            messages.push(message(Role::User, &format!("question {n}")));
        }
        let text = write(&messages, "omp", None, 4000);
        assert!(text.len() <= 4000 && text.len() > 3500, "{}", text.len());
        let (begin, rest) = text.split_once("left out").unwrap();
        assert!(begin.contains("## User\n\nThe first of all\n"));
        assert!(!begin.contains("answer 0 ") && !rest.contains("answer 100 "));
        assert!(rest.contains("\n## ") && rest.ends_with("question 199\n"));

        // One message alone may be too long, the first and the last.
        let long = "é".repeat(9000);
        let messages = [
            message(Role::User, &long),
            message(Role::Agent, &format!("{long} end")),
        ];
        let text = write(&messages, "omp", None, 4000);
        assert!(
            text.len() <= 4000 && text.ends_with("é end\n"),
            "{}",
            text.len()
        );
    }

    #[test]
    fn a_transcript_is_written_whole_without_what_tools_said() {
        let home = scratch("markdown");
        let roots = Roots {
            claude: home.join("projects"),
            ..Roots::of(&home)
        };
        let folder = roots.claude.join("-work-proj");
        fs::create_dir_all(&folder).unwrap();
        let of = |id: &str| Reference {
            session: Some(reference("claude", "id", id)),
            cwd: Some("/work/proj".to_owned()),
        };
        // More than is read of one a device follows, and more messages.
        let line = |n: usize| {
            let parent = n
                .checked_sub(1)
                .map_or("null".to_owned(), |n| format!("\"u{n}\""));
            let role = ["user", "assistant"][n % 2];
            let pad = "x".repeat(8000);
            format!(
                r#"{{"type":"{role}","uuid":"u{n}","parentUuid":{parent},"timestamp":"2026-12-25T00:00:00Z","pad":"{pad}","message":{{"role":"{role}","content":[{{"type":"text","text":"message {n}."}}]}}}}"#
            ) + "\n"
        };
        let text: String = (0..1500).map(line).collect();
        fs::write(folder.join("long.jsonl"), text).unwrap();
        let text = markdown(&of("long"), &roots, "Claude Code")
            .unwrap()
            .unwrap();
        assert!(!text.contains("left out"));
        for n in [0, 1, 749, 1499] {
            assert!(text.contains(&format!("\nmessage {n}.\n")), "{n}");
        }

        fs::write(folder.join("one.jsonl"), fixture("claude.jsonl")).unwrap();
        let text = markdown(&of("one"), &roots, "Claude Code")
            .unwrap()
            .unwrap();
        assert!(text.contains("\n- "), "{text}");
        for result in fixture("claude.jsonl").lines() {
            let entry: serde_json::Value = serde_json::from_str(result).unwrap();
            let parts = entry["message"]["content"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            for part in parts.iter().filter(|part| part["type"] == "tool_result") {
                let said = part["content"].as_str().unwrap_or_default();
                assert!(said.len() < 20 || !text.contains(said), "{said}");
            }
        }
        assert_eq!(markdown(&of("none"), &roots, "Claude Code").unwrap(), None);
        fs::remove_dir_all(home).unwrap();
    }
}
