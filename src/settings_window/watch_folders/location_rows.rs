//! Location-tagging rows for the per-folder rules dialog.

use gettextrs::gettext;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use glib::clone;
use gtk::prelude::*;
use gtk::{Box, Button};
use libadwaita as adw;

use crate::app_context::AppContext;
use crate::config::{FixedLocation, FolderLocationMode, FolderRules};
use crate::library::{GeoPoint, pick_location};
use crate::watch_path_display::display_watch_path;

use super::rules_dialog::{combo_row, switch_row};

/// Location-tagging rows grouped together so `RulesForm` stays compact.
pub(super) struct LocationRows {
    mode: adw::ComboRow,
    fixed_row: adw::ActionRow,
    choose_btn: Button,
    overwrite: adw::SwitchRow,
    fixed_location: Rc<RefCell<Option<FixedLocation>>>,
}

impl LocationRows {
    pub(super) fn new(current: &FolderRules) -> Self {
        let mode_idx = location_mode_index(current.location_mode);
        let mode = combo_row(
            &gettext("Upload Location"),
            &location_mode_description(mode_idx),
            &[
                &gettext("Disabled"),
                &gettext("Current Device Location"),
                &gettext("Specific Location"),
            ],
            mode_idx,
        );
        let choose_btn = Button::builder()
            .label(gettext("Choose…"))
            .valign(gtk::Align::Center)
            .build();
        let fixed_row = adw::ActionRow::builder()
            .title(gettext("Specific Location"))
            .subtitle(fixed_location_subtitle(current.fixed_location.as_ref()))
            .subtitle_lines(2)
            .build();
        fixed_row.add_suffix(&choose_btn);
        let overwrite = switch_row(
            &gettext("Overwrite Existing Location"),
            &gettext("Replace GPS coordinates even when a photo already has a location."),
            2,
            current.overwrite_existing_location,
        );
        overwrite.set_title_lines(1);
        Self {
            mode,
            fixed_row,
            choose_btn,
            overwrite,
            fixed_location: Rc::new(RefCell::new(current.fixed_location.clone())),
        }
    }

    pub(super) fn append_to(&self, content: &Box) {
        let group = adw::PreferencesGroup::builder()
            .title(gettext("Location"))
            .build();
        group.add(&self.mode);
        group.add(&self.fixed_row);
        group.add(&self.overwrite);
        content.append(&group);
    }

    pub(super) fn connect(
        &self,
        dialog: &adw::Window,
        ctx: &Arc<AppContext>,
        folder_path: &str,
        save_btn: &Button,
    ) {
        self.sync_visibility(save_btn);
        let (fixed_row, overwrite, fixed_loc, save) = (
            self.fixed_row.clone(),
            self.overwrite.clone(),
            self.fixed_location.clone(),
            save_btn.clone(),
        );
        self.mode.connect_selected_notify(move |row| {
            let idx = row.selected();
            row.set_subtitle(&location_mode_description(idx));
            fixed_row.set_visible(idx == 2);
            overwrite.set_visible(idx != 0);
            save.set_sensitive(idx != 2 || fixed_loc.borrow().is_some());
        });
        self.connect_choose_button(dialog, ctx, folder_path, save_btn);
    }

    pub(super) fn values(&self) -> (FolderLocationMode, Option<FixedLocation>, bool) {
        let fixed_location = self.fixed_location.borrow().clone();
        let location_mode = match location_mode_from_index(self.mode.selected()) {
            FolderLocationMode::Fixed if fixed_location.is_none() => FolderLocationMode::Disabled,
            other => other,
        };
        (location_mode, fixed_location, self.overwrite.is_active())
    }

    fn sync_visibility(&self, save_btn: &Button) {
        let idx = self.mode.selected();
        self.fixed_row.set_visible(idx == 2);
        self.overwrite.set_visible(idx != 0);
        save_btn.set_sensitive(idx != 2 || self.fixed_location.borrow().is_some());
    }

    fn connect_choose_button(
        &self,
        dialog: &adw::Window,
        ctx: &Arc<AppContext>,
        folder_path: &str,
        save_btn: &Button,
    ) {
        let (ctx, subtitle) = (ctx.clone(), display_watch_path(folder_path));
        let (fixed_row, fixed_loc, mode, save) = (
            self.fixed_row.clone(),
            self.fixed_location.clone(),
            self.mode.clone(),
            save_btn.clone(),
        );
        self.choose_btn.connect_clicked(clone!(
            #[weak]
            dialog,
            move |_| {
                let initial = fixed_loc
                    .borrow()
                    .as_ref()
                    .and_then(|loc| GeoPoint::new(loc.latitude, loc.longitude));
                let cfg = ctx.config.read().data.clone();
                let (fixed_row, fixed_loc, mode, save) = (
                    fixed_row.clone(),
                    fixed_loc.clone(),
                    mode.clone(),
                    save.clone(),
                );
                pick_location(
                    &dialog,
                    ctx.api_client.clone(),
                    &cfg,
                    &subtitle,
                    initial,
                    Rc::new(move |point, label| {
                        let updated = FixedLocation::new(point.lat, point.lon, label);
                        fixed_row.set_subtitle(&fixed_location_subtitle(updated.as_ref()));
                        *fixed_loc.borrow_mut() = updated;
                        save.set_sensitive(mode.selected() != 2 || fixed_loc.borrow().is_some());
                    }),
                );
            }
        ));
    }
}

fn location_mode_index(mode: FolderLocationMode) -> u32 {
    match mode {
        FolderLocationMode::Disabled => 0,
        FolderLocationMode::Device => 1,
        FolderLocationMode::Fixed => 2,
    }
}

fn location_mode_from_index(index: u32) -> FolderLocationMode {
    match index {
        1 => FolderLocationMode::Device,
        2 => FolderLocationMode::Fixed,
        _ => FolderLocationMode::Disabled,
    }
}

fn location_mode_description(index: u32) -> String {
    match index {
        1 => gettext("Tag newly added files with this device's location."),
        2 => gettext("Tag uploads from this folder with a chosen location."),
        _ => gettext("Do not automatically tag location for this folder."),
    }
}

fn fixed_location_subtitle(location: Option<&FixedLocation>) -> String {
    match location {
        Some(loc) => loc.display(),
        None => gettext("Choose a location on the map"),
    }
}
