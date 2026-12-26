use std::rc::Rc;

use gtk::prelude::*;

use crate::api_client::LibraryFeatures;

use super::LibraryWindowUi;
use super::explore_view::ExploreSections;
use super::state::{LibraryPage, LibrarySource, Location};

pub(super) fn load(ui: &Rc<LibraryWindowUi>) {
    let ui = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        let features = ui.ctx.api_client.fetch_library_features().await;
        ui.features.set(features);
        let explore_changed = apply(&ui, features);
        let current = super::navigation::current(&ui);
        if let Location::Source(source) = &current {
            super::memories::sync(&ui, source);
        }
        if !is_available(&features, &current) {
            super::navigation::navigate_source(&ui, LibrarySource::AllAssets);
        } else if explore_changed && current == Location::Source(LibrarySource::Explore) {
            super::load_explore_landing(ui.clone());
        }
    });
}

fn apply(ui: &LibraryWindowUi, features: LibraryFeatures) -> bool {
    let rows = [
        ("trash", features.trash),
        ("people", features.people),
        ("search", features.search),
        ("tags", features.tags),
        ("folders", features.folders),
        ("shared-links", features.shared_links),
        ("map", features.map),
        ("duplicates", features.duplicates),
        ("memories", features.memories),
        ("places", features.places),
        ("missing-location", features.places),
    ];
    for (key, visible) in rows {
        super::sidebar::set_row_visible(&ui.sidebar, key, visible);
    }
    super::bottom_nav::set_button_visible(&ui.bottom_nav, "people", features.people);
    super::bottom_nav::set_button_visible(&ui.bottom_nav, "map", features.map);
    ui.search_button.set_visible(features.search);
    ui.bulk.tags.set_sensitive(features.tags);
    ui.bulk.rating.set_sensitive(features.ratings);
    super::search_view::set_available_modes(&ui.search_view, features.smart_search, features.ocr);
    super::search_view::set_filter_features(&ui.search_view, &features);
    let sections = ExploreSections {
        people: features.people,
        places: features.places,
        things: features.smart_search,
    };
    let changed = ui.explore.sections.replace(sections) != sections;
    if changed {
        ui.explore.populated.set(false);
    }
    changed
}

pub(super) fn is_available(features: &LibraryFeatures, location: &Location) -> bool {
    match location {
        Location::Source(LibrarySource::Trash) => features.trash,
        Location::Source(LibrarySource::Person { .. }) | Location::Page(LibraryPage::People) => {
            features.people
        }
        Location::Source(LibrarySource::Tag { .. }) | Location::Page(LibraryPage::Tags { .. }) => {
            features.tags
        }
        Location::Source(LibrarySource::Folder { .. })
        | Location::Page(LibraryPage::Folders { .. }) => features.folders,
        Location::Page(LibraryPage::SharedLinks) => features.shared_links,
        Location::Page(LibraryPage::Duplicates) => features.duplicates,
        Location::Page(LibraryPage::Search) => features.search,
        // Without reverse geocoding every photo has no city, so Missing Location would list all.
        Location::Source(LibrarySource::Place { .. } | LibrarySource::MissingLocation { .. })
        | Location::Page(LibraryPage::Places) => features.places,
        Location::Source(
            LibrarySource::Thing { .. }
            | LibrarySource::SmartSearch { .. }
            | LibrarySource::Similar { .. },
        ) => features.smart_search,
        Location::Source(LibrarySource::OcrSearch { .. }) => features.ocr,
        Location::Source(LibrarySource::Memory { .. }) | Location::Page(LibraryPage::Memories) => {
            features.memories
        }
        Location::Source(LibrarySource::MapArea { .. })
        | Location::Page(LibraryPage::Map { .. }) => features.map,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turned_off_features_make_their_views_unavailable() {
        let features = LibraryFeatures {
            trash: false,
            people: false,
            tags: false,
            ..LibraryFeatures::default()
        };
        let person = Location::Source(LibrarySource::Person {
            id: "p".into(),
            name: "Ana".into(),
        });
        assert!(!is_available(&features, &person));
        assert!(!is_available(
            &features,
            &Location::Source(LibrarySource::Trash)
        ));
        assert!(!is_available(
            &features,
            &Location::Page(LibraryPage::Tags { path: None })
        ));
        assert!(is_available(
            &features,
            &Location::Source(LibrarySource::Favorites)
        ));
        assert!(is_available(
            &LibraryFeatures::default(),
            &Location::Page(LibraryPage::People)
        ));
    }
}
