//! The Preferences page in Account: edit Immich user preferences without opening the web UI.

use gettextrs::gettext;
use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use libadwaita::prelude::*;
use serde_json::json;

use crate::api_client::UserPreferences;
use crate::library::LibraryWindowUi;
use crate::library::context_menu::show_error_toast;

use super::{needs_permission, note_row};

#[derive(Clone)]
struct PrefControls {
    suppress: Rc<Cell<bool>>,
    status_group: libadwaita::PreferencesGroup,
    status_row: libadwaita::ActionRow,
    features_group: libadwaita::PreferencesGroup,
    memories_group: libadwaita::PreferencesGroup,
    downloads_group: libadwaita::PreferencesGroup,
    memories: libadwaita::SwitchRow,
    memories_duration: libadwaita::SpinRow,
    ratings: libadwaita::SwitchRow,
    tags: libadwaita::SwitchRow,
    folders: libadwaita::SwitchRow,
    folders_sidebar_web: libadwaita::SwitchRow,
    recently_added_sidebar_web: libadwaita::SwitchRow,
    album_default_order: libadwaita::ComboRow,
    shared_links: libadwaita::SwitchRow,
    people: libadwaita::SwitchRow,
    embedded_videos: libadwaita::SwitchRow,
}

pub(super) fn page(ui: &Rc<LibraryWindowUi>) -> libadwaita::PreferencesPage {
    let controls = PrefControls::new();
    let page = libadwaita::PreferencesPage::builder()
        .title(gettext("Preferences"))
        .icon_name("emblem-system-symbolic")
        .build();
    page.add(&controls.status_group);
    page.add(&controls.features_group);
    page.add(&controls.memories_group);
    page.add(&controls.downloads_group);
    controls.wire(ui);
    controls.load(ui);
    page
}

struct FeatureGroupWidgets {
    group: libadwaita::PreferencesGroup,
    memories: libadwaita::SwitchRow,
    ratings: libadwaita::SwitchRow,
    tags: libadwaita::SwitchRow,
    folders: libadwaita::SwitchRow,
    folders_sidebar_web: libadwaita::SwitchRow,
    recently_added_sidebar_web: libadwaita::SwitchRow,
    album_default_order: libadwaita::ComboRow,
    shared_links: libadwaita::SwitchRow,
    people: libadwaita::SwitchRow,
}

fn build_album_order_row() -> libadwaita::ComboRow {
    libadwaita::ComboRow::builder()
        .title(gettext("Default Album Order"))
        .model(&gtk::StringList::new(&[
            &gettext("Newest First"),
            &gettext("Oldest First"),
        ]))
        .build()
}

fn build_features_group() -> FeatureGroupWidgets {
    let group = hidden_group(&gettext("Features"));
    let memories = switch_row(&gettext("Memories"), &gettext("Show “On this day” cards"));
    let ratings = switch_row(&gettext("Ratings"), &gettext("Show star ratings on photos"));
    let tags = switch_row(&gettext("Tags"), &gettext("Show Tags in the library"));
    let folders = switch_row(&gettext("Folders"), &gettext("Show Folders in the library"));
    let folders_sidebar_web = switch_row(
        &gettext("Folders in Web Sidebar"),
        &gettext("Show Folders in Immich's web sidebar"),
    );
    let recently_added_sidebar_web = switch_row(
        &gettext("Recently Added in Web Sidebar"),
        &gettext("Show Recently Added in Immich's web sidebar"),
    );
    recently_added_sidebar_web.set_visible(false);
    let album_default_order = build_album_order_row();
    let shared_links = switch_row(
        &gettext("Shared Links"),
        &gettext("Show Shared Links in the library"),
    );
    let people = switch_row(&gettext("People"), &gettext("Show People in the library"));
    for row in [
        &memories,
        &ratings,
        &tags,
        &folders,
        &folders_sidebar_web,
        &recently_added_sidebar_web,
        &shared_links,
        &people,
    ] {
        group.add(row);
    }
    group.add(&album_default_order);
    FeatureGroupWidgets {
        group,
        memories,
        ratings,
        tags,
        folders,
        folders_sidebar_web,
        recently_added_sidebar_web,
        album_default_order,
        shared_links,
        people,
    }
}

