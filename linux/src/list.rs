//! A list that opens at a control: the colours, the fonts, which way a device
//! is added, the tabs there is no room for. `j` `k` move, `Enter` takes, `Esc`
//! leaves.

use std::cell::Cell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use gtk::{gdk, graphene, gsk};
use mphant_desk::{Code, Key, Swatch};

use crate::desk::icon::{self, Icon};
use crate::desk::{keys, set_class};
use crate::keys::Press;
use crate::widgets;

#[derive(Debug, Clone, Default)]
pub struct Item {
    pub title: String,
    /// Quieter, at the right.
    pub detail: String,
    pub icon: Option<String>,
    /// Colours in small.
    pub swatch: Option<Swatch>,
    /// The keys that do the same elsewhere.
    pub keys: String,
    /// A line stands over it.
    pub apart: bool,
}

/// What happened in a list.
pub enum Chose {
    /// The cursor moved there.
    Moved(usize),
    Took(usize),
    /// It closed and nothing was taken.
    Left,
}

struct List {
    popover: gtk::Popover,
    scroller: gtk::ScrolledWindow,
    rows: Vec<gtk::Box>,
    at: Cell<usize>,
    /// Its end was told.
    is_over: Cell<bool>,
    tell: Box<dyn Fn(Chose)>,
}

/// Opens a list under `anchor`, with the cursor on `at`.
pub fn open(
    anchor: &gtk::Widget,
    items: &[Item],
    at: usize,
    width: i32,
    tell: impl Fn(Chose) + 'static,
) {
    let popover = gtk::Popover::new();
    popover.add_css_class("menu");
    popover.set_has_arrow(false);
    popover.set_halign(gtk::Align::End);
    popover.set_position(gtk::PositionType::Bottom);
    let column = widgets::vbox(0);
    column.set_accessible_role(gtk::AccessibleRole::ListBox);
    column.set_focusable(true);
    let rows: Vec<gtk::Box> = items.iter().map(|item| row(item, &column)).collect();
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_propagate_natural_height(true);
    scroller.set_max_content_height(500);
    scroller.set_size_request(width - 12, -1);
    scroller.set_child(Some(&column));
    popover.set_child(Some(&scroller));
    popover.set_parent(anchor);
    let list = Rc::new(List {
        popover,
        scroller,
        rows,
        at: Cell::new(usize::MAX),
        is_over: Cell::new(false),
        tell: Box::new(tell),
    });
    list.listen(anchor);
    list.popover.popup();
    column.grab_focus();
    list.mark(at.min(items.len().saturating_sub(1)));
}

fn row(item: &Item, column: &gtk::Box) -> gtk::Box {
    if item.apart {
        let line = widgets::hbox(0);
        line.add_css_class("rule");
        line.add_css_class("apart");
        column.append(&line);
    }
    let row = widgets::hbox(10);
    row.add_css_class("desk-row");
    row.set_accessible_role(gtk::AccessibleRole::Option);
    if let Some(swatch) = &item.swatch {
        row.append(&in_small(swatch));
    }
    if let Some(icon) = &item.icon {
        row.append(&Icon::new(icon, icon::SMALL));
    }
    let title = widgets::label(&item.title, &["desk-row-text"]);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title.set_hexpand(true);
    row.append(&title);
    if !item.detail.is_empty() {
        row.append(&widgets::label(&item.detail, &["desk-row-detail"]));
    }
    if !item.keys.is_empty() {
        row.append(&keys(&item.keys));
    }
    widgets::name(&row, &item.title);
    column.append(&row);
    row
}

/// A theme's ground with a few of its colours.
pub fn in_small(swatch: &Swatch) -> gtk::Box {
    const SIZE: (f32, f32) = (64.0, 20.0);
    const DOT: f32 = 6.0;
    const GAP: f32 = 4.0;
    let colour = |hex: u32| {
        let part = |shift: u32| (hex >> shift & 0xff) as f32 / 255.0;
        gdk::RGBA::new(part(16), part(8), part(0), 1.0)
    };
    let snapshot = gtk::Snapshot::new();
    let whole = graphene::Rect::new(0.0, 0.0, SIZE.0, SIZE.1);
    let shape = gsk::RoundedRect::from_rect(whole, 4.0);
    snapshot.push_rounded_clip(&shape);
    snapshot.append_color(&colour(swatch.background), &whole);
    snapshot.pop();
    let line = gdk::RGBA::new(0.5, 0.5, 0.5, 0.35);
    snapshot.append_border(&shape, &[1.0; 4], &[line; 4]);
    let count = swatch.hues.len() as f32;
    let mut x = (SIZE.0 - count * DOT - (count - 1.0) * GAP) / 2.0;
    for hue in &swatch.hues {
        let dot = graphene::Rect::new(x, (SIZE.1 - DOT) / 2.0, DOT, DOT);
        snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(dot, DOT / 2.0));
        snapshot.append_color(&colour(*hue), &dot);
        snapshot.pop();
        x += DOT + GAP;
    }
    let size = graphene::Size::new(SIZE.0, SIZE.1);
    let picture = gtk::Picture::new();
    picture.set_paintable(snapshot.to_paintable(Some(&size)).as_ref());
    picture.set_can_shrink(false);
    // A picture grows as wide as its height allows, which a column keeps small.
    let small = widgets::vbox(0);
    small.set_valign(gtk::Align::Center);
    small.append(&picture);
    small
}

