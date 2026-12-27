//! omp. Its user chooses how it looks: one of eight shapes around the text
//! field, what the status line holds and what stands between that, one of
//! three sets of symbols, the main screen or one of its own. So the field is
//! found from the cursor, which omp keeps in it, by what a shape puts beside
//! the text. The status line only adds what omp says of itself, and nothing
//! depends on it.

use mphant_protocol::{AgentField, Typing};
use mphant_term::CursorShape;
use unicode_width::UnicodeWidthChar;

use super::{Field, Look, before_gap, mode, rule, words, written};

/// Brings the screen to what the rules know, whatever the user chose.
pub(super) fn normal(look: &mut Look) {
    in_unicode(&mut look.rows);
    // With `showHardwareCursor: false` omp draws the bar itself too.
    let mut at = 0;
    let row = look.rows.get_mut(look.cursor.row);
    if let Some(row) = row
        && let Some((bar, _)) = row.char_indices().find(|(_, c)| {
            let here = at == look.cursor.col && *c == '▏';
            at += c.width().unwrap_or(0);
            here
        })
    {
        let behind = &row[bar + '▏'.len_utf8()..];
        let blank = if behind.starts_with(' ') { " " } else { "" };
        *row = format!("{}{blank}{behind}", &row[..bar]);
        row.truncate(row.trim_end().len());
    }
}

/// Brings the signs the rules go by to those of the set `unicode`. In `nerd`
/// they are a font's own; in `ascii` a box is made of `+`, `-` and `|`.
fn in_unicode(rows: &mut [String]) {
    for row in rows.iter_mut() {
        if row.contains(['\u{f054}', '\u{f12b7}']) {
            *row = row.replace('\u{f054}', "❯").replace('\u{f12b7}', "⎋");
        } else if let Some(rest) = row.strip_prefix("  Esc ") {
            *row = format!("  ⎋ {rest}");
        } else if let Some(rest) = row.strip_prefix("> ") {
            *row = format!("❯ {rest}");
        }
    }
    let edge = |row: &str| row.starts_with("+-") && row.ends_with("-+");
    // The boxes of the other sets are round.
    if !rows.iter().any(|row| edge(row)) || rows.iter().any(|row| row.starts_with('╭')) {
        return;
    }
    let mut inside = false;
    for at in 0..rows.len() {
        let goes_on = rows.get(at + 1).is_some_and(|row| row.starts_with('|'));
        let row = &rows[at];
        let corners = match (edge(row), inside) {
            (true, false) => ('╭', '╮'),
            (true, true) if goes_on => ('├', '┤'),
            (true, true) => ('╰', '╯'),
            (false, true) if row.starts_with('|') => {
                let inner = row[1..].strip_suffix('|').unwrap_or(&row[1..]);
                let inner = match inner.strip_prefix(" > ") {
                    Some(chosen) => format!(" ❯ {chosen}"),
                    None => inner.to_owned(),
                };
                rows[at] = format!("│{inner}│");
                continue;
            }
            (false, _) => {
                inside = false;
                continue;
            }
        };
        inside = corners.0 != '╰';
        let inner = &row[1..row.len() - 1];
        let left = inner.len() - inner.trim_start_matches('-').len();
        let middle = inner[left..].trim_end_matches('-');
        let right = inner.len() - left - middle.len();
        rows[at] = format!(
            "{}{}{middle}{}{}",
            corners.0,
            "─".repeat(left),
            "─".repeat(right),
            corners.1
        );
    }
}

/// The text field in its shape: `composer.shape` in omp's settings.
#[derive(Debug, PartialEq, Eq)]
struct Framed {
    /// The first row that belongs to it: the band, rule or border on top.
    top: usize,
    /// The rows of the text, and the columns it stands between.
    first: usize,
    last: usize,
    left: usize,
    right: usize,
    /// The last row that belongs to it. A menu or the status line follows.
    foot: usize,
}

/// A box with a name on its edge, `╭─ Ask ───╮`, as omp draws what it asks
/// and lists. Its text field and its steps have more of the line first.
fn titled(row: &str) -> bool {
    row.starts_with("╭─ ")
}

