use gettextrs::gettext;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use glib::clone;
use gtk::prelude::*;
use gtk::{Box, Button, Orientation, ScrolledWindow};
use libadwaita as adw;

use crate::app_context::AppContext;
use crate::config::{
    FixedLocation, FolderLocationMode, FolderRules, FolderSyncMethod, StartupCatchupMode,
};
use crate::library::{GeoPoint, pick_location};
use crate::watch_path_display::display_watch_path;

use super::{parent_window, suffix_row};

/// What the rules dialog edits for one folder row.
#[derive(Clone)]
pub(crate) struct RulesTarget {
    pub(crate) ctx: Arc<AppContext>,
    pub(crate) folder_path: String,
    pub(crate) fallback_catchup_mode: StartupCatchupMode,
    pub(crate) rules: Rc<RefCell<FolderRules>>,
    pub(crate) uploads_to_library: Rc<Cell<bool>>,
    pub(crate) on_changed: Rc<dyn Fn()>,
}

/// "Folder Rules" sub-row whose button opens the rules dialog.
pub(super) fn add_rules_row(expander_row: &adw::ExpanderRow, target: RulesTarget) {
    let rules_btn = Button::builder()
        .label(gettext("Rules"))
        .tooltip_text(gettext("Edit folder rules"))
        .valign(gtk::Align::Center)
        .build();
    expander_row.add_row(&suffix_row(&gettext("Folder Rules"), &rules_btn));
    rules_btn.connect_clicked(clone!(
        #[weak]
        expander_row,
        move |_| {
            let Some(window) = parent_window(&expander_row) else {
                return;
            };
            let target = target.clone();
            glib::idle_add_local_once(move || show_folder_rules_dialog(&window, target));
        }
    ));
}

pub(crate) fn show_folder_rules_dialog(
    parent: &impl gtk::prelude::IsA<gtk::Window>,
    target: RulesTarget,
) {
    let (dialog, content) = rules_dialog_shell(parent, &target.folder_path);
    let current = target.rules.borrow().clone();
    let form = RulesForm::new(
        &current,
        target.fallback_catchup_mode.clone(),
        target.uploads_to_library.get(),
    );
    form.append_to(&content);

    let (cancel_btn, save_btn) = append_save_cancel(&content);
    form.location
        .connect(&dialog, &target.ctx, &target.folder_path, &save_btn);
    cancel_btn.connect_clicked(clone!(
        #[weak]
        dialog,
        move |_| dialog.close()
    ));
    let parent_win = parent.as_ref().clone();
    save_btn.connect_clicked(clone!(
        #[weak]
        dialog,
        move |_| {
            let updated = form.rules(&target.rules.borrow());
            let enable_device = updated.location_mode == FolderLocationMode::Device;
            *target.rules.borrow_mut() = updated;
            (target.on_changed)();
            dialog.close();
            if enable_device {
                prime_device_location(&parent_win, target.ctx.clone());
            }
        }
    ));
    dialog.present();
}

fn prime_device_location(window: &gtk::Window, ctx: Arc<AppContext>) {
    let window = window.clone();
    glib::MainContext::default().spawn_local(async move {
        if let Err(err) = ctx.location_provider.prime_with_window(&window).await {
            log::info!("Device location permission not primed: {}", err);
        }
    });
}

