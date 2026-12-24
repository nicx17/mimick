//! Resources-inspired crisp scrolling grid graphs for Immich queues.

use std::collections::VecDeque;

use gtk::cairo;

pub(super) const MAX_SAMPLES: usize = 40;
pub(super) const POLL_SECS: u64 = 2;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct QueueSample {
    pub(super) active: f64,
    pub(super) waiting: f64,
    pub(super) failed: f64,
}

impl QueueSample {
    pub(super) fn peak(self) -> f64 {
        self.active.max(self.waiting).max(self.failed)
    }
}

/// Rolling sample buffer with smooth scale transitions and scroll tracking.
#[derive(Debug, Clone)]
pub(super) struct QueueHistory {
    pub(super) samples: VecDeque<QueueSample>,
    prev_max: f64,
    target_max: f64,
    pub(super) scroll_ticks: u64,
}

impl Default for QueueHistory {
    fn default() -> Self {
        Self {
            samples: VecDeque::with_capacity(MAX_SAMPLES),
            prev_max: 1.0,
            target_max: 1.0,
            scroll_ticks: 0,
        }
    }
}

impl QueueHistory {
    pub(super) fn push(&mut self, sample: QueueSample) {
        if self.samples.len() >= MAX_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
        self.scroll_ticks = self.scroll_ticks.wrapping_add(1);
        self.prev_max = self.target_max;
        let peak = self
            .samples
            .iter()
            .fold(0.0_f64, |acc, s| acc.max(s.peak()));
        self.target_max = nice_ceiling(peak);
    }

    pub(super) fn is_quiet(&self) -> bool {
        self.samples.iter().all(|s| s.peak() == 0.0)
    }

    pub(super) fn smooth_max(&self, progress: f64) -> f64 {
        let t = progress.clamp(0.0, 1.0);
        (self.prev_max + (self.target_max - self.prev_max) * t).max(1.0)
    }
}

/// Round peak upward to a clean integer axis ceiling (1, 2, 4, 5, 10, 20, 50, ...).
pub(super) fn nice_ceiling(peak: f64) -> f64 {
    if peak <= 1.0 {
        return 1.0;
    }
    if peak <= 2.0 {
        return 2.0;
    }
    let exp = peak.log10().floor();
    let base = 10.0_f64.powf(exp);
    let frac = peak / base;
    let mult = if frac <= 2.0 {
        2.0
    } else if frac <= 4.0 {
        4.0
    } else if frac <= 5.0 {
        5.0
    } else {
        10.0
    };
    (mult * base).max(1.0)
}

/// Convert Immich camelCase queue IDs into readable headings.
pub(super) fn human_queue_name(raw: &str) -> String {
    if raw == "ocr" {
        return "OCR".to_string();
    }
    let mut out = String::with_capacity(raw.len() + 4);
    for (i, ch) in raw.chars().enumerate() {
        if i == 0 {
            for up in ch.to_uppercase() {
                out.push(up);
            }
        } else if ch.is_uppercase() {
            out.push(' ');
            out.push(ch);
        } else {
            out.push(ch);
        }
    }
    out
}

#[derive(Clone, Copy)]
pub(super) struct DrawParams {
    pub(super) slide: f64,
    pub(super) paused: bool,
    pub(super) show_time_labels: bool,
    pub(super) fg: (f64, f64, f64),
}

