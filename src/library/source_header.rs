use crate::i18n::plural_n;
use gettextrs::{gettext, ngettext};
use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;

use super::LibraryWindowUi;
use super::asset_tags::color_dot;
use super::explore_view::spawn_person_thumbnail;
use super::header_format::{capitalize, count_label, count_text};
use super::state::{LibrarySource, Location};
use super::tree_page::leaf_name;

mod enrichment;

const AVATAR_SIZE: i32 = 64;

pub(super) struct SourceHeader {
    pub root: gtk::Box,
    /// Facts beside the actions; the narrow breakpoint stacks the actions below them.
    /// The view's name is only in the title bar, so it isn't repeated here.
    pub top: gtk::Box,
    pub extra: gtk::Box,
    pub status: gtk::Stack,
    /// Sits in the controls row beside Upload; `show` shows it where a slideshow fits.
    pub slideshow: gtk::Button,
    leading: gtk::Box,
    facts: gtk::Label,
    description: gtk::Label,
    actions: libadwaita::WrapBox,
    status_error: gtk::Label,
    count: RefCell<Option<String>>,
    details: RefCell<Vec<String>>,
}

/// What sits before the facts: a person's face or a tag's colour, else nothing.
enum Leading {
    None,
    Person { id: String, name: String },
    TagColor(Option<String>),
}

struct HeaderTop {
    root: gtk::Box,
    leading: gtk::Box,
    facts: gtk::Label,
    actions: libadwaita::WrapBox,
}

pub(super) fn build_source_header() -> SourceHeader {
    let top = build_header_top();
    let description = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .visible(false)
        .build();
    let extra = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    root.append(&top.root);
    root.append(&description);
    root.append(&extra);
    let (status, status_error) = build_status_stack();
    let slideshow = gtk::Button::builder()
        .icon_name("mimick-slideshow-symbolic")
        .tooltip_text(gettext("Play Slideshow"))
        .css_classes(["flat"])
        .build();
    SourceHeader {
        root,
        top: top.root,
        extra,
        status,
        slideshow,
        leading: top.leading,
        facts: top.facts,
        description,
        actions: top.actions,
        status_error,
        count: RefCell::default(),
        details: RefCell::default(),
    }
}

impl SourceHeader {
    /// Adds a row under the facts; the rows' box shows only while one of them does,
    /// so an empty one adds no spacing above the photos.
    pub(super) fn add_extra(&self, row: &impl IsA<gtk::Widget>) {
        self.extra.append(row);
        let extra = self.extra.downgrade();
        let sync = Rc::new(move || {
            if let Some(extra) = extra.upgrade() {
                extra.set_visible(shows_a_row(&extra));
            }
        });
        let on_visible = sync.clone();
        row.connect_visible_notify(move |_| on_visible());
        if let Some(revealer) = row.dynamic_cast_ref::<gtk::Revealer>() {
            let on_reveal = sync.clone();
            revealer.connect_reveal_child_notify(move |_| on_reveal());
        }
        sync();
    }
}

/// Whether a row in `extra` is showing; a revealer counts only while it reveals.
fn shows_a_row(extra: &gtk::Box) -> bool {
    let mut row = extra.first_child();
    while let Some(widget) = row {
        let revealed = widget
            .downcast_ref::<gtk::Revealer>()
            .is_none_or(gtk::Revealer::reveals_child);
        if widget.get_visible() && revealed {
            return true;
        }
        row = widget.next_sibling();
    }
    false
}

fn build_header_top() -> HeaderTop {
    let leading = gtk::Box::builder()
        .valign(gtk::Align::Center)
        .visible(false)
        .build();
    let facts = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .css_classes(["dim-label"])
        .visible(false)
        .build();
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .hexpand(true)
        .valign(gtk::Align::Center)
        .build();
    text.append(&facts);
    let actions = libadwaita::WrapBox::builder()
        .child_spacing(6)
        .line_spacing(6)
        .valign(gtk::Align::Center)
        .build();
    let title_row = gtk::Box::builder().spacing(12).build();
    title_row.append(&leading);
    title_row.append(&text);
    let root = gtk::Box::builder().spacing(12).build();
    root.append(&title_row);
    root.append(&actions);
    HeaderTop {
        root,
        leading,
        facts,
        actions,
    }
}