/// The text field one row of which is `at`.
fn framed(look: &Look, at: usize, end: usize) -> Option<Framed> {
    let row = |at: usize| look.row(at);
    // `field` and `rail` have a bar beside each row.
    let bar = row(at).chars().next().filter(|c| matches!(c, '▐' | '▎'));
    if let Some(bar) = bar {
        let first = look.first(at, |row| row.starts_with(bar));
        let last = (at..=end)
            .take_while(|&at| row(at).starts_with(bar))
            .last()
            .unwrap_or(at);
        return Some(Framed {
            top: first,
            first,
            last,
            left: 2,
            right: look.cols.saturating_sub(2),
            foot: last,
        });
    }
    if row(at).starts_with(['│', '╰']) {
        let first = look.first(at, |row| row.starts_with('│'));
        let top = first
            .checked_sub(1)
            .filter(|&top| row(top).starts_with('╭'));
        if let Some(top) = top {
            let foot = (at..=end).find(|&at| row(at).starts_with('╰'))?;
            // The lower edge is the last row of the text, or one of its own.
            let own = row(foot).trim_matches(['╰', '─', '╯']).is_empty();
            return (!titled(row(top))).then(|| Framed {
                top,
                first,
                last: if own { foot - 1 } else { foot },
                left: 3,
                right: look.cols.saturating_sub(3),
                foot,
            });
        }
    }
    let goes_on = |row: &str| row.is_empty() || row.starts_with(' ');
    let first = (0..=at).rev().find(|&at| !goes_on(row(at)))?;
    let above = first.checked_sub(1);
    let ruled = above.filter(|&above| row(above).starts_with('─'));
    // The band is there also when nothing is on it.
    let (top, first, left, right) = match row(first) {
        band if band.starts_with("╰─") && !band.ends_with(['╯', '╮']) => {
            (above.unwrap_or(first), first, 3, look.cols)
        }
        // `claude` and `rule` have a rule on top, `borderless` has none.
        prompt if prompt.starts_with('❯') => (ruled.unwrap_or(first), first, 2, look.cols),
        // `pi` has rules and no sign.
        line if rule(line) && first < at => (first, first + 1, 1, look.cols.saturating_sub(1)),
        _ => return None,
    };
    let below = (at + 1..=end).find(|&at| !goes_on(row(at)));
    let closed = below.filter(|&at| rule(row(at)));
    if left == 1 && closed.is_none() {
        return None;
    }
    if row(top).starts_with('─')
        && let Some(foot) = closed
    {
        return Some(Framed {
            top,
            first,
            last: foot - 1,
            left,
            right,
            foot,
        });
    }
    let blank = &"   "[..left];
    let last = match below {
        // A menu's names stand where the text goes on in these shapes.
        Some(_) if left < 3 => at,
        _ => (at + 1..=end)
            .take_while(|&at| row(at).is_empty() || row(at).starts_with(blank))
            .last()
            .unwrap_or(at),
    };
    Some(Framed {
        top,
        first,
        last,
        left,
        right,
        foot: last,
    })
}

