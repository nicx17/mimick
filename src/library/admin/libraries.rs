//! Server Management → External Libraries tab: list, scan, create, edit, and delete.

use std::rc::{Rc, Weak};

use gettextrs::{gettext, ngettext};
use glib::clone;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::{ExternalLibrary, LibraryDraft};
use crate::i18n::{fill, plural_n};
use crate::library::LibraryWindowUi;
use crate::library::dialogs::popover_menu;
use crate::library::lightbox::format_datetime_display;

use super::{
    boxed_list, confirm, editor_dialog, error_row, note_row, show_error, single_group_tab,
};

pub(super) struct LibrariesTab {
    pub(super) root: gtk::ScrolledWindow,
    ui: Weak<LibraryWindowUi>,
    list: gtk::ListBox,
}

impl LibrariesTab {
    pub(super) fn reload(&self) {
        if let Some(ui) = self.ui.upgrade() {
            reload(ui, self.list.clone());
        }
    }
}

pub(super) fn build(ui: &Rc<LibraryWindowUi>) -> LibrariesTab {
    let add = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text(gettext("New external library"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let list = boxed_list();
    let group = libadwaita::PreferencesGroup::builder()
        .title(gettext("External Libraries"))
        .header_suffix(&add)
        .build();
    group.add(&list);
    let root = single_group_tab(&group);
    list.append(&note_row(&gettext("Loading…")));
    let list_add = list.clone();
    add.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| present_editor(&ui, &list_add, None)
    ));
    LibrariesTab {
        root,
        ui: Rc::downgrade(ui),
        list,
    }
}

fn reload(ui: Rc<LibraryWindowUi>, list: gtk::ListBox) {
    glib::MainContext::default().spawn_local(async move {
        match ui.ctx.api_client.fetch_libraries().await {
            Ok(libs) => {
                list.remove_all();
                for lib in &libs {
                    list.append(&library_row(&ui, &list, lib));
                }
                if libs.is_empty() {
                    list.append(&note_row(&gettext("No external libraries configured.")));
                }
            }
            Err(err) => {
                list.remove_all();
                list.append(&error_row(&err, "library.read"));
            }
        }
    });
}

fn library_row(
    ui: &Rc<LibraryWindowUi>,
    list: &gtk::ListBox,
    lib: &ExternalLibrary,
) -> libadwaita::ActionRow {
    let assets = fill(
        ngettext("{n} asset", "{n} assets", plural_n(lib.asset_count)),
        &[("n", &lib.asset_count.to_string())],
    );
    let subtitle = match lib.refreshed_at.as_deref() {
        Some(ts) => format!("{assets} · {}", format_datetime_display(ts)),
        None => assets,
    };
    let row = libadwaita::ActionRow::builder()
        .title(&lib.name)
        .subtitle(subtitle)
        .use_markup(false)
        .subtitle_lines(2)
        .build();
    let scan = gtk::Button::builder()
        .label(gettext("Scan"))
        .valign(gtk::Align::Center)
        .build();
    let id_s = lib.id.clone();
    scan.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| {
            let (ui, id) = (ui.clone(), id_s.clone());
            glib::MainContext::default().spawn_local(async move {
                match ui.ctx.api_client.scan_library(&id).await {
                    Ok(()) => ui
                        .toasts
                        .add_toast(libadwaita::Toast::new(&gettext("Library scan started"))),
                    Err(err) => show_error(&ui.window, &gettext("Could Not Scan Library"), &err),
                }
            });
        }
    ));
    row.add_suffix(&scan);
    row.add_suffix(&library_menu(ui, list, lib));
    row
}