/// Draw a Resources-style framed oscilloscope graph with scrolling orthogonal grid.
pub(super) fn draw_waveform(
    cr: &cairo::Context,
    width: f64,
    height: f64,
    history: &QueueHistory,
    params: DrawParams,
) {
    if width <= 16.0 || height <= 16.0 {
        return;
    }
    let footer_h = if params.show_time_labels { 16.0 } else { 0.0 };
    let rect = PlotRect {
        x: 0.5,
        y: 0.5,
        w: (width - 1.0).max(1.0),
        h: (height - footer_h - 1.0).max(1.0),
    };
    let step_x = rect.w / (MAX_SAMPLES - 1) as f64;
    let slide_px = (1.0 - params.slide.clamp(0.0, 1.0)) * step_x;

    clip_rounded_rect(cr, rect, 7.0);
    let _ = cr.save();
    cr.clip();
    cr.set_source_rgba(params.fg.0, params.fg.1, params.fg.2, 0.03);
    let _ = cr.paint();

    draw_grid(cr, rect, step_x, history.scroll_ticks, slide_px, params.fg);

    if history.samples.is_empty() || history.is_quiet() {
        draw_baseline(cr, rect, params.paused, params.fg);
    } else {
        let max_val = history.smooth_max(params.slide);
        let shift = if history.samples.len() >= 2 {
            slide_px
        } else {
            0.0
        };
        let specs = [
            SeriesSpec {
                value_of: |s| s.waiting,
                color: (0.90, 0.65, 0.04),
                fill_alpha: 0.13,
                stroke_w: 1.5,
            },
            SeriesSpec {
                value_of: |s| s.failed,
                color: (0.88, 0.11, 0.14),
                fill_alpha: 0.14,
                stroke_w: 1.5,
            },
            SeriesSpec {
                value_of: |s| s.active,
                color: (0.21, 0.52, 0.89),
                fill_alpha: 0.18,
                stroke_w: 2.0,
            },
        ];
        for spec in specs {
            draw_series_layer(cr, &history.samples, rect, max_val, shift, spec);
        }
    }
    let _ = cr.restore();

    draw_border(cr, rect, 7.0, params.fg);
    draw_axis_labels(cr, rect, history, params);
}

#[derive(Clone, Copy)]
struct PlotRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

fn clip_rounded_rect(cr: &cairo::Context, r: PlotRect, radius: f64) {
    let rad = radius.min(r.w * 0.5).min(r.h * 0.5);
    let right = r.x + r.w;
    let bottom = r.y + r.h;
    cr.new_sub_path();
    cr.arc(
        right - rad,
        r.y + rad,
        rad,
        -std::f64::consts::FRAC_PI_2,
        0.0,
    );
    cr.arc(
        right - rad,
        bottom - rad,
        rad,
        0.0,
        std::f64::consts::FRAC_PI_2,
    );
    cr.arc(
        r.x + rad,
        bottom - rad,
        rad,
        std::f64::consts::FRAC_PI_2,
        std::f64::consts::PI,
    );
    cr.arc(
        r.x + rad,
        r.y + rad,
        rad,
        std::f64::consts::PI,
        3.0 * std::f64::consts::FRAC_PI_2,
    );
    cr.close_path();
}

fn draw_border(cr: &cairo::Context, r: PlotRect, radius: f64, fg: (f64, f64, f64)) {
    clip_rounded_rect(cr, r, radius);
    cr.set_source_rgba(fg.0, fg.1, fg.2, 0.16);
    cr.set_line_width(1.0);
    let _ = cr.stroke();
}

fn draw_grid(
    cr: &cairo::Context,
    r: PlotRect,
    step_x: f64,
    ticks: u64,
    slide_px: f64,
    fg: (f64, f64, f64),
) {
    cr.set_source_rgba(fg.0, fg.1, fg.2, 0.08);
    cr.set_line_width(1.0);
    for frac in [0.25, 0.5, 0.75] {
        let y = (r.y + r.h * frac).round() + 0.5;
        cr.move_to(r.x, y);
        cr.line_to(r.x + r.w, y);
    }
    let grid_every = 8_usize;
    let offset = (ticks as usize % grid_every) as f64;
    let mut col = (MAX_SAMPLES as f64) - offset;
    while col >= -8.0 {
        let x = (r.x + col * step_x + slide_px).round() + 0.5;
        if x > r.x && x < r.x + r.w {
            cr.move_to(x, r.y);
            cr.line_to(x, r.y + r.h);
        }
        col -= grid_every as f64;
    }
    let _ = cr.stroke();
}

fn draw_baseline(cr: &cairo::Context, r: PlotRect, paused: bool, fg: (f64, f64, f64)) {
    let y = r.y + r.h - 1.5;
    cr.set_source_rgba(fg.0, fg.1, fg.2, if paused { 0.25 } else { 0.36 });
    cr.set_line_width(1.5);
    if paused {
        cr.set_dash(&[4.0, 5.0], 0.0);
    }
    cr.move_to(r.x, y);
    cr.line_to(r.x + r.w, y);
    let _ = cr.stroke();
    if paused {
        cr.set_dash(&[], 0.0);
    }
}

#[derive(Clone, Copy)]
struct SeriesSpec {
    value_of: fn(&QueueSample) -> f64,
    color: (f64, f64, f64),
    fill_alpha: f64,
    stroke_w: f64,
}

