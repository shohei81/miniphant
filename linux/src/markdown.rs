//! The Markdown a bot writes, cut into blocks the way the Mac app cuts it,
//! with the inline markup (bold, italic, code, links) rendered as Pango
//! markup. A block is one label, so a search can mark what it finds in the
//! text as shown.

use adw::prelude::*;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use crate::widgets;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Paragraph(String),
    Heading(String),
    /// A fenced code block, or a table kept as the text it was typed as.
    Code(String),
    /// A list item; `depth` counts levels of nesting.
    Item {
        marker: String,
        depth: usize,
        text: String,
    },
    Quote(String),
    Rule,
}

fn heading(line: &str) -> Option<&str> {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &line[hashes..];
    rest.starts_with([' ', '\t']).then(|| rest.trim_start())
}

fn is_rule(line: &str) -> bool {
    line.len() >= 3
        && ["-", "*", "_"]
            .iter()
            .any(|c| line.chars().all(|x| x.to_string() == *c))
}

/// `(indent, marker, text)` of a list item line.
fn item(line: &str) -> Option<(usize, String, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    let rest = &line[indent..];
    let (marker, after) = if let Some(after) = rest.strip_prefix(['-', '*', '+']) {
        ("•".to_owned(), after)
    } else {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let after = &rest[digits..];
        if digits == 0 || !after.starts_with(['.', ')']) {
            return None;
        }
        (rest[..digits + 1].to_owned(), &after[1..])
    };
    if !after.starts_with([' ', '\t']) {
        return None;
    }
    Some((indent, marker, after.trim_start()))
}

pub fn blocks(source: &str) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut paragraph: Vec<&str> = Vec::new();
    let end_paragraph = |blocks: &mut Vec<Block>, paragraph: &mut Vec<&str>| {
        if !paragraph.is_empty() {
            blocks.push(Block::Paragraph(paragraph.join("\n")));
            paragraph.clear();
        }
    };
    let mut lines = source.split('\n');
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            end_paragraph(&mut blocks, &mut paragraph);
            // Still open while the bot is writing: everything so far is code.
            let code: Vec<&str> = lines
                .by_ref()
                .take_while(|next| !next.trim().starts_with("```"))
                .collect();
            blocks.push(Block::Code(code.join("\n")));
        } else if trimmed.is_empty() {
            end_paragraph(&mut blocks, &mut paragraph);
        } else if let Some(text) = heading(trimmed) {
            end_paragraph(&mut blocks, &mut paragraph);
            blocks.push(Block::Heading(text.to_owned()));
        } else if is_rule(trimmed) {
            end_paragraph(&mut blocks, &mut paragraph);
            blocks.push(Block::Rule);
        } else if let Some((indent, marker, text)) = item(line) {
            end_paragraph(&mut blocks, &mut paragraph);
            blocks.push(Block::Item {
                marker,
                depth: indent / 2,
                text: text.to_owned(),
            });
        } else if let Some(quoted) = trimmed.strip_prefix('>') {
            end_paragraph(&mut blocks, &mut paragraph);
            let quoted = quoted.trim();
            match blocks.last_mut() {
                Some(Block::Quote(earlier)) => {
                    earlier.push('\n');
                    earlier.push_str(quoted);
                }
                _ => blocks.push(Block::Quote(quoted.to_owned())),
            }
        } else if trimmed.starts_with('|') {
            end_paragraph(&mut blocks, &mut paragraph);
            match blocks.last_mut() {
                Some(Block::Code(earlier)) if earlier.starts_with('|') => {
                    earlier.push('\n');
                    earlier.push_str(trimmed);
                }
                _ => blocks.push(Block::Code(trimmed.to_owned())),
            }
        } else if paragraph.is_empty()
            && line.starts_with(' ')
            && matches!(blocks.last(), Some(Block::Item { .. }))
        {
            // An indented line right after a list item continues it.
            if let Some(Block::Item { text, .. }) = blocks.last_mut() {
                text.push('\n');
                text.push_str(trimmed);
            }
        } else {
            paragraph.push(line);
        }
    }
    end_paragraph(&mut blocks, &mut paragraph);
    blocks
}

