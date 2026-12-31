//! Widget builders for the Set Location / Choose Location dialog.

use gettextrs::gettext;

use gtk::prelude::*;
use libadwaita::prelude::*;

const WORLD_ZOOM: f64 = 2.0;
const WORLD_CENTRE: (f64, f64) = (20.0, 0.0);
const MIN_MAP_HEIGHT: i32 = 220;
const DIALOG_HEIGHT: i32 = 660;
const MAX_RESULTS_HEIGHT: i32 = 200;

pub(super) fn dialog_shell(
    subtitle: &str,
    content: &gtk::Box,
    save: &gtk::Button,
) -> libadwaita::Dialog {
    let cancel = gtk::Button::builder().label(gettext("Cancel")).build();
    let header = libadwaita::HeaderBar::builder()
        .show_start_title_buttons(false)
        .show_end_title_buttons(false)
        .title_widget(&libadwaita::WindowTitle::new(
            &gettext("Set Location"),
            subtitle,
        ))
        .build();
    header.pack_start(&cancel);
    header.pack_end(save);
    let scroller = gtk::ScrolledWindow::builder()
        .child(content)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .vexpand(true)
        .build();
    let toolbar = libadwaita::ToolbarView::builder()
        .content(&scroller)
        .build();
    toolbar.add_top_bar(&header);
    let dialog = libadwaita::Dialog::builder()
        .title(gettext("Set Location"))
        .content_width(560)
        .content_height(DIALOG_HEIGHT)
        .child(&toolbar)
        .build();
    let dialog_ref = dialog.clone();
    cancel.connect_clicked(move |_| {
        dialog_ref.close();
    });
    dialog
}

/// Search results, scrolling once there are more than fit above the map.
pub(super) fn results_list() -> (gtk::ListBox, gtk::ScrolledWindow) {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let scroller = gtk::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(MAX_RESULTS_HEIGHT)
        .visible(false)
        .build();
    (list, scroller)
}

pub(super) struct PickerMapWidgets {
    pub overlay: gtk::Overlay,
    pub map: shumate::SimpleMap,
    pub layer: shumate::MarkerLayer,
    pub satellite_toggle: gtk::ToggleButton,
}

/// The map fills the dialog's spare height, with a corner toggle for Hybrid satellite imagery.
pub(super) fn picker_map() -> PickerMapWidgets {
    let map = shumate::SimpleMap::builder()
        .height_request(MIN_MAP_HEIGHT)
        .vexpand(true)
        .build();
    let viewport = map.viewport().expect("SimpleMap creates its viewport");
    viewport.set_zoom_level(WORLD_ZOOM);
    if let Some(inner) = map.map() {
        inner.center_on(WORLD_CENTRE.0, WORLD_CENTRE.1);
    }
    let layer = shumate::MarkerLayer::new(&viewport);
    map.add_overlay_layer(&layer);
    let satellite_toggle = gtk::ToggleButton::builder()
        .icon_name("mimick-layers-symbolic")
        .tooltip_text(gettext("Toggle satellite view"))
        .css_classes(["flat", "mimick-map-control"])
        .build();
    let card = gtk::Box::builder()
        .overflow(gtk::Overflow::Hidden)
        .halign(gtk::Align::End)
        .valign(gtk::Align::Start)
        .margin_top(10)
        .margin_end(10)
        .css_classes(["mimick-map-card"])
        .build();
    card.append(&satellite_toggle);
    let overlay = gtk::Overlay::builder()
        .child(&map)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["mimick-location-map"])
        .build();
    overlay.add_overlay(&card);
    PickerMapWidgets {
        overlay,
        map,
        layer,
        satellite_toggle,
    }
}

pub(super) fn coords_row() -> (libadwaita::EntryRow, gtk::Button, gtk::Button) {
    let coords = libadwaita::EntryRow::builder()
        .title(gettext("Latitude, Longitude"))
        .build();
    let locate = gtk::Button::builder()
        .icon_name("find-location-symbolic")
        .tooltip_text(gettext("Use current location"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let paste = gtk::Button::builder()
        .icon_name("edit-paste-symbolic")
        .tooltip_text(gettext("Paste coordinates"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    coords.add_suffix(&locate);
    coords.add_suffix(&paste);
    (coords, locate, paste)
}

/// Shows the subtitle as the row's main text, like a property.
pub(super) fn place_row() -> libadwaita::ActionRow {
    libadwaita::ActionRow::builder()
        .title(gettext("Place"))
        .subtitle_selectable(true)
        .css_classes(["property"])
        .visible(false)
        .build()
}

pub(super) fn coords_list(
    coords: &libadwaita::EntryRow,
    place: &libadwaita::ActionRow,
) -> gtk::ListBox {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    list.append(coords);
    list.append(place);
    list
}

/// Destructive row inside a `GtkListBox` for clearing existing GPS coordinates.
pub(super) fn remove_location_list() -> (gtk::ListBox, libadwaita::ActionRow) {
    let row = libadwaita::ActionRow::builder()
        .title(gettext("Remove Location"))
        .activatable(true)
        .css_classes(["error"])
        .build();
    row.add_prefix(&gtk::Image::from_icon_name("user-trash-symbolic"));
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    list.append(&row);
    (list, row)
}
