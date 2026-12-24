//! Filter, sort direction, grouping, and view-mode controls and projection for the Albums page.

use gettextrs::gettext;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use gtk::prelude::*;

use crate::api_client::LibraryAlbum;

/// Ownership filter for the full Albums page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlbumsFilter {
    #[default]
    All,
    Owned,
    Shared,
}

/// Sort modes available for the albums landing page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlbumsSort {
    #[default]
    Newest,
    Updated,
    RecentPhoto,
    Name,
    MostAssets,
}

#[derive(Clone, Debug)]
pub(super) struct AlbumsControls {
    pub row: libadwaita::WrapBox,
    pub filter_box: gtk::Box,
    pub filter_all: gtk::ToggleButton,
    pub filter_owned: gtk::ToggleButton,
    pub filter_shared: gtk::ToggleButton,
    pub sort_dir: gtk::ToggleButton,
    pub group_year: gtk::ToggleButton,
    pub list_view: gtk::ToggleButton,
    pub expand_all: gtk::Button,
    pub collapse_all: gtk::Button,
    pub filter: Rc<Cell<AlbumsFilter>>,
    pub ascending: Rc<Cell<bool>>,
    pub grouped: Rc<Cell<bool>>,
    pub list_mode: Rc<Cell<bool>>,
    pub expanded_years: Rc<RefCell<Vec<gtk::Expander>>>,
}

fn icon_toggle(icon: &str, tooltip: &str) -> gtk::ToggleButton {
    gtk::ToggleButton::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .build()
}

fn hidden_flat_button(label: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .css_classes(["flat"])
        .visible(false)
        .build()
}

impl AlbumsControls {
    pub(super) fn new() -> Self {
        let (filter_box, filter_all, filter_owned, filter_shared) = build_filter_group();
        let sort_dir = icon_toggle(
            "view-sort-descending-symbolic",
            &gettext("Reverse sort order"),
        );
        let group_year = icon_toggle("x-office-calendar-symbolic", &gettext("Group by year"));
        let list_view = icon_toggle("view-list-symbolic", &gettext("List view"));
        let expand_all = hidden_flat_button(&gettext("Expand all"));
        let collapse_all = hidden_flat_button(&gettext("Collapse all"));
        let row = libadwaita::WrapBox::builder()
            .child_spacing(6)
            .line_spacing(6)
            .build();
        for w in [
            filter_box.upcast_ref::<gtk::Widget>(),
            sort_dir.upcast_ref(),
            group_year.upcast_ref(),
            list_view.upcast_ref(),
            expand_all.upcast_ref(),
            collapse_all.upcast_ref(),
        ] {
            row.append(w);
        }
        Self {
            row,
            filter_box,
            filter_all,
            filter_owned,
            filter_shared,
            sort_dir,
            group_year,
            list_view,
            expand_all,
            collapse_all,
            filter: Rc::default(),
            ascending: Rc::new(Cell::new(false)),
            grouped: Rc::new(Cell::new(false)),
            list_mode: Rc::new(Cell::new(false)),
            expanded_years: Rc::default(),
        }
    }

    pub(super) fn connect(&self, rerender: Rc<dyn Fn()>) {
        connect_filter_buttons(self, &rerender);
        connect_view_toggles(self, &rerender);
        connect_expand_buttons(self);
    }
}

fn connect_view_toggles(controls: &AlbumsControls, rerender: &Rc<dyn Fn()>) {
    let (asc, cb) = (controls.ascending.clone(), rerender.clone());
    controls.sort_dir.connect_toggled(move |btn| {
        asc.set(btn.is_active());
        btn.set_icon_name(if btn.is_active() {
            "view-sort-ascending-symbolic"
        } else {
            "view-sort-descending-symbolic"
        });
        cb();
    });
    let (grouped, expand, collapse, cb) = (
        controls.grouped.clone(),
        controls.expand_all.clone(),
        controls.collapse_all.clone(),
        rerender.clone(),
    );
    controls.group_year.connect_toggled(move |btn| {
        let active = btn.is_active();
        grouped.set(active);
        expand.set_visible(active);
        collapse.set_visible(active);
        cb();
    });
    let (list_mode, cb) = (controls.list_mode.clone(), rerender.clone());
    controls.list_view.connect_toggled(move |btn| {
        list_mode.set(btn.is_active());
        btn.set_icon_name(if btn.is_active() {
            "view-grid-symbolic"
        } else {
            "view-list-symbolic"
        });
        btn.set_tooltip_text(Some(&if btn.is_active() {
            gettext("Grid view")
        } else {
            gettext("List view")
        }));
        cb();
    });
}

