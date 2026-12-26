//! What an agent did, in words: the line that stands for folded steps.

use unicode_width::UnicodeWidthStr;

use crate::{Block, Step, StepDetail, StepKind};

/// How many lines of a step's input, and how many of its output, show below it
/// until the user asks for all: the first ones of the input, the last ones of
/// the output.
pub const STEP_LINES: u32 = 12;

impl StepDetail {
    /// More than [`STEP_LINES`] of its input or its output.
    pub(crate) fn is_long(&self) -> bool {
        let long = |text: &str| text.lines().nth(STEP_LINES as usize).is_some();
        long(&self.input) || self.output.as_deref().is_some_and(long)
    }
}

impl Block {
    /// The line that stands for its steps while they are folded: `Read 2
    /// files, ran 3 commands · 18 s`.
    pub fn summary(&self, japanese: bool) -> String {
        summary(&self.steps, self.took_ms, japanese)
    }
}

/// `Read 2 files, ran 3 commands · 18 s`: each kind once, in the order they
/// first came.
pub fn summary(steps: &[Step], took_ms: Option<u64>, japanese: bool) -> String {
    let mut kinds: Vec<StepKind> = Vec::new();
    for step in steps {
        if !kinds.contains(&step.kind) {
            kinds.push(step.kind);
        }
    }
    let mut parts: Vec<String> = kinds
        .into_iter()
        .map(|kind| {
            let of_kind: Vec<&Step> = steps.iter().filter(|step| step.kind == kind).collect();
            let count = match kind {
                // The same file read twice is one file.
                StepKind::Read | StepKind::Edit => files(&of_kind),
                _ => of_kind.len(),
            };
            said(kind, count, japanese)
        })
        .collect();
    parts.extend(failed(steps, japanese));
    let mut line = parts.join(if japanese { "、" } else { ", " });
    if let Some(first) = line.chars().next() {
        line.replace_range(..first.len_utf8(), &first.to_uppercase().to_string());
    }
    with_time(line, took_ms, japanese)
}

/// [`summary`] where it has no more room than `columns` of the terminal's
/// kind: when its words need more, only how many there were, `7 steps, 1
/// failed · 4 s`.
pub fn summary_within(
    columns: usize,
    steps: &[Step],
    took_ms: Option<u64>,
    japanese: bool,
) -> String {
    let line = summary(steps, took_ms, japanese);
    if line.width() <= columns {
        return line;
    }
    let count = steps.len();
    let failed = failed(steps, japanese);
    let line = match (japanese, failed) {
        (true, None) => format!("作業{count}件"),
        (true, Some(failed)) => format!("作業{count}件、{failed}"),
        (false, None) => format!("{count} steps"),
        (false, Some(failed)) => format!("{count} steps, {failed}"),
    };
    with_time(line, took_ms, japanese)
}

fn failed(steps: &[Step], japanese: bool) -> Option<String> {
    let failed = steps.iter().filter(|step| step.failed).count();
    (failed > 0).then(|| {
        if japanese {
            format!("失敗{failed}件")
        } else {
            format!("{failed} failed")
        }
    })
}

fn with_time(line: String, took_ms: Option<u64>, japanese: bool) -> String {
    match took_ms {
        Some(took) => format!("{line} · {}", duration(took, japanese)),
        None => line,
    }
}

fn files(steps: &[&Step]) -> usize {
    let mut named: Vec<&str> = steps.iter().filter_map(|s| s.target.as_deref()).collect();
    let unnamed = steps.len() - named.len();
    named.sort_unstable();
    named.dedup();
    named.len() + unnamed
}