fn build_status_stack() -> (gtk::Stack, gtk::Label) {
    let error_view = super::build_status_view(
        "dialog-warning-symbolic",
        &gettext("Library data unavailable"),
        &gettext("Could not load library assets"),
    );
    let status_error = error_view
        .last_child()
        .and_downcast::<gtk::Label>()
        .expect("status-view subtitle label");
    let status = gtk::Stack::builder()
        .vexpand(true)
        .vhomogeneous(false)
        .build();
    status.add_named(&gtk::Box::new(gtk::Orientation::Vertical, 0), Some("none"));
    status.add_named(&super::build_loading_view(), Some("loading"));
    status.add_named(
        &super::build_status_view(
            "image-x-generic-symbolic",
            &gettext("Nothing Here"),
            &gettext("There are no photos or videos to show."),
        ),
        Some("empty"),
    );
    status.add_named(&error_view, Some("error"));
    (status, status_error)
}

pub(super) fn set_status(ui: &LibraryWindowUi, status: &str, error: Option<&str>) {
    if let Some(error) = error {
        ui.header.status_error.set_label(error);
    }
    ui.header.status.set_visible_child_name(status);
    ui.header.status.set_visible(status != "none");
    ui.grid.canvas.set_visible(status == "none");
}

pub(super) fn refresh(ui: &Rc<LibraryWindowUi>) {
    if let Location::Source(source) = super::navigation::current(ui) {
        show(ui, &source);
    }
}

pub(super) fn set_loaded_count(ui: &LibraryWindowUi, count: usize) {
    *ui.header.count.borrow_mut() = Some(count_label(count as u64));
    render_facts(&ui.header);
}

pub(super) fn show(ui: &Rc<LibraryWindowUi>, source: &LibrarySource) {
    let header = &ui.header;
    *header.count.borrow_mut() = None;
    header.details.borrow_mut().clear();
    render_facts(header);
    set_description(header, None);
    clear_actions(header);
    let watchable = !matches!(source, LibrarySource::Trash | LibrarySource::Explore);
    let slideshow = watchable && !super::utilities::is_utility(source);
    header.slideshow.set_visible(slideshow);
    for widget in super::utilities::header_actions(ui, source) {
        header.actions.append(&widget);
    }
    // Before the ⋯ menu, which comes once the album's details load.
    if super::controls::current_album(ui).is_some() {
        header.actions.append(&ui.controls.source_revealer);
    }
    let (leading, title) = basics(ui, source);
    set_leading(ui, leading);
    set_title(ui, &title);
    enrich(ui, source);
    super::memories::sync(ui, source);
}

/// The controls row's slideshow button.
pub(super) fn connect_slideshow(ui: &Rc<LibraryWindowUi>) {
    let weak = Rc::downgrade(ui);
    ui.header.slideshow.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            play_slideshow(&ui);
        }
    });
}

/// From the first photo shown; the grid may still be loading its first page.
fn play_slideshow(ui: &Rc<LibraryWindowUi>) {
    if ui.grid.model.n_items() == 0 {
        ui.toasts
            .add_toast(libadwaita::Toast::new(&gettext("Nothing to show yet")));
        return;
    }
    super::lightbox::start_slideshow_at(ui, 0, None);
}

fn basics(ui: &LibraryWindowUi, source: &LibrarySource) -> (Leading, String) {
    match source {
        LibrarySource::AllAssets | LibrarySource::Unified => {
            if let Some(stats) = ui.ctx.library_state.lock().status.stats.clone() {
                *ui.header.details.borrow_mut() = vec![
                    count_text(
                        stats.images,
                        ngettext("{n} photo", "{n} photos", plural_n(stats.images)),
                    ),
                    count_text(
                        stats.videos,
                        ngettext("{n} video", "{n} videos", plural_n(stats.videos)),
                    ),
                ];
            }
            (Leading::None, gettext("Photos"))
        }
        LibrarySource::Person { id, name } => (
            Leading::Person {
                id: id.clone(),
                name: name.clone(),
            },
            name.clone(),
        ),
        LibrarySource::Tag { name, .. } => (Leading::TagColor(None), leaf_name(name).to_string()),
        other => {
            let title = library_title(other)
                .or_else(|| utility_title(other))
                .unwrap_or_else(|| found_title(other));
            (Leading::None, title)
        }
    }
}