/// What omp says of itself in its status line, whatever separates the parts:
/// `π > INSERT > ⬢ Opus 5.6 · ◉ max > …`.
fn parts(status: &str) -> Vec<String> {
    let between = |c: char| {
        matches!(
            c,
            '>' | '<' | '▶' | '◀' | '─' | '│' | '|' | '▌' | '·' | '█' | '╭' | '╮' | '\u{e0b0}'
                ..='\u{e0b3}' | '\u{e0b6}' | '\u{e0bb}'
        )
    };
    status
        .replace(" / ", "│")
        .replace("   ", "│")
        .replace("--", "│")
        // The effort behind the model, in the set `ascii`.
        .replace(" - [", "│[")
        .split(between)
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The signs in front of the model: its own, or that of the effort.
const MODEL: &[&str] = &[
    "⬢",
    "⦸",
    "⟳",
    "∞",
    "○",
    "◔",
    "◑",
    "◒",
    "◕",
    "◉",
    "[M]",
    "\u{ec19}",
    "\u{f05e}",
    "\u{f074}",
    "\u{f06d}",
    "\u{f0aa3}",
    "\u{f0a9f}",
    "\u{f0aa1}",
    "\u{f0a9e}",
    "\u{f0aa5}",
    "\u{f06e4}",
];

/// `5%`, also as `◫ 5.7%/200K`.
fn full(part: &str) -> Option<String> {
    let part = part.trim_start_matches(['◫', '-', ' ']);
    let (number, _) = part.split_once('%')?;
    let is_number = |c: char| c.is_ascii_digit() || c == '.';
    (!number.is_empty() && number.chars().all(is_number)).then(|| format!("{number}%"))
}

/// The effort `part` of the status line names, in omp's words, some of them
/// shortened: `◑ med`, in `nerd` behind another sign and in `ascii` as `[med]`.
fn effort(part: &str) -> Option<String> {
    const EFFORTS: &[&str] = &[
        "off",
        "min",
        "minimal",
        "low",
        "med",
        "medium",
        "high",
        "xhi",
        "xhigh",
        "max",
        "persistent",
    ];
    // Behind the sign for `auto` stands what that came to for this turn.
    if part.starts_with(['⟳', '\u{f074}']) || part.starts_with("[~]") {
        return Some("auto".to_owned());
    }
    if matches!(part, "∞" | "\u{f06e4}") {
        return Some("persistent".to_owned());
    }
    let word = words(part).trim_end_matches(']');
    EFFORTS.contains(&word).then(|| word.to_owned())
}

pub(super) fn read(look: &Look) -> Field {
    let Some(end) = look.end() else {
        return Field::unknown();
    };
    let row = |at: usize| look.row(at);
    let closes = |at: usize| row(at).starts_with('╰') && row(at).ends_with('╯');
    let boxed = |bottom: usize| {
        let top = (0..bottom).rev().find(|&at| row(at).starts_with('╭'))?;
        titled(row(top)).then_some(top)
    };
    let asks = look.title.starts_with("π !");
    if asks {
        let mut boxes = (0..=end).rev().filter(|&at| closes(at));
        if let Some(top) = boxes.find_map(boxed) {
            return Field::dialog(top, end);
        }
    }
    let cursor = look.cursor;
    if !cursor.visible {
        // What goes back in the conversation has all of the screen, its keys
        // over a rule at the end.
        if end > 0 && rule(row(end)) && row(end - 1).contains("  ↑/↓ step  ") {
            return Field::dialog(0, end);
        }
        // A list ends the main screen, and a field may be left above it.
        if !look.alternate
            && closes(end)
            && let Some(top) = boxed(end)
        {
            return Field::dialog(top, end);
        }
    }
    let field = match cursor.visible {
        true => framed(look, cursor.row.min(end), end),
        // Something else has the keyboard, such as a list of its agents.
        false if !look.alternate => (1..=end)
            .rev()
            .filter(|&at| row(at).starts_with(['╰', '❯', '▐', '▎']))
            .find_map(|at| framed(look, at, end)),
        false => None,
    };
    if look.alternate && field.is_none() {
        // Settings and pickers have a screen of their own.
        return match (0..end).find(|&at| row(at).starts_with('╭')) {
            Some(top) if closes(end) => Field::dialog(top, end),
            _ => Field::unknown(),
        };
    }

    // Its left half first, which some shapes have in a row below.
    let status = field.as_ref().map_or_else(Vec::new, |field| {
        let bar = |at: &usize| row(*at).starts_with(' ') && !row(*at).starts_with("  ");
        let below = (field.foot + 1..=end).find(bar);
        let on_top = (field.top < field.first).then_some(field.top);
        let rows = below.into_iter().chain(on_top);
        rows.flat_map(|at| parts(row(at))).collect()
    });
    let named = status.iter().find_map(|part| mode(part));
    // A bar in Insert mode, a block in Normal mode, whatever the shape.
    let shape = cursor.visible.then_some(cursor.shape);
    let typing = match (named, shape) {
        _ if asks => Typing::Plain,
        (Some(Typing::Insert), _) | (None, Some(CursorShape::Bar)) => Typing::Insert,
        (_, Some(CursorShape::Block)) => Typing::Normal,
        _ => Typing::Plain,
    };
    let Some(field) = field else {
        // In a shape of an extension's, that it takes input is all that shows.
        let takes = matches!(shape, Some(CursorShape::Bar | CursorShape::Block))
            && look.title.starts_with("π ")
            && !row(cursor.row).is_empty();
        return match takes {
            true => Field::new(typing, cursor.row, end, false),
            false => Field {
                typing,
                ..Field::unknown()
            },
        };
    };

    let open = (field.foot + 1..=end).any(|at| {
        let row = row(at);
        row.starts_with(['❯', '─']) || row.starts_with("  ") && !row.starts_with("   ")
    });
    let signed = |part: &String| {
        let mut name = part.as_str();
        // In front of an effort that omp chose itself stands a sign for that.
        while let Some(rest) = MODEL.iter().find_map(|sign| name.strip_prefix(sign)) {
            name = rest.trim_start();
        }
        (name.len() < part.len() && !name.is_empty()).then(|| name.to_owned())
    };
    let named = status.iter().position(|part| signed(part).is_some());
    let model = named.and_then(|at| signed(&status[at]));
    // The part behind it, if that is one: `⬢ Thinker · ◑ med`.
    let effort = named
        .and_then(|at| status.get(at + 1))
        .and_then(|part| effort(part));
    let full = status.iter().find_map(|part| full(part));
    let does = (field.top.saturating_sub(2)..field.top)
        .rev()
        .map(row)
        .find(|row| !row.is_empty())
        .and_then(|row| row.strip_prefix("  ⎋ "));
    // How long, beside a sign that turns: `⠇ 3s`.
    let turns = |c: char| ('\u{2801}'..='\u{28ff}').contains(&c) || "-\\/".contains(c);
    let time = status
        .iter()
        .filter(|part| part.starts_with(turns))
        .map(|part| words(part))
        .find(|part| part.ends_with('s'));
    let text = written(look, field.first, field.last, field.left, field.right);
    Field {
        agent: Some(AgentField {
            text,
            about: model.into_iter().chain(full).collect(),
            activity: does.map(|does| {
                format!("{} {}", before_gap(does), time.unwrap_or_default())
                    .trim()
                    .to_owned()
            }),
        }),
        effort,
        ..Field::new(typing, field.top, end, open)
    }
}
