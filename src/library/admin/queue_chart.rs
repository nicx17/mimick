//! Smooth animated Cairo waveform sparklines for Immich background queues.

use std::collections::VecDeque;

use gtk::cairo;

pub(super) const MAX_SAMPLES: usize = 40;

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

/// Rolling sample buffer with smooth vertical scale transitions.
#[derive(Debug, Clone)]
pub(super) struct QueueHistory {
    pub(super) samples: VecDeque<QueueSample>,
    prev_max: f64,
    target_max: f64,
}

impl Default for QueueHistory {
    fn default() -> Self {
        Self {
            samples: VecDeque::with_capacity(MAX_SAMPLES),
            prev_max: 1.0,
            target_max: 1.0,
        }
    }
}

impl QueueHistory {
    pub(super) fn push(&mut self, sample: QueueSample) {
        if self.samples.len() >= MAX_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
        self.prev_max = self.target_max;
        let peak = self
            .samples
            .iter()
            .fold(0.0_f64, |acc, s| acc.max(s.peak()));
        self.target_max = peak.max(1.0);
    }

    pub(super) fn is_quiet(&self) -> bool {
        self.samples.iter().all(|s| s.peak() == 0.0)
    }

    pub(super) fn has_active(&self) -> bool {
        self.samples.back().is_some_and(|s| s.active > 0.0)
    }

    pub(super) fn smooth_max(&self, progress: f64) -> f64 {
        let t = progress.clamp(0.0, 1.0);
        (self.prev_max + (self.target_max - self.prev_max) * t).max(1.0)
    }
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
    pub(super) pulse: f64,
    pub(super) paused: bool,
    pub(super) fg: (f64, f64, f64),
}

pub(super) fn draw_waveform(
    cr: &cairo::Context,
    width: f64,
    height: f64,
    history: &QueueHistory,
    params: DrawParams,
) {
    if width <= 8.0 || height <= 8.0 {
        return;
    }
    let pad_top = 8.0;
    let pad_bottom = 6.0;
    let plot_h = (height - pad_top - pad_bottom).max(1.0);
    let base_y = pad_top + plot_h;
    draw_guides(cr, width, pad_top, base_y, params.fg);

    if history.samples.is_empty() || history.is_quiet() {
        draw_resting_wave(cr, width, base_y, params);
        return;
    }
    let max_val = history.smooth_max(params.slide);
    let slide = if history.samples.len() >= 2 {
        (1.0 - params.slide.clamp(0.0, 1.0)) * (width / (MAX_SAMPLES - 1) as f64)
    } else {
        0.0
    };
    let waiting = series_points(
        &history.samples,
        |s| s.waiting,
        width,
        base_y,
        plot_h,
        max_val,
        slide,
    );
    let failed = series_points(
        &history.samples,
        |s| s.failed,
        width,
        base_y,
        plot_h,
        max_val,
        slide,
    );
    let active = series_points(
        &history.samples,
        |s| s.active,
        width,
        base_y,
        plot_h,
        max_val,
        slide,
    );

    draw_area_series(cr, &waiting, base_y, (0.96, 0.65, 0.14), 0.24, 1.5);
    draw_area_series(cr, &failed, base_y, (0.88, 0.35, 0.35), 0.24, 1.5);
    draw_area_series(cr, &active, base_y, (0.23, 0.51, 0.96), 0.34, 2.1);

    if let Some(&(lx, ly)) = active.last() {
        draw_live_dot(
            cr,
            lx,
            ly,
            history.has_active(),
            params.pulse,
            (0.23, 0.51, 0.96),
        );
    }
}

fn draw_guides(cr: &cairo::Context, width: f64, pad_top: f64, base_y: f64, fg: (f64, f64, f64)) {
    cr.set_source_rgba(fg.0, fg.1, fg.2, 0.08);
    cr.set_line_width(1.0);
    for y in [pad_top, (pad_top + base_y) * 0.5, base_y] {
        cr.move_to(0.0, y);
        cr.line_to(width, y);
    }
    let _ = cr.stroke();
}

fn draw_resting_wave(cr: &cairo::Context, width: f64, base_y: f64, params: DrawParams) {
    let alpha = if params.paused { 0.22 } else { 0.34 };
    cr.set_source_rgba(params.fg.0, params.fg.1, params.fg.2, alpha);
    cr.set_line_width(1.5);
    if params.paused {
        cr.set_dash(&[4.0, 5.0], 0.0);
        cr.move_to(0.0, base_y - 1.0);
        cr.line_to(width, base_y - 1.0);
        let _ = cr.stroke();
        cr.set_dash(&[], 0.0);
        return;
    }
    let y = base_y - 2.0;
    cr.move_to(0.0, y);
    cr.line_to(width, y);
    let _ = cr.stroke();
}

