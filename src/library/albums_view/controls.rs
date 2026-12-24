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

impl AlbumsControls {
    pub(super) fn new() -> Self {
        let (filter_box, filter_all, filter_owned, filter_shared) = build_filter_group();
        let sort_dir = gtk::ToggleButton::builder()
            .icon_name("view-sort-descending-symbolic")
            .tooltip_text(gettext("Reverse sort order"))
            .build();
        let group_year = gtk::ToggleButton::builder()
            .icon_name("x-office-calendar-symbolic")
            .tooltip_text(gettext("Group by year"))
            .build();
        let list_view = gtk::ToggleButton::builder()
            .icon_name("view-list-symbolic")
            .tooltip_text(gettext("List view"))
            .build();
        let expand_all = gtk::Button::builder()
            .label(gettext("Expand all"))
            .css_classes(["flat"])
            .visible(false)
            .build();
        let collapse_all = gtk::Button::builder()
            .label(gettext("Collapse all"))
            .css_classes(["flat"])
            .visible(false)
            .build();
        let row = libadwaita::WrapBox::builder()
            .child_spacing(6)
            .line_spacing(6)
            .build();
        row.append(&filter_box);
        row.append(&sort_dir);
        row.append(&group_year);
        row.append(&list_view);
        row.append(&expand_all);
        row.append(&collapse_all);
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
        let (asc, cb) = (self.ascending.clone(), rerender.clone());
        self.sort_dir.connect_toggled(move |btn| {
            asc.set(btn.is_active());
            btn.set_icon_name(if btn.is_active() {
                "view-sort-ascending-symbolic"
            } else {
                "view-sort-descending-symbolic"
            });
            cb();
        });
        let (grouped, expand, collapse, cb) = (
            self.grouped.clone(),
            self.expand_all.clone(),
            self.collapse_all.clone(),
            rerender.clone(),
        );
        self.group_year.connect_toggled(move |btn| {
            let active = btn.is_active();
            grouped.set(active);
            expand.set_visible(active);
            collapse.set_visible(active);
            cb();
        });
        let (list_mode, cb) = (self.list_mode.clone(), rerender);
        self.list_view.connect_toggled(move |btn| {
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
        let list = self.expanded_years.clone();
        self.expand_all.connect_clicked(move |_| {
            for exp in list.borrow().iter() {
                exp.set_expanded(true);
            }
        });
        let list = self.expanded_years.clone();
        self.collapse_all.connect_clicked(move |_| {
            for exp in list.borrow().iter() {
                exp.set_expanded(false);
            }
        });
    }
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
