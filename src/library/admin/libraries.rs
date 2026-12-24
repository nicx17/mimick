//! Server Management → External Libraries: list, scan, create, edit, and delete.

use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::{ExternalLibrary, LibraryDraft};
use crate::i18n::{fill, plural_n};
use crate::library::LibraryWindowUi;
use crate::library::dialogs::popover_menu;
use crate::library::lightbox::format_datetime_display;

use super::{boxed_list, confirm, error_row, note_row, show_error};

pub(super) fn page(
    ui: &Rc<LibraryWindowUi>,
    dialog: &libadwaita::PreferencesDialog,
) -> libadwaita::PreferencesPage {
    let page = libadwaita::PreferencesPage::builder()
        .title(gettext("Libraries"))
        .icon_name("folder-symbolic")
        .build();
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
    page.add(&group);
    list.append(&note_row(&gettext("Loading…")));
    let (ui_add, dlg_add, list_add) = (ui.clone(), dialog.clone(), list.clone());
    add.connect_clicked(move |_| present_editor(&ui_add, &dlg_add, &list_add, None));
    reload(ui.clone(), dialog.clone(), list);
    page
}

fn reload(ui: Rc<LibraryWindowUi>, dialog: libadwaita::PreferencesDialog, list: gtk::ListBox) {
    glib::MainContext::default().spawn_local(async move {
        match ui.ctx.api_client.fetch_libraries().await {
            Ok(libs) => {
                list.remove_all();
                for lib in &libs {
                    list.append(&library_row(&ui, &dialog, &list, lib));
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
    dialog: &libadwaita::PreferencesDialog,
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
    let (ui_s, dlg_s, id_s) = (ui.clone(), dialog.clone(), lib.id.clone());
    scan.connect_clicked(move |_| {
        let (ui, dlg, id) = (ui_s.clone(), dlg_s.clone(), id_s.clone());
        glib::MainContext::default().spawn_local(async move {
            match ui.ctx.api_client.scan_library(&id).await {
                Ok(()) => ui
                    .toasts
                    .add_toast(libadwaita::Toast::new(&gettext("Library scan started"))),
                Err(err) => show_error(&dlg, &gettext("Could Not Scan Library"), &err),
            }
        });
    });
    row.add_suffix(&scan);
    row.add_suffix(&library_menu(ui, dialog, list, lib));
    row
}

fn library_menu(
    ui: &Rc<LibraryWindowUi>,
    dialog: &libadwaita::PreferencesDialog,
    list: &gtk::ListBox,
    lib: &ExternalLibrary,
) -> gtk::MenuButton {
    let btn = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text(gettext("Library actions"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let (ui_e, dlg_e, list_e, lib_e) = (ui.clone(), dialog.clone(), list.clone(), lib.clone());
    let (ui_d, dlg_d, list_d, lib_d) = (ui.clone(), dialog.clone(), list.clone(), lib.clone());
    popover_menu(
        &btn,
        vec![
            (
                gettext("Edit…"),
                Box::new(move || present_editor(&ui_e, &dlg_e, &list_e, Some(&lib_e))),
            ),
            (
                gettext("Delete…"),
                Box::new(move || {
                    let (ui_c, dlg_c, list_c, id) = (
                        ui_d.clone(),
                        dlg_d.clone(),
                        list_d.clone(),
                        lib_d.id.clone(),
                    );
                    confirm(
                        &dlg_d,
                        &fill(gettext("Delete {name}?"), &[("name", &lib_d.name)]),
                        &gettext("Files on disk are kept; Immich removes the library entry."),
                        &gettext("Delete"),
                        true,
                        move || {
                            let (ui, dlg, list, id) =
                                (ui_c.clone(), dlg_c.clone(), list_c.clone(), id.clone());
                            glib::MainContext::default().spawn_local(async move {
                                match ui.ctx.api_client.delete_library(&id).await {
                                    Ok(()) => reload(ui, dlg, list),
                                    Err(err) => {
                                        show_error(&dlg, &gettext("Could Not Delete Library"), &err)
                                    }
                                }
                            });
                        },
                    );
                }),
            ),
        ],
    );
    btn
}

fn present_editor(
    ui: &Rc<LibraryWindowUi>,
    parent: &libadwaita::PreferencesDialog,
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
    let (editor, save) = editor_dialog(existing.is_some(), &body);
    let (ui, parent_save, list, edit_id) = (
        ui.clone(),
        parent.clone(),
        list.clone(),
        existing.map(|l| l.id.clone()),
    );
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
                &parent_save,
                &gettext("Invalid Library"),
                &gettext("Enter a library name."),
            );
            return;
        }
        save_library(
            ui.clone(),
            parent_save.clone(),
            editor_close.clone(),
            list.clone(),
            edit_id.clone(),
            draft,
        );
    });
    editor.present(Some(parent));
}

fn save_library(
    ui: Rc<LibraryWindowUi>,
    parent: libadwaita::PreferencesDialog,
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
                        &parent,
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
                reload(ui, parent, list);
            }
            Err(err) => show_error(&parent, &gettext("Could Not Save Library"), &err),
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

fn editor_dialog(editing: bool, body: &gtk::Box) -> (libadwaita::Dialog, gtk::Button) {
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(body)
        .build();
    let save = gtk::Button::builder()
        .label(if editing {
            gettext("Save")
        } else {
            gettext("Create")
        })
        .css_classes(["suggested-action"])
        .build();
    let header = libadwaita::HeaderBar::new();
    header.pack_end(&save);
    let toolbar = libadwaita::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&scroller));
    let dialog = libadwaita::Dialog::builder()
        .title(if editing {
            gettext("Edit Library")
        } else {
            gettext("New Library")
        })
        .content_width(440)
        .content_height(500)
        .child(&toolbar)
        .build();
    (dialog, save)
}
