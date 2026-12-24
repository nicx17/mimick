//! Windowed, animated thumbnail film strip beneath the lightbox photo for quick jumping.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use gtk::prelude::*;
use libadwaita::prelude::AnimationExt;

use super::Lightbox;
use crate::library::asset_object::AssetObject;

const THUMB_SIZE: i32 = 40;
const THUMB_SPACING: i32 = 4;
const STEP_PX: f64 = (THUMB_SIZE + THUMB_SPACING) as f64;
const HALF_WINDOW: u32 = 10;
const RING_MS: u32 = 220;
const SCROLL_MS: u32 = 260;

pub(super) struct FilmStrip {
    pub(super) root: gtk::Box,
    scroller: gtk::ScrolledWindow,
    thumbs: gtk::Box,
    indicator_layer: gtk::Fixed,
    indicator: gtk::Box,
    /// Currently mounted thumbnails in order: `(index, asset_id, button)`.
    tiles: RefCell<VecDeque<(u32, String, gtk::Button)>>,
    ring_x: Rc<Cell<f64>>,
    ring_ready: Cell<bool>,
    ring_anim: RefCell<Option<libadwaita::TimedAnimation>>,
    scroll_anim: Rc<RefCell<Option<libadwaita::TimedAnimation>>>,
    scroll_gen: Rc<Cell<u64>>,
}

impl FilmStrip {
    pub(super) fn new() -> Self {
        let thumbs = gtk::Box::builder().spacing(THUMB_SPACING).build();
        let indicator = gtk::Box::builder()
            .width_request(THUMB_SIZE)
            .height_request(THUMB_SIZE)
            .can_target(false)
            .css_classes(["mimick-film-indicator"])
            .build();
        let indicator_layer = gtk::Fixed::builder().can_target(false).build();
        indicator_layer.put(&indicator, 0.0, 0.0);
        let overlay = gtk::Overlay::builder().child(&thumbs).build();
        overlay.add_overlay(&indicator_layer);
        // `External` vscrollbar policy so GTK honors `max_content_height`.
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::External)
            .propagate_natural_width(true)
            .propagate_natural_height(true)
            .min_content_height(THUMB_SIZE)
            .max_content_height(THUMB_SIZE)
            .child(&overlay)
            .build();
        let root = gtk::Box::builder()
            .spacing(4)
            .halign(gtk::Align::Center)
            .visible(false)
            .css_classes(["mimick-film-strip"])
            .build();
        root.append(&scroller);
        Self {
            root,
            scroller,
            thumbs,
            indicator_layer,
            indicator,
            tiles: RefCell::default(),
            ring_x: Rc::new(Cell::new(0.0)),
            ring_ready: Cell::new(false),
            ring_anim: RefCell::default(),
            scroll_anim: Rc::default(),
            scroll_gen: Rc::new(Cell::new(0)),
        }
    }

    pub(super) fn clear(&self) {
        self.stop_animations();
        self.ring_ready.set(false);
        self.tiles.borrow_mut().clear();
        while let Some(child) = self.thumbs.first_child() {
            self.thumbs.remove(&child);
        }
        self.root.set_visible(false);
    }

    fn stop_animations(&self) {
        self.scroll_gen.set(self.scroll_gen.get().wrapping_add(1));
        if let Some(anim) = self.ring_anim.take() {
            anim.pause();
        }
        if let Some(anim) = self.scroll_anim.borrow_mut().take() {
            anim.pause();
        }
    }

    fn place_indicator(&self, x: f64) {
        self.ring_x.set(x);
        self.indicator_layer.move_(&self.indicator, x, 0.0);
    }
}

/// Inclusive start and exclusive end of the centered thumbnail window.
pub(super) fn window_bounds(pos: u32, total: u32) -> (u32, u32) {
    let start = pos.saturating_sub(HALF_WINDOW);
    let end = pos.saturating_add(HALF_WINDOW + 1).min(total);
    (start, end)
}

/// Left-edge pixel position for the thumbnail at `offset` within the strip.
fn tile_x(offset: usize) -> f64 {
    offset as f64 * STEP_PX
}

/// Horizontal shift caused by popping/prepending tiles at the front of the window.
fn front_shift_px(removed_front: usize, added_front: usize) -> f64 {
    (added_front as f64 - removed_front as f64) * STEP_PX
}

/// Target scroll adjustment that centers `offset` within the visible viewport.
fn target_scroll_x(offset: usize, page_size: f64, lower: f64, upper: f64) -> f64 {
    let center = (offset as f64 + 0.5) * STEP_PX;
    (center - page_size / 2.0).clamp(lower, (upper - page_size).max(lower))
}

