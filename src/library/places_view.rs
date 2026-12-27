//! Dedicated Places page listing every geocoded city with search, sort, and grid/list views.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gettextrs::{gettext, ngettext};
use glib::clone;
use gtk::prelude::*;

use crate::api_client::PlaceItem;
use crate::app_context::AppContext;
use crate::i18n::{fill, plural_n};

use super::LibraryWindowUi;
use super::explore_view::explore_tile;
use super::state::LibrarySource;

const LIST_THUMB_SIZE: i32 = 44;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PlacesSort {
    #[default]
    NameAsc,
    NameDesc,
}

pub(super) struct PlacesView {
    pub root: gtk::Box,
    search: gtk::SearchEntry,
    sort: gtk::DropDown,
    list_toggle: gtk::ToggleButton,
    count_label: gtk::Label,
    grid: gtk::FlowBox,
    list: gtk::ListBox,
    empty: libadwaita::StatusPage,
    sort_mode: Cell<PlacesSort>,
    list_mode: Cell<bool>,
    places: RefCell<Vec<PlaceItem>>,
}

pub(super) fn build_places_view() -> PlacesView {
    let (toolbar, search, sort, list_toggle, count_label) = build_toolbar();
    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(2)
        .max_children_per_line(20)
        .column_spacing(8)
        .row_spacing(12)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Start)
        .margin_top(12)
        .margin_bottom(16)
        .margin_start(12)
        .margin_end(12)
        .build();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .margin_top(12)
        .margin_bottom(16)
        .margin_start(12)
        .margin_end(12)
        .visible(false)
        .build();
    let empty = libadwaita::StatusPage::builder()
        .icon_name("mark-location-symbolic")
        .vexpand(true)
        .visible(false)
        .build();
    let scroller = build_scroller(&grid, &list, &empty);
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    root.append(&toolbar);
    root.append(&scroller);
    PlacesView {
        root,
        search,
        sort,
        list_toggle,
        count_label,
        grid,
        list,
        empty,
        sort_mode: Cell::new(PlacesSort::NameAsc),
        list_mode: Cell::new(false),
        places: RefCell::default(),
    }
}

fn build_scroller(
    grid: &gtk::FlowBox,
    list: &gtk::ListBox,
    empty: &libadwaita::StatusPage,
) -> gtk::ScrolledWindow {
    let clamp = libadwaita::Clamp::builder()
        .maximum_size(820)
        .child(list)
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    content.append(grid);
    content.append(&clamp);
    content.append(empty);
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&content)
        .build()
}