fn hidden_group(title: &str) -> libadwaita::PreferencesGroup {
    libadwaita::PreferencesGroup::builder()
        .title(title)
        .visible(false)
        .build()
}

fn build_memories_group() -> (libadwaita::PreferencesGroup, libadwaita::SpinRow) {
    let group = hidden_group(&gettext("Memories"));
    let duration = libadwaita::SpinRow::with_range(1.0, 60.0, 1.0);
    duration.set_title(&gettext("Duration (seconds)"));
    duration.set_subtitle(&gettext("How long each memory photo stays on screen"));
    group.add(&duration);
    (group, duration)
}

fn build_downloads_group() -> (libadwaita::PreferencesGroup, libadwaita::SwitchRow) {
    let group = hidden_group(&gettext("Downloads"));
    let embedded_videos = switch_row(
        &gettext("Include Embedded Videos"),
        &gettext("Include motion photo clips in album zip downloads"),
    );
    group.add(&embedded_videos);
    (group, embedded_videos)
}

impl PrefControls {
    fn new() -> Self {
        let status_group = libadwaita::PreferencesGroup::new();
        let status_row = note_row(&gettext("Loading preferences…"));
        status_group.add(&status_row);
        let feat = build_features_group();
        let (memories_group, memories_duration) = build_memories_group();
        let (downloads_group, embedded_videos) = build_downloads_group();
        Self {
            suppress: Rc::new(Cell::new(true)),
            status_group,
            status_row,
            features_group: feat.group,
            memories_group,
            downloads_group,
            memories: feat.memories,
            memories_duration,
            ratings: feat.ratings,
            tags: feat.tags,
            folders: feat.folders,
            folders_sidebar_web: feat.folders_sidebar_web,
            recently_added_sidebar_web: feat.recently_added_sidebar_web,
            album_default_order: feat.album_default_order,
            shared_links: feat.shared_links,
            people: feat.people,
            embedded_videos,
        }
    }

    fn load(&self, ui: &Rc<LibraryWindowUi>) {
        let controls = self.clone();
        let ui = ui.clone();
        glib::MainContext::default().spawn_local(async move {
            match ui.ctx.api_client.fetch_preferences().await {
                Ok(prefs) => controls.apply(prefs),
                Err(err) => controls.show_error(&err),
            }
        });
    }

    fn apply(&self, prefs: UserPreferences) {
        self.suppress.set(true);
        self.memories.set_active(prefs.memories_enabled);
        self.memories_duration
            .set_value(f64::from(prefs.memories_duration));
        self.memories_duration.set_sensitive(prefs.memories_enabled);
        self.ratings.set_active(prefs.ratings_enabled);
        self.tags.set_active(prefs.tags_enabled);
        self.folders.set_active(prefs.folders_enabled);
        self.folders_sidebar_web
            .set_active(prefs.folders_sidebar_web);
        if let Some(show_recent) = prefs.recently_added_sidebar_web {
            self.recently_added_sidebar_web.set_active(show_recent);
            self.recently_added_sidebar_web.set_visible(true);
        }
        self.album_default_order.set_selected(u32::from(
            prefs.albums_default_asset_order == crate::api_client::SortOrder::Asc,
        ));
        self.shared_links.set_active(prefs.shared_links_enabled);
        self.people.set_active(prefs.people_enabled);
        self.embedded_videos
            .set_active(prefs.download_include_embedded_videos);
        self.status_group.set_visible(false);
        self.features_group.set_visible(true);
        self.memories_group.set_visible(true);
        self.downloads_group.set_visible(true);
        self.suppress.set(false);
    }

