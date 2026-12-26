//! Saved searches (smart collections) pinned in the library sidebar.

use std::rc::Rc;

use gettextrs::gettext;
use glib::clone;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::MetadataSearchFilters;
use crate::config::SavedSearch;
use crate::i18n::{fill, plural_n};

use super::dialogs::{TextPrompt, prompt_text};
use super::search_panel::active_filter_count;
use super::search_wiring::build_search_source;
use super::{LibraryWindowUi, navigation, search_view};

/// Populate the sidebar's Saved Searches section and wire the Save button.
pub(super) fn connect(ui: &Rc<LibraryWindowUi>) {
    refresh(ui);
    ui.search_view.save_button.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| prompt_save_current(&ui)
    ));
}

/// Rebuild the sidebar list from `config.data.saved_searches`.
pub(super) fn refresh(ui: &Rc<LibraryWindowUi>) {
    let list = &ui.sidebar.saved_searches_list;
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let saved = ui.ctx.config.read().data.saved_searches.clone();
    ui.sidebar
        .saved_searches_expander
        .set_visible(!saved.is_empty());
    for entry in saved {
        list.append(&saved_row(ui, entry));
    }
}

fn saved_row(ui: &Rc<LibraryWindowUi>, entry: SavedSearch) -> libadwaita::ActionRow {
    let row = libadwaita::ActionRow::builder()
        .title(&entry.name)
        .subtitle(summary_line(&entry))
        .use_markup(false)
        .title_lines(1)
        .subtitle_lines(1)
        .activatable(true)
        .build();
    row.add_prefix(&gtk::Image::from_icon_name("user-bookmarks-symbolic"));
    row.add_suffix(&row_actions_button(ui, &entry));
    let ui_run = Rc::downgrade(ui);
    row.connect_activated(move |_| {
        if let Some(ui) = ui_run.upgrade() {
            run_saved(&ui, &entry);
        }
    });
    row
}

fn row_actions_button(ui: &Rc<LibraryWindowUi>, entry: &SavedSearch) -> gtk::MenuButton {
    let button = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text(gettext("Saved search options"))
        .valign(gtk::Align::Center)
        .css_classes(["flat", "circular"])
        .build();
    let (ui_r, id_r, name_r) = (Rc::downgrade(ui), entry.id.clone(), entry.name.clone());
    let (ui_d, id_d) = (Rc::downgrade(ui), entry.id.clone());
    super::dialogs::popover_menu(
        &button,
        vec![
            (
                gettext("Rename…"),
                Box::new(move || {
                    if let Some(ui) = ui_r.upgrade() {
                        prompt_rename(&ui, id_r.clone(), &name_r);
                    }
                }),
            ),
            (
                gettext("Remove"),
                Box::new(move || {
                    if let Some(ui) = ui_d.upgrade() {
                        delete_saved(&ui, &id_d);
                    }
                }),
            ),
        ],
    );
    button
}

fn prompt_save_current(ui: &Rc<LibraryWindowUi>) {
    let query = ui.search_view.search_entry.text().trim().to_string();
    let filters = search_view::collect_filters(&ui.search_view);
    let mode = search_view::selected_mode(&ui.search_view);
    if query.is_empty() && filters == MetadataSearchFilters::default() {
        ui.toasts.add_toast(libadwaita::Toast::new(&gettext(
            "Enter a query or pick a filter to save",
        )));
        return;
    }
    let suggested = default_name(mode, &query, &filters);
    let ui_save = ui.clone();
    prompt_text(
        ui,
        TextPrompt {
            heading: &gettext("Save Search"),
            body: &gettext("Pin this search to the sidebar for quick access."),
            initial: &suggested,
            placeholder: &gettext("Collection name"),
            accept: &gettext("Save"),
        },
        move |name| save_entry(&ui_save, name, mode, query.clone(), filters.clone()),
    );
}

fn save_entry(
    ui: &Rc<LibraryWindowUi>,
    raw_name: String,
    mode: u32,
    query: String,
    filters: MetadataSearchFilters,
) {
    let name = raw_name.trim().to_string();
    if name.is_empty() {
        return;
    }
    {
        let mut config = ui.ctx.config.write();
        let id = next_saved_id(&config.data.saved_searches);
        config.data.saved_searches.push(SavedSearch {
            id,
            name: name.clone(),
            mode,
            query,
            filters,
        });
        let _ = config.save();
    }
    refresh(ui);
    let msg = fill(gettext("Saved \"{name}\""), &[("name", &name)]);
    ui.toasts.add_toast(libadwaita::Toast::new(&msg));
}

