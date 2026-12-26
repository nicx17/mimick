//! Export resized, metadata-stripped copies of photos for sharing (JPEG or WebP).

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::i18n::{fill, plural_n};

use super::LibraryWindowUi;
use super::context_menu::{MenuAsset, decode_asset_texture, show_error_toast};
use super::dialogs::{scrolling_dialog, toast_with_action};
use super::download::{
    begin_download_session, finish_download_item, open_local_with_default_app, track_download_item,
    unique_path,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportFormat {
    Jpeg,
    Webp,
}

impl ExportFormat {
    fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ExportOptions {
    format: ExportFormat,
    max_dimension: Option<u32>,
    quality: u8,
}

const MAX_DIMENSIONS: [Option<u32>; 4] = [Some(1080), Some(1600), Some(2048), None];
const QUALITIES: [u8; 3] = [75, 85, 92];

/// Present the Export for Sharing dialog for one or more image assets.
pub(super) fn present(ui: Rc<LibraryWindowUi>, assets: Vec<MenuAsset>) {
    if assets.is_empty() {
        return;
    }
    let count = assets.len();
    let title = if count == 1 {
        gettext("Export for Sharing")
    } else {
        fill(
            ngettext("Export {n} Photo", "Export {n} Photos", plural_n(count)),
            &[("n", &count.to_string())],
        )
    };
    let (group, format_row, size_row, quality_row) = build_options_group();
    let export_btn = gtk::Button::builder()
        .label(gettext("Export…"))
        .css_classes(["suggested-action"])
        .build();
    let header = libadwaita::HeaderBar::new();
    header.pack_end(&export_btn);
    let content = libadwaita::Clamp::builder()
        .maximum_size(480)
        .margin_top(12)
        .margin_bottom(16)
        .margin_start(12)
        .margin_end(12)
        .child(&group)
        .build();
    let dialog = scrolling_dialog(&title, &header, &content, (400, 340));
    let dialog_ref = dialog.clone();
    let ui_export = ui.clone();
    export_btn.connect_clicked(move |_| {
        let opts = read_options(&format_row, &size_row, &quality_row);
        dialog_ref.close();
        begin_export(ui_export.clone(), assets.clone(), opts);
    });
    dialog.present(Some(&ui.window));
}

fn build_options_group() -> (
    libadwaita::PreferencesGroup,
    libadwaita::ComboRow,
    libadwaita::ComboRow,
    libadwaita::ComboRow,
) {
    let group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Export Options"))
        .description(gettext(
            "GPS location, camera info, and EXIF metadata are stripped automatically.",
        ))
        .build();
    let format_row = combo_row(&gettext("Format"), &["JPEG", "WebP"], 0);
    let size_labels = [
        gettext("1080 px (Messaging)"),
        gettext("1600 px (Web)"),
        gettext("2048 px (High)"),
        gettext("Original resolution"),
    ];
    let size_refs: Vec<&str> = size_labels.iter().map(String::as_str).collect();
    let size_row = combo_row(&gettext("Max Size"), &size_refs, 2);
    let quality_labels = [
        gettext("Compact (75%)"),
        gettext("Balanced (85%)"),
        gettext("High (92%)"),
    ];
    let quality_refs: Vec<&str> = quality_labels.iter().map(String::as_str).collect();
    let quality_row = combo_row(&gettext("Quality"), &quality_refs, 1);
    group.add(&format_row);
    group.add(&size_row);
    group.add(&quality_row);
    (group, format_row, size_row, quality_row)
}

fn combo_row(title: &str, items: &[&str], selected: u32) -> libadwaita::ComboRow {
    libadwaita::ComboRow::builder()
        .title(title)
        .model(&gtk::StringList::new(items))
        .selected(selected)
        .build()
}

fn read_options(
    format_row: &libadwaita::ComboRow,
    size_row: &libadwaita::ComboRow,
    quality_row: &libadwaita::ComboRow,
) -> ExportOptions {
    let format = if format_row.selected() == 1 {
        ExportFormat::Webp
    } else {
        ExportFormat::Jpeg
    };
    let max_dimension = MAX_DIMENSIONS
        .get(size_row.selected() as usize)
        .copied()
        .flatten();
    let quality = QUALITIES
        .get(quality_row.selected() as usize)
        .copied()
        .unwrap_or(85);
    ExportOptions {
        format,
        max_dimension,
        quality,
    }
}

fn begin_export(ui: Rc<LibraryWindowUi>, assets: Vec<MenuAsset>, opts: ExportOptions) {
    glib::MainContext::default().spawn_local(async move {
        if assets.len() == 1 {
            export_single(ui, &assets[0], opts).await;
        } else {
            export_batch(ui, assets, opts).await;
        }
    });
}

async fn export_single(ui: Rc<LibraryWindowUi>, asset: &MenuAsset, opts: ExportOptions) {
    let initial = suggested_filename(&asset.filename, opts.format);
    let Some(path) = pick_save_file(&ui.window, &initial).await else {
        return;
    };
    begin_download_session(&ui.ctx, initial.clone());
    let _progress = track_download_item(&ui.ctx, asset.asset_id.clone(), Some(initial), None);
    let result = export_one_to_path(&ui, asset, &path, opts).await;
    finish_download_item(&ui.ctx, &asset.asset_id);
    match result {
        Ok(()) => {
            let dir = path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| path.clone());
            show_saved_toast(&ui, &gettext("Photo exported"), &dir);
        }
        Err(err) => show_error_toast(&ui, &gettext("Export failed"), &err),
    }
}

async fn export_batch(ui: Rc<LibraryWindowUi>, assets: Vec<MenuAsset>, opts: ExportOptions) {
    let Some(dir) = pick_folder(&ui.window).await else {
        return;
    };
    let label = fill(
        ngettext("{n} photo", "{n} photos", plural_n(assets.len())),
        &[("n", &assets.len().to_string())],
    );
    begin_download_session(&ui.ctx, label);
    let (mut ok, mut failed) = (0_u32, 0_u32);
    for asset in &assets {
        let name = suggested_filename(&asset.filename, opts.format);
        let dest = unique_path(&dir, &name);
        let _p = track_download_item(&ui.ctx, asset.asset_id.clone(), Some(name), None);
        match export_one_to_path(&ui, asset, &dest, opts).await {
            Ok(()) => ok += 1,
            Err(err) => {
                log::warn!("Export failed for {}: {err}", asset.filename);
                failed += 1;
            }
        }
        finish_download_item(&ui.ctx, &asset.asset_id);
    }
    ui.grid.selection.unselect_all();
    ui.select_toggle.set_active(false);
    show_batch_toast(&ui, ok, failed, &dir);
}

fn show_batch_toast(ui: &LibraryWindowUi, ok: u32, failed: u32, dir: &Path) {
    if ok == 0 {
        ui.toasts
            .add_toast(libadwaita::Toast::new(&gettext("Export failed")));
        return;
    }
    let base = fill(
        ngettext("Exported {n} photo", "Exported {n} photos", plural_n(ok)),
        &[("n", &ok.to_string())],
    );
    let msg = if failed > 0 {
        let fail = fill(
            ngettext("{n} failed", "{n} failed", plural_n(failed)),
            &[("n", &failed.to_string())],
        );
        format!("{base} · {fail}")
    } else {
        base
    };
    show_saved_toast(ui, &msg, dir);
}

fn show_saved_toast(ui: &LibraryWindowUi, message: &str, dir: &Path) {
    let dir_str = dir.display().to_string();
    ui.toasts.add_toast(toast_with_action(
        message,
        &gettext("Open Folder"),
        move || open_local_with_default_app(&dir_str),
    ));
}

async fn export_one_to_path(
    ui: &LibraryWindowUi,
    asset: &MenuAsset,
    dest: &Path,
    opts: ExportOptions,
) -> Result<(), String> {
    let (texture, _) = decode_asset_texture(ui, asset).await?;
    let width = u32::try_from(texture.width()).map_err(|_| gettext("Invalid image dimensions"))?;
    let height =
        u32::try_from(texture.height()).map_err(|_| gettext("Invalid image dimensions"))?;
    let mut dl = gdk4::TextureDownloader::new(&texture);
    dl.set_format(gdk4::MemoryFormat::R8g8b8a8);
    dl.set_color_state(&gdk4::ColorState::srgb());
    let (bytes, stride) = dl.download_bytes();
    let raw = bytes.to_vec();
    let encoded = tokio::task::spawn_blocking(move || {
        let packed = rgba_from_strided(&raw, width, height, stride);
        let rgba = image::RgbaImage::from_raw(width, height, packed)
            .ok_or_else(|| gettext("Could not prepare image buffer"))?;
        encode_rgba(rgba, opts)
    })
    .await
    .map_err(|err| err.to_string())??;
    tokio::fs::write(dest, encoded)
        .await
        .map_err(|err| err.to_string())
}

async fn pick_save_file(window: &libadwaita::ApplicationWindow, initial: &str) -> Option<PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Export Photo"))
        .initial_name(initial)
        .build();
    dialog.save(Some(window), gtk::gio::Cancellable::NONE, move |res| {
        let _ = tx.send(res.ok().and_then(|f| f.path()));
    });
    rx.await.ok().flatten()
}