impl List {
    fn mark(self: &Rc<Self>, to: usize) {
        let from = self.at.replace(to);
        if from == to {
            return;
        }
        for (at, chosen) in [(from, false), (to, true)] {
            if let Some(row) = self.rows.get(at) {
                set_class(row, "chosen", chosen);
                row.update_state(&[gtk::accessible::State::Selected(Some(chosen))]);
            }
        }
        let list = Rc::downgrade(self);
        // Once it has its place.
        glib::idle_add_local_once(move || {
            if let Some(list) = list.upgrade()
                && let Some(row) = list.rows.get(list.at.get())
                && let Some(column) = row.parent()
                && let Some(bounds) = row.compute_bounds(&column)
            {
                let top = f64::from(bounds.y());
                let place = list.scroller.vadjustment();
                place.clamp_page(top, top + f64::from(bounds.height()));
            }
        });
    }

    fn end(&self, how: Chose) {
        if self.is_over.replace(true) {
            return;
        }
        self.popover.popdown();
        // Its row goes on with the keyboard, before anything else that opens
        // takes it.
        let mut around = self.popover.parent();
        while let Some(widget) = around {
            if widget.is_focusable() {
                widget.grab_focus();
                break;
            }
            around = widget.parent();
        }
        (self.tell)(how);
    }

    fn listen(self: &Rc<Self>, anchor: &gtk::Widget) {
        // The control keeps the list for as long as it is open. When it goes
        // before that, it does not let go of the popover by itself.
        let list = self.clone();
        let kept = Cell::new(Some(anchor.connect_destroy(move |_| {
            list.end(Chose::Left);
            list.popover.unparent();
        })));
        let (weak, anchor) = (Rc::downgrade(self), anchor.downgrade());
        self.popover.connect_closed(move |popover| {
            if let Some(list) = weak.upgrade() {
                list.end(Chose::Left);
            }
            let (popover, anchor, kept) = (popover.clone(), anchor.clone(), kept.take());
            glib::idle_add_local_once(move || {
                popover.unparent();
                if let (Some(anchor), Some(kept)) = (anchor.upgrade(), kept) {
                    anchor.disconnect(kept);
                }
            });
        });
        for (at, row) in self.rows.iter().enumerate() {
            let click = gtk::GestureClick::new();
            let weak = Rc::downgrade(self);
            click.connect_released(move |_, _, _, _| {
                if let Some(list) = weak.upgrade() {
                    list.end(Chose::Took(at));
                }
            });
            row.add_controller(click);
        }
        let pressed = gtk::EventControllerKey::new();
        pressed.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        pressed.connect_key_pressed(move |controller, _, _, _| {
            let press = controller.current_event().and_then(Press::new);
            if let (Some(list), Some(key)) = (weak.upgrade(), press.and_then(|press| press.key)) {
                list.key(key);
            }
            glib::Propagation::Stop
        });
        self.popover.add_controller(pressed);
    }

    fn key(self: &Rc<Self>, key: Key) {
        let (at, last) = (self.at.get(), self.rows.len().saturating_sub(1));
        let ctrl = |c| key == Key::ctrl(c);
        let to = match key.code {
            _ if ctrl('n') => at + 1,
            _ if ctrl('p') => at.saturating_sub(1),
            _ if ctrl('d') => at + 8,
            _ if ctrl('u') => at.saturating_sub(8),
            _ if key.ctrl || key.alt || key.cmd => return,
            Code::Char('j') | Code::Down | Code::Tab if !key.shift => at + 1,
            Code::Char('k') | Code::Up | Code::Tab => at.saturating_sub(1),
            Code::Char('g') | Code::Home => 0,
            Code::Char('G') | Code::End => last,
            Code::Enter | Code::Char(' ' | 'l') => return self.end(Chose::Took(at)),
            Code::Esc | Code::Char('q' | 'h') => return self.end(Chose::Left),
            _ => return,
        };
        let to = to.min(last);
        if to != at {
            self.mark(to);
            (self.tell)(Chose::Moved(to));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[gtk::test]
    fn a_list_goes_with_the_control_it_opened_at() {
        let window = gtk::Window::new();
        let around = widgets::vbox(0);
        let anchor = gtk::Button::with_label("Add");
        around.append(&anchor);
        window.set_child(Some(&around));
        window.present();
        let lefts = Rc::new(Cell::new(0));
        let told = lefts.clone();
        open(
            anchor.upcast_ref(),
            &[Item::default()],
            0,
            304,
            move |how| {
                assert!(matches!(how, Chose::Left));
                told.set(told.get() + 1);
            },
        );
        let popover = anchor.last_child().and_downcast::<gtk::Popover>();
        let popover = popover.expect("it is open").downgrade();
        while glib::MainContext::default().iteration(false) {}
        assert!(popover.upgrade().is_some_and(|list| list.is_visible()));
        around.remove(&anchor);
        drop(anchor);
        // GTK holds what it drew until the next frame.
        let end = Instant::now() + Duration::from_secs(5);
        while popover.upgrade().is_some() && Instant::now() < end {
            glib::MainContext::default().iteration(false);
        }
        assert_eq!(lefts.get(), 1);
        assert!(popover.upgrade().is_none());
        // Nobody holds what it was to tell.
        assert_eq!(Rc::strong_count(&lefts), 1);
        window.destroy();
    }
}
