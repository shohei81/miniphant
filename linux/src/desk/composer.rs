//! The app's own field under a conversation. In Insert mode it is a native
//! text view; else the desk moves a block cursor in it, and the view only
//! draws.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, graphene, gsk, pango};
use mphant_desk::{Attachment, StripPart};

use super::icon::{self, Icon};
use super::runs::Runs;
use super::{Callback, label, theme, tiles};
use crate::l10n::tr;
use crate::markdown::LoadImage;

/// What was pasted into the field or dropped on it, and is no text.
pub enum Given {
    Files(Vec<gio::File>),
    Picture(gdk::Texture),
}

pub struct Composer {
    pub root: gtk::Box,
    field: Field,
    scroller: gtk::ScrolledWindow,
    placeholder: gtk::Label,
    /// The files that go with the message.
    files: gtk::Box,
    images: RefCell<Option<LoadImage>>,
    /// Who a message waits for; else that is in `runs`.
    mark: Icon,
    runs: Runs,
    about: gtk::Label,
    send: gtk::Button,
    shown: RefCell<Option<mphant_desk::Composer>>,
    composing: Cell<bool>,
    /// The app itself changes the field.
    filling: Cell<bool>,
    /// The text and the cursor the desk knows.
    told: RefCell<(String, u32)>,
    /// The character a drag began on or came to.
    dragged: Cell<Option<u32>>,
    on_written: Callback<super::Written>,
    on_compose: Callback<dyn Fn(u32, bool)>,
    on_send: Callback<dyn Fn()>,
    on_attach: Callback<dyn Fn()>,
    on_detach: Callback<dyn Fn(u32)>,
    on_open: Callback<dyn Fn(String)>,
    on_given: Callback<dyn Fn(Given)>,
}

impl Composer {
    pub fn new() -> Rc<Self> {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("desk-panel");
        root.add_css_class("desk-composer");

        let files = gtk::Box::new(gtk::Orientation::Vertical, 0);
        files.add_css_class("desk-files");
        files.set_visible(false);
        root.append(&files);

        let field: Field = glib::Object::new();
        field.set_wrap_mode(gtk::WrapMode::WordChar);
        field.set_accepts_tab(false);
        // Lines of 22; a text view knows no line height.
        field.set_pixels_above_lines(3);
        field.set_pixels_below_lines(3);
        field.set_pixels_inside_wrap(6);
        let scroller = gtk::ScrolledWindow::new();
        // A scrollbar would give the field a least height of its own.
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::External);
        scroller.set_propagate_natural_height(true);
        // An empty view says it needs nothing until it was laid out.
        scroller.set_min_content_height(22);
        scroller.set_child(Some(&field));
        // The view would scroll to a new line instead of growing by it.
        let grows = scroller.downgrade();
        scroller.vadjustment().connect_value_changed(move |place| {
            if let Some(scroller) = grows.upgrade()
                && place.value() > 0.0
                && place.upper() <= f64::from(scroller.max_content_height())
            {
                place.set_value(0.0);
            }
        });
        let placeholder = label(&["desk-composer-placeholder"], pango::EllipsizeMode::End);
        placeholder.set_can_target(false);
        placeholder.set_valign(gtk::Align::Start);
        let typing = gtk::Overlay::new();
        typing.set_child(Some(&scroller));
        typing.add_overlay(&placeholder);
        root.append(&typing);

        let quiet = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        quiet.add_css_class("desk-quiet");
        let mark = Icon::new("agent-shell", 14);
        quiet.append(&mark);
        let runs = Runs::new();
        quiet.append(&runs.root);
        let about = label(&[], pango::EllipsizeMode::End);
        // It gets what the others leave, so it is cut first.
        about.set_max_width_chars(1);
        about.set_hexpand(true);
        quiet.append(&about);
        let attach = button("paperclip", tr("Attach files", "ファイルを添付"));
        quiet.append(&attach);
        let send = button("arrow-up", tr("Send", "送信"));
        send.add_css_class("send");
        quiet.append(&send);
        root.append(&quiet);

