//! The sidebar host: the sidebar beside the detail pane, folded to a strip
//! or open at the width the user dragged it to.

use std::rc::Rc;

use adw::prelude::*;

use super::App;
use crate::sidebar;

impl App {
    /// The window's body: the sidebar at the start, `detail` beside it.
    pub(super) fn sidebar_split(
        self: &Rc<Self>,
        sidebar: &sidebar::Sidebar,
        detail: &gtk::Box,
    ) -> gtk::Paned {
        let main = gtk::Paned::new(gtk::Orientation::Horizontal);
        main.add_css_class("sidebar-split");
        main.set_start_child(Some(&sidebar.root));
        main.set_end_child(Some(detail));
        main.set_resize_start_child(false);
        main.set_shrink_start_child(false);
        main.set_shrink_end_child(false);
        let weak = Rc::downgrade(self);
        main.connect_position_notify(move |split| {
            if let Some(app) = weak.upgrade() {
                app.sidebar_dragged(split);
            }
        });
        let weak = Rc::downgrade(self);
        self.window.connect_default_width_notify(move |_| {
            if let Some(app) = weak.upgrade() {
                app.lay_out_sidebar();
            }
        });
        main
    }

    /// Whether the sidebar shows folded: folded by the user, or the window
    /// is narrower than 1024 and the user did not open it there.
    fn sidebar_folded(&self) -> bool {
        let state = self.state.borrow();
        state.sidebar_folded
            || (self.window.default_width() < sidebar::FOLD_WIDTH && !state.sidebar_opened_narrow)
    }

    /// Shows the sidebar folded or open at its width.
    pub(super) fn lay_out_sidebar(&self) {
        if self.window.default_width() >= sidebar::FOLD_WIDTH {
            self.state.borrow_mut().sidebar_opened_narrow = false;
        }
        let folded = self.sidebar_folded();
        let width = self.state.borrow().sidebar_width;
        let ui = self.ui.borrow();
        let Some(ui) = ui.as_ref() else { return };
        ui.sidebar.fold(folded);
        ui.split
            .set_position(if folded { sidebar::STRIP } else { width });
    }

    pub fn toggle_sidebar(&self) {
        let folded = self.sidebar_folded();
        {
            let mut state = self.state.borrow_mut();
            state.sidebar_folded = !folded;
            state.sidebar_opened_narrow =
                folded && self.window.default_width() < sidebar::FOLD_WIDTH;
        }
        self.lay_out_sidebar();
    }

    /// Keeps a dragged sidebar within its bounds and remembers its width.
    fn sidebar_dragged(&self, split: &gtk::Paned) {
        let folded = self.sidebar_folded();
        let wanted = if folded {
            sidebar::STRIP
        } else {
            sidebar::width(split.position())
        };
        if split.position() != wanted {
            split.set_position(wanted);
            return;
        }
        if !folded && self.state.borrow().sidebar_width != wanted {
            self.state.borrow_mut().sidebar_width = wanted;
            self.save();
        }
    }
}
