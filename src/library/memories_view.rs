//! Dedicated Memories page: browse past and saved memories, save/unsave, or delete them.

use crate::i18n::{fill, plural_n};
use gettextrs::{gettext, ngettext};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use chrono::Datelike;
use glib::clone;
use gtk::prelude::*;

use crate::api_client::Memory;

use super::LibraryWindowUi;
use super::context_menu::show_error_toast;
use super::dialogs::confirm;
use super::explore_view::cover_frame;
use super::memories::memory_title;

pub(super) struct MemoriesView {
    pub root: gtk::Box,
    filter_all: gtk::ToggleButton,
    filter_saved: gtk::ToggleButton,
    grid: gtk::FlowBox,
    empty: libadwaita::StatusPage,
    saved_only: Cell<bool>,
    memories: RefCell<Vec<Memory>>,
}

pub(super) fn build_memories_view() -> MemoriesView {
    let (toolbar, filter_all, filter_saved) = build_filter_bar();
    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(2)
        .max_children_per_line(20)
        .row_spacing(12)
        .column_spacing(8)
        .margin_top(12)
        .margin_bottom(16)
        .margin_start(12)
        .margin_end(12)
        .valign(gtk::Align::Start)
        .build();
    let empty = libadwaita::StatusPage::builder()
        .icon_name("x-office-calendar-symbolic")
        .vexpand(true)
        .visible(false)
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    content.append(&grid);
    content.append(&empty);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&content)
        .build();
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    root.append(&toolbar);
    root.append(&scroller);
    MemoriesView {
        root,
        filter_all,
        filter_saved,
        grid,
        empty,
        saved_only: Cell::new(false),
        memories: RefCell::default(),
    }
}

fn build_filter_bar() -> (gtk::Box, gtk::ToggleButton, gtk::ToggleButton) {
    let filter_all = gtk::ToggleButton::builder()
        .label(gettext("All"))
        .active(true)
        .build();
    let filter_saved = gtk::ToggleButton::builder()
        .label(gettext("Saved"))
        .group(&filter_all)
        .build();
    let seg = gtk::Box::builder()
        .css_classes(["linked"])
        .halign(gtk::Align::Start)
        .build();
    seg.append(&filter_all);
    seg.append(&filter_saved);
    let toolbar = gtk::Box::builder()
        .margin_top(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    toolbar.append(&seg);
    (toolbar, filter_all, filter_saved)
}

pub(super) fn connect_memories_view(ui: &Rc<LibraryWindowUi>) {
    ui.memories_page.filter_all.connect_toggled(clone!(
        #[weak]
        ui,
        move |btn| {
            if btn.is_active() {
                ui.memories_page.saved_only.set(false);
                reload(ui.clone());
            }
        }
    ));
    ui.memories_page.filter_saved.connect_toggled(clone!(
        #[weak]
        ui,
        move |btn| {
            if btn.is_active() {
                ui.memories_page.saved_only.set(true);
                reload(ui.clone());
            }
        }
    ));
}

pub(super) fn show(ui: &Rc<LibraryWindowUi>) {
    ui.content_stack.set_visible_child_name("memories");
    reload(ui.clone());
}

fn reload(ui: Rc<LibraryWindowUi>) {
    if ui.ctx.offline.is_offline() {
        if ui.memories_page.memories.borrow().is_empty() {
            ui.memories_page.grid.set_visible(false);
            super::offline_ui::show_offline_status(&ui.memories_page.empty);
        } else {
            render(&ui);
        }
        return;
    }
    let saved_only = ui.memories_page.saved_only.get().then_some(true);
    glib::MainContext::default().spawn_local(async move {
        match ui.ctx.api_client.fetch_all_memories(saved_only).await {
            Ok(memories) => {
                *ui.memories_page.memories.borrow_mut() = memories;
                render(&ui);
            }
            Err(err) => super::offline_ui::show_page_load_error(
                &ui,
                &gettext("Could Not Load Memories"),
                &err,
                Some("memory.read"),
            ),
        }
    });
}

fn render(ui: &Rc<LibraryWindowUi>) {
    let view = &ui.memories_page;
    while let Some(child) = view.grid.first_child() {
        view.grid.remove(&child);
    }
    let this_year = chrono::Local::now().year();
    let memories = view.memories.borrow();
    for memory in memories.iter() {
        view.grid.insert(&memory_card(ui, memory, this_year), -1);
    }
    let (title, body) = if view.saved_only.get() {
        (
            gettext("No Saved Memories"),
            gettext("Save a memory to keep it easy to revisit."),
        )
    } else {
        (
            gettext("No Memories"),
            gettext("Memories appear here once Immich generates them."),
        )
    };
    view.empty.set_title(&title);
    view.empty.set_description(Some(&body));
    view.empty.set_visible(memories.is_empty());
    view.grid.set_visible(!memories.is_empty());
}

fn memory_card(ui: &Rc<LibraryWindowUi>, memory: &Memory, this_year: i32) -> gtk::Box {
    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .build();
    let (thumb, picture) = cover_frame();
    if let Some(cover) = memory.assets.first() {
        super::thumbnail_loader::load_into_picture(ui.ctx.clone(), cover.id.clone(), picture, true);
    }
    let title = memory_title(memory, this_year);
    let open = gtk::Button::builder()
        .child(&thumb)
        .tooltip_text(&title)
        .css_classes(["flat", "mimick-tile-btn"])
        .build();
    let mem_open = memory.clone();
    open.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| super::memories::open_memory(&ui, mem_open.clone())
    ));
    card.append(&open);
    card.append(&card_footer(ui, memory, &title));
    card
}

