//! `@session:3` in what is sent to an agent: it gets a file about that session.

use std::fs;
use std::path::Path;
use std::process::Command as Program;
use std::time::Duration;

use mphant_protocol::{ChatMessage, Command, NewSession, Role, ServerMessage, Viewport};
use tokio::time::{sleep, timeout};

use crate::common::{Home, Hub, WAIT};
use crate::sessions::{Device, prompt};

fn git(dir: &Path, args: &[&str]) {
    let mut git = Program::new("git");
    git.args(["-c", "user.name=t", "-c", "user.email=t@t"]);
    assert!(git.current_dir(dir).args(args).status().unwrap().success());
}

/// Claude Code with room for a long line, and a first message.
async fn open(device: &mut Device, folder: &Path, text: &str) -> String {
    let open = Command::NewSession(NewSession {
        cwd: folder.to_str().unwrap().into(),
        harness: Some("claude".into()),
        text: Some(text.into()),
        viewport: Some(Viewport {
            cols: 400,
            rows: 24,
            dark: true,
        }),
        ..NewSession::default()
    });
    match device.ask(open).await {
        ServerMessage::SessionOpened {
            session,
            unsent: None,
            ..
        } => session,
        answer => panic!("{answer:?}"),
    }
}

/// What agents were told that has all of `words` in it.
async fn told(home: &Home, words: &[&str]) -> String {
    let projects = home.user().join(".claude/projects");
    let there = async {
        loop {
            let folders = fs::read_dir(&projects).into_iter().flatten().flatten();
            let files = folders.flat_map(|folder| fs::read_dir(folder.path()).unwrap().flatten());
            let texts: Vec<_> = files
                .filter_map(|file| fs::read_to_string(file.path()).ok())
                .collect();
            let mut lines = texts.iter().flat_map(|text| text.lines());
            let line = lines.find(|line| {
                line.contains("\"user\"") && words.iter().all(|word| line.contains(word))
            });
            if let Some(line) = line {
                let entry: serde_json::Value = serde_json::from_str(line).unwrap();
                return entry["message"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .into();
            }
            sleep(Duration::from_millis(50)).await;
        }
    };
    let told = timeout(WAIT, there).await;
    told.unwrap_or_else(|_| panic!("no agent was told {words:?}"))
}

async fn history(device: &mut Device, session: &str) -> Vec<ChatMessage> {
    let session = session.to_owned();
    let ask = Command::SessionChat { session, limit: 10 };
    match device.ask(ask).await {
        ServerMessage::SessionHistory { messages, .. } => messages,
        answer => panic!("{answer:?}"),
    }
}

/// What the user or the agent said, once that is so many messages, and with how
/// many files.
async fn said(
    device: &mut Device,
    session: &str,
    role: Role,
    messages: usize,
) -> Vec<(String, usize)> {
    let there = async {
        loop {
            let all = history(device, session).await.into_iter();
            let said: Vec<_> = all
                .filter(|message| message.role == role)
                .map(|message| (message.text, message.files.len()))
                .collect();
            if said.len() == messages {
                return said;
            }
            sleep(Duration::from_millis(50)).await;
        }
    };
    let said = timeout(WAIT, there).await;
    said.unwrap_or_else(|_| panic!("{role:?} did not say {messages} messages"))
}

#[tokio::test]
async fn an_agent_gets_what_another_session_changed_and_said() {
    let home = Home::new("mention");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let project = home.project().canonicalize().unwrap();
    fs::write(project.join("a.txt"), "one\n").unwrap();
    git(&project, &["init", "-q", "-b", "main"]);
    git(&project, &["add", "."]);
    git(&project, &["commit", "-q", "-m", "begin"]);
    fs::write(project.join("a.txt"), "two\n").unwrap();
    fs::write(project.join("new.md"), "```\n").unwrap();

    let first = open(&mut laptop, &project, "write a poem").await;
    said(&mut laptop, &first, Role::Agent, 1).await;
    laptop
        .until("the branch", |d| {
            let session = d.session(&first);
            session.is_some_and(|session| session.branch.is_some())
        })
        .await;
    // In the first message of a new one, and in a prompt.
    let named = format!("Read @session:{first}, `@session:{first}` and @session:99");
    let second = open(&mut laptop, &project, &named).await;
    let text = told(&home, &["Read "]).await;
    let (path, rest) = text
        .strip_prefix("Read ")
        .and_then(|text| text.split_once(','))
        .unwrap();
    assert_eq!(rest, format!(" `@session:{first}` and @session:99"));
    let file = fs::read_to_string(path).unwrap();
    assert!(file.starts_with(&format!("# Session {first}: ")), "{file}");
    let order = [
        "- Agent: Claude Code\n",
        "- Branch: main\n",
        "\n````diff\n",
        "\n-one\n+two\n",
        "\n+```\n",
        "\n````\n",
        "# A conversation with Claude Code\n",
        "\nwrite a poem\n",
        "\nyou said write a poem\n",
    ];
    let mut from = 0;
    for part in order {
        let at = file[from..].find(part);
        from += at.unwrap_or_else(|| panic!("no {part:?} after {from} in {file}"));
    }

    // Not itself; the same one twice is one file.
    let line = format!("/review @session:{first} @session:{first} @session:{second}");
    laptop.done(prompt(&second, &line)).await;
    let text = told(&home, &["/review "]).await;
    let words: Vec<_> = text.split(' ').collect();
    assert_eq!(words[1], words[2]);
    assert!(Path::new(words[1]).is_file());
    assert_ne!(words[1], path, "as it is now");
    assert_eq!(words[3], format!("@session:{second}"));

    // The user reads what they wrote.
    let wrote = said(&mut laptop, &second, Role::User, 2).await;
    assert_eq!(wrote, [(named, 0), (line, 0)]);
}

#[tokio::test]
async fn a_shell_can_be_named_and_gets_its_line_as_it_is() {
    let home = Home::new("mention-shell");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let shell = laptop.open(&home.project(), None).await;
    let other = laptop.open(&home.project(), None).await;
    laptop.attach(&shell, None).await;
    let line = format!("echo as-it-is @session:{other}");
    laptop.done(prompt(&shell, &line)).await;
    laptop.row(&format!("as-it-is @session:{other}")).await;

    open(
        &mut laptop,
        &home.project(),
        &format!("Read @session:{shell}"),
    )
    .await;
    let text = told(&home, &["Read /"]).await;
    let file = fs::read_to_string(text.strip_prefix("Read ").unwrap()).unwrap();
    for part in [
        "- Agent: none, a shell\n",
        "Its folder is in no git repository.\n",
        "There is no conversation in this session.\n",
    ] {
        assert!(file.contains(part), "no {part:?} in {file}");
    }
}