    fn show_error(&self, err: &str) {
        let message = if err.contains("401") || err.contains("403") {
            needs_permission("userPreference.read")
        } else {
            err.to_string()
        };
        self.status_row.set_title(&message);
    }

    fn wire(&self, ui: &Rc<LibraryWindowUi>) {
        self.bind_switch(ui, &self.memories, "memories");
        self.bind_switch(ui, &self.ratings, "ratings");
        self.bind_switch(ui, &self.tags, "tags");
        self.bind_switch(ui, &self.folders, "folders");
        self.bind_switch(ui, &self.shared_links, "sharedLinks");
        self.bind_switch(ui, &self.people, "people");
        self.wire_extra_prefs(ui);
        self.wire_embedded_videos(ui);
        self.wire_duration(ui);
    }

    fn wire_extra_prefs(&self, ui: &Rc<LibraryWindowUi>) {
        let (controls, ui_f) = (self.clone(), ui.clone());
        self.folders_sidebar_web.connect_active_notify(move |sw| {
            if !controls.suppress.get() {
                save(
                    &ui_f,
                    json!({ "folders": { "sidebarWeb": sw.is_active() } }),
                    false,
                );
            }
        });
        let (controls, ui_r) = (self.clone(), ui.clone());
        self.recently_added_sidebar_web
            .connect_active_notify(move |sw| {
                if !controls.suppress.get() {
                    save(
                        &ui_r,
                        json!({ "recentlyAdded": { "sidebarWeb": sw.is_active() } }),
                        false,
                    );
                }
            });
        let (controls, ui_a) = (self.clone(), ui.clone());
        self.album_default_order.connect_selected_notify(move |dd| {
            if !controls.suppress.get() {
                let order = if dd.selected() == 1 { "asc" } else { "desc" };
                save(
                    &ui_a,
                    json!({ "albums": { "defaultAssetOrder": order } }),
                    false,
                );
            }
        });
    }

    fn bind_switch(
        &self,
        ui: &Rc<LibraryWindowUi>,
        row: &libadwaita::SwitchRow,
        key: &'static str,
    ) {
        let (controls, ui) = (self.clone(), ui.clone());
        row.connect_active_notify(move |switch| {
            if controls.suppress.get() {
                return;
            }
            let enabled = switch.is_active();
            if key == "memories" {
                controls.memories_duration.set_sensitive(enabled);
            }
            save(&ui, json!({ key: { "enabled": enabled } }), true);
        });
    }

    fn wire_embedded_videos(&self, ui: &Rc<LibraryWindowUi>) {
        let (controls, ui) = (self.clone(), ui.clone());
        self.embedded_videos.connect_active_notify(move |switch| {
            if controls.suppress.get() {
                return;
            }
            let include = switch.is_active();
            save(
                &ui,
                json!({ "download": { "includeEmbeddedVideos": include } }),
                false,
            );
        });
    }

    fn wire_duration(&self, ui: &Rc<LibraryWindowUi>) {
        let (controls, ui) = (self.clone(), ui.clone());
        self.memories_duration.connect_value_notify(move |spin| {
            if controls.suppress.get() {
                return;
            }
            let duration = spin.value().round().clamp(1.0, 60.0) as u32;
            save(&ui, json!({ "memories": { "duration": duration } }), true);
        });
    }
}

fn switch_row(title: &str, subtitle: &str) -> libadwaita::SwitchRow {
    libadwaita::SwitchRow::builder()
        .title(title)
        .subtitle(subtitle)
        .build()
}

fn save(ui: &Rc<LibraryWindowUi>, patch: serde_json::Value, reload_features: bool) {
    let ui = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        if let Err(err) = ui.ctx.api_client.update_preferences(patch).await {
            let detail = if err.contains("401") || err.contains("403") {
                needs_permission("userPreference.update")
            } else {
                err
            };
            show_error_toast(&ui, &gettext("Couldn't save preferences"), &detail);
            return;
        }
        if reload_features {
            crate::library::features::load(&ui);
        }
    });
}
