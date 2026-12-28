//! What the app draws of a [`mphant_desk::Desk`]: a text with its cursor, a
//! conversation's composer and all around it, the steps of an agent, the
//! picker, the hints, the status line, the tabs, the windows' heads and an
//! empty window. Each takes the desk's types and says through callbacks what
//! the mouse or a native field did; none knows of a hub, nor changes the desk
//! by itself.
//! Their look is in `data/desk.css`; what is drawn by hand takes its colours
//! from [`theme`].

mod asked;
pub mod asking;
pub mod composer;
pub mod connect;
pub mod empty;
mod grid;
pub mod head;
pub mod hints;
pub mod icon;
pub mod invite;
pub mod menu;
pub mod moment;
pub mod picker;
mod question;
mod rows;
mod runs;
pub mod status;
pub mod steps;
pub mod tabs;
pub mod talk;
pub mod text;
pub mod theme;
pub mod tiles;

#[cfg(test)]
mod gallery;

use std::cell::RefCell;

use gtk::prelude::*;
use mphant_desk::Status;

use crate::l10n::tr;
use icon::Icon;

/// What the app does when the mouse or a field did something, set once.
type Callback<F> = RefCell<Option<Box<F>>>;

/// Takes a field's text and its cursor, in Unicode characters.
type Written = dyn Fn(&str, u32);

/// A label in the style classes given, cut with an ellipsis where it does
/// not fit.
fn label(classes: &[&str], ellipsize: gtk::pango::EllipsizeMode) -> gtk::Label {
    let label = gtk::Label::new(None);
    label.set_xalign(0.0);
    label.set_ellipsize(ellipsize);
    label.set_css_classes(classes);
    label
}

/// Keys in symbols, all of a sequence on one cap.
pub fn keys(keys: &str) -> gtk::Box {
    let cap: gtk::Box = gtk::glib::Object::builder()
        .property("accessible-role", gtk::AccessibleRole::Img)
        .build();
    cap.add_css_class("desk-keys");
    cap.set_halign(gtk::Align::End);
    cap.set_valign(gtk::Align::Center);
    // Else it would grow with what is on it.
    cap.set_hexpand(false);
    set_keys(&cap, keys);
    cap
}

/// Writes other keys on a cap, which is not there without any. Fonts have no `␣` to speak of, so that one is
/// an icon.
pub fn set_keys(cap: &gtk::Box, keys: &str) {
    const SPACE: char = '␣';
    while let Some(child) = cap.first_child() {
        cap.remove(&child);
    }
    for part in keys.split_inclusive(SPACE) {
        let text = part.trim_end_matches(SPACE);
        if !text.is_empty() {
            let words = label(&[], gtk::pango::EllipsizeMode::None);
            words.set_text(text);
            words.set_xalign(0.5);
            words.set_hexpand(true);
            cap.append(&words);
        }
        if part.ends_with(SPACE) {
            let space = Icon::new("key-space", 12);
            space.set_hexpand(true);
            cap.append(&space);
        }
    }
    cap.set_visible(!keys.is_empty());
    cap.update_property(&[gtk::accessible::Property::Label(&spoken(keys))]);
}

/// A sentence in one line with the keys it names on caps. `keys` tells where
/// they are, from and up to, in characters.
pub fn sentence(line: &gtk::Box, text: &str, keys: &[(u32, u32)]) {
    crate::widgets::clear(line);
    for (piece, is_key) in pieces(text, keys) {
        if is_key {
            line.append(&self::keys(piece));
        } else {
            let words = label(&[], gtk::pango::EllipsizeMode::End);
            words.set_text(piece.trim());
            line.append(&words);
        }
    }
    line.update_property(&[gtk::accessible::Property::Label(&spoken(text))]);
}

/// Keys as they are read out.
pub fn spoken(keys: &str) -> String {
    let space = format!("{} ", tr("Space", "スペース"));
    keys.replace('␣', &space).trim_end().to_owned()
}

/// A text by its keys and what stands between them.
fn pieces<'a>(text: &'a str, keys: &[(u32, u32)]) -> Vec<(&'a str, bool)> {
    let byte = |at: u32| {
        let mut characters = text.char_indices();
        characters
            .nth(at as usize)
            .map_or(text.len(), |(byte, _)| byte)
    };
    let mut pieces = Vec::new();
    let mut done = 0;
    for (from, to) in keys {
        let (from, to) = (byte(*from), byte(*to));
        pieces.push((&text[done..from], false));
        pieces.push((&text[from..to], true));
        done = to;
    }
    pieces.push((&text[done..], false));
    pieces.retain(|(piece, _)| !piece.trim().is_empty());
    pieces
}

/// An icon on a ground of its own, over what stands in the middle.
fn badge(name: &str) -> gtk::Box {
    let badge = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    badge.add_css_class("desk-badge");
    badge.set_halign(gtk::Align::Center);
    let icon = Icon::new(name, 28);
    icon.set_hexpand(true);
    icon.set_halign(gtk::Align::Center);
    badge.append(&icon);
    badge
}