fn rules_dialog_shell(
    parent: &impl gtk::prelude::IsA<gtk::Window>,
    folder_path: &str,
) -> (adw::Window, Box) {
    let dialog = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(gettext("Folder Rules"))
        .default_width(420)
        .default_height(680)
        .width_request(360)
        .build();
    let content = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(12)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    let scroll = ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .vexpand(true)
        .child(&content)
        .build();
    dialog.set_content(Some(&scroll));
    let title = gtk::Label::builder()
        .label(display_watch_path(folder_path))
        .halign(gtk::Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .max_width_chars(28)
        .css_classes(["title-4"])
        .build();
    content.append(&title);
    (dialog, content)
}

fn append_save_cancel(content: &Box) -> (Button, Button) {
    let actions = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .halign(gtk::Align::End)
        .build();
    let cancel_btn = Button::builder().label(gettext("Cancel")).build();
    let save_btn = Button::builder()
        .label(gettext("Save"))
        .css_classes(vec!["suggested-action".to_string()])
        .build();
    actions.append(&cancel_btn);
    actions.append(&save_btn);
    content.append(&actions);
    (cancel_btn, save_btn)
}

/// Editable rows of the folder rules dialog.
struct RulesForm {
    sync_method: adw::ComboRow,
    startup_scan: adw::ComboRow,
    delete_folder_to_album: adw::SwitchRow,
    delete_album_to_folder: adw::SwitchRow,
    ignore_hidden: adw::SwitchRow,
    include_xmp: adw::SwitchRow,
    max_size_entry: adw::EntryRow,
    extensions_entry: adw::EntryRow,
    location: LocationRows,
}

/// Location-tagging rows grouped together so `RulesForm` stays compact.
struct LocationRows {
    mode: adw::ComboRow,
    fixed_row: adw::ActionRow,
    choose_btn: Button,
    overwrite: adw::SwitchRow,
    fixed_location: Rc<RefCell<Option<FixedLocation>>>,
}

impl LocationRows {
    fn new(current: &FolderRules) -> Self {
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

    fn append_to(&self, content: &Box) {
        let group = adw::PreferencesGroup::builder()
            .title(gettext("Location"))
            .build();
        group.add(&self.mode);
        group.add(&self.fixed_row);
        group.add(&self.overwrite);
        content.append(&group);
    }

    fn connect(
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

fn switch_row(title: &str, subtitle: &str, subtitle_lines: i32, active: bool) -> adw::SwitchRow {
    adw::SwitchRow::builder()
        .title(title)
        .subtitle(subtitle)
        .title_lines(2)
        .subtitle_lines(subtitle_lines)
        .active(active)
        .build()
}

fn combo_row(title: &str, subtitle: &str, items: &[&str], selected: u32) -> adw::ComboRow {
    let row = adw::ComboRow::builder()
        .title(title)
        .subtitle(subtitle)
        .title_lines(1)
        .subtitle_lines(2)
        .model(&gtk::StringList::new(items))
        .build();
    row.set_selected(selected);
    row
}

fn entry_row(title: &str, text: &str) -> adw::EntryRow {
    adw::EntryRow::builder().title(title).text(text).build()
}

/// What each sync method does, shown under the Sync Method row.
pub(super) fn sync_method_description(index: u32) -> String {
    match index {
        0 => gettext("Uploads new photos and downloads new album photos."),
        _ => String::new(),
    }
}

impl RulesForm {
    fn new(current: &FolderRules, fallback: StartupCatchupMode, uploads_to_library: bool) -> Self {
        let (delete_folder_to_album, delete_album_to_folder) = deletion_rows(current);
        let (ignore_hidden, include_xmp) = filter_rows(current);
        let (max_size_entry, extensions_entry) = limit_entries(current);
        let form = Self {
            sync_method: combo_row(
                &gettext("Sync Method"),
                &sync_method_description(sync_method_index(&current.sync_method)),
                &[
                    &gettext("Full Sync"),
                    &gettext("Upload Only"),
                    &gettext("Download Only"),
                ],
                sync_method_index(&current.sync_method),
            ),
            startup_scan: combo_row(
                &gettext("When Mimick Starts, Check"),
                &gettext("Which files in this folder are checked at startup."),
                &crate::settings_window::behavior::catchup_labels()
                    .each_ref()
                    .map(String::as_str),
                catchup_index(&current.startup_catchup_mode.clone().unwrap_or(fallback)),
            ),
            delete_folder_to_album,
            delete_album_to_folder,
            ignore_hidden,
            include_xmp,
            max_size_entry,
            extensions_entry,
            location: LocationRows::new(current),
        };
        if uploads_to_library {
            form.restrict_to_library();
        } else {
            form.sync_method.connect_selected_notify(|row| {
                row.set_subtitle(&sync_method_description(row.selected()));
            });
        }
        form
    }

    fn restrict_to_library(&self) {
        self.sync_method.set_subtitle(&gettext(
            "Library uploads can only upload from this folder.",
        ));
        self.sync_method.set_sensitive(false);
        self.delete_folder_to_album
            .set_subtitle(&gettext("Not available for library uploads."));
        self.delete_folder_to_album.set_active(false);
        self.delete_folder_to_album.set_sensitive(false);
    }

    fn append_to(&self, content: &Box) {
        let section = |title: &str, rows: &[&gtk::Widget]| {
            let group = adw::PreferencesGroup::builder().title(title).build();
            for row in rows {
                group.add(*row);
            }
            content.append(&group);
        };
        section(
            &gettext("Sync"),
            &[
                self.sync_method.upcast_ref(),
                self.startup_scan.upcast_ref(),
            ],
        );
        self.location.append_to(content);
        section(
            &gettext("Deletions"),
            &[
                self.delete_folder_to_album.upcast_ref(),
                self.delete_album_to_folder.upcast_ref(),
            ],
        );
        section(
            &gettext("Files"),
            &[
                self.ignore_hidden.upcast_ref(),
                self.include_xmp.upcast_ref(),
                self.max_size_entry.upcast_ref(),
                self.extensions_entry.upcast_ref(),
            ],
        );
    }

    /// Rules from the form. Album-to-folder mirroring keeps its stored value while
    /// its switch is forced off.
    fn rules(&self, previous: &FolderRules) -> FolderRules {
        let fixed_location = self.location.fixed_location.borrow().clone();
        let location_mode = match location_mode_from_index(self.location.mode.selected()) {
            FolderLocationMode::Fixed if fixed_location.is_none() => FolderLocationMode::Disabled,
            other => other,
        };
        FolderRules {
            ignore_hidden: self.ignore_hidden.is_active(),
            max_file_size_mb: parse_max_size(&self.max_size_entry.text()),
            allowed_extensions: parse_extensions(&self.extensions_entry.text()),
            sync_method: sync_method_from_index(self.sync_method.selected()),
            startup_catchup_mode: Some(catchup_from_index(self.startup_scan.selected())),
            delete_folder_to_album: self.delete_folder_to_album.is_active(),
            delete_album_to_folder: previous.delete_album_to_folder,
            include_xmp_sidecar: Some(self.include_xmp.is_active()),
            location_mode,
            fixed_location,
            overwrite_existing_location: self.location.overwrite.is_active(),
        }
    }
}

fn deletion_rows(current: &FolderRules) -> (adw::SwitchRow, adw::SwitchRow) {
    let folder_to_album = switch_row(
        &gettext("Delete from Immich Too"),
        &gettext("Moves the Immich copy to the Immich trash."),
        3,
        current.delete_folder_to_album,
    );
    // Forced off and insensitive until the Flatpak Trash portal fix lands upstream.
    let album_to_folder = switch_row(
        &gettext("Delete from This Folder Too"),
        &gettext("Waiting on a Flatpak trash portal fix."),
        4,
        false,
    );
    album_to_folder.set_sensitive(false);
    (folder_to_album, album_to_folder)
}

fn filter_rows(current: &FolderRules) -> (adw::SwitchRow, adw::SwitchRow) {
    let ignore_hidden = switch_row(
        &gettext("Skip Hidden Files"),
        &gettext("Names starting with a dot, like .thumbnails"),
        3,
        current.ignore_hidden,
    );
    let include_xmp = switch_row(
        &gettext("Upload XMP Sidecars"),
        &gettext("Send .xmp edit files along with their photos."),
        2,
        current.include_xmp_sidecar.unwrap_or(true),
    );
    ignore_hidden.set_title_lines(1);
    include_xmp.set_title_lines(1);
    (ignore_hidden, include_xmp)
}

fn limit_entries(current: &FolderRules) -> (adw::EntryRow, adw::EntryRow) {
    let max_size = current
        .max_file_size_mb
        .map(|value| value.to_string())
        .unwrap_or_default();
    (
        entry_row(
            &gettext("Largest File in MB (empty for no limit)"),
            &max_size,
        ),
        entry_row(
            &gettext("Only These Types, e.g. jpg, png, mp4 (empty for all)"),
            &current.allowed_extensions.join(", "),
        ),
    )
}

pub(super) fn sync_method_index(method: &FolderSyncMethod) -> u32 {
    match method {
        FolderSyncMethod::Full => 0,
        FolderSyncMethod::UploadOnly => 1,
        FolderSyncMethod::DownloadOnly => 2,
    }
}

pub(super) fn sync_method_from_index(index: u32) -> FolderSyncMethod {
    match index {
        1 => FolderSyncMethod::UploadOnly,
        2 => FolderSyncMethod::DownloadOnly,
        _ => FolderSyncMethod::Full,
    }
}

pub fn catchup_index(mode: &StartupCatchupMode) -> u32 {
    match mode {
        StartupCatchupMode::Full => 0,
        StartupCatchupMode::RecentOnly => 1,
        StartupCatchupMode::NewFilesOnly => 2,
    }
}

pub fn catchup_from_index(index: u32) -> StartupCatchupMode {
    match index {
        1 => StartupCatchupMode::RecentOnly,
        2 => StartupCatchupMode::NewFilesOnly,
        _ => StartupCatchupMode::Full,
    }
}

/// Blank or non-numeric input means "no limit".
pub(super) fn parse_max_size(text: &str) -> Option<u64> {
    text.trim().parse::<u64>().ok()
}

/// Comma-separated extensions, lowercased, with any leading dot removed.
pub(super) fn parse_extensions(text: &str) -> Vec<String> {
    text.split(',')
        .map(|part| part.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|part| !part.is_empty())
        .collect()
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