        let composer = Rc::new(Self {
            root,
            field,
            scroller,
            placeholder,
            files,
            images: RefCell::default(),
            mark,
            runs,
            about,
            send,
            shown: RefCell::default(),
            composing: Cell::new(false),
            filling: Cell::new(false),
            told: RefCell::default(),
            dragged: Cell::new(None),
            on_written: RefCell::default(),
            on_compose: RefCell::default(),
            on_send: RefCell::default(),
            on_attach: RefCell::default(),
            on_detach: RefCell::default(),
            on_open: RefCell::default(),
            on_given: RefCell::default(),
        });
        let weak = Rc::downgrade(&composer);
        attach.connect_clicked(move |_| {
            if let Some(composer) = weak.upgrade() {
                call(&composer.on_attach);
            }
        });
        let weak = Rc::downgrade(&composer);
        composer.send.connect_clicked(move |_| {
            if let Some(composer) = weak.upgrade() {
                call(&composer.on_send);
            }
        });
        composer.listen_to_field();
        composer.listen_to_pointer();
        composer
    }

    /// The field, which has the keyboard in Insert mode.
    pub fn field(&self) -> gtk::TextView {
        self.field.clone().upcast()
    }

    /// An input method composes in the field: its keys are its own.
    pub fn composing(&self) -> bool {
        self.composing.get()
    }

    /// The text or the cursor changed in the native field.
    pub fn on_written(&self, action: impl Fn(&str, u32) + 'static) {
        *self.on_written.borrow_mut() = Some(Box::new(action));
    }

    /// The pointer went down on a character while the field is not typed in,
    /// or was dragged to one: then the last argument is true.
    pub fn on_compose(&self, action: impl Fn(u32, bool) + 'static) {
        *self.on_compose.borrow_mut() = Some(Box::new(action));
    }

    pub fn on_send(&self, action: impl Fn() + 'static) {
        *self.on_send.borrow_mut() = Some(Box::new(action));
    }

    pub fn on_attach(&self, action: impl Fn() + 'static) {
        *self.on_attach.borrow_mut() = Some(Box::new(action));
    }

    /// One of what the session runs is to be another.
    pub fn on_run(&self, action: impl Fn(StripPart) + 'static) {
        self.runs.on_run(action);
    }

    /// An attachment is to go: its index.
    pub fn on_detach(&self, action: impl Fn(u32) + 'static) {
        *self.on_detach.borrow_mut() = Some(Box::new(action));
    }

    /// An attachment is to be shown: its path.
    pub fn on_open(&self, action: impl Fn(String) + 'static) {
        *self.on_open.borrow_mut() = Some(Box::new(action));
    }

    /// Where the pictures among the attachments come from.
    pub fn set_images(&self, images: LoadImage) {
        self.images.replace(Some(images));
    }

    pub fn on_given(&self, action: impl Fn(Given) + 'static) {
        *self.on_given.borrow_mut() = Some(Box::new(action));
    }

    /// The field takes at most two fifths of a window of this height.
    pub fn set_room(&self, height: i32) {
        // Without the quiet row and what is around the text.
        let most = (height * 2 / 5 - 64).max(22);
        if self.scroller.max_content_height() != most {
            self.scroller.set_max_content_height(most);
        }
    }

    /// `agent` is its mark. `solid`: the window and the composer in it have
    /// the keyboard, so a block cursor is filled.
    pub fn show(
        self: &Rc<Self>,
        composer: &mphant_desk::Composer,
        agent: Option<&str>,
        solid: bool,
    ) {
        // Beside words of one's own for an answer stands nobody's name.
        let names = composer.strip.is_empty() && !composer.about.is_empty();
        self.mark.set_or_hide(agent.filter(|_| names));
        self.field.imp().set_solid(solid);
        if self.shown.borrow().as_ref() == Some(composer) {
            return;
        }
        let old = self.shown.replace(Some(composer.clone()));
        self.field.imp().set_insert(composer.insert);
        if old
            .as_ref()
            .is_none_or(|old| old.revision != composer.revision)
        {
            self.fill(composer);
        }
        self.field.imp().set_cursor(composer.cursor);
        self.placeholder.set_text(&composer.placeholder);
        self.field
            .update_property(&[gtk::accessible::Property::Label(&composer.placeholder)]);
        if old.as_ref().is_none_or(|old| old.about != composer.about) {
            self.about.set_text(&composer.about.join(" · "));
        }
        self.runs.show(&composer.strip);
        let files = &composer.attachments;
        if old.as_ref().is_none_or(|old| old.attachments != *files) {
            self.show_files(files);
        }
        self.sync();
    }

    /// Puts the desk's text, cursor and selection into the field.
    fn fill(&self, composer: &mphant_desk::Composer) {
        let buffer = self.field.buffer();
        self.filling.set(true);
        if text_of(&buffer) != composer.text {
            buffer.set_text(&composer.text);
        }
        let at = |offset: u32| buffer.iter_at_offset(offset as i32);
        match composer.selected {
            Some((from, to)) => buffer.select_range(&at(from), &at(to)),
            None => buffer.place_cursor(&at(composer.cursor)),
        }
        self.told.replace((composer.text.clone(), composer.cursor));
        self.filling.set(false);
        let mut cursor = at(composer.cursor);
        self.field.scroll_to_iter(&mut cursor, 0.0, false, 0.0, 0.0);
    }

    fn show_files(self: &Rc<Self>, files: &[Attachment]) {
        if let Some(before) = self.files.first_child() {
            self.files.remove(&before);
        }
        self.files.set_visible(!files.is_empty());
        if files.is_empty() {
            return;
        }
        let paths: Vec<String> = files.iter().map(|file| file.path.clone()).collect();
        let weak = Rc::downgrade(self);
        let open: tiles::Act = Rc::new(move |at| {
            if let Some(composer) = weak.upgrade()
                && let Some(open) = &*composer.on_open.borrow()
            {
                open(paths[at as usize].clone());
            }
        });
        let weak = Rc::downgrade(self);
        let detach: tiles::Act = Rc::new(move |at| {
            // The tile goes with it: not while its button is still at work.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(composer) = weak.upgrade()
                    && let Some(detach) = &*composer.on_detach.borrow()
                {
                    detach(at);
                }
            });
        });
        let images = self.images.borrow();
        self.files
            .append(&tiles::view(files, images.as_ref(), &open, Some(&detach)));
    }

    /// What depends on whether there is text.
    fn sync(&self) {
        let shown = self.shown.borrow();
        let Some(composer) = &*shown else {
            return;
        };
        let empty = self.field.buffer().char_count() == 0;
        self.placeholder.set_visible(empty && !self.composing.get());
        let nothing = empty && composer.attachments.is_empty();
        let stops = composer.working && nothing;
        if stops {
            icon::set_button(&self.send, "circle-stop", tr("Stop", "停止"));
        } else {
            icon::set_button(&self.send, "arrow-up", tr("Send", "送信"));
        }
        self.send.set_sensitive(stops || !nothing);
    }

    /// Says what the native field has now, once for each change.
    fn tell(&self) {
        if self.filling.get() {
            return;
        }
        let buffer = self.field.buffer();
        let now = (text_of(&buffer), buffer.cursor_position() as u32);
        if *self.told.borrow() == now {
            return;
        }
        self.told.replace(now.clone());
        if let Some(written) = &*self.on_written.borrow() {
            written(&now.0, now.1);
        }
    }

    fn listen_to_field(self: &Rc<Self>) {
        let buffer = self.field.buffer();
        let weak = Rc::downgrade(self);
        buffer.connect_changed(move |_| {
            if let Some(composer) = weak.upgrade() {
                composer.sync();
                composer.tell();
            }
        });
        let weak = Rc::downgrade(self);
        buffer.connect_cursor_position_notify(move |_| {
            if let Some(composer) = weak.upgrade() {
                composer.tell();
            }
        });
        let weak = Rc::downgrade(self);
        self.field.connect_preedit_changed(move |_, preedit| {
            if let Some(composer) = weak.upgrade() {
                composer.composing.set(!preedit.is_empty());
                composer.sync();
            }
        });
        let weak = Rc::downgrade(self);
        self.field.connect_paste_clipboard(move |field| {
            field.stop_signal_emission_by_name("paste-clipboard");
            if let Some(composer) = weak.upgrade() {
                composer.paste();
            }
        });

        // Before the field's own, which would take a file for its name.
        let drop = gtk::DropTarget::new(glib::Type::INVALID, gdk::DragAction::COPY);
        drop.set_types(&[gdk::FileList::static_type(), gdk::Texture::static_type()]);
        drop.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        drop.connect_drop(move |_, value, _, _| {
            let given = if let Ok(files) = value.get::<gdk::FileList>() {
                Given::Files(files.files())
            } else if let Ok(picture) = value.get::<gdk::Texture>() {
                Given::Picture(picture)
            } else {
                return false;
            };
            if let Some(composer) = weak.upgrade() {
                composer.give(given);
            }
            true
        });
        self.root.add_controller(drop);
    }

    fn give(&self, given: Given) {
        if let Some(give) = &*self.on_given.borrow() {
            give(given);
        }
    }

    /// The system's clipboard: files and pictures are handed on, text goes
    /// in at the cursor, in every mode.
    pub fn paste(self: &Rc<Self>) {
        let clipboard = self.field.clipboard();
        let formats = clipboard.formats();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let files = formats.contains_type(gdk::FileList::static_type());
            let text = formats.contains_type(String::static_type());
            let priority = glib::Priority::DEFAULT;
            if files
                && let Ok(value) = clipboard
                    .read_value_future(gdk::FileList::static_type(), priority)
                    .await
                && let Ok(files) = value.get::<gdk::FileList>()
            {
                if let Some(composer) = weak.upgrade() {
                    composer.give(Given::Files(files.files()));
                }
            } else if text && let Ok(Some(text)) = clipboard.read_text_future().await {
                if let Some(composer) = weak.upgrade() {
                    composer.insert(&text);
                }
            } else if let Ok(Some(picture)) = clipboard.read_texture_future().await
                && let Some(composer) = weak.upgrade()
            {
                composer.give(Given::Picture(picture));
            }
        });
    }

    /// Puts text in at the cursor, in place of what is selected.
    fn insert(&self, text: &str) {
        let buffer = self.field.buffer();
        buffer.begin_user_action();
        self.filling.set(true);
        buffer.delete_selection(false, true);
        self.filling.set(false);
        // Line ends of other systems are only line ends.
        buffer.insert_at_cursor(&text.replace("\r\n", "\n").replace('\r', "\n"));
        buffer.end_user_action();
        let mut cursor = buffer.iter_at_offset(buffer.cursor_position());
        self.field.scroll_to_iter(&mut cursor, 0.0, false, 0.0, 0.0);
    }

    fn listen_to_pointer(self: &Rc<Self>) {
        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        // While the desk has the cursor, the field's own selecting is off.
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        drag.connect_drag_begin(move |gesture, x, y| {
            let Some(composer) = weak.upgrade() else {
                return;
            };
            if composer.field.imp().insert() {
                gesture.set_state(gtk::EventSequenceState::Denied);
                return;
            }
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let extend = gesture
                .current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK);
            composer.dragged.set(None);
            composer.point(x, y, extend);
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_update(move |gesture, by_x, by_y| {
            if let (Some(composer), Some((x, y))) = (weak.upgrade(), gesture.start_point()) {
                composer.point(x + by_x, y + by_y, true);
            }
        });
        self.field.add_controller(drag);
    }

    fn point(&self, x: f64, y: f64, extend: bool) {
        let (x, y) = self.field.window_to_buffer_coords(
            gtk::TextWindowType::Widget,
            x.round() as i32,
            y.round() as i32,
        );
        let at = match self.field.iter_at_location(x, y) {
            Some(at) => at,
            // Behind a line's end or below the text: the nearest character.
            None => {
                let (mut line, _) = self.field.line_at_y(y);
                if !line.ends_line() {
                    line.forward_to_line_end();
                }
                line
            }
        };
        let offset = at.offset() as u32;
        if self.dragged.replace(Some(offset)) != Some(offset)
            && let Some(compose) = &*self.on_compose.borrow()
        {
            compose(offset, extend);
        }
    }
}

