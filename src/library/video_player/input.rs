//! Button, volume, seek, and pointer event wiring for `VideoPlayer`.

use std::rc::Rc;

use gtk::prelude::*;

use super::VideoPlayer;
use super::controls::volume_icon;

impl VideoPlayer {
    pub(super) fn connect_buttons(self: &Rc<Self>) {
        let c = &self.controls;
        c.play.connect_clicked(self.on_click(|p| p.toggle_play()));
        c.stop.connect_clicked(self.on_click(|p| p.stop()));
        c.back.connect_clicked(self.on_click(|p| p.skip(false)));
        c.forward.connect_clicked(self.on_click(|p| p.skip(true)));
        c.fullscreen
            .connect_clicked(self.on_click(|p| (p.hooks.fullscreen)()));
        for check in &c.speeds {
            check.connect_toggled(self.on_picked(|p| p.apply_speed()));
        }
        // A closed menu leaves focus on its button, where Space would reopen it.
        for menu in [&c.speed, &c.tracks, &c.volume_menu] {
            let play = c.play.downgrade();
            menu.connect_active_notify(move |menu| {
                if !menu.is_active()
                    && let Some(play) = play.upgrade()
                {
                    play.grab_focus();
                }
            });
        }
        let weak = Rc::downgrade(self);
        c.seek.connect_change_value(move |_, _, value| {
            if let Some(p) = weak.upgrade() {
                p.seek_to(value);
            }
            glib::Propagation::Proceed
        });
    }

    pub(super) fn connect_volume(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.controls.volume.connect_value_changed(move |scale| {
            if let Some(p) = weak.upgrade() {
                p.play.set_volume(scale.value());
                p.update_volume_icon();
            }
        });
        let weak = Rc::downgrade(self);
        self.controls.mute.connect_toggled(move |mute| {
            if let Some(p) = weak.upgrade() {
                p.play.set_mute(mute.is_active());
                p.update_volume_icon();
            }
        });
    }

    pub(super) fn connect_pointer(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.controls.hover.connect_motion(move |_, _, _| {
            if let Some(p) = weak.upgrade() {
                p.bump_controls();
            }
        });
        let motion = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(self);
        motion.connect_motion(move |_, x, y| {
            if let Some(p) = weak.upgrade()
                && p.pointer.replace((x, y)) != (x, y)
            {
                p.bump_controls();
            }
        });
        self.surface.add_controller(motion);
        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |_, n_press, _, _| {
            let Some(p) = weak.upgrade() else {
                return;
            };
            match n_press {
                1 => p.bump_controls(),
                2 => (p.hooks.fullscreen)(),
                _ => {}
            }
        });
        self.surface.add_controller(click);
    }

    fn on_click<F: Fn(&Rc<Self>) + 'static>(
        self: &Rc<Self>,
        f: F,
    ) -> impl Fn(&gtk::Button) + use<F> {
        let weak = Rc::downgrade(self);
        move |_| {
            if let Some(p) = weak.upgrade() {
                f(&p);
            }
        }
    }

    pub(super) fn on_picked<F: Fn(&Rc<Self>) + 'static>(
        self: &Rc<Self>,
        f: F,
    ) -> impl Fn(&gtk::CheckButton) + use<F> {
        let weak = Rc::downgrade(self);
        move |check| {
            if check.is_active()
                && let Some(p) = weak.upgrade()
            {
                f(&p);
            }
        }
    }

    fn update_volume_icon(&self) {
        self.controls
            .volume_menu
            .set_icon_name(volume_icon(self.volume(), self.muted()));
    }
}
