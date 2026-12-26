//! In-process WebP and PNG decoders avoiding `glycin-image-rs` IPC memory overhead.

use super::{color, fit_pixbuf, fitted_size, pixbuf_texture};

/// Decode WebP bytes in-process with libwebp, optional scaling, and ICC colour.
pub(in crate::library) fn decode_webp_bytes(
    bytes: &[u8],
    max_edge: Option<u32>,
) -> Option<gdk4::Texture> {
    let image = webp::Decoder::new(bytes).decode()?;
    let layout = webp_layout(&image)?;
    let icc = color::icc_profile(bytes);
    let raw = image.to_vec();
    Some(finish_raw_texture(raw, layout, icc.as_deref(), max_edge))
}

/// Decode PNG bytes in-process via `image`, avoiding `glycin-image-rs` IPC overhead.
pub(in crate::library) fn decode_png_bytes(
    bytes: &[u8],
    max_edge: Option<u32>,
) -> Option<gdk4::Texture> {
    let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let icc = color::icc_profile(bytes);
    let has_alpha = decoded.color().has_alpha();
    let (pixels, format, bpp) = if has_alpha {
        (
            decoded.to_rgba8().into_raw(),
            gdk4::MemoryFormat::R8g8b8a8,
            4,
        )
    } else {
        (decoded.to_rgb8().into_raw(), gdk4::MemoryFormat::R8g8b8, 3)
    };
    let layout = color::Layout {
        width: i32::try_from(decoded.width()).ok()?,
        height: i32::try_from(decoded.height()).ok()?,
        stride: usize::try_from(decoded.width()).ok()?.checked_mul(bpp)?,
        format,
    };
    Some(finish_raw_texture(pixels, layout, icc.as_deref(), max_edge))
}

fn finish_raw_texture(
    pixels: Vec<u8>,
    layout: color::Layout,
    icc: Option<&[u8]>,
    max_edge: Option<u32>,
) -> gdk4::Texture {
    let oversized =
        max_edge.is_some_and(|edge| fitted_size(layout.width, layout.height, edge).is_some());
    if !oversized {
        return color::texture(glib::Bytes::from_owned(pixels), &layout, icc);
    }
    let has_alpha = layout.format == gdk4::MemoryFormat::R8g8b8a8;
    let pixbuf = gtk::gdk_pixbuf::Pixbuf::from_mut_slice(
        pixels,
        gtk::gdk_pixbuf::Colorspace::Rgb,
        has_alpha,
        8,
        layout.width,
        layout.height,
        layout.stride as i32,
    );
    let fitted = fit_pixbuf(pixbuf, max_edge.unwrap_or(u32::MAX));
    pixbuf_texture(&fitted, icc).unwrap_or_else(|| {
        let fallback_layout = color::pixbuf_layout(&fitted);
        color::texture(fitted.read_pixel_bytes(), &fallback_layout, icc)
    })
}

fn webp_layout(image: &webp::WebPImage) -> Option<color::Layout> {
    let (format, bpp) = if image.is_alpha() {
        (gdk4::MemoryFormat::R8g8b8a8, 4)
    } else {
        (gdk4::MemoryFormat::R8g8b8, 3)
    };
    Some(color::Layout {
        width: i32::try_from(image.width()).ok()?,
        height: i32::try_from(image.height()).ok()?,
        stride: usize::try_from(image.width()).ok()?.checked_mul(bpp)?,
        format,
    })
}
