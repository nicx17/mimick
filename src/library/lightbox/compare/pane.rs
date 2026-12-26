//! One side of the 2-up Compare overlay: caption bar, favorite toggle, and zoomable picture.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;

use crate::api_client::ThumbnailSize;
use crate::library::asset_object::AssetObject;
use crate::library::favorites::{FavoriteHooks, heart_icon, heart_tooltip, toggle_favorite};
use crate::library::lightbox::apply_lightbox_zoom;
use crate::library::{LOCAL_ID_PREFIX, LibraryWindowUi, load_texture_oriented};

/// One pane (Anchor or Candidate) in 2-up Compare mode.
pub(super) struct ComparePane {
    pub(super) root: gtk::Box,
    pub(super) scrolled: gtk::ScrolledWindow,
    pub(super) picture: gtk::Picture,
    pub(super) focus_btn: gtk::Button,
    filename: gtk::Label,
    favorite_btn: gtk::Button,
    item: RefCell<Option<AssetObject>>,
    load_gen: Cell<u64>,
}

impl ComparePane {
    pub(super) fn new(role_label: &str) -> Rc<Self> {
        let (header, filename, favorite_btn, focus_btn) = build_pane_header(role_label);
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Contain)
            .hexpand(true)
            .vexpand(true)
            .build();
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .kinetic_scrolling(false)
            .hexpand(true)
            .vexpand(true)
            .child(&picture)
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["mimick-compare-pane"])
            .build();
        root.append(&header);
        root.append(&scrolled);
        Rc::new(Self {
            root,
            scrolled,
            picture,
            focus_btn,
            filename,
            favorite_btn,
            item: RefCell::new(None),
            load_gen: Cell::new(0),
        })
    }

    pub(super) fn connect_favorite(self: &Rc<Self>, ui: &Rc<LibraryWindowUi>) {
        let pane = Rc::downgrade(self);
        let ui = Rc::downgrade(ui);
        self.favorite_btn.connect_clicked(move |_| {
            if let (Some(pane), Some(ui)) = (pane.upgrade(), ui.upgrade()) {
                pane.toggle_favorite(&ui);
            }
        });
    }

    pub(super) fn toggle_favorite(self: &Rc<Self>, ui: &Rc<LibraryWindowUi>) {
        let Some(item) = self.item.borrow().clone() else {
            return;
        };
        let pane = Rc::downgrade(self);
        let hooks = FavoriteHooks {
            on_change: Rc::new(move |fav| {
                if let Some(pane) = pane.upgrade() {
                    pane.show_heart(fav);
                }
            }),
            on_removed: Rc::new(|| {}),
        };
        toggle_favorite(ui, &item, hooks);
    }

    pub(super) fn load(self: &Rc<Self>, ui: &Rc<LibraryWindowUi>, item: AssetObject, zoom: f64) {
        let generation = self.load_gen.get().wrapping_add(1);
        self.load_gen.set(generation);
        let name: String = item.property("filename");
        let id = item.id();
        let local_path: String = item.property("local-path");
        let edited = item.is_edited();
        let on_server = !id.starts_with(LOCAL_ID_PREFIX);
        self.filename.set_label(&name);
        self.favorite_btn.set_visible(on_server);
        self.show_heart(item.is_favorite());
        *self.item.borrow_mut() = Some(item);

        let placeholder = ui
            .ctx
            .thumbnail_cache
            .get_cached_preview(&id, edited)
            .or_else(|| {
                ui.ctx
                    .thumbnail_cache
                    .peek_cached(&id, ThumbnailSize::Thumbnail)
            });
        if let Some(cached) = placeholder {
            self.picture.set_paintable(Some(&cached));
            apply_lightbox_zoom(&self.picture, &self.scrolled, zoom);
        } else {
            self.picture.set_paintable(None::<&gtk::gdk::Paintable>);
        }

        let pane = self.clone();
        let ui = ui.clone();
        glib::MainContext::default().spawn_local(async move {
            let texture = fetch_compare_texture(&ui, &id, &local_path, edited).await;
            if pane.load_gen.get() != generation {
                return;
            }
            if let Some(tex) = texture {
                pane.picture.set_paintable(Some(&tex));
                apply_lightbox_zoom(&pane.picture, &pane.scrolled, zoom);
            }
        });
    }

    pub(super) fn apply_zoom(&self, zoom: f64) {
        apply_lightbox_zoom(&self.picture, &self.scrolled, zoom);
    }

    pub(super) fn clear(&self) {
        self.load_gen.set(self.load_gen.get().wrapping_add(1));
        *self.item.borrow_mut() = None;
        self.picture.set_paintable(None::<&gtk::gdk::Paintable>);
        self.picture.set_size_request(-1, -1);
    }

    fn show_heart(&self, favorite: bool) {
        self.favorite_btn.set_icon_name(heart_icon(favorite));
        self.favorite_btn
            .set_tooltip_text(Some(&heart_tooltip(favorite)));
    }
}

fn build_pane_header(role_label: &str) -> (gtk::Box, gtk::Label, gtk::Button, gtk::Button) {
    let badge = gtk::Label::builder()
        .label(role_label)
        .css_classes(["mimick-compare-badge", "caption-heading"])
        .build();
    let filename = gtk::Label::builder()
        .hexpand(true)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .css_classes(["caption"])
        .build();
    let favorite_btn = gtk::Button::builder()
        .icon_name(heart_icon(false))
        .tooltip_text(heart_tooltip(false))
        .css_classes(["flat", "circular"])
        .build();
    let focus_btn = gtk::Button::builder()
        .icon_name("go-jump-symbolic")
        .tooltip_text(gettext("Open this photo in viewer"))
        .css_classes(["flat", "circular"])
        .build();
    let header = gtk::Box::builder()
        .spacing(6)
        .margin_top(4)
        .margin_bottom(4)
        .margin_start(8)
        .margin_end(4)
        .css_classes(["mimick-compare-caption"])
        .build();
    header.append(&badge);
    header.append(&filename);
    header.append(&favorite_btn);
    header.append(&focus_btn);
    (header, filename, favorite_btn, focus_btn)
}

async fn fetch_compare_texture(
    ui: &LibraryWindowUi,
    asset_id: &str,
    local_path: &str,
    edited: bool,
) -> Option<gdk4::Texture> {
    if !local_path.is_empty() && !edited {
        return load_texture_oriented(Path::new(local_path)).await;
    }
    if asset_id.starts_with(LOCAL_ID_PREFIX) {
        return None;
    }
    ui.ctx
        .thumbnail_cache
        .load_preview(asset_id, edited)
        .await
        .ok()
}