fn said(kind: StepKind, count: usize, japanese: bool) -> String {
    if japanese {
        return match kind {
            StepKind::Run => format!("コマンド{count}件"),
            StepKind::Read => format!("読み込み{count}件"),
            StepKind::Edit => format!("変更{count}件"),
            StepKind::Search => format!("検索{count}回"),
            StepKind::Web => format!("ウェブ{count}回"),
            StepKind::Agent => format!("エージェント{count}件"),
            StepKind::Plan => "計画を更新".into(),
            StepKind::Ask => format!("質問{count}件"),
            StepKind::Compact => "会話を圧縮".into(),
            StepKind::Tool => format!("ツール{count}回"),
        };
    }
    let many = |what: &str| {
        let s = if count == 1 { "" } else { "s" };
        format!("{count} {what}{s}")
    };
    let times = if count == 1 {
        "once".into()
    } else {
        format!("{count} times")
    };
    match kind {
        StepKind::Run => format!("ran {}", many("command")),
        StepKind::Read => format!("read {}", many("file")),
        StepKind::Edit => format!("changed {}", many("file")),
        StepKind::Search => format!("searched {times}"),
        StepKind::Web => format!("used the web {times}"),
        StepKind::Agent => format!("started {}", many("agent")),
        StepKind::Plan => "updated the plan".into(),
        StepKind::Ask => format!("asked {}", many("question")),
        StepKind::Compact => "shortened the conversation".into(),
        StepKind::Tool => format!("used {}", many("tool")),
    }
}

/// `0.4 s`, `18 s`, `4 min 8 s`, `1 h 5 min`.
pub fn duration(ms: u64, japanese: bool) -> String {
    let (second, minute, hour) = if japanese {
        ("秒", "分", "時間")
    } else {
        (" s", " min", " h")
    };
    let seconds = (ms + 500) / 1000;
    let two = |a: u64, unit: &str, b: u64, smaller: &str| {
        if b == 0 {
            format!("{a}{unit}")
        } else if japanese {
            format!("{a}{unit}{b}{smaller}")
        } else {
            format!("{a}{unit} {b}{smaller}")
        }
    };
    match seconds {
        _ if ms < 950 => format!("0.{}{second}", ((ms + 50) / 100).max(1)),
        ..60 => format!("{seconds}{second}"),
        60..3600 => two(seconds / 60, minute, seconds % 60, second),
        _ => two(seconds / 3600, hour, seconds % 3600 / 60, minute),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(kind: StepKind, target: &str) -> Step {
        Step {
            kind,
            target: Some(target.into()),
            ..Step::default()
        }
    }

    #[test]
    fn steps_are_told_in_words() {
        let mut steps = vec![
            step(StepKind::Read, "a.rs"),
            step(StepKind::Run, "ls"),
            step(StepKind::Read, "b.rs"),
            step(StepKind::Read, "a.rs"),
            step(StepKind::Run, "ls"),
            step(StepKind::Run, "cargo test"),
        ];
        let say = |steps: &[Step], japanese| summary(steps, Some(18_000), japanese);
        assert_eq!(say(&steps, false), "Read 2 files, ran 3 commands · 18 s");
        assert_eq!(say(&steps, true), "読み込み2件、コマンド3件 · 18秒");
        steps.truncate(2);
        steps[1].failed = true;
        steps.push(step(StepKind::Search, "x"));
        assert_eq!(
            summary(&steps, None, false),
            "Read 1 file, ran 1 command, searched once, 1 failed"
        );
        assert_eq!(summary(&[], None, false), "");
    }

    #[test]
    fn a_line_without_room_only_counts() {
        let mut steps = vec![
            step(StepKind::Read, "a.rs"),
            step(StepKind::Search, "x"),
            step(StepKind::Run, "ls"),
            step(StepKind::Edit, "a.rs"),
        ];
        let say = |columns, steps: &[Step], japanese| {
            summary_within(columns, steps, Some(91_000), japanese)
        };
        assert_eq!(
            say(200, &steps, false),
            summary(&steps, Some(91_000), false)
        );
        assert_eq!(say(44, &steps, false), "4 steps · 1 min 31 s");
        steps[2].failed = true;
        assert_eq!(say(44, &steps, false), "4 steps, 1 failed · 1 min 31 s");
        assert_eq!(say(44, &steps, true), "作業4件、失敗1件 · 1分31秒");
        assert_eq!(say(44, &steps[..2], true), "読み込み1件、検索1回 · 1分31秒");
    }

    #[test]
    fn a_duration_has_two_units_at_most() {
        for (ms, said) in [
            (40, "0.1 s"),
            (420, "0.4 s"),
            (980, "1 s"),
            (18_400, "18 s"),
            (59_700, "1 min"),
            (248_000, "4 min 8 s"),
            (3_900_000, "1 h 5 min"),
        ] {
            assert_eq!(duration(ms, false), said);
        }
        assert_eq!(duration(248_000, true), "4分8秒");
    }
}