/// Calls `away` for a click on `ground` beside `card`.
fn on_ground(ground: &impl IsA<gtk::Widget>, card: &gtk::Widget, away: impl Fn() + 'static) {
    let click = gtk::GestureClick::new();
    let card = card.downgrade();
    click.connect_released(move |gesture, _, x, y| {
        let place = gtk::graphene::Point::new(x as f32, y as f32);
        let on_card = gesture
            .widget()
            .and_then(|ground| card.upgrade()?.compute_bounds(&ground))
            .is_some_and(|card| card.contains_point(&place));
        if !on_card {
            away();
        }
    });
    ground.add_controller(click);
}

/// A branch's icon before a label for its name, which can be cut.
fn branch() -> (gtk::Box, gtk::Label) {
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    root.add_css_class("desk-branch");
    root.append(&Icon::new("git-branch", 14));
    let name = label(&[], gtk::pango::EllipsizeMode::End);
    root.append(&name);
    (root, name)
}

/// Sets a label's text and hides it while there is none.
pub fn set_or_hide(label: &gtk::Label, text: &str) {
    if label.text() != text {
        label.set_text(text);
    }
    label.set_visible(!text.is_empty());
}

/// The name of a machine, before what is there. Only one longer than most is
/// cut.
fn machine() -> gtk::Label {
    label(&["desk-machine"], gtk::pango::EllipsizeMode::None)
}

fn name_machine(label: &gtk::Label, name: Option<&str>) {
    const LONG: i32 = 20;
    let name = name.unwrap_or("");
    let is_cut = name.chars().count() as i32 > LONG;
    let most = if is_cut { LONG } else { -1 };
    label.set_width_chars(most);
    label.set_max_width_chars(most);
    label.set_ellipsize(if is_cut {
        gtk::pango::EllipsizeMode::End
    } else {
        gtk::pango::EllipsizeMode::None
    });
    set_or_hide(label, name);
}

/// Adds or takes away a style class.
pub fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    if on {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}

/// `+18 −4`: lines that came and went, each in its colour. Hidden while
/// there are none.
pub struct Counts {
    pub root: gtk::Box,
    added: gtk::Label,
    removed: gtk::Label,
}

impl Counts {
    pub fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        root.add_css_class("desk-counts");
        let added = label(&["added"], gtk::pango::EllipsizeMode::None);
        root.append(&added);
        let removed = label(&["removed"], gtk::pango::EllipsizeMode::None);
        root.append(&removed);
        Self {
            root,
            added,
            removed,
        }
    }

    pub fn show(&self, added: Option<u32>, removed: Option<u32>) {
        let (plus, minus) = counts(added, removed);
        set_or_hide(&self.added, &plus);
        set_or_hide(&self.removed, &minus);
        self.root.set_visible(!plus.is_empty() || !minus.is_empty());
    }
}

/// How counted lines are written; a side without any is left out.
fn counts(added: Option<u32>, removed: Option<u32>) -> (String, String) {
    let say = |sign: char, count: Option<u32>| match count {
        None | Some(0) => String::new(),
        Some(count) => format!("{sign}{count}"),
    };
    (say('+', added), say('−', removed))
}

/// The slot at the end of a session's row, which keeps its size whatever it
/// holds: a spinner while it works, a dot while it waits, one in ink when it
/// finished unseen, and nothing otherwise.
struct Mark {
    root: gtk::Stack,
    dot: gtk::Box,
}

impl Mark {
    fn new() -> Self {
        let root = gtk::Stack::new();
        root.add_css_class("desk-mark");
        root.set_valign(gtk::Align::Center);
        root.add_named(
            &gtk::Box::new(gtk::Orientation::Horizontal, 0),
            Some("none"),
        );
        root.add_named(&Icon::spinner(), Some("spinner"));
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("dot");
        dot.set_halign(gtk::Align::Center);
        dot.set_valign(gtk::Align::Center);
        root.add_named(&dot, Some("dot"));
        Self { root, dot }
    }

    fn set(&self, status: Option<Status>) {
        let (page, says) = match status {
            Some(Status::Working) => ("spinner", tr("working", "作業中")),
            Some(Status::Blocked) => ("dot", tr("waits for you", "あなたを待っています")),
            Some(Status::Done) => ("dot", tr("finished", "完了")),
            Some(Status::Idle | Status::Unknown) | None => ("none", ""),
        };
        self.root.set_visible_child_name(page);
        set_class(&self.dot, "unseen", status == Some(Status::Done));
        self.root
            .update_property(&[gtk::accessible::Property::Description(says)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_is_split_where_its_keys_are() {
        assert_eq!(
            pieces("設定 has ended. ␣bu opens it again", &[(14, 17)]),
            [
                ("設定 has ended. ", false),
                ("␣bu", true),
                (" opens it again", false)
            ]
        );
        assert_eq!(pieces("^c stops", &[(0, 2)])[0], ("^c", true));
        assert_eq!(pieces("Saved", &[]), [("Saved", false)]);
    }
}