fn series_points(
    samples: &VecDeque<QueueSample>,
    value_of: fn(&QueueSample) -> f64,
    width: f64,
    base_y: f64,
    plot_h: f64,
    max_val: f64,
    slide_px: f64,
) -> Vec<(f64, f64)> {
    let step = width / (MAX_SAMPLES - 1) as f64;
    let start_idx = MAX_SAMPLES.saturating_sub(samples.len());
    samples
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let x = ((start_idx + i) as f64 * step + slide_px).min(width);
            let frac = (value_of(s) / max_val).clamp(0.0, 1.0);
            let y = base_y - frac * plot_h;
            (x, y)
        })
        .collect()
}

fn trace_smooth_line(cr: &cairo::Context, points: &[(f64, f64)]) {
    let Some(&(x0, y0)) = points.first() else {
        return;
    };
    cr.move_to(x0, y0);
    for pair in points.windows(2) {
        let (ax, ay) = pair[0];
        let (bx, by) = pair[1];
        let mx = (ax + bx) * 0.5;
        cr.curve_to(mx, ay, mx, by, bx, by);
    }
}

fn draw_area_series(
    cr: &cairo::Context,
    points: &[(f64, f64)],
    base_y: f64,
    color: (f64, f64, f64),
    fill_alpha: f64,
    stroke_w: f64,
) {
    if points.len() < 2 {
        return;
    }
    let min_y = points.iter().fold(base_y, |acc, &(_, y)| acc.min(y));
    if (base_y - min_y).abs() < 0.2 {
        return;
    }
    let (first_x, _) = points[0];
    let (last_x, _) = points[points.len() - 1];
    trace_smooth_line(cr, points);
    cr.line_to(last_x, base_y);
    cr.line_to(first_x, base_y);
    cr.close_path();

    let grad = cairo::LinearGradient::new(0.0, min_y, 0.0, base_y);
    grad.add_color_stop_rgba(0.0, color.0, color.1, color.2, fill_alpha);
    grad.add_color_stop_rgba(1.0, color.0, color.1, color.2, 0.01);
    let _ = cr.set_source(&grad);
    let _ = cr.fill();

    trace_smooth_line(cr, points);
    cr.set_source_rgba(color.0, color.1, color.2, 0.92);
    cr.set_line_width(stroke_w);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    let _ = cr.stroke();
}

fn draw_live_dot(
    cr: &cairo::Context,
    x: f64,
    y: f64,
    is_active: bool,
    pulse: f64,
    color: (f64, f64, f64),
) {
    if !is_active {
        return;
    }
    let halo_r = 4.5 + 4.5 * pulse;
    let halo_alpha = 0.36 * (1.0 - 0.7 * pulse);
    cr.set_source_rgba(color.0, color.1, color.2, halo_alpha);
    cr.arc(x, y, halo_r, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();

    cr.set_source_rgba(color.0, color.1, color.2, 1.0);
    cr.arc(x, y, 3.0, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();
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
        assert_eq!(
            human_queue_name("storageTemplateMigration"),
            "Storage Template Migration"
        );
    }

    #[test]
    fn history_caps_samples_and_smooths_scale() {
        let mut h = QueueHistory::default();
        assert!(h.is_quiet());
        for i in 0..(MAX_SAMPLES + 5) {
            h.push(QueueSample {
                active: i as f64,
                waiting: 0.0,
                failed: 0.0,
            });
        }
        assert_eq!(h.samples.len(), MAX_SAMPLES);
        assert!(!h.is_quiet());
        assert!(h.has_active());
        assert!(h.smooth_max(1.0) >= 44.0);
        assert!(h.smooth_max(0.0) >= 43.0);
    }

    #[test]
    fn series_points_align_latest_sample_to_right_edge() {
        let mut samples = VecDeque::new();
        samples.push_back(QueueSample {
            active: 5.0,
            waiting: 0.0,
            failed: 0.0,
        });
        let pts = series_points(&samples, |s| s.active, 200.0, 50.0, 40.0, 10.0, 0.0);
        assert_eq!(pts.len(), 1);
        assert!((pts[0].0 - 200.0).abs() < 0.01);
        assert!((pts[0].1 - 30.0).abs() < 0.01);
    }
}