/// Title for the Utilities grids.
fn utility_title(source: &LibrarySource) -> Option<String> {
    match source {
        LibrarySource::LargeFiles { .. } => Some(gettext("Large Files")),
        LibrarySource::MissingLocation { .. } => Some(gettext("Missing Location")),
        LibrarySource::UnusualDates { .. } => Some(gettext("Unusual Dates")),
        _ => None,
    }
}

/// Title for library places: local files, collections, albums, partners, folders.
fn library_title(source: &LibrarySource) -> Option<String> {
    let title = match source {
        LibrarySource::LocalAll => gettext("On This Computer"),
        LibrarySource::RecentlyAdded => gettext("Recently Added"),
        LibrarySource::Explore => gettext("Explore"),
        LibrarySource::Favorites => gettext("Favorites"),
        LibrarySource::Archive => gettext("Archive"),
        LibrarySource::Trash => gettext("Trash"),
        LibrarySource::Album { name, .. }
        | LibrarySource::AlbumLocal { name, .. }
        | LibrarySource::AlbumUnified { name, .. }
        | LibrarySource::Partner { name, .. } => name.clone(),
        LibrarySource::Folder { path } => leaf_name(path).to_string(),
        LibrarySource::Memory { title, .. } => title.clone(),
        _ => return None,
    };
    Some(title)
}

/// Title for places and searches.
fn found_title(source: &LibrarySource) -> String {
    match source {
        LibrarySource::Place { city } => city.clone(),
        LibrarySource::MapArea { label, .. } => label.clone(),
        LibrarySource::Thing { query } => capitalize(query),
        LibrarySource::Similar { filename, .. } => {
            crate::i18n::fill(gettext("Similar to {name}"), &[("name", filename)])
        }
        LibrarySource::SmartSearch { query, .. }
        | LibrarySource::MetadataSearch { query }
        | LibrarySource::OcrSearch { query }
        | LibrarySource::LocalSearch { query }
        | LibrarySource::UnifiedSearch { query } => query.clone(),
        _ => gettext("Search Results"),
    }
}

fn enrich(ui: &Rc<LibraryWindowUi>, source: &LibrarySource) {
    enrichment::enrich(ui, source);
}

fn set_title(ui: &LibraryWindowUi, title: &str) {
    super::navigation::set_view_title(ui, title);
}

fn set_leading(ui: &LibraryWindowUi, leading: Leading) {
    let slot = &ui.header.leading;
    while let Some(child) = slot.first_child() {
        slot.remove(&child);
    }
    let widget: gtk::Widget = match leading {
        Leading::None => return slot.set_visible(false),
        Leading::Person { id, name } => {
            let avatar = libadwaita::Avatar::new(AVATAR_SIZE, Some(&name), true);
            let avatar_for_image = avatar.clone();
            spawn_person_thumbnail(ui.ctx.clone(), id, move |texture| {
                avatar_for_image.set_custom_image(Some(texture))
            });
            avatar.upcast()
        }
        Leading::TagColor(color) => color_dot(color.as_deref(), 20).upcast(),
    };
    slot.append(&widget);
    slot.set_visible(true);
}

fn clear_actions(header: &SourceHeader) {
    while let Some(child) = header.actions.first_child() {
        header.actions.remove(&child);
    }
}

fn add_action(header: &SourceHeader, icon: &str, tooltip: &str, on_click: impl Fn() + 'static) {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    button.connect_clicked(move |_| on_click());
    header.actions.append(&button);
}

pub(super) fn set_details(header: &SourceHeader, details: Vec<String>) {
    *header.details.borrow_mut() = details;
    render_facts(header);
}

fn set_description(header: &SourceHeader, description: Option<&str>) {
    let text = description.map(str::trim).unwrap_or_default();
    header.description.set_label(text);
    header.description.set_visible(!text.is_empty());
}

fn render_facts(header: &SourceHeader) {
    let parts: Vec<String> = header
        .count
        .borrow()
        .iter()
        .cloned()
        .chain(header.details.borrow().iter().cloned())
        .filter(|part| !part.is_empty())
        .collect();
    let text = parts.join(" · ");
    header.facts.set_label(&text);
    header.facts.set_visible(!text.is_empty());
}
