use gettextrs::gettext;
use std::sync::Arc;

use gstreamer as gst;
use gstreamer::prelude::GstBinExt;
use gstreamer_play as gst_play;
use gtk::prelude::*;
use parking_lot::Mutex;

/// True when GStreamer has an HLS demuxer plugin installed (`hlsdemux2` or `hlsdemux`).
pub(in crate::library) fn hls_supported() -> bool {
    gst::ElementFactory::find("hlsdemux2").is_some()
        || gst::ElementFactory::find("hlsdemux").is_some()
}

pub(super) fn build_play(
    volume: f64,
    muted: bool,
    headers: Arc<Mutex<Vec<(String, String)>>>,
) -> Result<(gst_play::Play, gtk::gdk::Paintable), String> {
    let (sink, paintable) = video_sink()?;
    let play = gst_play::Play::new(None::<gst_play::PlayVideoRenderer>);
    let mut config = play.config();
    config.set_position_update_interval(250);
    config.set_seek_accurate(true);
    play.set_config(config).map_err(|e| e.to_string())?;
    let pipeline = play.pipeline();
    pipeline.set_property("video-sink", &sink);
    if let Ok(tempo) = gst::ElementFactory::make("scaletempo").build() {
        pipeline.set_property("audio-filter", &tempo);
    }
    connect_headers(&pipeline, headers);
    play.set_volume(volume);
    play.set_mute(muted);
    Ok((play, paintable))
}

pub(super) fn frame_duration(numer: i32, denom: i32) -> Option<gst::ClockTime> {
    if numer <= 0 || denom <= 0 {
        return None;
    }
    Some(gst::ClockTime::from_nseconds(
        1_000_000_000 * denom as u64 / numer as u64,
    ))
}

fn video_sink() -> Result<(gst::Element, gtk::gdk::Paintable), String> {
    let gtk_sink = gst::ElementFactory::make("gtk4paintablesink")
        .build()
        .map_err(|_| {
            gettext("The GStreamer GTK 4 video sink (gst-plugin-gtk4) is not installed.")
        })?;
    let paintable = gtk_sink.property::<gtk::gdk::Paintable>("paintable");
    if !paintable.has_property("gl-context")
        || paintable
            .property::<Option<gtk::gdk::GLContext>>("gl-context")
            .is_none()
    {
        return Ok((gtk_sink, paintable));
    }
    let gl_sink = gst::ElementFactory::make("glsinkbin")
        .property("sink", &gtk_sink)
        .build()
        .map_err(|e| e.to_string())?;
    Ok((gl_sink, paintable))
}

fn apply_extra_headers(element: &gst::Element, headers_store: &Mutex<Vec<(String, String)>>) {
    if !element.has_property("extra-headers") {
        return;
    }
    let pairs = headers_store.lock().clone();
    if pairs.is_empty() {
        return;
    }
    let mut builder = gst::Structure::builder("extra-headers");
    for (name, val) in pairs {
        builder = builder.field(&name, val);
    }
    element.set_property("extra-headers", builder.build());
}

fn connect_headers(pipeline: &gst::Element, headers_store: Arc<Mutex<Vec<(String, String)>>>) {
    let source_headers = headers_store.clone();
    pipeline.connect("source-setup", false, move |args| {
        if let Ok(source) = args[1].get::<gst::Element>() {
            apply_extra_headers(&source, &source_headers);
        }
        None
    });
    if let Some(bin) = pipeline.downcast_ref::<gst::Bin>() {
        bin.connect_deep_element_added(move |_, _, element| {
            apply_extra_headers(element, &headers_store);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_duration_handles_ntsc_and_unknown_rates() {
        assert_eq!(
            frame_duration(30, 1),
            Some(gst::ClockTime::from_nseconds(33_333_333))
        );
        assert_eq!(
            frame_duration(30000, 1001),
            Some(gst::ClockTime::from_nseconds(33_366_666))
        );
        assert_eq!(frame_duration(0, 1), None);
    }
}