fn asset_at(ui: &crate::library::LibraryWindowUi, idx: u32) -> Option<String> {
    ui.grid
        .model
        .item(idx)
        .and_downcast::<AssetObject>()
        .map(|item| item.id())
}

impl Lightbox {
    pub(super) fn sync_film_strip_visible(&self) {
        let enabled = self.ui.ctx.config.read().data.library_film_strip;
        let total = self.ui.grid.model.n_items();
        let shown = enabled
            && total > 1
            && !self.edit_mode.is_active()
            && !self.face_mode.is_active()
            && !self.ui.window.is_fullscreen()
            && !self.stack.root.get_visible();
        self.film_strip.root.set_visible(shown);
    }

    pub(super) fn sync_film_strip(self: &Rc<Self>) {
        let enabled = self.ui.ctx.config.read().data.library_film_strip;
        let total = self.ui.grid.model.n_items();
        if !enabled || total <= 1 {
            self.film_strip.clear();
            return;
        }
        let pos = self.pos.get().min(total - 1);
        let (start, end) = window_bounds(pos, total);
        let shift_px = if self.can_slide_film_strip(start, end) {
            self.slide_film_strip(start, end)
        } else {
            self.rebuild_film_strip(start, end);
            0.0
        };
        let count = i32::try_from(self.film_strip.tiles.borrow().len()).unwrap_or(0);
        let width = count.saturating_mul(THUMB_SIZE + THUMB_SPACING) - THUMB_SPACING;
        self.film_strip.scroller.set_max_content_width(width.max(0));
        self.mark_film_strip_current(pos);
        self.sync_film_strip_visible();
        self.animate_film_strip_to(pos, shift_px);
    }

    /// True when the existing tiles overlap `start..end` and still match the model.
    fn can_slide_film_strip(&self, start: u32, end: u32) -> bool {
        let tiles = self.film_strip.tiles.borrow();
        let (Some((cur_start, _, _)), Some((cur_end_incl, _, _))) = (tiles.front(), tiles.back())
        else {
            return false;
        };
        let cur_end = cur_end_incl + 1;
        let overlap_start = start.max(*cur_start);
        let overlap_end = end.min(cur_end);
        if overlap_start >= overlap_end {
            return false;
        }
        tiles
            .iter()
            .filter(|(idx, _, _)| *idx == overlap_start || *idx + 1 == overlap_end)
            .all(|(idx, id, _)| asset_at(&self.ui, *idx).as_deref() == Some(id.as_str()))
    }

    /// Keep overlapping thumbnails alive; returns the pixel shift at the front edge.
    fn slide_film_strip(self: &Rc<Self>, start: u32, end: u32) -> f64 {
        let mut tiles = self.film_strip.tiles.borrow_mut();
        let mut removed_front = 0usize;
        while tiles.front().is_some_and(|(idx, _, _)| *idx < start) {
            if let Some((_, _, btn)) = tiles.pop_front() {
                self.film_strip.thumbs.remove(&btn);
                removed_front += 1;
            }
        }
        while tiles.back().is_some_and(|(idx, _, _)| *idx >= end) {
            if let Some((_, _, btn)) = tiles.pop_back() {
                self.film_strip.thumbs.remove(&btn);
            }
        }
        let mut added_front = 0usize;
        let mut front = tiles.front().map_or(end, |(idx, _, _)| *idx);
        while front > start {
            front -= 1;
            if let Some(id) = asset_at(&self.ui, front) {
                let btn = self.film_thumb(front, &id);
                self.film_strip.thumbs.prepend(&btn);
                tiles.push_front((front, id, btn));
                added_front += 1;
            }
        }
        let mut next = tiles.back().map_or(start, |(idx, _, _)| idx + 1);
        while next < end {
            if let Some(id) = asset_at(&self.ui, next) {
                let btn = self.film_thumb(next, &id);
                self.film_strip.thumbs.append(&btn);
                tiles.push_back((next, id, btn));
            }
            next += 1;
        }
        front_shift_px(removed_front, added_front)
    }

    fn rebuild_film_strip(self: &Rc<Self>, start: u32, end: u32) {
        self.film_strip.stop_animations();
        self.film_strip.ring_ready.set(false);
        self.film_strip.tiles.borrow_mut().clear();
        while let Some(child) = self.film_strip.thumbs.first_child() {
            self.film_strip.thumbs.remove(&child);
        }
        let mut tiles = VecDeque::new();
        for idx in start..end {
            if let Some(id) = asset_at(&self.ui, idx) {
                let btn = self.film_thumb(idx, &id);
                self.film_strip.thumbs.append(&btn);
                tiles.push_back((idx, id, btn));
            }
        }
        *self.film_strip.tiles.borrow_mut() = tiles;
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
            .css_classes(["flat", "mimick-film-thumb"])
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
        for (idx, _, btn) in self.film_strip.tiles.borrow().iter() {
            if *idx == pos {
                btn.add_css_class("mimick-film-current");
            } else {
                btn.remove_css_class("mimick-film-current");
            }
        }
    }