fn build_toolbar() -> (
    libadwaita::WrapBox,
    gtk::SearchEntry,
    gtk::DropDown,
    gtk::ToggleButton,
    gtk::Label,
) {
    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Filter places"))
        .hexpand(true)
        .max_width_chars(24)
        .build();
    let model = gtk::StringList::new(&[&gettext("A – Z"), &gettext("Z – A")]);
    let sort = gtk::DropDown::builder()
        .model(&model)
        .tooltip_text(gettext("Sort places"))
        .build();
    let list_toggle = gtk::ToggleButton::builder()
        .icon_name("view-list-symbolic")
        .tooltip_text(gettext("List view"))
        .build();
    let count_label = gtk::Label::builder()
        .xalign(0.0)
        .valign(gtk::Align::Center)
        .css_classes(["caption", "dim-label"])
        .build();
    let controls = gtk::Box::builder().spacing(6).build();
    controls.append(&sort);
    controls.append(&list_toggle);
    controls.append(&count_label);
    let toolbar = libadwaita::WrapBox::builder()
        .child_spacing(8)
        .line_spacing(6)
        .margin_top(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    toolbar.append(&search);
    toolbar.append(&controls);
    (toolbar, search, sort, list_toggle, count_label)
}

pub(super) fn connect_places_view(ui: Rc<LibraryWindowUi>) {
    ui.places.search.connect_search_changed(clone!(
        #[weak]
        ui,
        move |_| render(&ui)
    ));
    ui.places.sort.connect_selected_notify(clone!(
        #[weak]
        ui,
        move |dd| {
            let mode = if dd.selected() == 1 {
                PlacesSort::NameDesc
            } else {
                PlacesSort::NameAsc
            };
            ui.places.sort_mode.set(mode);
            render(&ui);
        }
    ));
    ui.places.list_toggle.connect_toggled(clone!(
        #[weak]
        ui,
        move |btn| {
            let list_mode = btn.is_active();
            ui.places.list_mode.set(list_mode);
            btn.set_icon_name(if list_mode {
                "view-grid-symbolic"
            } else {
                "view-list-symbolic"
            });
            btn.set_tooltip_text(Some(&if list_mode {
                gettext("Grid view")
            } else {
                gettext("List view")
            }));
            render(&ui);
        }
    ));
}

pub(super) fn show(ui: &Rc<LibraryWindowUi>) {
    ui.content_stack.set_visible_child_name("places");
    reload(ui.clone());
}

fn reload(ui: Rc<LibraryWindowUi>) {
    if ui.ctx.offline.is_offline() {
        if ui.places.places.borrow().is_empty() {
            ui.places.grid.set_visible(false);
            ui.places.list.set_visible(false);
            super::offline_ui::show_offline_status(&ui.places.empty);
        } else {
            render(&ui);
        }
        return;
    }
    glib::MainContext::default().spawn_local(async move {
        match ui.ctx.api_client.fetch_all_places().await {
            Ok(places) => {
                *ui.places.places.borrow_mut() = places;
                render(&ui);
            }
            Err(err) => super::offline_ui::show_page_load_error(
                &ui,
                &gettext("Could Not Load Places"),
                &err,
                None,
            ),
        }
    });
}

fn render(ui: &Rc<LibraryWindowUi>) {
    let view = &ui.places;
    while let Some(child) = view.grid.first_child() {
        view.grid.remove(&child);
    }
    view.list.remove_all();
    let places = view.places.borrow();
    let query = view.search.text();
    let shown = filter_and_sort_places(&places, &query, view.sort_mode.get());
    view.count_label.set_label(&fill(
        ngettext("{n} place", "{n} places", plural_n(shown.len())),
        &[("n", &shown.len().to_string())],
    ));
    let list_mode = view.list_mode.get();
    populate_items(ui, &shown, list_mode);
    let is_empty = shown.is_empty();
    view.grid.set_visible(!is_empty && !list_mode);
    view.list.set_visible(!is_empty && list_mode);
    set_empty_status(&view.empty, places.is_empty(), is_empty);
}

type PlaceClick = Rc<dyn Fn(&str, String, String)>;

fn populate_items(ui: &Rc<LibraryWindowUi>, shown: &[&PlaceItem], list_mode: bool) {
    let weak = Rc::downgrade(ui);
    let on_click: PlaceClick = Rc::new(move |_, city, _| {
        if let Some(ui) = weak.upgrade() {
            super::navigation::navigate_source(&ui, LibrarySource::Place { city });
        }
    });
    for place in shown {
        if list_mode {
            ui.places
                .list
                .append(&place_list_row(ui.ctx.clone(), place, on_click.clone()));
        } else {
            let tile = explore_tile(
                ui.ctx.clone(),
                "place",
                &place.city,
                &place.asset_id,
                on_click.clone(),
            );
            ui.places.grid.append(&tile);
        }
    }
}

fn set_empty_status(empty: &libadwaita::StatusPage, all_empty: bool, is_empty: bool) {
    let (title, body) = if all_empty {
        (
            gettext("No Places"),
            gettext("Photos with location data appear here grouped by city."),
        )
    } else {
        (
            gettext("No Matches"),
            gettext("No places match your filter."),
        )
    };
    empty.set_title(&title);
    empty.set_description(Some(&body));
    empty.set_visible(is_empty);
}

fn place_list_row(
    ctx: Arc<AppContext>,
    place: &PlaceItem,
    on_click: PlaceClick,
) -> gtk::ListBoxRow {
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .can_shrink(true)
        .width_request(LIST_THUMB_SIZE)
        .height_request(LIST_THUMB_SIZE)
        .build();
    let frame = gtk::Frame::builder()
        .width_request(LIST_THUMB_SIZE)
        .height_request(LIST_THUMB_SIZE)
        .overflow(gtk::Overflow::Hidden)
        .valign(gtk::Align::Center)
        .child(&picture)
        .build();
    super::thumbnail_loader::load_into_picture(ctx, place.asset_id.clone(), picture, false);
    let label = gtk::Label::builder()
        .label(&place.city)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["heading"])
        .build();
    let inner = gtk::Box::builder()
        .spacing(12)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(8)
        .margin_end(8)
        .build();
    inner.append(&frame);
    inner.append(&label);
    inner.append(&gtk::Image::from_icon_name("go-next-symbolic"));
    let row = gtk::ListBoxRow::builder()
        .activatable(true)
        .child(&inner)
        .build();
    let (city, asset_id) = (place.city.clone(), place.asset_id.clone());
    row.connect_activate(move |_| on_click("place", city.clone(), asset_id.clone()));
    row
}

fn filter_and_sort_places<'a>(
    places: &'a [PlaceItem],
    query: &str,
    sort: PlacesSort,
) -> Vec<&'a PlaceItem> {
    let q = query.trim().to_ascii_lowercase();
    let mut out: Vec<&PlaceItem> = places
        .iter()
        .filter(|p| q.is_empty() || p.city.to_ascii_lowercase().contains(&q))
        .collect();
    out.sort_by(|a, b| {
        let ord = a
            .city
            .to_ascii_lowercase()
            .cmp(&b.city.to_ascii_lowercase());
        match sort {
            PlacesSort::NameAsc => ord,
            PlacesSort::NameDesc => ord.reverse(),
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::{PlacesSort, filter_and_sort_places};
    use crate::api_client::PlaceItem;

    fn place(city: &str) -> PlaceItem {
        PlaceItem {
            city: city.into(),
            asset_id: format!("id-{city}"),
        }
    }

    #[test]
    fn filters_and_sorts_places_both_directions() {
        let items = vec![place("Tokyo"), place("Lisbon"), place("London")];
        let asc: Vec<&str> = filter_and_sort_places(&items, "l", PlacesSort::NameAsc)
            .into_iter()
            .map(|p| p.city.as_str())
            .collect();
        assert_eq!(asc, ["Lisbon", "London"]);
        let desc: Vec<&str> = filter_and_sort_places(&items, "", PlacesSort::NameDesc)
            .into_iter()
            .map(|p| p.city.as_str())
            .collect();
        assert_eq!(desc, ["Tokyo", "London", "Lisbon"]);
    }
}
