//! Asset files inspector in the lightbox details pane (`/api/asset-files`, Immich v4+).

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::{AssetFile, AssetFileType};
use crate::i18n::fill;
use crate::library::LibraryWindowUi;
use crate::library::context_menu::show_alert_dialog;
use crate::library::dialogs::confirm;

/// Section showing stored files (sidecars, transcodes, previews) attached to an asset.
pub(crate) struct FilesSection {
    pub(super) root: libadwaita::PreferencesGroup,
    rows: RefCell<Vec<gtk::Widget>>,
}

impl FilesSection {
    pub(super) fn new() -> Self {
        let root = libadwaita::PreferencesGroup::builder()
            .title(gettext("Files"))
            .visible(false)
            .build();
        Self {
            root,
            rows: RefCell::default(),
        }
    }

    pub(super) fn clear(&self) {
        for row in self.rows.borrow_mut().drain(..) {
            self.root.remove(&row);
        }
        self.root.set_visible(false);
    }

    pub(super) fn show(
        &self,
        ui: &Rc<LibraryWindowUi>,
        files: &[AssetFile],
        mine: bool,
        on_deleted: Rc<dyn Fn(String)>,
    ) {
        self.clear();
        if files.is_empty() {
            return;
        }
        self.root.set_visible(true);
        let mut rows = self.rows.borrow_mut();
        for file in files {
            let row = file_row(ui, file, mine, on_deleted.clone());
            self.root.add(&row);
            rows.push(row.upcast());
        }
    }
}

fn file_row(
    ui: &Rc<LibraryWindowUi>,
    file: &AssetFile,
    mine: bool,
    on_deleted: Rc<dyn Fn(String)>,
) -> libadwaita::ActionRow {
    let row = libadwaita::ActionRow::builder()
        .title(file_type_label(file.file_type))
        .subtitle(file_subtitle(file))
        .use_markup(false)
        .subtitle_lines(2)
        .build();
    row.add_suffix(&download_button(ui, file));
    if mine && file.file_type.can_delete() {
        row.add_suffix(&delete_button(ui, file, on_deleted));
    }
    row
}

fn file_type_label(kind: AssetFileType) -> String {
    match kind {
        AssetFileType::Fullsize => gettext("Fullsize"),
        AssetFileType::Preview => gettext("Preview"),
        AssetFileType::Thumbnail => gettext("Thumbnail"),
        AssetFileType::Sidecar => gettext("Sidecar"),
        AssetFileType::EncodedVideo => gettext("Encoded Video"),
    }
}

fn file_subtitle(file: &AssetFile) -> String {
    let mut parts = vec![file.file_name().to_string()];
    if file.is_edited {
        parts.push(gettext("Edited"));
    }
    if file.is_progressive {
        parts.push(gettext("Progressive"));
    }
    if file.is_transparent {
        parts.push(gettext("Transparent"));
    }
    parts.join(" · ")
}

fn download_button(ui: &Rc<LibraryWindowUi>, file: &AssetFile) -> gtk::Button {
    let btn = gtk::Button::builder()
        .icon_name("mimick-download-symbolic")
        .tooltip_text(gettext("Download file"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let (ui, file_id, name) = (
        Rc::downgrade(ui),
        file.id.clone(),
        file.file_name().to_string(),
    );
    btn.connect_clicked(move |_| {
        if let Some(ui) = ui.upgrade() {
            save_file_dialog(ui, file_id.clone(), name.clone());
        }
    });
    btn
}

fn save_file_dialog(ui: Rc<LibraryWindowUi>, file_id: String, name: String) {
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Save Asset File"))
        .initial_name(&name)
        .build();
    let window = ui.window.clone();
    dialog.save(Some(&window), None::<&gtk::gio::Cancellable>, move |res| {
        let Ok(target) = res else {
            return;
        };
        let Some(path) = target.path() else {
            return;
        };
        let (ui, file_id) = (ui.clone(), file_id.clone());
        glib::MainContext::default().spawn_local(async move {
            match ui.ctx.api_client.download_asset_file(&file_id).await {
                Ok(bytes) => match tokio::fs::write(&path, bytes).await {
                    Ok(()) => ui
                        .toasts
                        .add_toast(libadwaita::Toast::new(&gettext("File saved"))),
                    Err(err) => {
                        show_alert_dialog(&ui, &gettext("Could Not Save File"), &err.to_string())
                    }
                },
                Err(err) => show_alert_dialog(&ui, &gettext("Could Not Download File"), &err),
            }
        });
    });
}

fn delete_button(
    ui: &Rc<LibraryWindowUi>,
    file: &AssetFile,
    on_deleted: Rc<dyn Fn(String)>,
) -> gtk::Button {
    let btn = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(gettext("Delete file"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let (ui, file_id, name) = (
        Rc::downgrade(ui),
        file.id.clone(),
        file.file_name().to_string(),
    );
    btn.connect_clicked(move |_| {
        let Some(ui) = ui.upgrade() else {
            return;
        };
        let (ui_del, id) = (ui.clone(), file_id.clone());
        let on_deleted = on_deleted.clone();
        confirm(
            &ui,
            &fill(gettext("Delete {name}?"), &[("name", &name)]),
            &gettext("This removes the generated or sidecar file from Immich."),
            &gettext("Delete"),
            move || {
                let (ui, id) = (ui_del.clone(), id.clone());
                let on_deleted = on_deleted.clone();
                glib::MainContext::default().spawn_local(async move {
                    match ui.ctx.api_client.delete_asset_file(&id).await {
                        Ok(()) => on_deleted(id),
                        Err(err) => show_alert_dialog(&ui, &gettext("Could Not Delete File"), &err),
                    }
                });
            },
        );
    });
    btn
}