    fn animate_film_strip_to(&self, pos: u32, shift_px: f64) {
        let Some(offset) = self
            .film_strip
            .tiles
            .borrow()
            .iter()
            .position(|(idx, _, _)| *idx == pos)
        else {
            return;
        };
        self.animate_ring_to(offset, shift_px);
        self.animate_scroll_to(offset, shift_px);
    }

    fn animate_ring_to(&self, offset: usize, shift_px: f64) {
        let target_x = tile_x(offset);
        if let Some(anim) = self.film_strip.ring_anim.take() {
            anim.pause();
        }
        if !self.film_strip.ring_ready.replace(true) {
            self.film_strip.place_indicator(target_x);
            return;
        }
        // Compensate for tiles added/removed at the front so the ring glides continuously.
        let from_x = self.film_strip.ring_x.get() + shift_px;
        self.film_strip.place_indicator(from_x);
        if (target_x - from_x).abs() < 0.5 {
            self.film_strip.place_indicator(target_x);
            return;
        }
        let layer = self.film_strip.indicator_layer.downgrade();
        let indicator = self.film_strip.indicator.downgrade();
        let ring_x = self.film_strip.ring_x.clone();
        let target = libadwaita::CallbackAnimationTarget::new(move |value| {
            ring_x.set(value);
            if let (Some(layer), Some(indicator)) = (layer.upgrade(), indicator.upgrade()) {
                layer.move_(&indicator, value, 0.0);
            }
        });
        let anim = libadwaita::TimedAnimation::new(
            &self.film_strip.indicator_layer,
            from_x,
            target_x,
            RING_MS,
            target,
        );
        anim.set_easing(libadwaita::Easing::EaseOutCubic);
        anim.play();
        *self.film_strip.ring_anim.borrow_mut() = Some(anim);
    }

    fn animate_scroll_to(&self, offset: usize, shift_px: f64) {
        let generation = self.film_strip.scroll_gen.get().wrapping_add(1);
        self.film_strip.scroll_gen.set(generation);
        if let Some(anim) = self.film_strip.scroll_anim.borrow_mut().take() {
            anim.pause();
        }
        let adj_now = self.film_strip.scroller.hadjustment();
        if shift_px.abs() > 0.0 {
            adj_now.set_value((adj_now.value() + shift_px).max(adj_now.lower()));
        }
        let scroller = self.film_strip.scroller.downgrade();
        let scroll_anim = self.film_strip.scroll_anim.clone();
        let scroll_gen = self.film_strip.scroll_gen.clone();
        glib::idle_add_local_once(move || {
            if scroll_gen.get() != generation {
                return;
            }
            let Some(scroller) = scroller.upgrade() else {
                return;
            };
            let adj = scroller.hadjustment();
            let from = adj.value();
            let to = target_scroll_x(offset, adj.page_size(), adj.lower(), adj.upper());
            if (to - from).abs() < 0.5 {
                adj.set_value(to);
                return;
            }
            let adj_step = adj.clone();
            let target = libadwaita::CallbackAnimationTarget::new(move |value| {
                adj_step.set_value(value);
            });
            let anim = libadwaita::TimedAnimation::new(&scroller, from, to, SCROLL_MS, target);
            anim.set_easing(libadwaita::Easing::EaseOutCubic);
            anim.play();
            *scroll_anim.borrow_mut() = Some(anim);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{STEP_PX, front_shift_px, target_scroll_x, tile_x, window_bounds};

    #[test]
    fn window_bounds_centers_and_clamps() {
        assert_eq!(window_bounds(0, 5), (0, 5));
        assert_eq!(window_bounds(10, 30), (0, 21));
        assert_eq!(window_bounds(28, 30), (18, 30));
    }

    #[test]
    fn slide_geometry_keeps_ring_and_scroll_continuous() {
        assert_eq!(tile_x(0), 0.0);
        assert_eq!(tile_x(2), 2.0 * STEP_PX);
        assert_eq!(front_shift_px(1, 0), -STEP_PX);
        assert_eq!(front_shift_px(0, 1), STEP_PX);
        assert_eq!(target_scroll_x(0, 200.0, 0.0, 800.0), 0.0);
        assert_eq!(
            target_scroll_x(10, 200.0, 0.0, 924.0),
            10.5 * STEP_PX - 100.0
        );
    }
}