fn call(action: &Callback<dyn Fn()>) {
    if let Some(action) = &*action.borrow() {
        action();
    }
}

fn button(name: &str, says: &str) -> gtk::Button {
    let button = icon::button(name, icon::LARGE, says);
    button.add_css_class("desk-icon-button");
    // The keyboard has keys for all of them.
    button.set_focusable(false);
    button
}

fn text_of(buffer: &gtk::TextBuffer) -> String {
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .into()
}

glib::wrapper! {
    /// A text view with a block cursor while nothing is typed in it.
    pub struct Field(ObjectSubclass<field::Field>)
        @extends gtk::TextView, gtk::Widget,
        @implements gtk::Accessible, gtk::AccessibleText, gtk::Buildable, gtk::ConstraintTarget,
            gtk::Scrollable;
}

mod field {
    use super::*;

    #[derive(Default)]
    pub struct Field {
        insert: Cell<bool>,
        solid: Cell<bool>,
        cursor: Cell<u32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Field {
        const NAME: &'static str = "MphComposerField";
        type Type = super::Field;
        type ParentType = gtk::TextView;
    }

    impl ObjectImpl for Field {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_editable(false);
            self.obj().set_cursor_visible(false);
            theme::watch(&*self.obj(), |field| field.queue_draw());
        }
    }

