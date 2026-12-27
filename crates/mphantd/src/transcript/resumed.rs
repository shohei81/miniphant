//! Which of its conversations pi went on with. It says so to nobody, but draws
//! how that one ends, to which the ends of those it kept are compared.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read as _, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::Result;
use mphant_protocol::Role;

use super::find::{newest_first, omp_id, reference};
use super::messages::{Event, Spot};
use super::reader::Reader;
use super::{AgentSession, Format};

/// How much of the end of a transcript is read.
const END: u64 = 64 << 10;

/// The conversation of pi's in `root` of which `rows` show the end, if they
/// show it of one alone. It may have been begun in any folder.
pub(super) fn find(root: &Path, rows: &[String], taken: &HashSet<String>) -> Option<AgentSession> {
    let rows: Vec<String> = rows.iter().map(|row| bare(row)).collect();
    let mut files = newest_first(root);
    let kept: Vec<PathBuf> = files.iter().flat_map(|dir| newest_first(dir)).collect();
    files.extend(kept);
    let mut best: (Vec<usize>, Option<&str>) = (Vec::new(), None);
    for file in &files {
        let Some(id) = omp_id(file).filter(|id| !taken.contains(*id)) else {
            continue;
        };
        let places = places(&rows, &said(file).unwrap_or_default());
        match places.cmp(&best.0) {
            Ordering::Greater => best = (places, Some(id)),
            // Two that look the same here.
            Ordering::Equal => best.1 = None,
            Ordering::Less => {}
        }
    }
    best.1.map(|id| reference("pi", "id", id))
}

/// `text` without what a terminal and Markdown change of it.
fn bare(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// The lines last said in the transcript `file`, by the user and the agent.
fn said(file: &Path) -> Result<Vec<String>> {
    const NOWHERE: Spot = Spot::Line { at: 0, len: 0 };
    let mut file = File::open(file)?;
    let from = file.metadata()?.len().saturating_sub(END);
    file.seek(SeekFrom::Start(from))?;
    let mut end = Vec::new();
    file.take(END).read_to_end(&mut end)?;
    let mut reader = Reader::new(Format::Omp);
    let mut events = Vec::new();
    let mut said: Vec<(String, String)> = Vec::new();
    // It may begin in the middle of a line, which then is no JSON.
    for line in end.split(|&b| b == b'\n') {
        reader.parse(line, &NOWHERE, &mut events);
        for event in events.drain(..) {
            match event {
                Event::Put {
                    key,
                    role: Role::User | Role::Agent,
                    text,
                    ..
                } => said.push((key, text)),
                Event::Rewind { keys } => said.retain(|(key, _)| !keys.contains(key)),
                Event::Clear => said.clear(),
                _ => {}
            }
        }
    }
    let lines = said.iter().flat_map(|(_, text)| text.lines()).map(bare);
    Ok(lines.filter(|line| !line.is_empty()).collect())
}

/// In which of `rows` the last of `lines` begins, the one before it, and so on,
/// as far as they are there. The more there are and the further down, the
/// better they fit: what is between two of them no line explains.
fn places(rows: &[String], lines: &[String]) -> Vec<usize> {
    let mut end = rows.len();
    let place = |line: &String| {
        end = (1..=end).rev().find_map(|to| begins(&rows[..to], line))?;
        Some(end)
    };
    lines.iter().rev().map_while(place).collect()
}

/// Where `line` begins if it ends with the last of `rows`. The beginning of one
/// at the top may have no room.
fn begins(rows: &[String], line: &str) -> Option<usize> {
    let mut rest = line;
    for (at, row) in rows.iter().enumerate().rev() {
        if row.is_empty() {
            return None;
        }
        rest = rest.strip_suffix(row.as_str())?;
        if rest.is_empty() {
            return Some(at);
        }
    }
    Some(0)
}
