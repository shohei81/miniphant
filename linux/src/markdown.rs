//! The Markdown an agent writes, as widgets: text that wraps and can be
//! selected, code and drawings with a copy button, tables, and formulas that
//! sit on the line of the text around them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, graphene, gsk, pango};
use mphant_render::Picture;
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::desk::icon::{self, Icon};
use crate::desk::theme::{self, Theme, bytes};
use crate::l10n::tr;
use crate::selecting::{self, Part, Text};

/// Fetches an image by its path as written, and answers now or later, with
/// none when there is no such image.
pub type LoadImage = Rc<dyn Fn(&str, Box<dyn FnOnce(Option<gdk::Texture>)>)>;

// ── Reading ────────────────────────────────────────────────────────────

/// One widget's worth of a text, and where it stands.
#[derive(Debug, Clone, PartialEq)]
struct Block {
    content: Content,
    /// The quotes and lists it is in, the outermost first.
    nesting: Vec<Level>,
    /// What stands before it, when it begins an item of the innermost list.
    marker: Option<Marker>,
}

#[derive(Debug, Clone, PartialEq)]
enum Content {
    Prose(Prose),
    /// With its level, from 1.
    Heading(i32, Prose),
    Code {
        /// As the fence names it; empty for none.
        language: String,
        text: String,
    },
    Table {
        alignments: Vec<Alignment>,
        /// The first one is the head.
        rows: Vec<Vec<Prose>>,
    },
    /// A formula on a line of its own.
    Formula(String),
    Svg(String),
    Image {
        address: String,
        description: String,
    },
    Rule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Quote,
    /// With the digits of its highest number; none for bullets.
    List(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marker {
    Bullet,
    Number(u64),
    Task(bool),
}

/// Text with its inline markup.
#[derive(Debug, Clone, Default, PartialEq)]
struct Prose(Vec<Span>);

#[derive(Debug, Clone, PartialEq)]
enum Span {
    Text(String),
    Code(String),
    Formula(String),
    Open(Style),
    Close(Style),
}

#[derive(Debug, Clone, PartialEq)]
enum Style {
    Bold,
    Italic,
    Strike,
    Link(String),
}

/// What Markdown knows nothing of is taken out before it is read, and a
/// character that nobody writes stands in its place.
enum Object {
    Formula { latex: String, display: bool },
    Svg(String),
}

const FIRST_OBJECT: u32 = 0x10_0000;

fn placeholder(index: usize) -> Option<char> {
    char::from_u32(FIRST_OBJECT + index as u32)
}

/// A drawing written right into the text, with nothing around it: from a
/// line that starts with `<svg` to its end tag.
fn take_svg(source: &str, objects: &mut Vec<Object>) -> String {
    let mut rest = String::with_capacity(source.len());
    let mut fence: Option<&str> = None;
    let mut at = 0;
    while at < source.len() {
        let end = source[at..]
            .find('\n')
            .map_or(source.len(), |newline| at + newline + 1);
        let line = source[at..end].trim_start();
        if let Some(mark) = fence {
            if line.starts_with(mark) {
                fence = None;
            }
        } else if let Some(mark) = ["```", "~~~"].into_iter().find(|m| line.starts_with(m)) {
            fence = Some(mark);
        } else if line.starts_with("<svg")
            && let Some(length) = source[at..].find("</svg>")
            && let Some(place) = placeholder(objects.len())
        {
            let after = at + length + "</svg>".len();
            objects.push(Object::Svg(source[at..after].trim_start().to_owned()));
            rest.push(place);
            at = after;
            continue;
        }
        rest.push_str(&source[at..end]);
        at = end;
    }
    rest
}

fn take_formulas(source: &str, objects: &mut Vec<Object>) -> String {
    let mut rest = String::with_capacity(source.len());
    for piece in mphant_render::pieces(source) {
        match piece {
            mphant_render::Piece::Text(text) => rest.push_str(&text),
            mphant_render::Piece::Math { latex, display } => {
                if let Some(place) = placeholder(objects.len()) {
                    objects.push(Object::Formula { latex, display });
                    rest.push(place);
                }
            }
        }
    }
    rest
}

fn blocks(source: &str) -> Vec<Block> {
    let mut objects = Vec::new();
    let source = take_svg(source, &mut objects);
    let source = take_formulas(&source, &mut objects);
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    let mut reader = Reader {
        objects,
        ..Reader::default()
    };
    for event in pulldown_cmark::TextMergeStream::new(Parser::new_ext(&source, options)) {
        reader.read(event);
    }
    reader.flush();
    reader.blocks
}

#[derive(Default)]
struct Reader {
    objects: Vec<Object>,
    blocks: Vec<Block>,
    nesting: Vec<Level>,
    /// The number of the next item of each list around, and the first block
    /// of the list.
    lists: Vec<(Option<u64>, usize)>,
    marker: Option<Marker>,
    spans: Vec<Span>,
    open: Vec<Style>,
    /// A line break that counts once more text follows.
    breaks: bool,
    /// The level of the one that is read.
    heading: Option<i32>,
    /// The language and the text.
    code: Option<(String, String)>,
    image: Option<(String, String)>,
    table: Option<(Vec<Alignment>, Vec<Vec<Prose>>)>,
}

impl Reader {
    fn read(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => {
                if let Some((_, code)) = &mut self.code {
                    code.push_str(&text);
                } else {
                    self.text(&text);
                }
            }
            Event::Code(code) => match &mut self.image {
                Some((_, description)) => description.push_str(&code),
                None => self.code_words(&code),
            },
            Event::SoftBreak | Event::HardBreak => self.breaks = true,
            Event::Html(html) | Event::InlineHtml(html) => {
                let tag = html.trim();
                if tag.starts_with("<br") {
                    self.breaks = true;
                } else if !tag.starts_with("<!--") {
                    self.text(html.trim_end_matches('\n'));
                    self.breaks |= html.ends_with('\n');
                }
            }
            Event::Rule => self.block(Content::Rule),
            Event::TaskListMarker(done) => self.marker = Some(Marker::Task(done)),
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph | Tag::HtmlBlock => self.flush(),
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(level as i32);
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.nesting.push(Level::Quote);
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let language = match &kind {
                    CodeBlockKind::Fenced(info) => info.split([' ', ',']).next().unwrap_or(""),
                    CodeBlockKind::Indented => "",
                };
                self.code = Some((language.to_owned(), String::new()));
            }
            Tag::List(first) => {
                self.flush();
                self.lists.push((first, self.blocks.len()));
                self.nesting.push(Level::List(0));
            }
            Tag::Item => {
                self.flush();
                self.marker = Some(match self.lists.last_mut() {
                    Some((Some(next), _)) => {
                        let number = *next;
                        *next += 1;
                        Marker::Number(number)
                    }
                    _ => Marker::Bullet,
                });
            }
            Tag::Table(alignments) => {
                self.flush();
                self.table = Some((alignments, Vec::new()));
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some((_, rows)) = &mut self.table {
                    rows.push(Vec::new());
                }
            }
            Tag::Strong => self.style(Style::Bold),
            Tag::Emphasis => self.style(Style::Italic),
            Tag::Strikethrough => self.style(Style::Strike),
            Tag::Link { dest_url, .. } => self.style(Style::Link(dest_url.into_string())),
            Tag::Image { dest_url, .. } => {
                self.image = Some((dest_url.into_string(), String::new()));
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.flush(),
            TagEnd::Heading(_) => {
                self.flush();
                self.heading = None;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.nesting.pop();
            }
            TagEnd::CodeBlock => {
                if let Some((language, mut code)) = self.code.take() {
                    if code.ends_with('\n') {
                        code.pop();
                    }
                    self.block(if language == "svg" {
                        Content::Svg(code)
                    } else {
                        Content::Code {
                            language,
                            text: code,
                        }
                    });
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.nesting.pop();
                if let Some((Some(next), first)) = self.lists.pop() {
                    // Only now is it known how wide its numbers are.
                    let digits = next.saturating_sub(1).to_string().len();
                    let depth = self.nesting.len();
                    for block in &mut self.blocks[first..] {
                        block.nesting[depth] = Level::List(digits);
                    }
                }
            }
            TagEnd::Item => {
                self.flush();
                if self.marker.is_some() {
                    self.block(Content::Prose(Prose::default()));
                }
            }
            TagEnd::Table => {
                if let Some((alignments, rows)) = self.table.take() {
                    self.block(Content::Table { alignments, rows });
                }
            }
            TagEnd::TableCell => {
                let cell = self.take_prose();
                if let Some(row) = self.table.as_mut().and_then(|(_, rows)| rows.last_mut()) {
                    row.push(cell);
                }
            }
            TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link => {
                if let Some(style) = self.open.pop() {
                    self.spans.push(Span::Close(style));
                }
            }
            TagEnd::Image => {
                let Some((address, description)) = self.image.take() else {
                    return;
                };
                // The network hears of a message only when the user wants it to.
                let is_far = address.starts_with("http://") || address.starts_with("https://");
                if !self.within_line() && !is_far {
                    self.flush();
                    self.block(Content::Image {
                        address,
                        description,
                    });
                    return;
                }
                let says = if description.is_empty() {
                    address.clone()
                } else {
                    description
                };
                if self.open.iter().any(|s| matches!(s, Style::Link(_))) {
                    self.text(&says);
                } else {
                    self.style(Style::Link(address));
                    self.text(&says);
                    self.end(TagEnd::Link);
                }
            }
            _ => {}
        }
    }

    /// Whether what is read now can only be part of a line.
    fn within_line(&self) -> bool {
        self.heading.is_some()
            || self.table.is_some()
            || self.open.iter().any(|s| matches!(s, Style::Link(_)))
    }

    fn style(&mut self, style: Style) {
        self.push(Span::Open(style.clone()));
        self.open.push(style);
    }

    fn push(&mut self, span: Span) {
        let empty = |span: &Span| matches!(span, Span::Open(_) | Span::Close(_));
        if std::mem::take(&mut self.breaks) && !self.spans.iter().all(empty) {
            self.spans.push(Span::Text("\n".to_owned()));
        }
        self.spans.push(span);
    }

    fn text(&mut self, text: &str) {
        if let Some((_, description)) = &mut self.image {
            description.push_str(text);
            return;
        }
        let mut plain = 0;
        for (at, character) in text.char_indices() {
            let Some(index) = (character as u32).checked_sub(FIRST_OBJECT) else {
                continue;
            };
            let within_line = self.within_line();
            let (span, content) = match self.objects.get(index as usize) {
                Some(Object::Formula { latex, display }) => {
                    if *display && !within_line {
                        (None, Some(Content::Formula(latex.trim().to_owned())))
                    } else {
                        (Some(Span::Formula(latex.trim().to_owned())), None)
                    }
                }
                Some(Object::Svg(source)) => (None, Some(Content::Svg(source.clone()))),
                None => continue,
            };
            self.words(&text[plain..at]);
            plain = at + character.len_utf8();
            if let Some(span) = span {
                self.push(span);
            }
            if let Some(content) = content {
                self.flush();
                self.block(content);
            }
        }
        self.words(&text[plain..]);
    }

    /// Text without anything but bare addresses in it, which become links.
    fn words(&mut self, text: &str) {
        let links = if self.in_link() {
            Vec::new()
        } else {
            addresses(text)
        };
        self.linked(text, links, Span::Text);
    }

    /// The same for code, in which only pages and HTML files of the session are links.
    fn code_words(&mut self, text: &str) {
        let links = if self.in_link() {
            Vec::new()
        } else {
            pages(text, true)
        };
        self.linked(text, links, Span::Code);
    }

    fn in_link(&self) -> bool {
        self.open.iter().any(|s| matches!(s, Style::Link(_)))
    }

    fn linked(&mut self, text: &str, links: Vec<(Range<usize>, String)>, span: fn(String) -> Span) {
        let mut done = 0;
        for (at, address) in links {
            if at.start > done {
                self.push(span(text[done..at.start].to_owned()));
            }
            self.style(Style::Link(address));
            self.push(span(text[at.clone()].to_owned()));
            self.end(TagEnd::Link);
            done = at.end;
        }
        if done < text.len() {
            self.push(span(text[done..].to_owned()));
        }
    }

    /// What was read of a line so far; the styles that are open go on in the
    /// next one.
    fn take_prose(&mut self) -> Prose {
        let mut spans = std::mem::take(&mut self.spans);
        self.breaks = false;
        for style in self.open.iter().rev() {
            spans.push(Span::Close(style.clone()));
        }
        self.spans = self.open.iter().cloned().map(Span::Open).collect();
        Prose(spans)
    }

    /// Ends the text before something that is a block of its own.
    fn flush(&mut self) {
        if self.table.is_some() {
            return;
        }
        let prose = self.take_prose();
        if prose.readable().trim().is_empty() {
            return;
        }
        self.block(match self.heading {
            Some(level) => Content::Heading(level, prose),
            None => Content::Prose(prose),
        });
    }

    fn block(&mut self, content: Content) {
        self.blocks.push(Block {
            content,
            nesting: self.nesting.clone(),
            marker: self.marker.take(),
        });
    }
}

/// What of a text leads to a page of the session's machine, and where. `code`: all of it
/// is a name or a command, and no output.
fn pages(text: &str, code: bool) -> Vec<(Range<usize>, String)> {
    // Most say nothing of the kind.
    let named = ["localhost:", "0.0.", "[::", ".htm"];
    if !named.iter().any(|name| text.contains(name)) {
        return Vec::new();
    }
    let starts = text.grapheme_indices(true).map(|(at, _)| at);
    let starts: Vec<usize> = starts.chain([text.len()]).collect();
    let spans = mphant_desk::page_spans(text, code).into_iter();
    spans
        .map(|span| {
            let at = starts[span.start as usize]..starts[span.end as usize];
            (at, span.link)
        })
        .collect()
}

/// The same with all web addresses, in order.
fn addresses(text: &str) -> Vec<(Range<usize>, String)> {
    let mut found = pages(text, false);
    let mut from = 0;
    while let Some((at, length)) = address(&text[from..]) {
        let at = from + at..from + at + length;
        from = at.end;
        if found
            .iter()
            .all(|(other, _)| other.end <= at.start || at.end <= other.start)
        {
            found.push((at.clone(), text[at].to_owned()));
        }
    }
    found.sort_unstable_by_key(|(at, _)| at.start);
    found
}

/// Tells a screen reader of a label's links before it asks for the label. GTK enters the
/// label twice when it asks first, and the app ends with the next question after the label
/// is gone.
fn links_first(label: &gtk::Label) {
    label.connect_realize(|label| {
        let _ = label.first_accessible_child();
    });
}

/// Writes code or what a program said into a label. The pages of the session's machine
/// in it are links: a server says there where it is.
pub fn write_code(label: &gtk::Label, text: &str, open: impl Fn(&str) + 'static) {
    let links = pages(text, false);
    if links.is_empty() {
        return label.set_text(text);
    }
    let mut markup = String::new();
    let mut done = 0;
    for (at, address) in links {
        markup.push_str(&glib::markup_escape_text(&text[done..at.start]));
        markup.push_str("<a href=\"");
        markup.push_str(&glib::markup_escape_text(&address));
        markup.push_str("\">");
        markup.push_str(&glib::markup_escape_text(&text[at.clone()]));
        markup.push_str("</a>");
        done = at.end;
    }
    markup.push_str(&glib::markup_escape_text(&text[done..]));
    label.set_markup(&markup);
    links_first(label);
    label.connect_activate_link(move |_, address| {
        open(address);
        glib::Propagation::Stop
    });
}

/// Where the first bare web address in a text is, and its length: as far as
/// it is ASCII, without the punctuation that ends the sentence around it.
fn address(text: &str) -> Option<(usize, usize)> {
    let start = [text.find("https://"), text.find("http://")]
        .into_iter()
        .flatten()
        .min()?;
    let mut link = &text[start..];
    let end = link
        .find(|c: char| !c.is_ascii_graphic() || matches!(c, '<' | '>' | '"' | '`' | '|'))
        .unwrap_or(link.len());
    link = &link[..end];
    while let Some(last) = link.chars().last() {
        let ends = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' => true,
            ')' => link.matches(')').count() > link.matches('(').count(),
            ']' => link.matches(']').count() > link.matches('[').count(),
            _ => false,
        };
        if !ends {
            break;
        }
        link = &link[..link.len() - 1];
    }
    let scheme = link.find("://")? + 3;
    (link.len() > scheme).then_some((start, link.len()))
}

impl Prose {
    /// The text as one reads it, formulas as they were written.
    fn readable(&self) -> String {
        self.0
            .iter()
            .map(|span| match span {
                Span::Text(text) | Span::Code(text) | Span::Formula(text) => text.as_str(),
                Span::Open(_) | Span::Close(_) => "",
            })
            .collect()
    }
}

/// A Markdown text as it is read out: without its marks, and code, tables and
/// formulas as they were written.
pub fn spoken(source: &str) -> String {
    let parts = blocks(source).into_iter().map(|block| {
        let marker = match block.marker {
            Some(Marker::Number(number)) => format!("{number}. "),
            Some(Marker::Task(true)) => tr("done: ", "完了: ").to_owned(),
            Some(Marker::Task(false)) => tr("to do: ", "未完了: ").to_owned(),
            Some(Marker::Bullet) | None => String::new(),
        };
        let row = |cells: &Vec<Prose>| {
            let cells: Vec<String> = cells.iter().map(Prose::readable).collect();
            cells.join(", ")
        };
        let text = match block.content {
            Content::Prose(prose) | Content::Heading(_, prose) => prose.readable(),
            Content::Code { text, .. } | Content::Formula(text) => text,
            Content::Table { rows, .. } => rows.iter().map(row).collect::<Vec<_>>().join("\n"),
            Content::Svg(_) => tr("Drawing", "図").to_owned(),
            Content::Image {
                address,
                description,
            } => Some(description)
                .filter(|says| !says.is_empty())
                .unwrap_or(address),
            Content::Rule => String::new(),
        };
        marker + &text
    });
    let parts: Vec<String> = parts.filter(|part| !part.trim().is_empty()).collect();
    parts.join("\n")
}

// ── Showing ────────────────────────────────────────────────────────────

/// The size of the text in points, and of a formula on a line of its own.
const TEXT: f32 = 14.0;
const DISPLAY: f32 = 16.0;
/// A drawing's most, in points; the column makes it smaller still.
const WIDTH: f32 = 848.0;
const HEIGHT: f32 = 480.0;

type OnLink = Rc<RefCell<Option<Box<dyn Fn(&str)>>>>;

glib::wrapper! {
    /// A Markdown text. Set anew while it is being written, it keeps the
    /// widgets of all that stayed the same.
    pub struct Markdown(ObjectSubclass<imp::Markdown>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Markdown {
    pub fn new(load: LoadImage) -> Self {
        let view: Self = glib::Object::new();
        let _ = view.imp().load.set(load);
        view
    }

    pub fn set_source(&self, source: &str) {
        if *self.imp().source.borrow() != source {
            self.imp().source.replace(source.to_owned());
            self.imp().show(blocks(source));
        }
    }

    /// The text as it was written.
    pub fn source(&self) -> String {
        self.imp().source.borrow().clone()
    }

    /// Its texts that can be selected, in order. `gap`: before the first.
    pub fn texts(&self, gap: &str) -> Vec<Part> {
        self.imp().texts(gap)
    }

    /// Whether something in it is fetched or drawn after it is on show.
    pub fn has_pictures(&self) -> bool {
        self.imp().has_pictures()
    }

    /// A link was clicked; without this the desktop opens it. Called with
    /// the address as written, which may be a path.
    pub fn on_link(&self, action: impl Fn(&str) + 'static) {
        *self.imp().on_link.borrow_mut() = Some(Box::new(action));
    }
}

/// What the widgets of a block are made with.
struct Look {
    theme: Rc<Theme>,
    /// Pixels a point.
    scale: f32,
    load: LoadImage,
    on_link: OnLink,
    formulas: Formulas,
}

/// The formulas of a text as they were set at its scale, by how they are
/// written and whether they are blocks: a text that grows sets only new ones.
/// None for one that cannot be set.
type Formulas = Rc<RefCell<HashMap<(String, bool), Option<Formula>>>>;

/// A formula as a picture.
#[derive(Clone)]
struct Formula {
    texture: gdk::Texture,
    width: f32,
    height: f32,
    baseline: f32,
    /// What it was set in, when it has other colours, too. One without is
    /// drawn in any.
    colour: Option<gdk::RGBA>,
}

impl Formula {
    /// What its picture is drawn in to be of a colour.
    fn tint(&self, colour: gdk::RGBA) -> Option<gdk::RGBA> {
        self.colour.is_none().then_some(colour)
    }
}

impl Look {
    fn formula(&self, latex: &str, is_block: bool, colour: gdk::RGBA) -> Option<Formula> {
        let has_colours = ["color", r"\href", r"\url"];
        let has_colours = has_colours.iter().any(|command| latex.contains(command));
        let own = has_colours.then_some(colour);
        let key = (latex.to_owned(), is_block);
        let mut known = self.formulas.borrow_mut();
        if let Some(formula) = known.get(&key)
            && formula.as_ref().is_none_or(|formula| formula.colour == own)
        {
            return formula.clone();
        }
        let size = if is_block { DISPLAY } else { TEXT };
        let set = mphant_render::math(latex, is_block, size, bytes(colour), self.scale);
        let formula = set.and_then(|picture| {
            Some(Formula {
                texture: texture_of(&picture)?,
                width: picture.width,
                height: picture.height,
                baseline: picture.baseline,
                colour: own,
            })
        });
        known.insert(key, formula.clone());
        formula
    }
}

/// Draws a picture; with a tint all of it is in that colour.
fn append(
    snapshot: &gtk::Snapshot,
    texture: &gdk::Texture,
    place: &graphene::Rect,
    tint: Option<gdk::RGBA>,
) {
    let Some(tint) = tint else {
        return snapshot.append_texture(texture, place);
    };
    let mut opacity_alone = [0.0; 16];
    opacity_alone[15] = tint.alpha();
    snapshot.push_color_matrix(
        &graphene::Matrix::from_float(opacity_alone),
        &graphene::Vec4::new(tint.red(), tint.green(), tint.blue(), 0.0),
    );
    snapshot.append_texture(texture, place);
    snapshot.pop();
}

/// How far a block is from the one before it.
fn gap(before: &Block, block: &Block) -> i32 {
    let in_list = |block: &Block| matches!(block.nesting.last(), Some(Level::List(_)));
    if matches!(block.content, Content::Heading(..)) {
        20
    } else if matches!(before.content, Content::Heading(..)) {
        6
    } else if in_list(block) && (block.marker.is_some() || in_list(before)) && in_list(before) {
        4
    } else {
        12
    }
}

/// What is copied of a label, from one character to another: a formula as it
/// was written.
pub fn copied(label: &gtk::Label, from: usize, to: usize) -> String {
    let line = label.parent().and_downcast::<Line>();
    line.map_or_else(
        || label.text().chars().take(to).skip(from).collect(),
        |line| line.imp().selected(from, to),
    )
}

impl Block {
    /// The mark of the item it begins, as plain text.
    fn mark(&self) -> String {
        let is_list = |level: &&Level| matches!(level, Level::List(_));
        let depth = self.nesting.iter().filter(is_list).count();
        let mark = match self.marker {
            None => return String::new(),
            Some(Marker::Bullet) => "• ".to_owned(),
            Some(Marker::Number(number)) => format!("{number}. "),
            Some(Marker::Task(true)) => "[x] ".to_owned(),
            Some(Marker::Task(false)) => "[ ] ".to_owned(),
        };
        "  ".repeat(depth.saturating_sub(1)) + &mark
    }

    /// Whether its look is more than what style sheets say, so that another
    /// theme or screen needs it made anew.
    fn is_drawn(&self) -> bool {
        let drawn = |prose: &Prose| {
            prose
                .0
                .iter()
                .any(|s| matches!(s, Span::Formula(_) | Span::Code(_)))
        };
        match &self.content {
            Content::Prose(prose) | Content::Heading(_, prose) => drawn(prose),
            Content::Table { rows, .. } => rows.iter().flatten().any(drawn),
            Content::Formula(_) | Content::Svg(_) => true,
            Content::Code { .. } | Content::Image { .. } | Content::Rule => false,
        }
    }

    fn widget(&self, before: Option<&Block>, look: &Look) -> gtk::Widget {
        let gap = before.map_or(0, |before| gap(before, self));
        let content = self.content(look);
        content.set_hexpand(true);
        content.set_margin_top(gap);
        if self.nesting.is_empty() {
            return content;
        }
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        for (depth, level) in self.nesting.iter().enumerate() {
            match level {
                Level::Quote => {
                    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    bar.add_css_class("md-quote");
                    // One bar for all of a quote, and none in the gap
                    // before it.
                    let goes_on = before
                        .is_some_and(|b| b.nesting.get(..=depth) == self.nesting.get(..=depth));
                    bar.set_margin_top(if goes_on { 0 } else { gap });
                    line.append(&bar);
                }
                Level::List(digits) => {
                    let marker = self.marker.filter(|_| depth + 1 == self.nesting.len());
                    let place = marker_widget(marker);
                    let width = if *digits == 0 {
                        20
                    } else {
                        14 + 8 * *digits as i32
                    };
                    place.set_size_request(width, -1);
                    place.set_margin_top(gap);
                    line.append(&place);
                }
            }
        }
        line.append(&content);
        line.upcast()
    }

    fn content(&self, look: &Look) -> gtk::Widget {
        let quoted = self.nesting.contains(&Level::Quote);
        match &self.content {
            Content::Prose(prose) => line_of(prose, "md-text", quoted, look).upcast(),
            Content::Heading(level, prose) => {
                let heading = line_of(prose, "md-heading", quoted, look);
                heading.set_accessible_role(gtk::AccessibleRole::Heading);
                heading.update_property(&[gtk::accessible::Property::Level(*level)]);
                heading.upcast()
            }
            Content::Code { language, text } => code_block(text, language, &look.on_link),
            Content::Table { alignments, rows } => table(alignments, rows, look),
            Content::Formula(latex) => {
                let colour = if quoted {
                    look.theme.secondary
                } else {
                    look.theme.ink
                };
                match look.formula(latex, true, colour) {
                    Some(formula) => {
                        let tint = formula.tint(colour);
                        let drawing = Drawing::new(formula.texture, formula.width, formula.height);
                        drawing.imp().tint.set(tint);
                        drawing.set_halign(gtk::Align::Center);
                        with_copy(&drawing, latex, latex)
                    }
                    None => code_block(latex, "latex", &look.on_link),
                }
            }
            Content::Svg(source) => svg(source, look),
            Content::Image {
                address,
                description,
            } => image(address, description, look),
            Content::Rule => {
                let rule = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                rule.add_css_class("md-rule");
                rule.upcast()
            }
        }
    }
}

fn marker_widget(marker: Option<Marker>) -> gtk::Widget {
    let text = match marker {
        None => String::new(),
        Some(Marker::Bullet) => "•".to_owned(),
        Some(Marker::Number(number)) => format!("{number}."),
        Some(Marker::Task(done)) => {
            let slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let check: gtk::Box = glib::Object::builder()
                .property("accessible-role", gtk::AccessibleRole::Checkbox)
                .build();
            check.add_css_class("md-task");
            check.set_valign(gtk::Align::Start);
            check.set_hexpand(false);
            if done {
                let mark = Icon::new("check", 10);
                mark.set_hexpand(true);
                check.append(&mark);
                check.add_css_class("done");
            }
            check.update_state(&[gtk::accessible::State::Checked(if done {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            })]);
            slot.append(&check);
            return slot.upcast();
        }
    };
    let label = gtk::Label::new(Some(&text));
    label.add_css_class("md-marker");
    label.set_xalign(0.0);
    label.set_valign(gtk::Align::BaselineFill);
    label.upcast()
}

fn line_of(prose: &Prose, class: &str, quoted: bool, look: &Look) -> Line {
    let colour = if quoted {
        look.theme.secondary
    } else {
        look.theme.ink
    };
    let line = Line::new(prose, colour, look);
    line.label().add_css_class(class);
    if quoted {
        line.label().add_css_class("md-quoted");
    }
    line.set_valign(gtk::Align::BaselineFill);
    line
}

/// Code scrolls sideways rather than wrap. Its language stands over it.
fn code_block(code: &str, language: &str, on_link: &OnLink) -> gtk::Widget {
    let label = gtk::Label::new(None);
    let on_link = on_link.clone();
    write_code(&label, code, move |address| {
        if let Some(open) = &*on_link.borrow() {
            open(address);
        }
    });
    label.set_xalign(0.0);
    label.set_selectable(true);
    label.set_focusable(false);
    label.add_css_class("md-code-text");
    let block: gtk::Box = glib::Object::builder()
        .property("orientation", gtk::Orientation::Vertical)
        .property("accessible-role", gtk::AccessibleRole::Group)
        .build();
    let says = tr("Code", "コード");
    block.update_property(&[gtk::accessible::Property::Label(&if language.is_empty() {
        says.to_owned()
    } else {
        format!("{says}, {language}")
    })]);
    block.add_css_class("md-code");
    if !language.is_empty() {
        let name = gtk::Label::new(Some(language));
        name.set_xalign(0.0);
        name.add_css_class("md-code-language");
        block.append(&name);
    }
    block.append(&sideways(&label));
    with_copy(&block, code, "")
}

fn sideways(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
    scroller.set_propagate_natural_height(true);
    scroller.set_propagate_natural_width(true);
    scroller.set_child(Some(child));
    scroller
}

/// A block with a button over its corner that copies what it was written as,
/// there while the pointer is over the block.
fn with_copy(child: &impl IsA<gtk::Widget>, source: &str, name: &str) -> gtk::Widget {
    let says = tr("Copy", "コピー");
    let button = icon::button("copy", icon::SMALL, says);
    button.add_css_class("md-copy");
    button.set_halign(gtk::Align::End);
    button.set_valign(gtk::Align::Start);
    button.set_focusable(false);
    let source = source.to_owned();
    button.connect_clicked(move |button| {
        button.clipboard().set_text(&source);
        icon::set_button(button, "check", tr("Copied", "コピーしました"));
        let button = button.downgrade();
        glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
            if let Some(button) = button.upgrade() {
                icon::set_button(&button, "copy", says);
            }
        });
    });
    if !name.is_empty() {
        child
            .as_ref()
            .update_property(&[gtk::accessible::Property::Label(name)]);
        // A picture has no text to select: a click on it copies, too.
        let click = gtk::GestureClick::new();
        let copy = button.downgrade();
        click.connect_released(move |_, _, _, _| {
            if let Some(copy) = copy.upgrade() {
                copy.emit_clicked();
            }
        });
        child.as_ref().add_controller(click);
    }
    let block = gtk::Overlay::new();
    block.add_css_class("md-block");
    block.set_child(Some(child));
    block.add_overlay(&button);
    block.upcast()
}

fn table(alignments: &[Alignment], rows: &[Vec<Prose>], look: &Look) -> gtk::Widget {
    /// A column is not made narrower than this many characters, unless it
    /// has no more; then the table scrolls.
    const NARROWEST: usize = 12;
    let grid = gtk::Grid::new();
    grid.set_accessible_role(gtk::AccessibleRole::Table);
    for (row, cells) in rows.iter().enumerate() {
        for (column, cell) in cells.iter().enumerate() {
            let class = if row == 0 { "md-heading" } else { "md-text" };
            let line = line_of(cell, class, false, look);
            line.set_accessible_role(if row == 0 {
                gtk::AccessibleRole::ColumnHeader
            } else {
                gtk::AccessibleRole::Cell
            });
            let longest = cell.readable().width();
            line.label().set_width_chars(longest.min(NARROWEST) as i32);
            let (align, justify) = match alignments.get(column) {
                Some(Alignment::Right) => (1.0, gtk::Justification::Right),
                Some(Alignment::Center) => (0.5, gtk::Justification::Center),
                _ => (0.0, gtk::Justification::Left),
            };
            line.label().set_xalign(align);
            line.label().set_justify(justify);
            line.add_css_class("md-cell");
            if row > 0 {
                line.add_css_class("below");
            }
            if row == 0 {
                line.add_css_class("head");
            }
            grid.attach(&line, column as i32, row as i32, 1, 1);
        }
    }
    let table: Table = glib::Object::new();
    table.add_css_class("md-table");
    table.set_overflow(gtk::Overflow::Hidden);
    sideways(&grid).set_parent(&table);
    let _ = table.imp().0.set(grid);
    table.set_halign(gtk::Align::Start);
    table.upcast()
}

glib::wrapper! {
    /// As high as its grid is at its width. A scroller by itself is as high
    /// as the grid would be at its narrowest.
    pub struct Table(ObjectSubclass<imp::Table>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// A drawing in its place, as large as it says it is, until it is drawn:
/// one with text can take a while. What cannot be drawn is shown as code.
fn svg(source: &str, look: &Look) -> gtk::Widget {
    let drawing: Drawing = glib::Object::new();
    drawing.set_halign(gtk::Align::Start);
    if let Some((width, height)) = svg_size(source) {
        drawing.show(None, width, height);
    }
    let place = gtk::Box::new(gtk::Orientation::Vertical, 0);
    place.append(&with_copy(&drawing, source, tr("Drawing", "図")));

    let (weak, source) = (place.downgrade(), source.to_owned());
    let (palette, scale) = (look.theme.drawing(), look.scale);
    let on_link = look.on_link.clone();
    glib::spawn_future_local(async move {
        let text = source.clone();
        let drawn = gio::spawn_blocking(move || {
            let picture = mphant_render::svg(&text, WIDTH, scale, &palette)?;
            Some((texture_of(&picture)?, picture.width, picture.height))
        });
        match drawn.await.ok().flatten() {
            Some((texture, width, height)) => drawing.show(Some(texture), width, height),
            None => {
                if let Some(place) = weak.upgrade() {
                    if let Some(block) = place.first_child() {
                        place.remove(&block);
                    }
                    place.append(&code_block(&source, "svg", &on_link));
                }
            }
        }
    });
    place.upcast()
}

/// The size a drawing says it has in its first tag.
fn svg_size(source: &str) -> Option<(f32, f32)> {
    let tag = &source[..source.find('>')?];
    let value = |name: &str| {
        tag.match_indices(name).find_map(|(at, _)| {
            let rest = tag[at + name.len()..].trim_start().strip_prefix('=')?;
            let rest = rest.trim_start();
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let own = tag[..at].ends_with(char::is_whitespace);
            own.then(|| rest[1..].split(quote).next()).flatten()
        })
    };
    let length = |name: &str| {
        let text = value(name)?.trim();
        let points = text.strip_suffix("px").unwrap_or(text).parse::<f32>();
        points.ok().filter(|points| *points > 0.0)
    };
    if let (Some(width), Some(height)) = (length("width"), length("height")) {
        return Some((width, height));
    }
    let numbers: Vec<f32> = value("viewBox")?
        .split([' ', ',', '\n', '\t'])
        .filter_map(|number| number.parse().ok())
        .collect();
    match numbers[..] {
        [_, _, width, height] if width > 0.0 && height > 0.0 => Some((width, height)),
        _ => None,
    }
}

fn texture_of(picture: &Picture) -> Option<gdk::Texture> {
    gdk::Texture::from_bytes(&glib::Bytes::from(&picture.png)).ok()
}

/// An image, its description until it is there and when it cannot be.
fn image(address: &str, description: &str, look: &Look) -> gtk::Widget {
    let place = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let says = if description.is_empty() {
        address
    } else {
        description
    };
    let note = gtk::Label::new(Some(says));
    note.set_xalign(0.0);
    note.set_wrap(true);
    note.add_css_class("md-note");
    place.append(&note);
    let (weak, says) = (place.downgrade(), says.to_owned());
    (look.load)(
        address,
        Box::new(move |texture| {
            if let (Some(place), Some(texture)) = (weak.upgrade(), texture) {
                let (width, height) = (texture.width() as f32, texture.height() as f32);
                let drawing = Drawing::new(texture, width, height);
                drawing.set_halign(gtk::Align::Start);
                drawing.add_css_class("md-image");
                drawing.set_overflow(gtk::Overflow::Hidden);
                drawing.update_property(&[gtk::accessible::Property::Label(&says)]);
                while let Some(child) = place.first_child() {
                    place.remove(&child);
                }
                place.append(&drawing);
            }
        }),
    );
    place.upcast()
}

glib::wrapper! {
    /// A picture as large as it is, or as fits.
    pub struct Drawing(ObjectSubclass<imp::Drawing>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Drawing {
    fn new(texture: gdk::Texture, width: f32, height: f32) -> Self {
        let drawing: Self = glib::Object::new();
        drawing.show(Some(texture), width, height);
        drawing
    }

    /// Without a texture yet, it keeps its place free.
    fn show(&self, texture: Option<gdk::Texture>, width: f32, height: f32) {
        let fit = (WIDTH / width).min(HEIGHT / height).min(1.0);
        self.imp().size.set((width * fit, height * fit));
        self.imp().texture.replace(texture);
        self.queue_resize();
        self.queue_draw();
    }
}

glib::wrapper! {
    /// A label whose formulas and inline code are drawn with it. The label
    /// lays out, selects, copies and speaks the text; a formula is a gap in
    /// it as large as its picture.
    pub struct Line(ObjectSubclass<imp::Line>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// Stands for a formula in a label's text.
const GAP: char = '\u{fffc}';

/// A formula in a line.
struct Inline {
    /// The byte of the label's text it stands at.
    at: usize,
    latex: String,
    formula: Formula,
}

impl Line {
    fn new(prose: &Prose, colour: gdk::RGBA, look: &Look) -> Self {
        let mut markup = String::new();
        let mut text = String::new();
        let mut code = Vec::new();
        let mut formulas = Vec::new();
        for (index, span) in prose.0.iter().enumerate() {
            match span {
                Span::Text(part) => {
                    let part = part.replace(GAP, "\u{fffd}");
                    // Code can be a link.
                    let is_link = |span: &&Span| {
                        matches!(
                            span,
                            Span::Open(Style::Link(_)) | Span::Close(Style::Link(_))
                        )
                    };
                    let is_code = |span: Option<&Span>| matches!(span, Some(Span::Code(_)));
                    let after_code = is_code(prose.0[..index].iter().rev().find(|s| !is_link(s)));
                    let before_code = is_code(prose.0[index + 1..].iter().find(|s| !is_link(s)));
                    // The fill of code takes from the space beside it.
                    let wider = "<span letter_spacing=\"3072\"> </span>";
                    let mut middle = part.as_str();
                    if let Some(rest) = middle.strip_prefix(' ')
                        && after_code
                    {
                        markup.push_str(wider);
                        middle = rest;
                    }
                    let before = middle.strip_suffix(' ');
                    match before.filter(|_| before_code) {
                        Some(rest) => {
                            markup.push_str(&glib::markup_escape_text(rest));
                            markup.push_str(wider);
                        }
                        None => markup.push_str(&glib::markup_escape_text(middle)),
                    }
                    text.push_str(&part);
                }
                Span::Code(part) => {
                    markup.push_str("<span size=\"9600\" font_family=\"");
                    markup.push_str(&glib::markup_escape_text(&look.theme.mono));
                    markup.push_str("\">");
                    markup.push_str(&glib::markup_escape_text(part));
                    markup.push_str("</span>");
                    let (from, to) = (text.len(), text.len() + part.len());
                    match code.last_mut() {
                        // A link begins or ends within it.
                        Some((_, end)) if *end == from => *end = to,
                        _ => code.push((from, to)),
                    }
                    text.push_str(part);
                }
                Span::Formula(latex) => {
                    if let Some(formula) = look.formula(latex, false, colour) {
                        formulas.push(Inline {
                            at: text.len(),
                            latex: latex.clone(),
                            formula,
                        });
                        markup.push(GAP);
                        text.push(GAP);
                    } else {
                        // What it cannot draw is shown as it was written.
                        markup.push_str("<tt>");
                        markup.push_str(&glib::markup_escape_text(latex));
                        markup.push_str("</tt>");
                        text.push_str(latex);
                    }
                }
                Span::Open(style) => match style {
                    Style::Bold => markup.push_str("<b>"),
                    Style::Italic => markup.push_str("<i>"),
                    Style::Strike => markup.push_str("<s>"),
                    Style::Link(address) => {
                        markup.push_str("<a href=\"");
                        markup.push_str(&glib::markup_escape_text(address));
                        markup.push_str("\">");
                    }
                },
                Span::Close(style) => markup.push_str(match style {
                    Style::Bold => "</b>",
                    Style::Italic => "</i>",
                    Style::Strike => "</s>",
                    Style::Link(_) => "</a>",
                }),
            }
        }

        let line: Self = glib::Object::new();
        let label = line.label();
        label.set_markup(&markup);
        if !formulas.is_empty() {
            let attributes = crate::widgets::unhyphenated();
            let units = |points: f32| (points * pango::SCALE as f32).round() as i32;
            for Inline { at, formula, .. } in &formulas {
                let place = pango::Rectangle::new(
                    0,
                    -units(formula.baseline),
                    units(formula.width),
                    units(formula.height),
                );
                let mut shape = pango::AttrShape::new(&place, &place);
                shape.set_start_index(*at as u32);
                shape.set_end_index((at + GAP.len_utf8()) as u32);
                attributes.insert(shape);
            }
            label.set_attributes(Some(&attributes));
        }
        if markup.contains("<a href=") {
            links_first(label);
        }
        let on_link = look.on_link.clone();
        label.connect_activate_link(move |_, address| match &*on_link.borrow() {
            Some(open) => {
                open(address);
                glib::Propagation::Stop
            }
            None => glib::Propagation::Proceed,
        });
        if !formulas.is_empty() {
            let weak = line.downgrade();
            label.connect_copy_clipboard(move |label| {
                if let Some(line) = weak.upgrade()
                    && let Some((from, to)) = label.selection_bounds()
                {
                    label.stop_signal_emission_by_name("copy-clipboard");
                    let text = line.imp().selected(from as usize, to as usize);
                    label.clipboard().set_text(&text);
                }
            });
        }
        let _ = line.imp().drawn.set(imp::Drawn {
            formulas,
            colour,
            scale: look.scale,
            code,
        });
        line
    }

    fn label(&self) -> &gtk::Label {
        &self.imp().label
    }
}

mod imp {
    use std::cell::{Cell, OnceCell};

    use super::*;

    // ── The whole text ─────────────────────────────────────────────────

    pub struct Markdown {
        pub load: OnceCell<LoadImage>,
        pub on_link: OnLink,
        pub source: RefCell<String>,
        formulas: Formulas,
        blocks: RefCell<Vec<(Block, gtk::Widget)>>,
        scale: Cell<f64>,
        screen: RefCell<Option<(gdk::Surface, glib::SignalHandlerId)>>,
    }

    impl Default for Markdown {
        fn default() -> Self {
            Self {
                load: OnceCell::new(),
                on_link: OnLink::default(),
                source: RefCell::default(),
                formulas: Formulas::default(),
                blocks: RefCell::default(),
                scale: Cell::new(1.0),
                screen: RefCell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Markdown {
        const NAME: &'static str = "MphMarkdown";
        type Type = super::Markdown;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for Markdown {
        fn constructed(&self) {
            self.parent_constructed();
            let view = self.obj();
            view.set_orientation(gtk::Orientation::Vertical);
            theme::watch(&*view, |view| view.imp().draw_again());
            // It gets its text before its place, which is likely to be in the
            // app's window.
            let windows = gtk::Window::list_toplevels().into_iter();
            let mut surfaces = windows.filter_map(|window| window.native()?.surface());
            if let Some(surface) = surfaces.next() {
                self.scale.set(surface.scale());
            }
        }
    }

    impl WidgetImpl for Markdown {
        fn realize(&self) {
            self.parent_realize();
            let Some(surface) = self.obj().native().and_then(|native| native.surface()) else {
                return;
            };
            self.set_scale(surface.scale());
            let weak = self.obj().downgrade();
            let handler = surface.connect_scale_notify(move |surface| {
                if let Some(view) = weak.upgrade() {
                    view.imp().set_scale(surface.scale());
                }
            });
            self.screen.replace(Some((surface, handler)));
        }

        fn unrealize(&self) {
            if let Some((surface, handler)) = self.screen.take() {
                surface.disconnect(handler);
            }
            self.parent_unrealize();
        }
    }

    impl BoxImpl for Markdown {}

    impl Markdown {
        fn look(&self) -> Look {
            Look {
                theme: theme::now(),
                scale: self.scale.get() as f32,
                load: self
                    .load
                    .get()
                    .expect("a Markdown is made with its loader")
                    .clone(),
                on_link: self.on_link.clone(),
                formulas: self.formulas.clone(),
            }
        }

        pub(super) fn show(&self, fresh: Vec<Block>) {
            let view = self.obj();
            let look = self.look();
            let mut shown = self.blocks.borrow_mut();
            let same = shown
                .iter()
                .zip(&fresh)
                .take_while(|((old, _), new)| old == *new)
                .count();
            for (_, widget) in shown.drain(same..) {
                view.remove(&widget);
            }
            for block in fresh.into_iter().skip(same) {
                let widget = block.widget(shown.last().map(|(before, _)| before), &look);
                view.append(&widget);
                shown.push((block, widget));
            }
        }

        pub(super) fn texts(&self, first: &str) -> Vec<Part> {
            let blocks = self.blocks.borrow();
            let mut texts = Vec::new();
            for (index, (block, widget)) in blocks.iter().enumerate() {
                let before = index.checked_sub(1).map(|index| &blocks[index].0);
                let joins = before.is_some_and(|before| super::gap(before, block) == 4);
                let columns = match &block.content {
                    Content::Table { rows, .. } => rows.first().map_or(1, Vec::len).max(1),
                    _ => 1,
                };
                for (cell, label) in selecting::labels(widget).into_iter().enumerate() {
                    let gap = match cell {
                        0 if texts.is_empty() => first,
                        0 if joins => "\n",
                        0 => "\n\n",
                        cell if cell % columns == 0 => "\n",
                        _ => "\t",
                    };
                    texts.push(Part::Text(Text {
                        label,
                        gap: gap.to_owned(),
                        mark: if cell == 0 {
                            block.mark()
                        } else {
                            String::new()
                        },
                    }));
                }
                if let Content::Formula(latex) = &block.content {
                    texts.push(Part::Source(format!("$${latex}$$")));
                }
            }
            texts
        }

        pub(super) fn has_pictures(&self) -> bool {
            let is_late =
                |content: &Content| matches!(content, Content::Svg(_) | Content::Image { .. });
            let blocks = self.blocks.borrow();
            blocks.iter().any(|(block, _)| is_late(&block.content))
        }

        fn set_scale(&self, scale: f64) {
            if self.scale.replace(scale) != scale {
                self.formulas.borrow_mut().clear();
                self.draw_again();
            }
        }

        /// Formulas and drawings in the colours and pixels of now.
        fn draw_again(&self) {
            let view = self.obj();
            let look = self.look();
            let mut shown = self.blocks.borrow_mut();
            for index in 0..shown.len() {
                let (before, rest) = shown.split_at_mut(index);
                let before = before.last();
                let (block, widget) = &mut rest[0];
                if block.is_drawn() {
                    let fresh = block.widget(before.map(|(block, _)| block), &look);
                    view.insert_child_after(&fresh, before.map(|(_, widget)| widget));
                    view.remove(widget);
                    *widget = fresh;
                }
            }
        }
    }

    // ── A picture ──────────────────────────────────────────────────────

    #[derive(Default)]
    pub struct Drawing {
        pub texture: RefCell<Option<gdk::Texture>>,
        /// All of it is drawn in this colour, if there is one.
        pub tint: Cell<Option<gdk::RGBA>>,
        pub size: Cell<(f32, f32)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Drawing {
        const NAME: &'static str = "MphDrawing";
        type Type = super::Drawing;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::Img);
        }
    }

    impl ObjectImpl for Drawing {}

    impl WidgetImpl for Drawing {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, space: i32) -> (i32, i32, i32, i32) {
            let (width, height) = self.size.get();
            if orientation == gtk::Orientation::Horizontal {
                return (0, width.ceil() as i32, -1, -1);
            }
            let fit = if space < 0 || width <= 0.0 {
                1.0
            } else {
                (space as f32 / width).min(1.0)
            };
            let height = (height * fit).ceil() as i32;
            // Of no known width it may be drawn as small as one likes.
            let least = if space < 0 { 0 } else { height };
            (least, height, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let texture = self.texture.borrow();
            let Some(texture) = &*texture else {
                return;
            };
            let (width, height) = self.size.get();
            let fit = (self.obj().width() as f32 / width).min(1.0);
            let place = graphene::Rect::new(0.0, 0.0, width * fit, height * fit);
            append(snapshot, texture, &place, self.tint.get());
        }
    }

    // ── A table ────────────────────────────────────────────────────────

    #[derive(Default)]
    pub struct Table(pub OnceCell<gtk::Grid>);

    #[glib::object_subclass]
    impl ObjectSubclass for Table {
        const NAME: &'static str = "MphMarkdownTable";
        type Type = super::Table;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Table {
        fn dispose(&self) {
            if let Some(scroller) = self.obj().first_child() {
                scroller.unparent();
            }
        }
    }

    impl WidgetImpl for Table {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, space: i32) -> (i32, i32, i32, i32) {
            let Some(grid) = self.0.get() else {
                return (0, 0, -1, -1);
            };
            let (least, wide, ..) = grid.measure(gtk::Orientation::Horizontal, -1);
            if orientation == gtk::Orientation::Horizontal {
                return (0, wide, -1, -1);
            }
            let space = if space < 0 { wide } else { space.max(least) };
            let (_, height, ..) = grid.measure(gtk::Orientation::Vertical, space);
            (height, height, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            if let Some(scroller) = self.obj().first_child() {
                scroller.measure(gtk::Orientation::Horizontal, -1);
                scroller.size_allocate(&gtk::Allocation::new(0, 0, width, height), -1);
            }
        }
    }

    // ── A line of text ─────────────────────────────────────────────────

    pub struct Drawn {
        pub(super) formulas: Vec<Inline>,
        /// Of the text.
        pub(super) colour: gdk::RGBA,
        /// Pixels a point in the formulas' pictures.
        pub(super) scale: f32,
        /// From and to which byte of the text.
        pub(super) code: Vec<(usize, usize)>,
    }

    #[derive(Default)]
    pub struct Line {
        pub label: gtk::Label,
        pub drawn: OnceCell<Drawn>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Line {
        const NAME: &'static str = "MphMarkdownLine";
        type Type = super::Line;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_layout_manager_type::<gtk::BinLayout>();
            class.set_accessible_role(gtk::AccessibleRole::Generic);
        }
    }

    impl ObjectImpl for Line {
        fn constructed(&self) {
            self.parent_constructed();
            let label = &self.label;
            label.set_xalign(0.0);
            label.set_yalign(0.0);
            label.set_valign(gtk::Align::BaselineFill);
            crate::widgets::wrap(label);
            label.set_selectable(true);
            label.set_focusable(false);
            label.set_parent(&*self.obj());
        }

        fn dispose(&self) {
            self.label.unparent();
        }
    }

    impl WidgetImpl for Line {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let Some(drawn) = self.drawn.get() else {
                return;
            };
            if drawn.code.is_empty() && drawn.formulas.is_empty() {
                self.parent_snapshot(snapshot);
                return;
            }
            let layout = self.label.layout();
            let (left, top) = self.label.layout_offsets();
            let origin = self
                .label
                .compute_point(&*self.obj(), &graphene::Point::new(left as f32, top as f32))
                .unwrap_or_else(graphene::Point::zero);
            let points = |units: i32| units as f32 / pango::SCALE as f32;
            // A picture's pixels on the screen's.
            let whole = |point: f32| (point * drawn.scale).round() / drawn.scale;

            // Each line on show: its first byte, the one behind it, and its
            // baseline.
            let mut lines = Vec::new();
            let mut iter = layout.iter();
            loop {
                if let Some(line) = iter.line_readonly() {
                    let baseline = origin.y() + points(iter.baseline());
                    let (_, extents) = iter.line_extents();
                    lines.push((line, origin.x() + points(extents.x()), baseline));
                }
                if !iter.next_line() {
                    break;
                }
            }

            for (from, to) in &drawn.code {
                for (line, x, baseline) in &lines {
                    let start = line.start_index() as usize;
                    let (from, to) = (
                        *from.max(&start),
                        *to.min(&(start + line.length() as usize)),
                    );
                    if from >= to {
                        continue;
                    }
                    let edges = [from, to].map(|at| points(line.index_to_x(at as i32, false)));
                    let (begin, end) = (edges[0].min(edges[1]), edges[0].max(edges[1]));
                    let fill = graphene::Rect::new(
                        x + begin - 2.0,
                        baseline - 13.0,
                        end - begin + 4.0,
                        17.0,
                    );
                    snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(fill, 4.0));
                    snapshot.append_color(&theme::now().fill, &fill);
                    snapshot.pop();
                }
            }
            self.parent_snapshot(snapshot);
            for Inline { at, formula, .. } in &drawn.formulas {
                for (line, x, baseline) in &lines {
                    let start = line.start_index() as usize;
                    if !(start..start + line.length() as usize).contains(at) {
                        continue;
                    }
                    let place = graphene::Rect::new(
                        whole(x + points(line.index_to_x(*at as i32, false))),
                        whole(baseline - formula.baseline),
                        formula.width,
                        formula.height,
                    );
                    let tint = formula.tint(drawn.colour);
                    append(snapshot, &formula.texture, &place, tint);
                }
            }
        }
    }

    impl Line {
        /// The label's text between two characters, with the formulas as
        /// they were written.
        pub fn selected(&self, from: usize, to: usize) -> String {
            let text = self.label.text();
            let formulas = self.drawn.get().map_or(&[][..], |drawn| &drawn.formulas);
            let mut selected = String::new();
            for (at, character) in text.char_indices().take(to).skip(from) {
                match formulas.iter().find(|formula| formula.at == at) {
                    Some(formula) => {
                        selected.push('$');
                        selected.push_str(&formula.latex);
                        selected.push('$');
                    }
                    None => selected.push(character),
                }
            }
            selected
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prose(text: &str) -> Prose {
        Prose(vec![Span::Text(text.to_owned())])
    }

    fn code(language: &str, text: &str) -> Content {
        Content::Code {
            language: language.into(),
            text: text.into(),
        }
    }

    fn contents(source: &str) -> Vec<Content> {
        blocks(source).into_iter().map(|b| b.content).collect()
    }

    fn only_prose(source: &str) -> Vec<Span> {
        match contents(source).pop() {
            Some(Content::Prose(Prose(spans))) => spans,
            other => panic!("not one paragraph: {other:?}"),
        }
    }

    #[test]
    fn lists_keep_their_nesting_and_their_marks() {
        let source = "9. nine\n10. ten\n    - [x] done\n    - [ ] open\n\n      more\n\nafter";
        let read: Vec<(String, Vec<Level>, Option<Marker>)> = blocks(source)
            .into_iter()
            .map(|block| match block.content {
                Content::Prose(prose) => (prose.readable(), block.nesting, block.marker),
                other => panic!("{other:?}"),
            })
            .collect();
        let (numbers, bullets) = (Level::List(2), Level::List(0));
        assert_eq!(
            read,
            [
                ("nine".into(), vec![numbers], Some(Marker::Number(9))),
                ("ten".into(), vec![numbers], Some(Marker::Number(10))),
                (
                    "done".into(),
                    vec![numbers, bullets],
                    Some(Marker::Task(true))
                ),
                (
                    "open".into(),
                    vec![numbers, bullets],
                    Some(Marker::Task(false))
                ),
                ("more".into(), vec![numbers, bullets], None),
                ("after".into(), vec![], None),
            ]
        );
    }

    #[test]
    fn a_table_has_cells_with_markup_and_formulas() {
        let source = "| 名前 | 式 |\n|:--|--:|\n| `a|b` | $x|y$ |\n| c | 2 |";
        let source = source.replace("`a|b`", "`a\\|b`");
        let Some(Content::Table { alignments, rows }) = contents(&source).pop() else {
            panic!("no table");
        };
        assert_eq!(alignments, [Alignment::Left, Alignment::Right]);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], [prose("名前"), prose("式")]);
        assert_eq!(rows[1][0], Prose(vec![Span::Code("a|b".into())]));
        assert_eq!(rows[1][1], Prose(vec![Span::Formula("x|y".into())]));
    }

    #[test]
    fn formulas_stand_in_the_text_or_by_themselves() {
        let source = "The **sum $a_1$** is\n$$\\sum_i a_i$$\nand costs $5 or $6.";
        assert_eq!(
            contents(source),
            [
                Content::Prose(Prose(vec![
                    Span::Text("The ".into()),
                    Span::Open(Style::Bold),
                    Span::Text("sum ".into()),
                    Span::Formula("a_1".into()),
                    Span::Close(Style::Bold),
                    Span::Text(" is".into()),
                ])),
                Content::Formula("\\sum_i a_i".into()),
                Content::Prose(prose("and costs $5 or $6.")),
            ]
        );
    }

    #[test]
    fn drawings_are_taken_from_the_text_and_from_code() {
        let svg = "<svg viewBox=\"0 0 1 1\">\n\n<rect/></svg>";
        assert_eq!(
            contents(&format!("Before\n\n{svg}\nafter")),
            [
                Content::Prose(prose("Before")),
                Content::Svg(svg.into()),
                Content::Prose(prose("after")),
            ]
        );
        assert_eq!(
            contents(&format!("```svg\n{svg}\n```")),
            [Content::Svg(svg.into())]
        );
        // One that is shown as code, and one that is still being written.
        assert_eq!(
            contents(&format!("```html\n{svg}\n```")),
            [code("html", svg)]
        );
        assert!(!contents("<svg>\n<rect/>").contains(&Content::Svg("<svg>\n<rect/>".into())));
    }

    #[test]
    fn code_that_is_still_open_is_code() {
        assert_eq!(
            contents("See:\n```rust\nlet x = 1;"),
            [Content::Prose(prose("See:")), code("rust", "let x = 1;")]
        );
    }

    #[test]
    fn an_image_is_a_block_and_in_a_cell_a_link() {
        assert_eq!(
            contents("Look: ![a plot](out/plot.png) here"),
            [
                Content::Prose(prose("Look: ")),
                Content::Image {
                    address: "out/plot.png".into(),
                    description: "a plot".into(),
                },
                Content::Prose(prose(" here")),
            ]
        );
        let Some(Content::Table { rows, .. }) = contents("| a |\n|---|\n| ![p](p.png) |").pop()
        else {
            panic!("no table");
        };
        assert_eq!(rows[1][0].0[0], Span::Open(Style::Link("p.png".into())));
    }

    #[test]
    fn an_image_from_the_network_is_a_link() {
        let link = |address: &str, says: &str| {
            let style = Style::Link(address.into());
            [
                Span::Open(style.clone()),
                Span::Text(says.into()),
                Span::Close(style),
            ]
        };
        let (plot, ci) = ("https://a.example/plot.png", "https://ci.example");
        assert_eq!(
            only_prose(&format!("![a plot]({plot})")),
            link(plot, "a plot")
        );
        // Without a description there is something to click on, too.
        assert_eq!(only_prose(&format!("![]({plot})")), link(plot, plot));
        // One that is a link already leads where that does.
        assert_eq!(only_prose(&format!("[![]({plot})]({ci})")), link(ci, plot));
    }

    #[test]
    fn bare_addresses_end_where_the_sentence_goes_on() {
        let linked = |text: &str| {
            only_prose(text).into_iter().find_map(|span| match span {
                Span::Open(Style::Link(address)) => Some(address),
                _ => None,
            })
        };
        let of = |text: &str, address: &str| {
            assert_eq!(linked(text).as_deref(), Some(address), "{text}");
        };
        of("See https://a.example/x_y_z.", "https://a.example/x_y_z");
        of("(https://a.example/w/A_(b))", "https://a.example/w/A_(b)");
        of("詳細はhttps://a.example/設定を", "https://a.example/");
        of("[here](https://b.example)", "https://b.example");
        assert_eq!(linked("only https:// so far"), None);
        assert_eq!(linked("`https://a.example`"), None);
        // A page of the session's machine, as agents write it.
        of("It runs at localhost:5173/x.", "http://localhost:5173/x");
        of("`http://localhost:5173/x`", "http://localhost:5173/x");
        of("「`slides/図.html`」", "slides/図.html");
        assert_eq!(linked("slides/index.html is done"), None);
    }

    #[test]
    fn a_drawing_tells_its_size_before_it_is_drawn() {
        let of =
            |attributes: &str| svg_size(&format!("<svg {attributes}><rect width=\"9\"/></svg>"));
        assert_eq!(of("viewBox=\"0 0 420 130\""), Some((420.0, 130.0)));
        assert_eq!(of("viewBox='0,0,10,20'"), Some((10.0, 20.0)));
        assert_eq!(of("width=\"200px\" height=\"100\""), Some((200.0, 100.0)));
        assert_eq!(
            of("width=\"100%\" viewBox=\"0 0 40 30\""),
            Some((40.0, 30.0))
        );
        assert_eq!(of("stroke-width=\"2\""), None);
    }

    fn view() -> Markdown {
        Markdown::new(Rc::new(|_, _| ()))
    }

    fn children(view: &Markdown) -> Vec<gtk::Widget> {
        let mut children = Vec::new();
        let mut next = view.first_child();
        while let Some(child) = next {
            next = child.next_sibling();
            children.push(child);
        }
        children
    }

    #[gtk::test]
    fn text_that_grows_keeps_the_widgets_before_its_end() {
        let view = view();
        view.set_source("# Plan\n\nFirst\n\nSec");
        let before = children(&view);
        view.set_source("# Plan\n\nFirst\n\nSecond\n\nThird");
        let after = children(&view);
        assert_eq!(after.len(), 4);
        assert_eq!(before[..2], after[..2]);
        assert_ne!(before[2], after[2]);
        view.set_source("");
        assert!(children(&view).is_empty());
    }

    #[gtk::test]
    fn a_formula_is_set_once_whatever_follows_it_and_whatever_its_colour() {
        let wear = |dark| {
            let own = mphant_desk::palette::own(dark);
            let palette = mphant_desk::palette::palette(&own);
            theme::set(&palette, 1.0, &pango::FontDescription::new());
        };
        let picture = |view: &Markdown| {
            let line = children(view)[0].clone().downcast::<Line>().unwrap();
            let drawn = line.imp().drawn.get().unwrap();
            drawn.formulas[0].formula.texture.clone()
        };
        wear(false);
        let view = view();
        view.set_source("So $x^2$");
        let first = picture(&view);
        view.set_source("So $x^2$ is $y$");
        assert_eq!(picture(&view), first);
        wear(true);
        assert_eq!(picture(&view), first);
        // What it says itself of its colours stands beside the text's.
        view.set_source(r"So $\color{red}{x} + y$");
        let dark = picture(&view);
        wear(false);
        assert_ne!(picture(&view), dark);
    }

    #[gtk::test]
    fn a_tinted_picture_is_all_in_that_colour() {
        let pixels = glib::Bytes::from_static(&[0, 0, 255, 255, 0, 0, 0, 0]);
        let picture = gdk::MemoryTexture::new(2, 1, gdk::MemoryFormat::R8g8b8a8, &pixels, 8);
        let whole = graphene::Rect::new(0.0, 0.0, 2.0, 1.0);
        let snapshot = gtk::Snapshot::new();
        let orange = gdk::RGBA::new(1.0, 0.6, 0.0, 1.0);
        append(&snapshot, picture.upcast_ref(), &whole, Some(orange));
        let renderer = gsk::CairoRenderer::new();
        renderer.realize(None).unwrap();
        let drawn = renderer.render_texture(snapshot.to_node().unwrap(), Some(&whole));
        renderer.unrealize();
        let mut download = gdk::TextureDownloader::new(&drawn);
        download.set_format(gdk::MemoryFormat::R8g8b8a8);
        assert_eq!(
            download.download_bytes().0[..],
            [255, 153, 0, 255, 0, 0, 0, 0]
        );
    }

    #[gtk::test]
    fn copied_text_has_its_formulas_as_written() {
        let look = Look {
            theme: theme::now(),
            scale: 1.0,
            load: Rc::new(|_, _| ()),
            on_link: OnLink::default(),
            formulas: Formulas::default(),
        };
        let line = Line::new(
            &Prose(only_prose("式 $x^2$ と $y$ です")),
            look.theme.ink,
            &look,
        );
        assert_eq!(line.imp().selected(2, 6), "$x^2$ と ");
        assert_eq!(line.imp().selected(0, 99), "式 $x^2$ と $y$ です");
    }
}
