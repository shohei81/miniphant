pub(super) mod agy;
mod attached;
mod claude;
mod codex;
mod find;
mod grok;
mod omp;
mod opencode;
mod past;
mod pending;
mod pi;
mod search;
mod steps;

use std::fs;
use std::path::{Path, PathBuf};

use mphant_protocol::Role;
use serde_json::Value;

use super::messages::{Changes, Spot};
use super::reader::Reader;
use super::*;

pub(super) fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sessions")
        .join(name);
    fs::read_to_string(path).unwrap()
}

impl Read {
    fn changed(self) -> Vec<ChatMessage> {
        match self {
            Read::Changed(messages) => messages,
            other => panic!("expected changes, read {other:?}"),
        }
    }
}

/// For lines that are read from no file.
const NOWHERE: Spot = Spot::Line { at: 0, len: 0 };

/// The lines of fixture `name` up to and including the one with `id`.
fn until(name: &str, id: &str) -> String {
    let text = fixture(name);
    let at = text.find(&format!(r#""id":"{id}""#)).unwrap();
    let end = text[at..].find('\n').unwrap() + at + 1;
    text[..end].to_owned()
}

/// Every message the lines make, in the end.
fn read_all(format: Format, text: &str) -> Vec<ChatMessage> {
    let mut transcript = Transcript::default();
    let mut reader = Reader::new(format);
    let mut events = Vec::new();
    for line in text.lines() {
        reader.parse(line.as_bytes(), &NOWHERE, &mut events);
        for event in events.drain(..) {
            transcript.apply(event);
        }
    }
    transcript.last(KEPT)
}

fn shown(messages: &[ChatMessage]) -> Vec<(Role, String, bool, bool)> {
    messages
        .iter()
        .map(|m| (m.role, m.text.chars().take(48).collect(), m.done, m.failed))
        .collect()
}

fn line(role: Role, text: &str) -> (Role, String, bool, bool) {
    (role, text.to_owned(), true, false)
}

fn texts(messages: &[ChatMessage]) -> Vec<String> {
    messages.iter().map(|m| m.text.clone()).collect()
}

/// A scratch directory of the test's own.
pub(super) fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mphantd-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_compaction_shows_as_a_step_not_as_the_users_words() {
    // Claude Code: `/compact`, its boundary, the summary it puts into
    // the user's turn, Claude Code's note, then the conversation goes on.
    let claude_lines = [
        r#"{"type":"user","uuid":"u1","timestamp":"2026-12-18T10:00:00Z","message":{"role":"user","content":"Fix the parser"}}"#,
        r#"{"type":"assistant","uuid":"a1","timestamp":"2026-12-18T10:00:05Z","message":{"role":"assistant","content":[{"type":"text","text":"Fixed."}]}}"#,
        r#"{"type":"user","uuid":"u2","timestamp":"2026-12-18T10:01:00Z","message":{"role":"user","content":"<command-name>/compact</command-name>\n<command-message>compact</command-message>\n<command-args></command-args>"}}"#,
        r#"{"type":"system","subtype":"compact_boundary","uuid":"b1","timestamp":"2026-12-18T10:01:30Z","content":"Conversation compacted","level":"info","isMeta":false,"compactMetadata":{"trigger":"manual","preTokens":152000}}"#,
        r#"{"type":"user","uuid":"s1","timestamp":"2026-12-18T10:01:30Z","isCompactSummary":true,"isVisibleInTranscriptOnly":true,"message":{"role":"user","content":"This session is being continued from a previous conversation that ran out of context. The conversation is summarized below: the user asked to fix the parser."}}"#,
        r#"{"type":"user","uuid":"u3","timestamp":"2026-12-18T10:01:31Z","message":{"role":"user","content":"<local-command-stdout>Compacted </local-command-stdout>"}}"#,
        r#"{"type":"system","subtype":"compact_boundary","uuid":"b2","timestamp":"2026-12-18T11:00:00Z","compactMetadata":{"trigger":"auto"}}"#,
        r#"{"type":"system","subtype":"turn_duration","uuid":"t1","timestamp":"2026-12-18T11:00:00Z"}"#,
        r#"{"type":"user","uuid":"u4","timestamp":"2026-12-18T11:00:10Z","message":{"role":"user","content":"Now add a test"}}"#,
    ];
    assert_eq!(
        shown(&read_all(Format::Claude, &claude_lines.join("\n"))),
        [
            line(Role::User, "Fix the parser"),
            line(Role::Agent, "Fixed."),
            line(Role::User, "/compact"),
            line(Role::Action, "compact: manual"),
            line(Role::Action, "compact: auto"),
            line(Role::User, "Now add a test"),
        ]
    );

    // Codex: the compaction item, and the `compacted` line with the
    // summary the model goes on from.
    let codex_lines = [
        r#"{"timestamp":"2026-12-18T10:00:00Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"i1","content":[{"type":"text","text":"Fix the parser"}]}}}"#,
        r#"{"timestamp":"2026-12-18T10:01:00Z","type":"compacted","payload":{"message":"Summary: the user asked to fix the parser.","replacement_history":[]}}"#,
        r#"{"timestamp":"2026-12-18T10:01:00Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"ContextCompaction","id":"i2"}}}"#,
        r#"{"timestamp":"2026-12-18T10:01:05Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"i3","content":[{"type":"Text","text":"Done."}]}}}"#,
    ];
    assert_eq!(
        shown(&read_all(Format::Codex, &codex_lines.join("\n"))),
        [
            line(Role::User, "Fix the parser"),
            line(Role::Action, "compact"),
            line(Role::Agent, "Done."),
        ]
    );
}

/// The file as it was while the agent waited for the user, then the rest.
fn waits_then_finishes(name: &str, format: Format, waiting_on: &str) {
    let text = fixture(name);
    let cut = text.find(waiting_on).unwrap();
    let cut = text[cut..].find('\n').unwrap() + cut + 1;
    let dir =
        std::env::temp_dir().join(format!("mphantd-transcript-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, &text[..cut]).unwrap();

    let mut follow = Follow::new(Source::File(format, path.clone()));
    let mut transcript = Transcript::default();
    let before = follow.read(&mut transcript).unwrap().changed();
    let pending = before.last().unwrap();
    assert_eq!(
        (pending.role, pending.done),
        (Role::Action, false),
        "{name}: {pending:?}"
    );

    // Nothing new, nothing changed.
    assert_eq!(follow.read(&mut transcript).unwrap().changed(), []);
    // The rest arrives in two writes, one of them ending mid-line.
    let rest = &text[cut..];
    let half = rest.len() / 2;
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    std::io::Write::write_all(&mut file, &rest.as_bytes()[..half]).unwrap();
    let mut after = follow.read(&mut transcript).unwrap().changed();
    std::io::Write::write_all(&mut file, &rest.as_bytes()[half..]).unwrap();
    after.extend(follow.read(&mut transcript).unwrap().changed());
    let answered = after.iter().find(|m| m.seq == pending.seq).unwrap();
    assert!(answered.done && !answered.failed, "{name}: {answered:?}");
    assert_eq!(transcript.last(KEPT), read_all(format, &text));

    // Cut short: read again from the start.
    fs::write(&path, "").unwrap();
    assert_eq!(follow.read(&mut transcript).unwrap(), Read::Again);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_step_waiting_for_the_user_shows_until_it_is_answered() {
    waits_then_finishes("claude.jsonl", Format::Claude, r#""name":"Write""#);
    waits_then_finishes("codex.jsonl", Format::Codex, r#"sandbox_permissions"#);
    waits_then_finishes("omp.jsonl", Format::Omp, r#""name":"ask""#);
}

#[test]
fn a_rewind_reaches_a_follower_as_cleared_then_the_kept_messages() {
    let home = scratch("rewind-follow");
    let roots = Roots::of(&home);
    let roots = Roots {
        claude: home.join("projects"),
        ..roots
    };
    let id = "f7e4918c-3e76-425c-ac50-a7cb34f47baa";
    let path = roots.claude.join("-work-proj").join(format!("{id}.jsonl"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = fixture("claude-rewind-tools.jsonl");
    let cut = text.find(r#""content":"say nine""#).unwrap();
    let cut = text[..cut].rfind('\n').unwrap() + 1;
    fs::write(&path, &text[..cut]).unwrap();
    let reference = Reference {
        session: Some(AgentSession {
            agent: "claude".into(),
            kind: "id".into(),
            value: id.into(),
        }),
        cwd: Some("/work/proj".into()),
    };
    let follower = Follower::default();
    let mut heard = Vec::new();
    follower.poll(Some(&reference), &roots, |rev, update| {
        heard.push((rev, update))
    });
    // The results of reads made at once branch off by themselves:
    // nothing is taken out.
    assert!(
        heard
            .drain(..)
            .all(|(_, update)| matches!(update, Update::Message(_)))
    );
    let before = follower.history(KEPT).1;
    assert_eq!(
        shown(&before),
        [
            line(Role::User, "say zero"),
            line(Role::Agent, "zero."),
            line(Role::User, "please read both files"),
            line(Role::Agent, "ok."),
            line(Role::Action, "Read: /work/proj/a.txt"),
            line(Role::Action, "Read: /work/proj/b.txt"),
            line(Role::Agent, "read them."),
            line(Role::User, "say eight"),
            line(Role::Agent, "read them."),
        ]
    );

    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    std::io::Write::write_all(&mut file, &text.as_bytes()[cut..]).unwrap();
    follower.poll(Some(&reference), &roots, |rev, update| {
        heard.push((rev, update))
    });
    let (cleared, rest) = heard.split_first().unwrap();
    assert!(matches!(cleared.1, Update::Cleared));
    let after: Vec<ChatMessage> = rest
        .iter()
        .map(|(_, update)| match update {
            Update::Message(message) => message.clone(),
            Update::Cleared => panic!("cleared twice"),
        })
        .collect();
    assert_eq!(texts(&after), ["say zero", "zero.", "say nine", "nine."]);
    // The kept messages keep their numbers; the updates count on.
    assert_eq!(after[..2], before[..2]);
    assert!(heard.windows(2).all(|w| w[0].0 + 1 == w[1].0));
    let (rev, history) = follower.history(KEPT);
    assert_eq!((rev, history), (heard.last().unwrap().0, after));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_transcript_put_in_place_of_the_one_read_is_read_again() {
    let dir = scratch("rotated");
    let path = dir.join("session.jsonl");
    let text = fixture("omp.jsonl");
    fs::write(&path, &text).unwrap();
    let mut follow = Follow::new(Source::File(Format::Omp, path.clone()));
    let mut transcript = Transcript::default();
    assert!(!follow.read(&mut transcript).unwrap().changed().is_empty());
    // A line longer than any kept is skipped, a line cut in half waits
    // for its end.
    let long = format!(
        "{{\"type\":\"message\",\"pad\":\"{}\"}}\n",
        "x".repeat(MAX_LINE)
    );
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    std::io::Write::write_all(&mut file, long.as_bytes()).unwrap();
    std::io::Write::write_all(&mut file, br#"{"type":"mess"#).unwrap();
    for _ in 0..3 {
        assert_eq!(follow.read(&mut transcript).unwrap().changed(), []);
    }
    std::io::Write::write_all(
        &mut file,
        br#"age","id":"z1","message":{"role":"user","content":[{"type":"text","text":"after"}]}}
"#,
    )
    .unwrap();
    assert_eq!(
        texts(&follow.read(&mut transcript).unwrap().changed()),
        ["after"]
    );
    // Another file of the same size or larger in its place.
    let swapped = dir.join("swapped.jsonl");
    fs::write(&swapped, text.repeat(2)).unwrap();
    fs::rename(&swapped, &path).unwrap();
    #[cfg(unix)]
    assert_eq!(follow.read(&mut transcript).unwrap(), Read::Again);
    fs::remove_dir_all(dir).unwrap();
}
