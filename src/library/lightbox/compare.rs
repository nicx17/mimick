//! 2-up side-by-side Compare mode in the lightbox with synced zoom & pan.

mod pane;

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;

use crate::library::asset_object::AssetObject;

use super::Lightbox;
use pane::ComparePane;

const MAX_COMPARE_ZOOM: f64 = 8.0;

struct CompareBar {
    root: libadwaita::WrapBox,
    prev_btn: gtk::Button,
    next_btn: gtk::Button,
    swap_btn: gtk::Button,
    zoom_out: gtk::Button,
    zoom_reset: gtk::Button,
    zoom_in: gtk::Button,
    done_btn: gtk::Button,
}

/// Overlay container holding the two comparison panes and synced zoom/pan controls.
pub(super) struct CompareMode {
    pub(super) root: gtk::Box,
    panes_box: gtk::Box,
    bar: CompareBar,
    left: Rc<ComparePane>,
    right: Rc<ComparePane>,
    anchor_pos: Cell<u32>,
    candidate_pos: Cell<u32>,
    zoom: Cell<f64>,
    syncing_scroll: Cell<bool>,
    active: Cell<bool>,
}

impl CompareMode {
    pub(super) fn new() -> Self {
        let bar = build_compare_bar();
        let left = ComparePane::new(&gettext("Anchor"));
        let right = ComparePane::new(&gettext("Candidate"));
        let panes_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .homogeneous(true)
            .spacing(6)
            .hexpand(true)
            .vexpand(true)
            .margin_start(6)
            .margin_end(6)
            .margin_bottom(6)
            .build();
        panes_box.append(&left.root);
        panes_box.append(&right.root);
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .visible(false)
            .css_classes(["mimick-compare-overlay"])
            .build();
        root.append(&bar.root);
        root.append(&panes_box);
        Self {
            root,
            panes_box,
            bar,
            left,
            right,
            anchor_pos: Cell::new(0),
            candidate_pos: Cell::new(0),
            zoom: Cell::new(1.0),
            syncing_scroll: Cell::new(false),
            active: Cell::new(false),
        }
    }

    pub(super) fn is_active(&self) -> bool {
        self.active.get()
    }

    pub(super) fn clear(&self) {
        self.active.set(false);
        self.root.set_visible(false);
        self.left.clear();
        self.right.clear();
    }
}

fn linked_buttons(buttons: &[&gtk::Button]) -> gtk::Box {
    let group = gtk::Box::builder().css_classes(["linked"]).build();
    for button in buttons {
        group.append(*button);
    }
    group
}

fn build_compare_bar() -> CompareBar {
    let prev_btn = icon_btn(
        "go-previous-symbolic",
        &gettext("Previous candidate (Left)"),
    );
    let next_btn = icon_btn("go-next-symbolic", &gettext("Next candidate (Right)"));
    let swap_btn = icon_btn(
        "object-flip-horizontal-symbolic",
        &gettext("Swap anchor & candidate (S)"),
    );
    let zoom_out = icon_btn("zoom-out-symbolic", &gettext("Zoom out (-)"));
    let zoom_reset = gtk::Button::builder()
        .label("100%")
        .tooltip_text(gettext("Reset zoom (0)"))
        .build();
    let zoom_in = icon_btn("zoom-in-symbolic", &gettext("Zoom in (+)"));
    let done_btn = gtk::Button::builder()
        .label(gettext("Done"))
        .tooltip_text(gettext("Close compare (Esc)"))
        .css_classes(["suggested-action", "pill"])
        .build();
    let root = libadwaita::WrapBox::builder()
        .child_spacing(8)
        .line_spacing(6)
        .halign(gtk::Align::Center)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(8)
        .margin_end(8)
        .build();
    root.append(&linked_buttons(&[&prev_btn, &next_btn]));
    root.append(&swap_btn);
    root.append(&linked_buttons(&[&zoom_out, &zoom_reset, &zoom_in]));
    root.append(&done_btn);
    CompareBar {
        root,
        prev_btn,
        next_btn,
        swap_btn,
        zoom_out,
        zoom_reset,
        zoom_in,
        done_btn,
    }
}

fn icon_btn(icon: &str, tooltip: &str) -> gtk::Button {
    gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .build()
}

impl Lightbox {
    pub(super) fn connect_compare(self: &Rc<Self>) {
        self.ui
            .split
            .bind_property("collapsed", &self.compare_mode.panes_box, "orientation")
            .transform_to(|_, collapsed: bool| {
                Some(if collapsed {
                    gtk::Orientation::Vertical
                } else {
                    gtk::Orientation::Horizontal
                })
            })
            .sync_create()
            .build();
        self.compare_mode.left.connect_favorite(&self.ui);
        self.compare_mode.right.connect_favorite(&self.ui);
        self.connect_compare_buttons();
        self.connect_compare_sync();
    }