async fn pick_folder(window: &libadwaita::ApplicationWindow) -> Option<PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Choose Export Folder"))
        .build();
    dialog.select_folder(Some(window), gtk::gio::Cancellable::NONE, move |res| {
        let _ = tx.send(res.ok().and_then(|f| f.path()));
    });
    rx.await.ok().flatten()
}

fn scaled_dimensions(width: u32, height: u32, max_dim: Option<u32>) -> (u32, u32) {
    let Some(max_dim) = max_dim else {
        return (width, height);
    };
    let longest = width.max(height);
    if longest <= max_dim || longest == 0 {
        return (width, height);
    }
    let scale = f64::from(max_dim) / f64::from(longest);
    let nw = ((f64::from(width) * scale).round() as u32).max(1);
    let nh = ((f64::from(height) * scale).round() as u32).max(1);
    (nw, nh)
}

fn suggested_filename(original: &str, format: ExportFormat) -> String {
    let safe = crate::sanitize::safe_filename(original).unwrap_or_else(|| "photo".to_string());
    let stem = Path::new(&safe)
        .file_stem()
        .and_then(std::ffi::OsStr::to_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("photo");
    format!("{stem}_shared.{}", format.extension())
}

fn rgba_from_strided(bytes: &[u8], width: u32, height: u32, stride: usize) -> Vec<u8> {
    let row_bytes = width as usize * 4;
    if stride == row_bytes {
        return bytes[..row_bytes * height as usize].to_vec();
    }
    let mut out = Vec::with_capacity(row_bytes * height as usize);
    for y in 0..height as usize {
        let start = y * stride;
        out.extend_from_slice(&bytes[start..start + row_bytes]);
    }
    out
}

fn encode_rgba(rgba: image::RgbaImage, opts: ExportOptions) -> Result<Vec<u8>, String> {
    let (nw, nh) = scaled_dimensions(rgba.width(), rgba.height(), opts.max_dimension);
    let resized = if (nw, nh) != (rgba.width(), rgba.height()) {
        image::imageops::resize(&rgba, nw, nh, image::imageops::FilterType::CatmullRom)
    } else {
        rgba
    };
    match opts.format {
        ExportFormat::Jpeg => {
            let rgb = image::DynamicImage::ImageRgba8(resized).to_rgb8();
            let mut out = Vec::new();
            let mut encoder =
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, opts.quality);
            encoder.encode_image(&rgb).map_err(|err| err.to_string())?;
            Ok(out)
        }
        ExportFormat::Webp => {
            let encoder =
                webp::Encoder::from_rgba(resized.as_raw(), resized.width(), resized.height());
            Ok(encoder.encode(f32::from(opts.quality)).to_vec())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ExportFormat, ExportOptions, encode_rgba, rgba_from_strided, scaled_dimensions,
        suggested_filename,
    };

    #[test]
    fn scaled_dimensions_downscales_without_upscaling() {
        assert_eq!(scaled_dimensions(4000, 3000, Some(2048)), (2048, 1536));
        assert_eq!(scaled_dimensions(1200, 800, Some(2048)), (1200, 800));
        assert_eq!(scaled_dimensions(3000, 4000, Some(1080)), (810, 1080));
        assert_eq!(scaled_dimensions(4000, 3000, None), (4000, 3000));
    }

    #[test]
    fn suggested_filename_uses_shared_suffix_and_format_extension() {
        assert_eq!(
            suggested_filename("IMG_1234.HEIC", ExportFormat::Jpeg),
            "IMG_1234_shared.jpg"
        );
        assert_eq!(
            suggested_filename("DSC001.ARW", ExportFormat::Webp),
            "DSC001_shared.webp"
        );
    }

    #[test]
    fn rgba_from_strided_strips_row_padding() {
        let padded = vec![1, 2, 3, 4, 99, 99, 5, 6, 7, 8, 99, 99];
        assert_eq!(
            rgba_from_strided(&padded, 1, 2, 6),
            vec![1, 2, 3, 4, 5, 6, 7, 8]
        );
    }

    #[test]
    fn encode_rgba_produces_clean_jpeg_and_webp() {
        let img = image::RgbaImage::from_pixel(32, 16, image::Rgba([40, 120, 200, 255]));
        let jpg = encode_rgba(
            img.clone(),
            ExportOptions {
                format: ExportFormat::Jpeg,
                max_dimension: Some(16),
                quality: 85,
            },
        )
        .unwrap();
        assert_eq!(&jpg[..2], &[0xFF, 0xD8]);
        assert!(!jpg.windows(6).any(|w| w == b"Exif\0\0"));

        let webp_bytes = encode_rgba(
            img,
            ExportOptions {
                format: ExportFormat::Webp,
                max_dimension: None,
                quality: 80,
            },
        )
        .unwrap();
        assert_eq!(&webp_bytes[..4], b"RIFF");
        assert_eq!(&webp_bytes[8..12], b"WEBP");
    }
}
