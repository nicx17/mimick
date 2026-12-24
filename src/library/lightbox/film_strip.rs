//! Windowed thumbnail film strip beneath the lightbox photo for quick jumping.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;

use super::Lightbox;
use crate::library::asset_object::AssetObject;

const THUMB_SIZE: i32 = 40;
const THUMB_SPACING: i32 = 4;
const HALF_WINDOW: u32 = 7;

pub(super) struct FilmStrip {
    pub(super) root: gtk::Box,
    scroller: gtk::ScrolledWindow,
    thumbs: gtk::Box,
    /// Range currently rendered: `(start, end, current_pos)`.
    rendered: RefCell<Option<(u32, u32, u32)>>,
}

impl FilmStrip {
    pub(super) fn new() -> Self {
        let thumbs = gtk::Box::builder().spacing(THUMB_SPACING).build();
        // `External` vscrollbar policy so GTK honors `max_content_height`.
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::External)
            .propagate_natural_width(true)
            .propagate_natural_height(true)
            .min_content_height(THUMB_SIZE)
            .max_content_height(THUMB_SIZE)
            .child(&thumbs)
            .build();
        let root = gtk::Box::builder()
            .spacing(4)
            .halign(gtk::Align::Center)
            .visible(false)
            .css_classes(["mimick-stack-strip"])
            .build();
        root.append(&scroller);
        Self {
            root,
            scroller,
            thumbs,
            rendered: RefCell::default(),
        }
    }

    pub(super) fn clear(&self) {
        self.rendered.take();
        while let Some(child) = self.thumbs.first_child() {
            self.thumbs.remove(&child);
        }
        self.root.set_visible(false);
    }
}

/// Inclusive start and exclusive end of the centered thumbnail window.
pub(super) fn window_bounds(pos: u32, total: u32) -> (u32, u32) {
    let start = pos.saturating_sub(HALF_WINDOW);
    let end = pos.saturating_add(HALF_WINDOW + 1).min(total);
    (start, end)
}

impl Lightbox {
    pub(super) fn sync_film_strip_visible(&self) {
        let total = self.ui.grid.model.n_items();
        let shown = total > 1
            && !self.edit_mode.is_active()
            && !self.face_mode.is_active()
            && !self.ui.window.is_fullscreen()
            && !self.stack.root.get_visible();
        self.film_strip.root.set_visible(shown);
    }

    pub(super) fn sync_film_strip(self: &Rc<Self>) {
        let total = self.ui.grid.model.n_items();
        if total <= 1 {
            self.film_strip.clear();
            return;
        }
        let pos = self.pos.get().min(total - 1);
        let (start, end) = window_bounds(pos, total);
        let already = self
            .film_strip
            .rendered
            .borrow()
            .is_some_and(|(s, e, _)| s == start && e == end);
        if already {
            self.mark_film_strip_current(pos);
            self.sync_film_strip_visible();
            return;
        }
        self.rebuild_film_strip(start, end, pos);
    }

    fn rebuild_film_strip(self: &Rc<Self>, start: u32, end: u32, pos: u32) {
        while let Some(child) = self.film_strip.thumbs.first_child() {
            self.film_strip.thumbs.remove(&child);
        }
        for idx in start..end {
            let Some(item) = self.ui.grid.model.item(idx).and_downcast::<AssetObject>() else {
                continue;
            };
            self.film_strip
                .thumbs
                .append(&self.film_thumb(idx, &item.id()));
        }
        let count = i32::try_from(end.saturating_sub(start)).unwrap_or(0);
        let width = count.saturating_mul(THUMB_SIZE + THUMB_SPACING) - THUMB_SPACING;
        self.film_strip.scroller.set_max_content_width(width);
        *self.film_strip.rendered.borrow_mut() = Some((start, end, pos));
        self.mark_film_strip_current(pos);
        self.sync_film_strip_visible();
    }

    fn film_thumb(self: &Rc<Self>, idx: u32, asset_id: &str) -> gtk::Button {
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .width_request(THUMB_SIZE)
            .height_request(THUMB_SIZE)
            .build();
        crate::library::thumbnail_loader::load_into_picture(
            self.ui.ctx.clone(),
            asset_id.to_string(),
            picture.clone(),
            false,
        );
        let button = gtk::Button::builder()
            .child(&picture)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["flat", "mimick-stack-thumb"])
            .build();
        button.set_widget_name(&idx.to_string());
        let lb = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(lb) = lb.upgrade() {
                lb.member.take();
                lb.pos.set(idx);
                lb.render();
            }
        });
        button
    }

    fn mark_film_strip_current(&self, pos: u32) {
        let needle = pos.to_string();
        let mut child = self.film_strip.thumbs.first_child();
        while let Some(thumb) = child {
            child = thumb.next_sibling();
            if thumb.widget_name() == needle {
                thumb.add_css_class("mimick-stack-current");
            } else {
                thumb.remove_css_class("mimick-stack-current");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::window_bounds;

    #[test]
    fn window_bounds_centers_and_clamps() {
        assert_eq!(window_bounds(0, 5), (0, 5));
        assert_eq!(window_bounds(10, 30), (3, 18));
        assert_eq!(window_bounds(28, 30), (21, 30));
    }
}
