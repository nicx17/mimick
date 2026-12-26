//! Keyboard-first Culling (Review) mode in the lightbox with auto-advance on Pick/Reject/Rate.

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;

use super::Lightbox;
use crate::library::actions::{TrashTarget, quick_trash_single};
use crate::library::favorites::heart_icon;
use crate::library::trash_view;

/// Overlay pill bar shown at the top of the lightbox while Review Mode is active.
pub(super) struct CullMode {
    pub(super) bar: gtk::Revealer,
    pick: gtk::Button,
    reject: gtk::Button,
    compare: gtk::Button,
    done: gtk::Button,
    active: Cell<bool>,
}

impl CullMode {
    pub(super) fn new() -> Self {
        let label = gtk::Label::builder()
            .label(gettext("Review"))
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .margin_start(8)
            .build();
        let pick = bar_icon_button(heart_icon(true), &gettext("Pick & next (F)"), false);
        let reject = bar_icon_button(
            "user-trash-symbolic",
            &gettext("Reject to trash & next (X)"),
            true,
        );
        let compare = bar_icon_button(
            "view-dual-symbolic",
            &gettext("Compare side by side (V)"),
            false,
        );
        let done = gtk::Button::builder()
            .label(gettext("Done"))
            .css_classes(["suggested-action", "pill"])
            .build();
        let content = gtk::Box::builder()
            .spacing(6)
            .css_classes(["osd", "mimick-mode-bar"])
            .build();
        content.append(&label);
        content.append(&pick);
        content.append(&reject);
        content.append(&compare);
        content.append(&done);
        let bar = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::Crossfade)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Start)
            .margin_top(12)
            .child(&content)
            .build();
        Self {
            bar,
            pick,
            reject,
            compare,
            done,
            active: Cell::new(false),
        }
    }

    pub(super) fn is_active(&self) -> bool {
        self.active.get()
    }
}

fn bar_icon_button(icon: &str, tooltip: &str, destructive: bool) -> gtk::Button {
    let btn = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .css_classes(["flat", "circular"])
        .build();
    if destructive {
        btn.add_css_class("destructive-action");
    }
    btn
}

impl Lightbox {
    pub(super) fn connect_cull(self: &Rc<Self>) {
        self.on_click(&self.cull_mode.pick, Self::cull_pick);
        self.on_click(&self.cull_mode.reject, Self::cull_reject);
        self.on_click(&self.cull_mode.compare, Self::enter_compare_mode);
        self.on_click(&self.cull_mode.done, |lb| lb.exit_cull_mode());
    }

    pub(super) fn toggle_cull_mode(self: &Rc<Self>) {
        if self.cull_mode.is_active() {
            self.exit_cull_mode();
        } else {
            self.enter_cull_mode();
        }
    }

    pub(super) fn enter_cull_mode(self: &Rc<Self>) {
        self.stop_slideshow();
        self.exit_face_mode();
        self.exit_edit_mode();
        self.cull_mode.active.set(true);
        self.cull_mode.bar.set_reveal_child(true);
        self.sync_cull_buttons();
    }

    pub(super) fn exit_cull_mode(&self) {
        self.cull_mode.active.set(false);
        self.cull_mode.bar.set_reveal_child(false);
    }

    pub(super) fn sync_cull_buttons(&self) {
        let can_compare = self.ui.grid.model.n_items() > 1;
        self.cull_mode.compare.set_visible(can_compare);
        let can_trash = !trash_view::is_trash_active(&self.ui)
            && self
                .current_item()
                .as_ref()
                .and_then(TrashTarget::from_item)
                .is_some();
        self.cull_mode.reject.set_sensitive(can_trash);
    }

    /// Keyboard handler while Review Mode is active (`C`/`Esc` exit, `F` pick, `X` reject, `1-5` rate + advance).
    pub(super) fn handle_cull_key(self: &Rc<Self>, key: gtk::gdk::Key) -> bool {
        use gtk::gdk::Key;
        if !self.cull_mode.is_active() {
            return false;
        }
        match key {
            Key::c | Key::C | Key::Escape => self.exit_cull_mode(),
            Key::f | Key::F => self.cull_pick(),
            Key::x | Key::X => self.cull_reject(),
            Key::v | Key::V => self.enter_compare_mode(),
            _ => {
                let Some(stars) = cull_digit_rating(key) else {
                    return false;
                };
                if self.details.rating.rate(stars) {
                    self.advance_after_cull();
                }
            }
        }
        true
    }

    fn cull_pick(self: &Rc<Self>) {
        let Some(item) = self.current_item() else {
            return;
        };
        if !item.is_favorite() {
            self.toggle_current_favorite();
        }
        self.advance_after_cull();
    }

    fn cull_reject(self: &Rc<Self>) {
        let Some(target) = self
            .current_item()
            .as_ref()
            .and_then(TrashTarget::from_item)
        else {
            return;
        };
        if !trash_view::is_trash_active(&self.ui) && self.ui.features.get().trash {
            let lb = self.clone();
            quick_trash_single(self.ui.clone(), target.remote_id().to_string(), move || {
                lb.after_trash();
            });
        } else {
            self.confirm_trash_current();
        }
    }

    fn advance_after_cull(self: &Rc<Self>) {
        if self.pos.get() + 1 < self.ui.grid.model.n_items() {
            self.goto_next();
        }
    }
}

fn cull_digit_rating(key: gtk::gdk::Key) -> Option<u8> {
    let digit = key.to_unicode()?.to_digit(10)?;
    u8::try_from(digit).ok().filter(|stars| *stars <= 5)
}

#[cfg(test)]
mod tests {
    use super::cull_digit_rating;
    use gtk::gdk::Key;

    #[test]
    fn cull_digit_rating_accepts_zero_through_five() {
        assert_eq!(cull_digit_rating(Key::_0), Some(0));
        assert_eq!(cull_digit_rating(Key::_4), Some(4));
        assert_eq!(cull_digit_rating(Key::_6), None);
        assert_eq!(cull_digit_rating(Key::x), None);
    }
}