    fn connect_compare_buttons(self: &Rc<Self>) {
        let bar = &self.compare_mode.bar;
        self.on_click(&bar.prev_btn, |lb| lb.step_compare_candidate(-1));
        self.on_click(&bar.next_btn, |lb| lb.step_compare_candidate(1));
        self.on_click(&bar.swap_btn, Self::swap_compare_panes);
        self.on_click(&bar.zoom_in, |lb| lb.compare_zoom_by(1.25));
        self.on_click(&bar.zoom_out, |lb| lb.compare_zoom_by(0.8));
        self.on_click(&bar.zoom_reset, |lb| lb.set_compare_zoom(1.0));
        self.on_click(&bar.done_btn, |lb| lb.exit_compare_mode(None));
        self.on_click(&self.compare_mode.left.focus_btn, |lb| {
            lb.exit_compare_mode(Some(lb.compare_mode.anchor_pos.get()));
        });
        self.on_click(&self.compare_mode.right.focus_btn, |lb| {
            lb.exit_compare_mode(Some(lb.compare_mode.candidate_pos.get()));
        });
    }

    fn connect_compare_sync(self: &Rc<Self>) {
        let left = &self.compare_mode.left;
        let right = &self.compare_mode.right;
        link_adjustments(
            self,
            &left.scrolled.hadjustment(),
            &right.scrolled.hadjustment(),
        );
        link_adjustments(
            self,
            &left.scrolled.vadjustment(),
            &right.scrolled.vadjustment(),
        );
        for pane in [left, right] {
            connect_pane_drag(&pane.scrolled);
            connect_pane_zoom(self, &pane.scrolled);
        }
    }

    pub(super) fn enter_compare_mode(self: &Rc<Self>) {
        let total = self.ui.grid.model.n_items();
        if total < 2 {
            return;
        }
        self.stop_slideshow();
        self.exit_face_mode();
        self.exit_edit_mode();
        let anchor = self.pos.get().min(total - 1);
        let candidate = next_candidate_pos(anchor, anchor, 1, total);
        self.compare_mode.anchor_pos.set(anchor);
        self.compare_mode.candidate_pos.set(candidate);
        self.compare_mode.zoom.set(1.0);
        self.compare_mode.bar.zoom_reset.set_label("100%");
        self.compare_mode.active.set(true);
        self.compare_mode.root.set_visible(true);
        self.reload_compare_pane(true);
        self.reload_compare_pane(false);
    }

    pub(super) fn exit_compare_mode(self: &Rc<Self>, jump_to: Option<u32>) {
        if !self.compare_mode.is_active() {
            return;
        }
        self.compare_mode.clear();
        if let Some(target) = jump_to
            && target != self.pos.get()
            && target < self.ui.grid.model.n_items()
        {
            self.pos.set(target);
            self.render();
        }
    }

    /// Keyboard handler while 2-up Compare Mode is active (arrows/S/zoom/1/2/Esc/V).
    pub(super) fn handle_compare_key(self: &Rc<Self>, key: gtk::gdk::Key) -> bool {
        use gtk::gdk::Key;
        if !self.compare_mode.is_active() {
            return false;
        }
        match key {
            Key::Escape | Key::v | Key::V => self.exit_compare_mode(None),
            Key::Left | Key::bracketleft => self.step_compare_candidate(-1),
            Key::Right | Key::bracketright => self.step_compare_candidate(1),
            Key::s | Key::S => self.swap_compare_panes(),
            Key::plus | Key::equal | Key::KP_Add => self.compare_zoom_by(1.25),
            Key::minus | Key::KP_Subtract => self.compare_zoom_by(0.8),
            Key::_0 | Key::KP_0 => self.set_compare_zoom(1.0),
            Key::_1 | Key::KP_1 => self.compare_mode.left.toggle_favorite(&self.ui),
            Key::_2 | Key::KP_2 => self.compare_mode.right.toggle_favorite(&self.ui),
            _ => {}
        }
        true
    }

    fn step_compare_candidate(self: &Rc<Self>, delta: i32) {
        let total = self.ui.grid.model.n_items();
        if total < 2 {
            return;
        }
        let anchor = self.compare_mode.anchor_pos.get();
        let current = self.compare_mode.candidate_pos.get();
        let next = next_candidate_pos(anchor, current, delta, total);
        self.compare_mode.candidate_pos.set(next);
        self.reload_compare_pane(false);
    }

    fn swap_compare_panes(self: &Rc<Self>) {
        let a = self.compare_mode.anchor_pos.get();
        let b = self.compare_mode.candidate_pos.get();
        self.compare_mode.anchor_pos.set(b);
        self.compare_mode.candidate_pos.set(a);
        self.reload_compare_pane(true);
        self.reload_compare_pane(false);
    }

    fn reload_compare_pane(&self, is_left: bool) {
        let pos = if is_left {
            self.compare_mode.anchor_pos.get()
        } else {
            self.compare_mode.candidate_pos.get()
        };
        let Some(item) = self.ui.grid.model.item(pos).and_downcast::<AssetObject>() else {
            return;
        };
        let pane = if is_left {
            &self.compare_mode.left
        } else {
            &self.compare_mode.right
        };
        pane.load(&self.ui, item, self.compare_mode.zoom.get());
    }