fn connect_expand_buttons(controls: &AlbumsControls) {
    let list = controls.expanded_years.clone();
    controls.expand_all.connect_clicked(move |_| {
        for exp in list.borrow().iter() {
            exp.set_expanded(true);
        }
    });
    let list = controls.expanded_years.clone();
    controls.collapse_all.connect_clicked(move |_| {
        for exp in list.borrow().iter() {
            exp.set_expanded(false);
        }
    });
}

fn connect_filter_buttons(controls: &AlbumsControls, rerender: &Rc<dyn Fn()>) {
    for (btn, mode) in [
        (&controls.filter_all, AlbumsFilter::All),
        (&controls.filter_owned, AlbumsFilter::Owned),
        (&controls.filter_shared, AlbumsFilter::Shared),
    ] {
        let (filter, cb) = (controls.filter.clone(), rerender.clone());
        btn.connect_toggled(move |btn| {
            if btn.is_active() {
                filter.set(mode);
                cb();
            }
        });
    }
}

fn build_filter_group() -> (
    gtk::Box,
    gtk::ToggleButton,
    gtk::ToggleButton,
    gtk::ToggleButton,
) {
    let all = gtk::ToggleButton::builder()
        .label(gettext("All"))
        .active(true)
        .build();
    let owned = gtk::ToggleButton::builder()
        .label(gettext("Owned"))
        .group(&all)
        .build();
    let shared = gtk::ToggleButton::builder()
        .label(gettext("Shared"))
        .group(&all)
        .build();
    let group = gtk::Box::builder().css_classes(["linked"]).build();
    group.append(&all);
    group.append(&owned);
    group.append(&shared);
    (group, all, owned, shared)
}

pub(super) fn compare_albums(
    a: &LibraryAlbum,
    b: &LibraryAlbum,
    sort: AlbumsSort,
) -> std::cmp::Ordering {
    match sort {
        AlbumsSort::Newest => b.created_at.cmp(&a.created_at),
        AlbumsSort::Updated => b.updated_at.cmp(&a.updated_at),
        AlbumsSort::RecentPhoto => b
            .end_date
            .as_deref()
            .unwrap_or(&b.created_at)
            .cmp(a.end_date.as_deref().unwrap_or(&a.created_at)),
        AlbumsSort::Name => a
            .album_name
            .to_ascii_lowercase()
            .cmp(&b.album_name.to_ascii_lowercase()),
        AlbumsSort::MostAssets => b.asset_count.cmp(&a.asset_count),
    }
}

pub(super) fn sort_albums(list: &mut [&LibraryAlbum], sort: AlbumsSort, ascending: bool) {
    list.sort_by(|a, b| {
        let pin = (!a.is_pinned).cmp(&!b.is_pinned);
        let ord = compare_albums(a, b, sort);
        let ord = if ascending { ord.reverse() } else { ord };
        pin.then(ord)
    });
}

/// Year label for grouping: newest photo year, else start date, else creation date.
pub(super) fn album_year(album: &LibraryAlbum) -> String {
    album
        .end_date
        .as_deref()
        .or(album.start_date.as_deref())
        .unwrap_or(&album.created_at)
        .get(..4)
        .filter(|y| y.len() == 4 && y.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or("Unknown")
        .to_string()
}

/// Group albums by year in descending year order.
pub(super) fn group_albums_by_year<'a>(
    albums: &[&'a LibraryAlbum],
) -> Vec<(String, Vec<&'a LibraryAlbum>)> {
    let mut map: BTreeMap<String, Vec<&'a LibraryAlbum>> = BTreeMap::new();
    for &album in albums {
        map.entry(album_year(album)).or_default().push(album);
    }
    let mut groups: Vec<_> = map.into_iter().collect();
    groups.reverse();
    groups
}