fn draw_series_layer(
    cr: &cairo::Context,
    samples: &VecDeque<QueueSample>,
    rect: PlotRect,
    max_val: f64,
    shift: f64,
    spec: SeriesSpec,
) {
    let pts = series_points(samples, spec.value_of, rect, max_val, shift);
    if pts.len() < 2 {
        return;
    }
    let base_y = rect.y + rect.h - 1.0;
    let has_data = pts.iter().any(|&(_, y)| (base_y - y).abs() > 0.25);
    if !has_data {
        return;
    }
    cr.move_to(pts[0].0, base_y);
    for &(x, y) in &pts {
        cr.line_to(x, y);
    }
    cr.line_to(pts[pts.len() - 1].0, base_y);
    cr.close_path();
    cr.set_source_rgba(spec.color.0, spec.color.1, spec.color.2, spec.fill_alpha);
    let _ = cr.fill();

    cr.move_to(pts[0].0, pts[0].1);
    for &(x, y) in &pts[1..] {
        cr.line_to(x, y);
    }
    cr.set_source_rgba(spec.color.0, spec.color.1, spec.color.2, 0.96);
    cr.set_line_width(spec.stroke_w);
    cr.set_line_join(cairo::LineJoin::Round);
    cr.set_line_cap(cairo::LineCap::Round);
    let _ = cr.stroke();
}

fn series_points(
    samples: &VecDeque<QueueSample>,
    value_of: fn(&QueueSample) -> f64,
    rect: PlotRect,
    max_val: f64,
    slide_px: f64,
) -> Vec<(f64, f64)> {
    let pad_top = 6.0;
    let base_y = rect.y + rect.h - 1.0;
    let plot_h = (base_y - (rect.y + pad_top)).max(1.0);
    let step = rect.w / (MAX_SAMPLES - 1) as f64;
    let start_idx = MAX_SAMPLES.saturating_sub(samples.len());
    samples
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let x = (rect.x + (start_idx + i) as f64 * step + slide_px).min(rect.x + rect.w);
            let frac = (value_of(s) / max_val).clamp(0.0, 1.0);
            (x, base_y - frac * plot_h)
        })
        .collect()
}

fn draw_axis_labels(cr: &cairo::Context, r: PlotRect, history: &QueueHistory, params: DrawParams) {
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
    cr.set_font_size(10.0);
    cr.set_source_rgba(params.fg.0, params.fg.1, params.fg.2, 0.56);

    let peak = if history.is_quiet() {
        "0".to_string()
    } else {
        format!("{}", history.target_max.round() as u64)
    };
    cr.move_to(r.x + 6.0, r.y + 13.0);
    let _ = cr.show_text(&peak);

    if params.show_time_labels {
        let span = (MAX_SAMPLES - 1) as u64 * POLL_SECS;
        let left_label = format!("{span}s");
        cr.move_to(r.x + 2.0, r.y + r.h + 12.5);
        let _ = cr.show_text(&left_label);
        if let Ok(ext) = cr.text_extents("0s") {
            cr.move_to(r.x + r.w - ext.width() - 2.0, r.y + r.h + 12.5);
            let _ = cr.show_text("0s");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_immich_queue_names() {
        assert_eq!(human_queue_name("ocr"), "OCR");
        assert_eq!(
            human_queue_name("thumbnailGeneration"),
            "Thumbnail Generation"
        );
    }

    #[test]
    fn nice_ceiling_rounds_to_clean_steps() {
        assert_eq!(nice_ceiling(0.0), 1.0);
        assert_eq!(nice_ceiling(1.0), 1.0);
        assert_eq!(nice_ceiling(3.0), 4.0);
        assert_eq!(nice_ceiling(7.0), 10.0);
        assert_eq!(nice_ceiling(23.0), 40.0);
    }

    #[test]
    fn history_caps_samples_and_tracks_scroll_ticks() {
        let mut h = QueueHistory::default();
        for i in 0..(MAX_SAMPLES + 5) {
            h.push(QueueSample {
                active: i as f64,
                waiting: 0.0,
                failed: 0.0,
            });
        }
        assert_eq!(h.samples.len(), MAX_SAMPLES);
        assert_eq!(h.scroll_ticks, (MAX_SAMPLES + 5) as u64);
        assert!(h.samples.back().is_some_and(|s| s.active > 0.0));
    }
}
