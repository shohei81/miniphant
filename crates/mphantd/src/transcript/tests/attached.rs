//! Messages with files as each harness wrote them down on 2026-12-26, with
//! the pictures' bytes cut.

use serde_json::json;

use super::opencode::{insert, opencode_db};
use super::*;

const A: &str = "/tmp/hub/uploads/aaaa000011112222.png";
const B: &str = "/tmp/hub/uploads/bbbb000011112222.png";
const C: &str = "/tmp/hub/uploads/cccc000011112222.txt";

/// The text of the user's messages, and the paths of their files.
fn sent(messages: &[ChatMessage]) -> Vec<(&str, Vec<&str>)> {
    let users = messages.iter().filter(|m| m.role == Role::User);
    users
        .map(|m| {
            let paths = m.files.iter().map(|file| file.path.as_str());
            (m.text.as_str(), paths.collect())
        })
        .collect()
}

#[test]
fn claude_says_beside_the_prompt_where_its_pictures_were() {
    let picture =
        r#"{"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBORw0K"}}"#;
    let source = |path: &str| format!(r#"{{"type":"text","text":"[Image: source: {path}]"}}"#);
    let entry = |uuid: &str, content: String, meta: bool| {
        format!(
            r#"{{"type":"user","uuid":"{uuid}","isMeta":{meta},"timestamp":"2026-12-26T05:59:12Z","message":{{"role":"user","content":[{content}]}}}}"#
        )
    };
    let text = |text: &str| json!({ "type": "text", "text": text }).to_string();
    let lines = [
        entry(
            "u1",
            format!("{},{picture}", text("[Image #1] What is this?")),
            false,
        ),
        entry("m1", source(A), true),
        entry(
            "u2",
            format!(
                "{},{picture},{picture}",
                text(&format!("[Image #2] [Image #3] {C}\nCompare"))
            ),
            false,
        ),
        entry("m2", format!("{},{}", source(A), source(B)), true),
        entry("u3", format!("{},{picture}", text("[Image #4]")), false),
        entry("m3", source(A), true),
        entry("m4", text("A note of Claude Code's own"), true),
    ];
    let messages = read_all(Format::Claude, &lines.join("\n"));
    assert_eq!(
        sent(&messages),
        [
            ("What is this?", vec![A]),
            ("Compare", vec![A, B, C]),
            ("", vec![A])
        ]
    );
    assert!(messages[1].files[0].picture && !messages[1].files[2].picture);
}

#[test]
fn codex_and_omp_say_it_with_the_prompt() {
    let codex = |content: Value| {
        json!({ "timestamp": "2026-12-26T05:59:13Z", "type": "event_msg", "payload": {
            "type": "item_completed",
            "item": { "type": "UserMessage", "id": content.to_string(), "content": content },
        }})
        .to_string()
    };
    let copy = "/var/folders/x/T/codex-clipboard-9zqj6K.png";
    let lines = [
        codex(json!([{ "type": "text", "text": format!("{A}\nWhat is this?") }])),
        codex(json!([
            { "type": "local_image", "path": copy },
            { "type": "text", "text": "[Image #1]" },
        ])),
    ];
    let messages = read_all(Format::Codex, &lines.join("\n"));
    assert_eq!(
        sent(&messages),
        [("What is this?", vec![A]), ("", vec![copy])]
    );
    assert_eq!(messages[1].files[0].name, "Image.png");

    let omp = |id: &str, parent: Value, message: Value| {
        json!({ "type": "message", "id": id, "parentId": parent,
                "timestamp": "2026-12-26T05:59:13Z", "message": message })
        .to_string()
    };
    let words = format!("{A}\n{B}\nCompare");
    let lines = [
        omp(
            "1",
            Value::Null,
            json!({ "role": "user", "content": [{ "type": "text", "text": words }],
            "richText": [words] }),
        ),
        omp(
            "2",
            json!("1"),
            json!({ "role": "user",
            "content": [{ "type": "text", "text": " " }, { "type": "image", "data": "UklG" }],
            "richText": [{ "type": "image", "n": 1, "link": A }, " "] }),
        ),
    ];
    let messages = read_all(Format::Omp, &lines.join("\n"));
    assert_eq!(sent(&messages), [("Compare", vec![A, B]), ("", vec![A])]);
}

#[test]
fn opencode_keeps_a_picture_as_a_part_of_its_own_and_is_read_twice() {
    let dir = scratch("attached");
    let path = dir.join("opencode.db");
    let (db, _) = opencode_db(&path);
    let row = |id: &str, data: Value| {
        json!({ "id": id, "message_id": "msg", "session_id": "ses", "time_created": 5000,
                "time_updated": 5000, "data": data })
    };
    insert(&db, "message", &row("msg", json!({ "role": "user" })));
    let text = json!({ "type": "text", "text": "[Image 1] " });
    insert(&db, "part", &row("prt1", text));
    let picture = json!({ "type": "file", "mime": "image/png", "filename": "a.png",
        "url": "data:image/png;base64,iVBORw0K", "source": { "type": "file", "path": A } });
    insert(&db, "part", &row("prt2", picture));
    let mut transcript = Transcript::default();
    let mut follow = Follow::new(Source::Opencode {
        db: path.clone(),
        session: "ses".into(),
    });
    follow.read(&mut transcript).unwrap();
    let last = transcript.last(1);
    assert_eq!(sent(&last), [("", vec![A])]);
    // Both rows were touched, and say the same.
    db.execute("UPDATE part SET time_updated = time_updated + 1", [])
        .unwrap();
    follow.read(&mut transcript).unwrap();
    assert_eq!(transcript.last(1), last);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn grok_lists_the_copies_it_made_of_the_pictures() {
    let copy = "/home/me/.grok/projects/x/assets/image-eb5b2189-600a-47f9-ad6f-c6bde9576315.png";
    let listed = format!(
        "<image_files>\nThe following images were provided by the user and saved to disk for future use:\n1. {copy}\n\nThese files can be read with tools.\n</image_files>"
    );
    let message = json!({ "role": "user", "content": [
        { "type": "image", "image": {}, "mimeType": "image/png" },
        { "type": "text", "text": listed },
        { "type": "text", "text": "<user_query>\n[Image #1] \n</user_query>" },
    ]});
    let mut events = Vec::new();
    super::super::grok::message_events("k", 1, &message, &mut events);
    let mut transcript = Transcript::default();
    for event in events {
        transcript.apply(event);
    }
    let messages = transcript.last(1);
    assert_eq!(sent(&messages), [("", vec![copy])]);
    assert_eq!(messages[0].files[0].name, "Image.png");
}
