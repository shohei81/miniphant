//! The addresses and the HTML files a text names.

use std::ops::Range;

use mphant_client::pages::{PageLink, page_link};
use unicode_segmentation::UnicodeSegmentation;

/// A piece of a text that leads to a page, for the apps to draw as a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageSpan {
    /// In characters (grapheme clusters).
    pub start: u32,
    /// Up to but not including.
    pub end: u32,
    /// For [`crate::Click::Link`], or the path of a file.
    pub link: String,
}

/// How the machine itself is called, before the number of a port.
const HERE: [&str; 5] = ["localhost:", "127.0.0.1:", "0.0.0.0:", "[::1]:", "[::]:"];

/// The web addresses in a text, those of the machine itself also without
/// `http://`, and its HTML files, in order.
pub(crate) fn all(text: &str) -> Vec<Range<usize>> {
    let mut found = web(text);
    let is_new = |found: &[Range<usize>], at: &Range<usize>| {
        found
            .iter()
            .all(|other| other.end <= at.start || at.end <= other.start)
    };
    for at in bare(text).into_iter().chain(files(text)) {
        if is_new(&found, &at) {
            found.push(at);
        }
    }
    found.sort_unstable_by_key(|at| at.start);
    found
}

/// Those a message names as such: the name of a file only as code or as the goal of
/// a link.
pub(crate) fn named(text: &str) -> Vec<&str> {
    let is_named =
        |at: &Range<usize>| !is_file(&text[at.clone()]) || text[..at.start].ends_with(['`', '(']);
    let named = all(text).into_iter().filter(is_named);
    named.map(|at| &text[at]).collect()
}

/// Whether it is the name of an HTML file, not an address.
pub(crate) fn is_file(link: &str) -> bool {
    matches!(page_link(link, Some("/")), Some(PageLink::File { .. }))
}

/// What of a text leads to a page of the session's machine. An HTML file only
/// where the text is code: in a sentence its name is mostly just a name.
pub fn page_spans(text: &str, code: bool) -> Vec<PageSpan> {
    let mut spans = Vec::new();
    // Counted on from the span before.
    let (mut at, mut characters) = (0, 0);
    for range in all(text) {
        let link = &text[range.clone()];
        let leads = match page_link(link, Some("/")) {
            Some(PageLink::Page { address }) => address,
            Some(PageLink::File { .. }) if code => link.into(),
            _ => continue,
        };
        let start = characters + text[at..range.start].graphemes(true).count() as u32;
        let end = start + link.graphemes(true).count() as u32;
        (at, characters) = (range.end, end);
        spans.push(PageSpan {
            start,
            end,
            link: leads,
        });
    }
    spans
}

fn web(text: &str) -> Vec<Range<usize>> {
    let starts = text.match_indices("http").filter(|(start, _)| {
        let rest = &text[*start..];
        rest.starts_with("http://") || rest.starts_with("https://")
    });
    let mut found: Vec<Range<usize>> = Vec::new();
    for (start, _) in starts {
        // One in the query of another belongs to that.
        if found.last().is_none_or(|last| last.end <= start) {
            found.push(start..start + whole(&text[start..]).len());
        }
    }
    found
}

fn bare(text: &str) -> Vec<Range<usize>> {
    let hosts = HERE.iter().flat_map(|host| text.match_indices(host));
    let found = hosts.filter_map(|(start, _)| {
        let before = text[..start].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || "._-/@:".contains(c)) {
            return None;
        }
        let link = whole(&text[start..]);
        let is_page = matches!(page_link(link, None), Some(PageLink::Page { .. }));
        is_page.then(|| start..start + link.len())
    });
    found.collect()
}

fn files(text: &str) -> Vec<Range<usize>> {
    let ends = |c: char| c.is_whitespace() || "<>\"`|「」（）、。([{'=,;".contains(c);
    let mut found: Vec<Range<usize>> = Vec::new();
    for (at, _) in text.match_indices(".htm") {
        let start = text[..at].char_indices().rev().find(|(_, c)| ends(*c));
        let start = start.map_or(0, |(at, c)| at + c.len_utf8());
        let link = whole(&text[start..]);
        if start + link.len() > at && is_file(link) && found.last().is_none_or(|one| one.end <= at)
        {
            found.push(start..start + link.len());
        }
    }
    found
}

/// A link as far as it goes: what ends the sentence around it, or its Markdown, is
/// no part of it.
fn whole(text: &str) -> &str {
    let ends = |c: char| c.is_whitespace() || "<>\"`|「」（）、。".contains(c);
    let mut link = &text[..text.find(ends).unwrap_or(text.len())];
    loop {
        let shorter = link.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', ']']);
        let opened = shorter.matches('(').count();
        let shorter = match shorter.strip_suffix(')') {
            Some(before) if shorter.matches(')').count() > opened => before,
            _ => shorter,
        };
        if shorter == link {
            return link;
        }
        link = shorter;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<&str> {
        all(text).into_iter().map(|at| &text[at]).collect()
    }

    #[test]
    fn a_link_ends_where_the_sentence_goes_on() {
        for (text, link) in [
            ("see https://a.dev/x.", "https://a.dev/x"),
            ("[docs](https://a.dev/x_(y)) and", "https://a.dev/x_(y)"),
            ("（https://a.dev/日本）", "https://a.dev/日本"),
            ("**http://a.dev**", "http://a.dev"),
            ("It runs at localhost:5173.", "localhost:5173"),
            ("`127.0.0.1:3000/x?y=1`", "127.0.0.1:3000/x?y=1"),
            ("[::1]:4321 か", "[::1]:4321"),
            ("「slides/index.html」を作りました", "slides/index.html"),
            ("[the deck](out/a.html#/3)", "out/a.html#/3"),
        ] {
            assert_eq!(found(text), [link], "{text}");
        }
    }

    #[test]
    fn what_only_looks_like_one_is_none() {
        for text in [
            "no https here",
            "localhost: a name",
            "my.localhost:80 and me@localhost:80",
            "src/index.html:12",
            "the .html files",
            "a.htmlx",
        ] {
            assert_eq!(found(text), Vec::<&str>::new(), "{text}");
        }
        let query = "https://a.dev/?to=http://localhost:3000/b.html";
        assert_eq!(found(query), [query]);
    }

    #[test]
    fn pieces_that_lead_to_a_page_are_counted_in_characters() {
        let spans = |text: &str, code| -> Vec<(u32, u32, String)> {
            let spans = page_spans(text, code).into_iter();
            spans.map(|one| (one.start, one.end, one.link)).collect()
        };
        let text = "開発👩‍💻: localhost:5173、https://a.dev、http://0.0.0.0:80/x";
        assert_eq!(
            spans(text, false),
            [
                (5, 19, "http://localhost:5173/".into()),
                (34, 53, "http://localhost:80/x".into())
            ]
        );
        assert_eq!(spans("open index.html", false), []);
        let file = (0, 10, "index.html".to_string());
        assert_eq!(spans("index.html", true), [file]);
        assert_eq!(spans("5173", true), []);
    }
}