fn library_menu(
    ui: &Rc<LibraryWindowUi>,
    list: &gtk::ListBox,
    lib: &ExternalLibrary,
) -> gtk::MenuButton {
    let btn = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text(gettext("Library actions"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let (weak_e, list_e, lib_e) = (Rc::downgrade(ui), list.clone(), lib.clone());
    let (weak_d, list_d, lib_d) = (Rc::downgrade(ui), list.clone(), lib.clone());
    popover_menu(
        &btn,
        vec![
            (
                gettext("Edit…"),
                Box::new(move || {
                    if let Some(ui_e) = weak_e.upgrade() {
                        present_editor(&ui_e, &list_e, Some(&lib_e));
                    }
                }),
            ),
            (
                gettext("Delete…"),
                Box::new(move || {
                    if let Some(ui_d) = weak_d.upgrade() {
                        confirm_delete_library(&ui_d, &list_d, &lib_d);
                    }
                }),
            ),
        ],
    );
    btn
}

fn confirm_delete_library(ui: &Rc<LibraryWindowUi>, list: &gtk::ListBox, lib: &ExternalLibrary) {
    let (ui_c, list_c, id) = (ui.clone(), list.clone(), lib.id.clone());
    confirm(
        &ui.window,
        &fill(gettext("Delete {name}?"), &[("name", &lib.name)]),
        &gettext("Files on disk are kept; Immich removes the library entry."),
        &gettext("Delete"),
        true,
        move || {
            let (ui, list, id) = (ui_c.clone(), list_c.clone(), id.clone());
            glib::MainContext::default().spawn_local(async move {
                match ui.ctx.api_client.delete_library(&id).await {
                    Ok(()) => reload(ui, list),
                    Err(err) => show_error(&ui.window, &gettext("Could Not Delete Library"), &err),
                }
            });
        },
    );
}

fn present_editor(
    ui: &Rc<LibraryWindowUi>,
    list: &gtk::ListBox,
    existing: Option<&ExternalLibrary>,
) {
    let name = libadwaita::EntryRow::builder()
        .title(gettext("Name"))
        .text(existing.map_or("", |l| l.name.as_str()))
        .build();
    let paths_view = lines_view(existing.map_or(&[], |l| l.import_paths.as_slice()));
    let excl_view = lines_view(existing.map_or(&[], |l| l.exclusion_patterns.as_slice()));
    let body = editor_body(&name, &paths_view, &excl_view);
    let (title, save_label) = if existing.is_some() {
        (gettext("Edit Library"), gettext("Save"))
    } else {
        (gettext("New Library"), gettext("Create"))
    };
    let (editor, save) = editor_dialog(&title, &save_label, &body, 500);
    let (ui_save, list, edit_id) = (ui.clone(), list.clone(), existing.map(|l| l.id.clone()));
    let editor_close = editor.clone();
    save.connect_clicked(move |_| {
        let draft = LibraryDraft {
            name: name.text().trim().to_string(),
            owner_id: None,
            import_paths: read_lines(&paths_view),
            exclusion_patterns: read_lines(&excl_view),
        };
        if draft.name.is_empty() {
            show_error(
                &ui_save.window,
                &gettext("Invalid Library"),
                &gettext("Enter a library name."),
            );
            return;
        }
        save_library(
            ui_save.clone(),
            editor_close.clone(),
            list.clone(),
            edit_id.clone(),
            draft,
        );
    });
    editor.present(Some(&ui.window));
}

fn save_library(
    ui: Rc<LibraryWindowUi>,
    editor: libadwaita::Dialog,
    list: gtk::ListBox,
    edit_id: Option<String>,
    mut draft: LibraryDraft,
) {
    glib::MainContext::default().spawn_local(async move {
        let res = match edit_id {
            Some(id) => {
                let body = serde_json::to_value(&draft).unwrap_or_default();
                ui.ctx.api_client.update_library(&id, body).await
            }
            None => {
                draft.owner_id = crate::library::ensure_current_user_id(&ui.ctx).await;
                if draft.owner_id.is_none() {
                    show_error(
                        &ui.window,
                        &gettext("Could Not Save Library"),
                        &gettext("Could not determine current user ID."),
                    );
                    return;
                }
                ui.ctx.api_client.create_library(&draft).await
            }
        };
        match res {
            Ok(_) => {
                editor.close();
                reload(ui, list);
            }
            Err(err) => show_error(&ui.window, &gettext("Could Not Save Library"), &err),
        }
    });
}

fn lines_view(lines: &[String]) -> gtk::TextView {
    let view = gtk::TextView::builder()
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .height_request(72)
        .top_margin(6)
        .bottom_margin(6)
        .left_margin(6)
        .right_margin(6)
        .build();
    view.buffer().set_text(&lines.join("\n"));
    view
}

fn read_lines(view: &gtk::TextView) -> Vec<String> {
    let buf = view.buffer();
    buf.text(&buf.start_iter(), &buf.end_iter(), false)
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn editor_body(
    name: &libadwaita::EntryRow,
    paths: &gtk::TextView,
    excl: &gtk::TextView,
) -> gtk::Box {
    let meta = libadwaita::PreferencesGroup::new();
    meta.add(name);
    let paths_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Import Paths"))
        .description(gettext("One path per line."))
        .build();
    paths_group.add(&gtk::Frame::builder().child(paths).build());
    let excl_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Exclusion Patterns"))
        .description(gettext("One glob pattern per line."))
        .build();
    excl_group.add(&gtk::Frame::builder().child(excl).build());
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(16)
        .margin_top(12)
        .margin_bottom(16)
        .margin_start(12)
        .margin_end(12)
        .build();
    body.append(&meta);
    body.append(&paths_group);
    body.append(&excl_group);
    body
}