    impl WidgetImpl for Field {}

    impl TextViewImpl for Field {
        fn snapshot_layer(&self, layer: gtk::TextViewLayer, snapshot: gtk::Snapshot) {
            self.parent_snapshot_layer(layer, snapshot.clone());
            if layer == gtk::TextViewLayer::AboveText && !self.insert.get() {
                self.draw_cursor(&snapshot);
            }
        }
    }

    impl Field {
        pub fn insert(&self) -> bool {
            self.insert.get()
        }

        pub fn set_insert(&self, insert: bool) {
            if self.insert.replace(insert) != insert {
                self.obj().set_editable(insert);
                self.obj().set_cursor_visible(insert);
                self.obj().queue_draw();
            }
        }

        pub fn set_solid(&self, solid: bool) {
            if self.solid.replace(solid) != solid {
                self.obj().queue_draw();
            }
        }

        pub fn set_cursor(&self, cursor: u32) {
            if self.cursor.replace(cursor) != cursor {
                self.obj().queue_draw();
            }
        }

        /// The block over the character the cursor is on, which is drawn
        /// again in the ground's colour.
        fn draw_cursor(&self, snapshot: &gtk::Snapshot) {
            let view = self.obj();
            let at = view.buffer().iter_at_offset(self.cursor.get() as i32);
            let place = view.iter_location(&at);
            let mut end = at;
            let text = if at.ends_line() || at.is_end() {
                None
            } else {
                end.forward_cursor_position();
                Some(at.visible_text(&end)).filter(|text| *text != "\t")
            };
            // At a line's end, and on a tab, as wide as a letter.
            let letter = view.create_pango_layout(Some("n"));
            let wide = match text {
                Some(_) if place.width() > 0 => place.width(),
                _ => letter.pixel_size().0,
            };
            let block = graphene::Rect::new(
                place.x() as f32,
                place.y() as f32,
                wide as f32,
                place.height() as f32,
            );
            let theme = theme::now();
            if !self.solid.get() {
                snapshot.append_border(
                    &gsk::RoundedRect::from_rect(block, 0.0),
                    &[1.0; 4],
                    &[theme.tertiary; 4],
                );
                return;
            }
            snapshot.append_color(&theme.ink, &block);
            if let Some(text) = text {
                let layout = view.create_pango_layout(Some(&text));
                let baseline = layout.baseline() / pango::SCALE;
                let line = letter.baseline() / pango::SCALE;
                // On the line's baseline, whatever font has the character.
                let y = place.y() + (place.height() - letter.pixel_size().1) / 2;
                snapshot.save();
                snapshot.translate(&graphene::Point::new(
                    place.x() as f32,
                    (y + line - baseline) as f32,
                ));
                snapshot.append_layout(&layout, &theme.background);
                snapshot.restore();
            }
        }
    }
}
