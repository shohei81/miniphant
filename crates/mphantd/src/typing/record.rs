//! Records the screens the rules stand on, from an agent that is installed
//! here, with what the rules make of them now:
//!
//! ```sh
//! RECORD=steps.txt cargo test -p mphantd records_screens -- --ignored --nocapture
//! ```
//!
//! Each line of the file is a step:
//!
//! | | |
//! | --- | --- |
//! | `size 100 30` | columns and rows, before `run` |
//! | `run omp --config box.yml` | what `sh` runs, in the folder of the file |
//! | `resize 200 400` | another size, once it runs |
//! | `type hello` | types it |
//! | `key esc` | presses a key, as the protocol names them |
//! | `until ╰─` | waits until a row holds this |
//! | `wait 300` | waits so many milliseconds, of one that always prints |
//! | `still 300` | waits until nothing was printed for so many milliseconds |
//! | `into /tmp/new` | where `save` writes, other than beside the fixtures there are |
//! | `ansi omp` | writes the whole terminal, colours and all, as `written/omp.ansi` |
//! | `save omp-done a turn is done` | writes the fixture of that name; with `says` in place of `save` also what the agent wrote |
//!
//! `tests/scripted-model.py` answers in place of a model, so that a turn is
//! the same each time and costs nothing.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use mphant_term::{Host, HostEvent, Open, Size, keys};
use tokio::sync::mpsc;
use tokio::time::timeout;

use super::*;
use crate::written;

/// How long a step may take.
const STEP: Duration = Duration::from_secs(20);

struct Terminal {
    host: Host,
    events: mpsc::Receiver<HostEvent>,
    id: u64,
    screen: Screen,
}

impl Terminal {
    /// Takes in what is printed until `done`, which is asked again whenever
    /// something was and at least every 20 ms, with how long that is ago.
    async fn follow(&mut self, step: &str, done: impl Fn(&Screen, Duration) -> bool) {
        let begun = Instant::now();
        let mut printed = begun;
        // Half a drawing shows what no one sees.
        while self.screen.updating() || !done(&self.screen, printed.elapsed()) {
            let rows = self.screen.rows().join("\n");
            assert!(begun.elapsed() < STEP, "`{step}` never came:\n{rows}");
            match timeout(Duration::from_millis(20), self.events.recv()).await {
                Ok(Some(HostEvent::Output { bytes, .. })) => {
                    printed = Instant::now();
                    let answer = self.screen.feed(&bytes).answer;
                    self.host.write(self.id, answer);
                }
                Ok(None | Some(HostEvent::Gone | HostEvent::Exited { .. })) => {
                    panic!("the agent ended during `{step}`:\n{rows}")
                }
                _ => {}
            }
        }
    }

    /// The screen as a fixture, `says` with what was written on it.
    fn fixture(&self, name: &str, about: &str, says: bool) -> String {
        let agent = screens::agent(name);
        let seen = Look::of(agent, &self.screen);
        let field = read(agent, &seen, screens::vim(name));
        // The fixture has the rows as they are.
        let look = Look::at(&self.screen);
        let mut text = format!("# {about}\nreads {}\n", screens::reads(&field));
        let holds = serde_json::to_string(&(&field.model, &field.agent)).unwrap();
        let shape = match look.cursor.shape {
            CursorShape::Default => "default",
            CursorShape::Block => "block",
            CursorShape::Bar => "bar",
            CursorShape::Underline => "underline",
        };
        let hidden = if look.cursor.visible { "" } else { " hidden" };
        let faint = if look.faint { " faint" } else { "" };
        let Cursor { row, col, .. } = look.cursor;
        writeln!(text, "holds {holds}").unwrap();
        writeln!(text, "cursor {row} {col} {shape}{hidden}{faint}").unwrap();
        writeln!(text, "alternate {}", look.alternate).unwrap();
        writeln!(text, "title {}", look.title).unwrap();
        for (name, value) in [("chosen", &look.chosen), ("tab", &look.tab)] {
            if let Some(value) = value {
                writeln!(text, "{name} {value}").unwrap();
            }
        }
        if says {
            let ground = grounds(&self.screen);
            let mut colors: Vec<Color> = Vec::new();
            let mut bands = String::new();
            for row in 0..look.rows.len() {
                if let Some(color) = ground(row) {
                    let known = colors.iter().position(|&c| c == color);
                    let at = known.unwrap_or_else(|| {
                        colors.push(color);
                        colors.len() - 1
                    });
                    write!(bands, " {row}={at}").unwrap();
                }
            }
            let (prompt, rows) = writing(agent, &seen, &field, &ground);
            let (top, bottom) = rows.expect("the agent wrote something");
            let above = self.screen.total() - look.rows.len();
            let lines: Vec<written::Row> = (top..=bottom)
                .map(|row| self.screen.line(above + row))
                .collect();
            let block = written::last(agent, &lines, look.cols, prompt).unwrap();
            let mut kept = written::Kept::default();
            kept.take(block);
            let said = written::markdown(agent, kept.rows(), look.cols);
            writeln!(text, "bands{bands}\nwrites {top}-{bottom}").unwrap();
            writeln!(text, "says {}", serde_json::to_string(&said).unwrap()).unwrap();
        }
        text.push_str("---\n");
        text.push_str(&look.rows.join("\n"));
        text.push('\n');
        text
    }
}

