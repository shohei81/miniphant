//! The icons, one family for all four apps (`design/icons`): outlines on a
//! grid of 24, stroked here in the colour of the text around them, and the
//! marks of the agents, which are filled. Drawn as paths, so they are sharp
//! at every scale.

use std::cell::RefCell;
use std::collections::HashMap;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk, pango};

use crate::l10n::tr;

/// In rows and lines of text.
pub const SMALL: i32 = 16;
/// In the composer and in heads.
pub const LARGE: i32 = 18;

/// The names and the path data, by name.
static ICONS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/icons.rs"));

/// The grid the icons are drawn on, and the width of their lines on it.
const GRID: f32 = 24.0;
const STROKE: f32 = 1.75;

/// How long the spinner takes for a turn, in microseconds, and in how many
/// steps it goes round.
const TURN: i64 = 1_000_000;
const STEPS: i64 = 24;

thread_local! {
    static PATHS: RefCell<HashMap<&'static str, gsk::Path>> = RefCell::default();
}

fn path(name: &str) -> Option<gsk::Path> {
    let at = ICONS.binary_search_by_key(&name, |(name, _)| name).ok()?;
    let (name, data) = ICONS[at];
    PATHS.with_borrow_mut(|paths| {
        if let Some(path) = paths.get(name) {
            return Some(path.clone());
        }
        let path = gsk::Path::parse(data).ok()?;
        paths.insert(name, path.clone());
        Some(path)
    })
}

/// Draws an icon into a square of `size`; `widget` has the font for the two
/// letters of an agent without a mark.
pub fn draw(
    snapshot: &gtk::Snapshot,
    widget: &impl IsA<gtk::Widget>,
    name: &str,
    size: f32,
    colour: &gdk::RGBA,
) {
    let Some(path) = path(name) else {
        if let Some(harness) = name.strip_prefix("agent-") {
            draw_letters(snapshot, widget, harness, size, colour);
        }
        return;
    };
    snapshot.save();
    snapshot.scale(size / GRID, size / GRID);
    if name.starts_with("agent-") || matches!(name, "miniphant" | "key-space") {
        snapshot.append_fill(&path, gsk::FillRule::Winding, colour);
    } else {
        let stroke = gsk::Stroke::new(STROKE);
        stroke.set_line_cap(gsk::LineCap::Round);
        stroke.set_line_join(gsk::LineJoin::Round);
        snapshot.append_stroke(&path, &stroke, colour);
    }
    snapshot.restore();
}

fn draw_letters(
    snapshot: &gtk::Snapshot,
    widget: &impl IsA<gtk::Widget>,
    harness: &str,
    size: f32,
    colour: &gdk::RGBA,
) {
    let layout = widget.create_pango_layout(Some(&letters(harness)));
    let mut font = layout.context().font_description().unwrap_or_default();
    font.set_weight(pango::Weight::Bold);
    font.set_absolute_size(f64::from(size) * 0.66 * f64::from(pango::SCALE));
    layout.set_font_description(Some(&font));
    let (width, height) = layout.pixel_size();
    snapshot.save();
    snapshot.translate(&graphene::Point::new(
        (size - width as f32) / 2.0,
        (size - height as f32) / 2.0,
    ));
    snapshot.append_layout(&layout, colour);
    snapshot.restore();
}

/// `goose` is `Go`, `my-agent` `Ma`.
fn letters(harness: &str) -> String {
    let mut words = harness
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty());
    let first = words.next().unwrap_or("?");
    let mut own = first.chars();
    let one = own.next().unwrap_or('?');
    let two = words
        .next()
        .and_then(|word| word.chars().next())
        .or_else(|| own.next());
    one.to_uppercase()
        .chain(two.into_iter().flat_map(char::to_lowercase))
        .collect()
}

/// What an icon says to those who do not see it. A button is named by what
/// it does instead.
pub fn meaning(name: &str) -> &str {
    if let Some(harness) = name.strip_prefix("agent-") {
        return match harness {
            "shell" => tr("shell", "シェル"),
            harness => harness,
        };
    }
    match name {
        "miniphant" => "Miniphant",
        "terminal" => tr("command", "コマンド"),
        "file-text" => tr("text", "テキスト"),
        "file-pen" => tr("change", "変更"),
        "search" => tr("search", "検索"),
        "globe" => tr("web", "ウェブ"),
        "bot" => tr("agent", "エージェント"),
        "list-todo" => tr("plan", "計画"),
        "message-circle-question" => tr("question", "質問"),
        "archive" => tr("shortened", "圧縮"),
        "plug" => tr("tool", "ツール"),
        "folder" | "folder-open" => tr("folder", "フォルダ"),
        "file" => tr("file", "ファイル"),
        "file-code" => tr("code", "コード"),
        "file-image" => tr("picture", "画像"),
        "file-json" => "JSON",
        "file-lock" => tr("locked file", "ロックファイル"),
        "file-archive" => tr("archive", "アーカイブ"),
        "file-diff" => tr("changes", "変更"),
        "git-branch" => tr("branch", "ブランチ"),
        "laptop" => tr("this computer", "このコンピュータ"),
        "server" => tr("machine", "マシン"),
        "shield" => tr("approval", "承認"),
        "circle-alert" | "triangle-alert" => tr("problem", "問題"),
        "wifi-off" | "unplug" => tr("not connected", "接続していません"),
        "info" => tr("notice", "お知らせ"),
        "pin" => tr("pinned", "ピン留め"),
        "loader-circle" => tr("working", "作業中"),
        _ => "",
    }
}