fn card_footer(ui: &Rc<LibraryWindowUi>, memory: &Memory, title: &str) -> gtk::Box {
    let row = gtk::Box::builder().spacing(4).build();
    row.append(&card_text_box(title, memory.assets.len()));
    row.append(&save_memory_button(ui, memory));
    row.append(&delete_memory_button(ui, memory, title));
    row
}

fn card_text_box(title: &str, count: usize) -> gtk::Box {
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .hexpand(true)
        .build();
    text.append(
        &gtk::Label::builder()
            .label(title)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["caption-heading"])
            .build(),
    );
    text.append(
        &gtk::Label::builder()
            .label(fill(
                ngettext("{n} photo", "{n} photos", plural_n(count)),
                &[("n", &count.to_string())],
            ))
            .xalign(0.0)
            .css_classes(["caption", "dim-label"])
            .build(),
    );
    text
}

fn save_memory_button(ui: &Rc<LibraryWindowUi>, memory: &Memory) -> gtk::Button {
    let save_btn = gtk::Button::builder()
        .icon_name(if memory.is_saved {
            "starred-symbolic"
        } else {
            "non-starred-symbolic"
        })
        .tooltip_text(if memory.is_saved {
            gettext("Unsave memory")
        } else {
            gettext("Save memory")
        })
        .css_classes(["flat", "circular"])
        .valign(gtk::Align::Center)
        .build();
    let (id, next) = (memory.id.clone(), !memory.is_saved);
    save_btn.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| toggle_saved(ui.clone(), id.clone(), next)
    ));
    save_btn
}

fn delete_memory_button(ui: &Rc<LibraryWindowUi>, memory: &Memory, title: &str) -> gtk::Button {
    let del_btn = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(gettext("Delete memory"))
        .css_classes(["flat", "circular"])
        .valign(gtk::Align::Center)
        .build();
    let (id, label) = (memory.id.clone(), title.to_string());
    del_btn.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| {
            let ui_rm = ui.clone();
            let id = id.clone();
            confirm(
                &ui,
                &fill(gettext("Delete “{title}”?"), &[("title", &label)]),
                &gettext("Your photos stay in your library."),
                &gettext("Delete"),
                move || delete_memory(ui_rm.clone(), id.clone()),
            );
        }
    ));
    del_btn
}

fn toggle_saved(ui: Rc<LibraryWindowUi>, id: String, saved: bool) {
    glib::MainContext::default().spawn_local(async move {
        if let Err(err) = ui.ctx.api_client.set_memory_saved(&id, saved).await {
            show_error_toast(&ui, &gettext("Couldn't update memory"), &err);
            return;
        }
        reload(ui);
    });
}

fn delete_memory(ui: Rc<LibraryWindowUi>, id: String) {
    glib::MainContext::default().spawn_local(async move {
        if let Err(err) = ui.ctx.api_client.delete_memory(&id).await {
            show_error_toast(&ui, &gettext("Couldn't delete memory"), &err);
            return;
        }
        reload(ui);
    });
}