    fn compare_zoom_by(&self, factor: f64) {
        self.set_compare_zoom(self.compare_mode.zoom.get() * factor);
    }

    fn set_compare_zoom(&self, target: f64) {
        let zoom = target.clamp(1.0, MAX_COMPARE_ZOOM);
        self.compare_mode.zoom.set(zoom);
        self.compare_mode
            .bar
            .zoom_reset
            .set_label(&format!("{}%", (zoom * 100.0).round() as i32));
        self.compare_mode.left.apply_zoom(zoom);
        self.compare_mode.right.apply_zoom(zoom);
    }
}

fn link_adjustments(lb: &Rc<Lightbox>, a: &gtk::Adjustment, b: &gtk::Adjustment) {
    mirror_adjustment(lb, a, b);
    mirror_adjustment(lb, b, a);
}

fn mirror_adjustment(lb: &Rc<Lightbox>, source: &gtk::Adjustment, target: &gtk::Adjustment) {
    let weak = Rc::downgrade(lb);
    let target = target.clone();
    source.connect_value_changed(move |src| {
        let Some(lb) = weak.upgrade() else {
            return;
        };
        if lb.compare_mode.syncing_scroll.replace(true) {
            return;
        }
        let frac = scroll_fraction(src.value(), src.upper(), src.page_size());
        let dst_range = (target.upper() - target.page_size()).max(0.0);
        target.set_value(frac * dst_range);
        lb.compare_mode.syncing_scroll.set(false);
    });
}

fn connect_pane_drag(scrolled: &gtk::ScrolledWindow) {
    let drag = gtk::GestureDrag::new();
    let origin = Rc::new(Cell::new((0.0_f64, 0.0_f64)));
    let sc_begin = scrolled.clone();
    let orig_begin = origin.clone();
    drag.connect_drag_begin(move |_, _, _| {
        orig_begin.set((
            sc_begin.hadjustment().value(),
            sc_begin.vadjustment().value(),
        ));
    });
    let sc_update = scrolled.clone();
    drag.connect_drag_update(move |_, ox, oy| {
        let (sx, sy) = origin.get();
        sc_update.hadjustment().set_value(sx - ox);
        sc_update.vadjustment().set_value(sy - oy);
    });
    scrolled.add_controller(drag);
}

fn connect_pane_zoom(lb: &Rc<Lightbox>, scrolled: &gtk::ScrolledWindow) {
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    let weak = Rc::downgrade(lb);
    scroll.connect_scroll(move |ctrl, _, dy| {
        let mods = ctrl.current_event_state();
        if !mods.contains(gtk::gdk::ModifierType::CONTROL_MASK) || dy == 0.0 {
            return glib::Propagation::Proceed;
        }
        if let Some(lb) = weak.upgrade() {
            lb.compare_zoom_by(if dy < 0.0 { 1.15 } else { 1.0 / 1.15 });
        }
        glib::Propagation::Stop
    });
    scrolled.add_controller(scroll);
}

/// Step candidate index by `delta` (`+1` or `-1`), wrapping around and skipping `anchor`.
fn next_candidate_pos(anchor: u32, current: u32, delta: i32, total: u32) -> u32 {
    if total <= 1 {
        return anchor;
    }
    let total_i = i64::from(total);
    let mut pos = (i64::from(current) + i64::from(delta)).rem_euclid(total_i) as u32;
    if pos == anchor {
        pos = (i64::from(pos) + i64::from(delta.signum().max(-1))).rem_euclid(total_i) as u32;
        if pos == anchor {
            pos = (anchor + 1) % total;
        }
    }
    pos
}

/// Normalized scroll ratio in `0.0..=1.0` so differing image aspect ratios pan in lockstep.
fn scroll_fraction(value: f64, upper: f64, page_size: f64) -> f64 {
    let range = upper - page_size;
    if range <= f64::EPSILON {
        0.0
    } else {
        (value / range).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{next_candidate_pos, scroll_fraction};

    #[test]
    fn next_candidate_pos_skips_anchor_and_wraps() {
        assert_eq!(next_candidate_pos(0, 0, 1, 4), 1);
        assert_eq!(next_candidate_pos(0, 3, 1, 4), 1);
        assert_eq!(next_candidate_pos(2, 1, 1, 4), 3);
        assert_eq!(next_candidate_pos(2, 3, -1, 4), 1);
        assert_eq!(next_candidate_pos(0, 1, 1, 2), 1);
    }

    #[test]
    fn scroll_fraction_handles_zero_range_and_bounds() {
        assert_eq!(scroll_fraction(0.0, 100.0, 100.0), 0.0);
        assert!((scroll_fraction(50.0, 300.0, 100.0) - 0.25).abs() < 1e-9);
        assert_eq!(scroll_fraction(999.0, 300.0, 100.0), 1.0);
    }
}