#[tokio::test]
#[ignore = "runs an agent that is installed here; see the top of this file"]
async fn records_screens() {
    let file = std::env::var("RECORD").expect("RECORD names the file with the steps");
    let file = std::fs::canonicalize(file).unwrap();
    let folder = file.parent().unwrap();
    let home = std::env::temp_dir().join(format!("mphantd-record-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let serves = home.clone();
    tokio::spawn(async move { mphant_term::host::serve(&serves).await });
    let (host, mut events) = loop {
        // It is started above, not by the command that is given here.
        if home.join("terminals/host.sock").exists() {
            break Host::connect(&home, &["/usr/bin/false".into()])
                .await
                .unwrap();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    while events.recv().await.unwrap() != HostEvent::Ready {}
    let mut events = Some(events);

    let mut size = Size {
        cols: 100,
        rows: 30,
    };
    let mut into = screens::folder();
    let mut terminal: Option<Terminal> = None;
    for step in std::fs::read_to_string(&file).unwrap().lines() {
        let (what, rest) = step.split_once(' ').unwrap_or((step, ""));
        if what.is_empty() || what.starts_with('#') {
            continue;
        }
        if what == "size" {
            let (cols, rows) = rest.split_once(' ').unwrap();
            size = Size {
                cols: cols.parse().unwrap(),
                rows: rows.parse().unwrap(),
            };
            continue;
        }
        if what == "into" {
            into = rest.into();
            continue;
        }
        if what == "run" {
            let open = Open {
                argv: vec!["/bin/sh".into(), "-c".into(), rest.to_owned()],
                env: Vec::new(),
                cwd: folder.to_owned(),
                size,
                labels: BTreeMap::new(),
                again: None,
            };
            terminal = Some(Terminal {
                id: host.open(open).await.unwrap(),
                host: host.clone(),
                events: events.take().expect("one `run` in a file"),
                screen: Screen::new(size, 3000, true),
            });
            continue;
        }
        let terminal = terminal.as_mut().expect("`run` comes first");
        let modes = terminal.screen.modes();
        match what {
            "type" => host.write(terminal.id, rest.as_bytes().to_vec()),
            "key" => host.write(terminal.id, keys::named(rest, modes).expect("a known key")),
            "resize" => {
                let (cols, rows) = rest.split_once(' ').unwrap();
                let size = Size {
                    cols: cols.parse().unwrap(),
                    rows: rows.parse().unwrap(),
                };
                terminal.screen.resize(size);
                host.resize(terminal.id, size);
            }
            "until" => {
                let shows = |screen: &Screen, _| screen.rows().iter().any(|row| row.contains(rest));
                terminal.follow(step, shows).await;
            }
            "wait" => {
                let begun = Instant::now();
                let pause = Duration::from_millis(rest.parse().unwrap());
                terminal.follow(step, |_, _| begun.elapsed() >= pause).await;
            }
            "still" => {
                let quiet = Duration::from_millis(rest.parse().unwrap());
                terminal.follow(step, |_, since| since >= quiet).await;
            }
            "ansi" => {
                let written = screens::folder().join(format!("../written/{rest}.ansi"));
                std::fs::write(written, terminal.screen.checkpoint(0)).unwrap();
            }
            "save" | "says" => {
                let (name, about) = rest.split_once(' ').unwrap();
                let fixture = terminal.fixture(name, about, what == "says");
                println!("── {name}\n{fixture}");
                std::fs::write(into.join(format!("{name}.txt")), fixture).unwrap();
            }
            _ => panic!("no step `{what}`"),
        }
    }
    if let Some(terminal) = terminal {
        host.close(terminal.id);
    }
    // What is left in it ends with the host.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let _ = std::fs::remove_dir_all(&home);
}