glib::wrapper! {
    /// An icon in the colour of the text around it.
    pub struct Icon(ObjectSubclass<imp::Icon>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Icon {
    pub fn new(name: &str, size: i32) -> Self {
        let icon: Self = glib::Object::new();
        icon.imp().size.set(size);
        icon.set_halign(gtk::Align::Center);
        icon.set_valign(gtk::Align::Center);
        icon.set(name);
        icon
    }

    /// What goes round while something is under way.
    pub fn spinner() -> Self {
        let icon = Self::new("loader-circle", 14);
        icon.add_css_class("spinner");
        icon.imp().turns.set(true);
        icon
    }

    /// Shows another icon in its place.
    pub fn set(&self, name: &str) {
        if self.imp().name.borrow().as_str() == name {
            return;
        }
        self.imp().name.replace(name.to_owned());
        let says = meaning(name);
        self.update_property(&[gtk::accessible::Property::Label(says)]);
        // One that only decorates what it stands beside says nothing.
        self.update_state(&[gtk::accessible::State::Hidden(says.is_empty())]);
        self.queue_draw();
    }

    /// Shows the icon there is, or hides itself.
    pub fn set_or_hide(&self, name: Option<&str>) {
        if let Some(name) = name {
            self.set(name);
        }
        self.set_visible(name.is_some());
    }
}

/// A button that is only an icon; `says` tells what it does.
pub fn button(name: &str, size: i32, says: &str) -> gtk::Button {
    let button = gtk::Button::new();
    button.set_child(Some(&Icon::new(name, size)));
    button.set_valign(gtk::Align::Center);
    describe(&button, says);
    button
}

/// Gives such a button another icon and purpose.
pub fn set_button(button: &gtk::Button, name: &str, says: &str) {
    if let Some(icon) = button.child().and_downcast::<Icon>() {
        icon.set(name);
    }
    describe(button, says);
}

fn describe(button: &gtk::Button, says: &str) {
    if button.tooltip_text().as_deref() != Some(says) {
        button.set_tooltip_text(Some(says));
        button.update_property(&[gtk::accessible::Property::Label(says)]);
    }
}

mod imp {
    use std::cell::Cell;

    use super::*;

    #[derive(Default)]
    pub struct Icon {
        pub name: RefCell<String>,
        pub size: Cell<i32>,
        pub turns: Cell<bool>,
        /// How far the spinner is round, in steps.
        step: Cell<i64>,
        ticking: RefCell<Option<gtk::TickCallbackId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Icon {
        const NAME: &'static str = "MphIcon";
        type Type = super::Icon;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("desk-icon");
            class.set_accessible_role(gtk::AccessibleRole::Img);
        }
    }

    impl ObjectImpl for Icon {}

    impl WidgetImpl for Icon {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (self.size.get(), self.size.get(), -1, -1)
        }

        fn map(&self) {
            self.parent_map();
            let moves = gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations());
            if !self.turns.get() || !moves {
                return;
            }
            let ticking = self.obj().add_tick_callback(|icon, clock| {
                let step = clock.frame_time() * STEPS / TURN % STEPS;
                if icon.imp().step.replace(step) != step {
                    icon.queue_draw();
                }
                glib::ControlFlow::Continue
            });
            self.ticking.replace(Some(ticking));
        }

        fn unmap(&self) {
            if let Some(ticking) = self.ticking.take() {
                ticking.remove();
            }
            self.parent_unmap();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let icon = self.obj();
            let size = self.size.get() as f32;
            // In the middle, on whole points, of whatever room there is.
            let x = ((icon.width() as f32 - size) / 2.0).floor();
            let y = ((icon.height() as f32 - size) / 2.0).floor();
            snapshot.save();
            snapshot.translate(&graphene::Point::new(x, y));
            if self.turns.get() {
                let middle = graphene::Point::new(size / 2.0, size / 2.0);
                snapshot.translate(&middle);
                snapshot.rotate(self.step.get() as f32 * 360.0 / STEPS as f32);
                snapshot.translate(&graphene::Point::new(-size / 2.0, -size / 2.0));
            }
            draw(snapshot, &*icon, &self.name.borrow(), size, &icon.color());
            snapshot.restore();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_can_be_drawn() {
        assert!(ICONS.is_sorted_by_key(|(name, _)| *name));
        for (name, _) in ICONS {
            assert!(path(name).is_some(), "{name}");
        }
        assert!(path("no-such-icon").is_none());
    }

    #[test]
    fn what_the_desk_names_is_there_and_has_a_meaning() {
        use mphant_desk::{QuestionKind, StepKind, icon};
        let steps = [
            StepKind::Run,
            StepKind::Read,
            StepKind::Edit,
            StepKind::Search,
            StepKind::Web,
            StepKind::Agent,
            StepKind::Plan,
            StepKind::Ask,
            StepKind::Compact,
            StepKind::Tool,
        ]
        .map(icon::step);
        let questions = [QuestionKind::Approval, QuestionKind::Question].map(icon::question);
        let files = ["a", "a.rs", "a.md", "a.png", "a.json", "a.lock", "a.zip"].map(icon::file);
        let named = steps.iter().chain(&questions).chain(&files);
        for name in named.copied().chain([icon::FOLDER]) {
            assert!(path(name).is_some(), "{name}");
            assert!(!meaning(name).is_empty(), "{name}");
        }
        for harness in [None, Some("claude"), Some("codex"), Some("omp")] {
            assert!(path(&icon::agent(harness)).is_some(), "{harness:?}");
        }
    }

    #[test]
    fn an_agent_without_a_mark_has_two_letters() {
        assert_eq!(letters("goose"), "Go");
        assert_eq!(letters("my-agent"), "Ma");
        assert_eq!(letters("q"), "Q");
        assert_eq!(letters(""), "?");
    }
}
