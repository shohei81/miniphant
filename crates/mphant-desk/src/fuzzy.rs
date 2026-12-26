//! Finds what a few letters may stand for: `mph` finds
//! `~/Documents/repo/miniphant`.

use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// Higher is likelier.
    pub score: i32,
    /// The characters (grapheme clusters) that matched, in order.
    pub at: Vec<u32>,
}

const HIT: i32 = 16;
/// It starts a word or a folder's name, which is what people type.
const START: i32 = 9;
const NEXT_TO_LAST: i32 = 7;
/// It is in the last part of a path.
const LAST_PART: i32 = 3;
const GAP: i32 = 3;
const GAP_MORE: i32 = 1;

/// Every word of `query` in `text`, its letters in order but not side by
/// side. A word with a capital letter asks for exactly these letters.
pub fn find(query: &str, text: &str) -> Option<Match> {
    let text: Vec<&str> = text.graphemes(true).collect();
    let mut found = Match {
        score: 0,
        at: Vec::new(),
    };
    for word in query.split_whitespace() {
        found.score += word_in(word, &text, &mut found.at)?;
    }
    found.at.sort_unstable();
    found.at.dedup();
    Some(found)
}

fn word_in(word: &str, text: &[&str], at: &mut Vec<u32>) -> Option<i32> {
    let exact = word.chars().any(char::is_uppercase);
    let word: Vec<&str> = word.graphemes(true).collect();
    let same = |a: &str, b: &str| {
        a == b
            || !exact
                && a.chars()
                    .flat_map(char::to_lowercase)
                    .eq(b.chars().flat_map(char::to_lowercase))
    };
    let width = text.len();
    // The best way to match the letters up to `row` with the last one at
    // `column`, and where the one before it is then.
    let mut best: Vec<Option<(i32, usize)>> = vec![None; word.len() * width];
    let last_part = text
        .iter()
        .rposition(|c| *c == "/")
        .map_or(0, |slash| slash + 1);
    let bonus = |column: usize| {
        let part = if column >= last_part { LAST_PART } else { 0 };
        part + if starts(text, column) { START } else { 0 }
    };
    for (row, letter) in word.iter().enumerate() {
        // The best before a gap, less what the gap costs so far.
        let mut over_gap: Option<(i32, usize)> = None;
        for column in row..width {
            let above = |column: usize| best[(row - 1) * width + column].map(|(score, _)| score);
            if row > 0 {
                over_gap = over_gap.map(|(score, from)| (score - GAP_MORE, from));
                if column >= 2
                    && let Some(score) = above(column - 2)
                    && over_gap.is_none_or(|(other, _)| score - GAP > other)
                {
                    over_gap = Some((score - GAP, column - 2));
                }
            }
            if !same(letter, text[column]) {
                continue;
            }
            let hit = HIT + bonus(column);
            let way = if row == 0 {
                Some((hit, column))
            } else {
                let next = above(column - 1).map(|score| (score + hit + NEXT_TO_LAST, column - 1));
                let gap = over_gap.map(|(score, from)| (score + hit, from));
                next.max(gap)
            };
            best[row * width + column] = way;
        }
    }
    let last = (word.len() - 1) * width;
    let (mut column, (score, _)) = best[last..]
        .iter()
        .enumerate()
        .filter_map(|(column, way)| Some((column, (*way)?)))
        // The first of the best.
        .rev()
        .max_by_key(|(_, (score, _))| *score)?;
    for row in (0..word.len()).rev() {
        at.push(column as u32);
        column = best[row * width + column]?.1;
    }
    Some(score)
}

/// A word or a name starts here.
fn starts(text: &[&str], column: usize) -> bool {
    let Some(before) = column.checked_sub(1).map(|before| text[before]) else {
        return true;
    };
    let is = |c: &str, what: fn(char) -> bool| c.chars().next().is_some_and(what);
    !is(before, char::is_alphanumeric)
        || is(before, char::is_lowercase) && is(text[column], char::is_uppercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best<'a>(query: &str, texts: &[&'a str]) -> Option<&'a str> {
        texts
            .iter()
            .filter_map(|text| Some((find(query, text)?.score, *text)))
            .rev()
            .max_by_key(|(score, _)| *score)
            .map(|(_, text)| text)
    }

    #[test]
    fn names_come_before_letters_strewn_over_a_path() {
        let folders = [
            "~/Documents/maps/internal",
            "~/Documents/repo/miniphant",
            "~/mini/old/things",
        ];
        assert_eq!(best("mini", &folders), Some("~/Documents/repo/miniphant"));
        assert_eq!(best("mph", &folders), Some("~/Documents/repo/miniphant"));
        assert_eq!(best("rep phant", &folders), Some(folders[1]));
        assert_eq!(best("xyz", &folders), None);
    }

    #[test]
    fn the_letters_that_matched_are_told() {
        assert_eq!(find("cc", "ClaudeCode").unwrap().at, [0, 6]);
        assert_eq!(find("mini", "a/mix/mini").unwrap().at, [6, 7, 8, 9]);
        assert_eq!(find("", "anything").unwrap().at, Vec::<u32>::new());
    }

    #[test]
    fn capitals_ask_for_capitals() {
        assert!(find("Doc", "~/documents").is_none());
        assert!(find("doc", "~/Documents").is_some());
    }

    #[test]
    fn japanese_names_are_found_by_their_characters() {
        let found = find("議事", "~/書類/会議の議事録").unwrap();
        assert_eq!(found.at, [8, 9]);
        assert!(find("議会", "会議").is_none());
    }
}