fn prompt_rename(ui: &Rc<LibraryWindowUi>, id: String, current: &str) {
    let ui_save = ui.clone();
    prompt_text(
        ui,
        TextPrompt {
            heading: &gettext("Rename Saved Search"),
            body: &gettext("Choose a new name for this saved search."),
            initial: current,
            placeholder: &gettext("Collection name"),
            accept: &gettext("Rename"),
        },
        move |name| {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return;
            }
            {
                let mut config = ui_save.ctx.config.write();
                if let Some(item) = config.data.saved_searches.iter_mut().find(|s| s.id == id) {
                    item.name = trimmed.to_string();
                    let _ = config.save();
                }
            }
            refresh(&ui_save);
        },
    );
}

fn delete_saved(ui: &Rc<LibraryWindowUi>, id: &str) {
    {
        let mut config = ui.ctx.config.write();
        config.data.saved_searches.retain(|s| s.id != id);
        let _ = config.save();
    }
    refresh(ui);
    ui.toasts
        .add_toast(libadwaita::Toast::new(&gettext("Saved search removed")));
}

fn run_saved(ui: &Rc<LibraryWindowUi>, entry: &SavedSearch) {
    search_view::select_mode(&ui.search_view, entry.mode);
    ui.search_view.search_entry.set_text(&entry.query);
    search_view::apply_filters(&ui.search_view, &entry.filters);
    let has_filters = entry.filters != MetadataSearchFilters::default();
    if let Some(source) =
        build_search_source(entry.mode, &entry.query, has_filters, entry.filters.clone())
    {
        navigation::navigate_source(ui, source);
        if ui.split.is_collapsed() {
            ui.split.set_show_sidebar(false);
        }
    }
}

fn mode_name(mode: u32) -> String {
    match mode {
        1 => gettext("Filename"),
        2 => gettext("OCR"),
        _ => gettext("Smart"),
    }
}

fn default_name(mode: u32, query: &str, filters: &MetadataSearchFilters) -> String {
    if !query.is_empty() {
        return query.to_string();
    }
    if let Some(city) = filters.city.as_deref() {
        return city.to_string();
    }
    if let Some(country) = filters.country.as_deref() {
        return country.to_string();
    }
    if filters.is_favorite == Some(true) {
        return gettext("Favorite Search");
    }
    format!("{} {}", mode_name(mode), gettext("Search"))
}

fn summary_line(entry: &SavedSearch) -> String {
    let count = active_filter_count(&entry.filters);
    let mut parts = Vec::new();
    if !entry.query.is_empty() {
        parts.push(format!("{} · {}", mode_name(entry.mode), entry.query));
    }
    if count > 0 {
        let label = gettextrs::ngettext("{n} filter", "{n} filters", plural_n(count));
        parts.push(fill(label, &[("n", &count.to_string())]));
    }
    if parts.is_empty() {
        mode_name(entry.mode)
    } else {
        parts.join(" · ")
    }
}

fn next_saved_id(existing: &[SavedSearch]) -> String {
    let mut n = existing.len() + 1;
    loop {
        let candidate = format!("saved-{n}");
        if !existing.iter().any(|s| s.id == candidate) {
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::{default_name, next_saved_id, summary_line};
    use crate::api_client::MetadataSearchFilters;
    use crate::config::SavedSearch;

    fn sample(id: &str, query: &str, city: Option<&str>) -> SavedSearch {
        SavedSearch {
            id: id.into(),
            name: "Trip".into(),
            mode: 0,
            query: query.into(),
            filters: MetadataSearchFilters {
                city: city.map(str::to_string),
                ..Default::default()
            },
        }
    }

    #[test]
    fn default_name_prefers_query_then_location() {
        let f = MetadataSearchFilters {
            city: Some("Kyoto".into()),
            ..Default::default()
        };
        assert_eq!(default_name(0, "sunset", &f), "sunset");
        assert_eq!(default_name(0, "", &f), "Kyoto");
    }

    #[test]
    fn next_saved_id_avoids_collisions() {
        let existing = vec![sample("saved-1", "a", None), sample("saved-2", "b", None)];
        assert_eq!(next_saved_id(&existing), "saved-3");
        let gapped = vec![sample("saved-2", "b", None)];
        assert_eq!(next_saved_id(&gapped), "saved-3");
    }

    #[test]
    fn summary_line_combines_query_and_filter_count() {
        let s = sample("s1", "beach", Some("Goa"));
        let summary = summary_line(&s);
        assert!(summary.contains("beach"));
        assert!(summary.contains("1"));
    }
}