/// Inline Markdown as Pango markup. A link is underlined: nothing else tells
/// it from the text around it.
pub fn inline(text: &str) -> String {
    let escape = |s: &str| gtk::glib::markup_escape_text(s).to_string();
    let mut out = String::new();
    for event in Parser::new_ext(text, pulldown_cmark::Options::ENABLE_STRIKETHROUGH) {
        match event {
            Event::Text(t) => out.push_str(&escape(&t)),
            Event::Code(code) => {
                out.push_str("<tt>");
                out.push_str(&escape(&code));
                out.push_str("</tt>");
            }
            Event::SoftBreak | Event::HardBreak => out.push('\n'),
            Event::Start(Tag::Strong) => out.push_str("<b>"),
            Event::End(TagEnd::Strong) => out.push_str("</b>"),
            Event::Start(Tag::Emphasis) => out.push_str("<i>"),
            Event::End(TagEnd::Emphasis) => out.push_str("</i>"),
            Event::Start(Tag::Strikethrough) => out.push_str("<s>"),
            Event::End(TagEnd::Strikethrough) => out.push_str("</s>"),
            Event::Start(Tag::Link { dest_url, .. }) => {
                out.push_str(&format!("<a href=\"{}\">", escape(&dest_url)));
            }
            Event::End(TagEnd::Link) => out.push_str("</a>"),
            Event::Html(html) | Event::InlineHtml(html) => out.push_str(&escape(&html)),
            // A block parsed inside a block (a stray `#` or `>`) is its text.
            Event::Start(Tag::Paragraph) | Event::End(TagEnd::Paragraph) => {}
            _ => {}
        }
    }
    out.trim_end_matches('\n').to_owned()
}

/// The text without its markup on one line, for a notification's body.
pub fn plain(source: &str, limit: usize) -> String {
    let unmarked = |text: &str| {
        gtk::pango::parse_markup(&inline(text), '\0')
            .map(|(_, text, _)| text.to_string())
            .unwrap_or_else(|_| text.to_owned())
    };
    let pieces: Vec<String> = blocks(source)
        .iter()
        .map(|block| match block {
            Block::Paragraph(text)
            | Block::Heading(text)
            | Block::Quote(text)
            | Block::Item { text, .. } => unmarked(text),
            Block::Code(code) => code.clone(),
            Block::Rule => String::new(),
        })
        .collect();
    let joined = pieces
        .iter()
        .flat_map(|piece| piece.split_whitespace())
        .collect::<Vec<_>>()
        .join(" ");
    if joined.chars().count() > limit {
        format!("{}…", joined.chars().take(limit).collect::<String>())
    } else {
        joined
    }
}

/// The widgets of one block, each holding one label whose text is what a
/// search looks through. Returns the widget and that label.
pub fn render(block: &Block) -> (gtk::Widget, Option<gtk::Label>) {
    match block {
        Block::Paragraph(text) | Block::Heading(text) => {
            let label = widgets::text("", &["chat"]);
            label.set_markup(&inline(text));
            if matches!(block, Block::Heading(_)) {
                label.add_css_class("heading");
            }
            (label.clone().upcast(), Some(label))
        }
        Block::Code(code) => {
            let well = widgets::well(code);
            let label = well
                .child()
                .and_then(|c| c.downcast::<gtk::Viewport>().ok())
                .and_then(|v| v.child());
            let label = label.and_then(|l| l.downcast::<gtk::Label>().ok());
            (well.upcast(), label)
        }
        Block::Item {
            marker,
            depth,
            text,
        } => {
            let line = widgets::hbox(8);
            line.set_margin_start(*depth as i32 * 16);
            let mark = widgets::label(marker, &["chat", "detail"]);
            mark.set_valign(gtk::Align::Start);
            line.append(&mark);
            let label = widgets::text("", &["chat"]);
            label.set_markup(&inline(text));
            label.set_hexpand(true);
            line.append(&label);
            (line.upcast(), Some(label))
        }
        Block::Quote(text) => {
            let label = widgets::text("", &["chat", "quote"]);
            label.set_markup(&inline(text));
            (label.clone().upcast(), Some(label))
        }
        Block::Rule => {
            let rule = widgets::hbox(0);
            rule.add_css_class("rule");
            (rule.upcast(), None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_cut_as_the_mac_app_cuts_them() {
        let source = "# Plan\nOne **bold** step.\n\n- first\n  more of it\n2. second\n> said\n> again\n---\n| a | b |\n| 1 | 2 |\n```\nlet x = 1;";
        assert_eq!(
            blocks(source),
            [
                Block::Heading("Plan".into()),
                Block::Paragraph("One **bold** step.".into()),
                Block::Item {
                    marker: "•".into(),
                    depth: 0,
                    text: "first\nmore of it".into()
                },
                Block::Item {
                    marker: "2.".into(),
                    depth: 0,
                    text: "second".into()
                },
                Block::Quote("said\nagain".into()),
                Block::Rule,
                Block::Code("| a | b |\n| 1 | 2 |".into()),
                Block::Code("let x = 1;".into()),
            ]
        );
    }

    #[test]
    fn a_notification_keeps_the_blocks_apart() {
        let source = "## Release notes\n\nThe hub runs on **Linux**:\n\n```\ncurl -fsSL x | sh\n```\n\n- one\n- two";
        assert_eq!(
            plain(source, 240),
            "Release notes The hub runs on Linux: curl -fsSL x | sh one two"
        );
        assert_eq!(plain(source, 13), "Release notes…");
    }

    #[test]
    fn inline_markup_is_escaped_pango() {
        assert_eq!(
            inline("a **b** `<c>` [d](https://e)"),
            "a <b>b</b> <tt>&lt;c&gt;</tt> <a href=\"https://e\">d</a>"
        );
    }
}
