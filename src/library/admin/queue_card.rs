//! Resources-style queue cards and aggregate hero monitor panel.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;

use crate::api_client::QueueInfo;
use crate::i18n::fill;

use super::queue_chart::{DrawParams, QueueHistory, QueueSample, draw_waveform, human_queue_name};
use super::queues::{QueuesState, prompt_empty, toggle_pause, trigger_start};

/// Full-width aggregate activity panel above the per-queue grid.
pub(super) struct HeroMonitor {
    pub(super) root: gtk::Box,
    pub(super) canvas: gtk::DrawingArea,
    active_val: gtk::Label,
    waiting_val: gtk::Label,
    failed_val: gtk::Label,
    delayed_val: gtk::Label,
    history: Rc<RefCell<QueueHistory>>,
}

impl HeroMonitor {
    pub(super) fn build(slide: &Rc<Cell<f64>>) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(10)
            .css_classes(["card", "mimick-queue-card", "mimick-queue-hero"])
            .build();
        let (kpis, active_val, waiting_val, failed_val, delayed_val) = build_hero_kpis();
        let history = Rc::new(RefCell::new(QueueHistory::default()));
        let paused = Rc::new(Cell::new(false));
        let canvas = build_canvas(&history, &paused, slide, 128, true);
        root.append(&kpis);
        root.append(&canvas);
        Self {
            root,
            canvas,
            active_val,
            waiting_val,
            failed_val,
            delayed_val,
            history,
        }
    }

    pub(super) fn is_quiet(&self) -> bool {
        self.history.borrow().is_quiet()
    }

    pub(super) fn update(&self, queues: &[QueueInfo]) {
        let mut active = 0_i64;
        let mut waiting = 0_i64;
        let mut failed = 0_i64;
        let mut delayed = 0_i64;
        for q in queues {
            active += q.statistics.active.max(0);
            waiting += q.statistics.waiting.max(0);
            failed += q.statistics.failed.max(0);
            delayed += q.statistics.delayed.max(0);
        }
        self.history.borrow_mut().push(QueueSample {
            active: active as f64,
            waiting: waiting as f64,
            failed: failed as f64,
        });
        self.active_val.set_label(&active.to_string());
        self.waiting_val.set_label(&waiting.to_string());
        self.failed_val.set_label(&failed.to_string());
        self.delayed_val.set_label(&delayed.to_string());
        self.canvas.queue_draw();
    }
}

fn build_hero_kpis() -> (
    libadwaita::WrapBox,
    gtk::Label,
    gtk::Label,
    gtk::Label,
    gtk::Label,
) {
    let wrap = libadwaita::WrapBox::builder()
        .child_spacing(18)
        .line_spacing(8)
        .build();
    let active = kpi_stat(&wrap, &gettext("Active"), "mimick-queue-dot-active");
    let waiting = kpi_stat(&wrap, &gettext("Waiting"), "mimick-queue-dot-waiting");
    let failed = kpi_stat(&wrap, &gettext("Failed"), "mimick-queue-dot-failed");
    let delayed = kpi_stat(&wrap, &gettext("Delayed"), "mimick-queue-dot-delayed");
    (wrap, active, waiting, failed, delayed)
}

fn kpi_stat(parent: &libadwaita::WrapBox, label_text: &str, dot_class: &str) -> gtk::Label {
    let dot = gtk::Box::builder()
        .width_request(8)
        .height_request(8)
        .valign(gtk::Align::Center)
        .css_classes(["mimick-queue-dot", dot_class])
        .build();
    let name = gtk::Label::builder()
        .label(label_text)
        .css_classes(["caption", "dim-label"])
        .build();
    let top = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(6)
        .build();
    top.append(&dot);
    top.append(&name);
    let value = gtk::Label::builder()
        .label("0")
        .xalign(0.0)
        .css_classes(["title-2", "numeric"])
        .build();
    let col = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .build();
    col.append(&top);
    col.append(&value);
    parent.append(&col);
    value
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StartMode {
    MissingAndAll,
    StartOnly,
    None,
}

fn start_mode_for(name: &str) -> StartMode {
    match name {
        "thumbnailGeneration"
        | "metadataExtraction"
        | "videoConversion"
        | "faceDetection"
        | "facialRecognition"
        | "smartSearch"
        | "duplicateDetection"
        | "sidecar"
        | "ocr" => StartMode::MissingAndAll,
        "storageTemplateMigration" | "migration" => StartMode::StartOnly,
        _ => StartMode::None,
    }
}

pub(super) struct QueueCard {
    root: gtk::Box,
    pill: gtk::Label,
    pause_btn: gtk::Button,
    empty_btn: gtk::Button,
    failed_btn: gtk::Button,
    pub(super) canvas: gtk::DrawingArea,
    metrics_lbl: gtk::Label,
    history: Rc<RefCell<QueueHistory>>,
    paused: Rc<Cell<bool>>,
}

impl QueueCard {
    pub(super) fn build(state: &QueuesState, queue: &QueueInfo) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .css_classes(["card", "mimick-queue-card"])
            .build();
        let history = Rc::new(RefCell::new(QueueHistory::default()));
        let paused = Rc::new(Cell::new(queue.is_paused));
        let pill = gtk::Label::builder()
            .css_classes(["mimick-queue-pill"])
            .valign(gtk::Align::Center)
            .build();
        let header = card_header(&queue.name, &pill);
        let canvas = build_canvas(&history, &paused, &state.slide, 76, false);
        let metrics_lbl = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["caption", "numeric", "dim-label"])
            .build();
        let (actions, pause_btn, empty_btn, failed_btn) =
            build_actions(state, &queue.name, &paused);
        root.append(&header);
        root.append(&canvas);
        root.append(&metrics_lbl);
        root.append(&actions);
        state.grid.insert(&root, -1);
        Self {
            root,
            pill,
            pause_btn,
            empty_btn,
            failed_btn,
            canvas,
            metrics_lbl,
            history,
            paused,
        }
    }

    pub(super) fn has_activity(&self) -> bool {
        !self.history.borrow().is_quiet()
    }

    pub(super) fn update(&self, queue: &QueueInfo) {
        let s = &queue.statistics;
        self.paused.set(queue.is_paused);
        self.history.borrow_mut().push(QueueSample {
            active: s.active.max(0) as f64,
            waiting: s.waiting.max(0) as f64,
            failed: s.failed.max(0) as f64,
        });
        update_status_pill(&self.pill, queue);
        update_action_buttons(&self.pause_btn, &self.empty_btn, &self.failed_btn, queue);
        self.metrics_lbl.set_label(&fill(
            gettext("Active {active} · Waiting {waiting} · Failed {failed} · Delayed {delayed}"),
            &[
                ("active", &s.active.to_string()),
                ("waiting", &s.waiting.to_string()),
                ("failed", &s.failed.to_string()),
                ("delayed", &s.delayed.to_string()),
            ],
        ));
        self.root
            .set_opacity(if queue.is_paused { 0.78 } else { 1.0 });
        self.canvas.queue_draw();
    }
}

fn card_header(name: &str, pill: &gtk::Label) -> gtk::Box {
    let title = gtk::Label::builder()
        .label(human_queue_name(name))
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["heading"])
        .build();
    let header = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .build();
    header.append(&title);
    header.append(pill);
    header
}

fn build_actions(
    state: &QueuesState,
    name: &str,
    paused: &Rc<Cell<bool>>,
) -> (libadwaita::WrapBox, gtk::Button, gtk::Button, gtk::Button) {
    let actions = libadwaita::WrapBox::builder()
        .child_spacing(6)
        .line_spacing(6)
        .css_classes(["mimick-queue-actions"])
        .build();

    let pause_btn = action_button(&gettext("Pause"), &gettext("Pause or resume queue"));
    let (s_p, name_p, paused_p) = (state.clone(), name.to_string(), paused.clone());
    pause_btn.connect_clicked(move |_| toggle_pause(&s_p, &name_p, !paused_p.get()));
    actions.append(&pause_btn);
    append_start_buttons(&actions, state, name);

    let empty_btn = action_button(&gettext("Empty"), &gettext("Remove waiting jobs"));
    let (s_e, name_e) = (state.clone(), name.to_string());
    empty_btn.connect_clicked(move |_| prompt_empty(&s_e, &name_e, false));
    actions.append(&empty_btn);

    let failed_btn = action_button(
        &gettext("Clear Failed"),
        &gettext("Remove waiting and failed jobs"),
    );
    let (s_f, name_f) = (state.clone(), name.to_string());
    failed_btn.connect_clicked(move |_| prompt_empty(&s_f, &name_f, true));
    actions.append(&failed_btn);

    (actions, pause_btn, empty_btn, failed_btn)
}

fn append_start_buttons(actions: &libadwaita::WrapBox, state: &QueuesState, name: &str) {
    match start_mode_for(name) {
        StartMode::MissingAndAll => {
            let missing = action_button(&gettext("Missing"), &gettext("Queue unprocessed items"));
            let (s_m, name_m) = (state.clone(), name.to_string());
            missing.connect_clicked(move |_| trigger_start(&s_m, &name_m, false));
            let all = action_button(
                &gettext("All"),
                &gettext("Re-process all items in this queue"),
            );
            let (s_a, name_a) = (state.clone(), name.to_string());
            all.connect_clicked(move |_| trigger_start(&s_a, &name_a, true));
            actions.append(&missing);
            actions.append(&all);
        }
        StartMode::StartOnly => {
            let start = action_button(&gettext("Start"), &gettext("Start this job queue"));
            let (s_s, name_s) = (state.clone(), name.to_string());
            start.connect_clicked(move |_| trigger_start(&s_s, &name_s, false));
            actions.append(&start);
        }
        StartMode::None => {}
    }
}

fn action_button(label: &str, tooltip: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .tooltip_text(tooltip)
        .css_classes(["mimick-queue-btn"])
        .build()
}

fn update_action_buttons(
    pause_btn: &gtk::Button,
    empty_btn: &gtk::Button,
    failed_btn: &gtk::Button,
    queue: &QueueInfo,
) {
    pause_btn.set_label(&if queue.is_paused {
        gettext("Resume")
    } else {
        gettext("Pause")
    });
    let s = &queue.statistics;
    let queued = s.waiting.max(0) + s.delayed.max(0) + s.paused.max(0);
    if queued > 0 {
        empty_btn.set_label(&fill(
            gettext("Empty ({count})"),
            &[("count", &queued.to_string())],
        ));
        empty_btn.set_sensitive(true);
    } else {
        empty_btn.set_label(&gettext("Empty"));
        empty_btn.set_sensitive(false);
    }
    let failed = s.failed.max(0);
    if failed > 0 {
        failed_btn.set_label(&fill(
            gettext("Clear Failed ({count})"),
            &[("count", &failed.to_string())],
        ));
        failed_btn.add_css_class("destructive-action");
        failed_btn.set_sensitive(true);
    } else {
        failed_btn.set_label(&gettext("Clear Failed"));
        failed_btn.remove_css_class("destructive-action");
        failed_btn.set_sensitive(false);
    }
}

fn build_canvas(
    history: &Rc<RefCell<QueueHistory>>,
    paused: &Rc<Cell<bool>>,
    slide: &Rc<Cell<f64>>,
    height: i32,
    show_time_labels: bool,
) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_height(height)
        .hexpand(true)
        .build();
    let (history, paused, slide) = (history.clone(), paused.clone(), slide.clone());
    area.set_draw_func(move |widget, cr, width, height| {
        let color = widget.color();
        let params = DrawParams {
            slide: slide.get(),
            paused: paused.get(),
            show_time_labels,
            fg: (
                color.red() as f64,
                color.green() as f64,
                color.blue() as f64,
            ),
        };
        draw_waveform(cr, width as f64, height as f64, &history.borrow(), params);
    });
    area
}

fn update_status_pill(pill: &gtk::Label, queue: &QueueInfo) {
    for cls in [
        "is-paused",
        "is-active",
        "is-failed",
        "is-waiting",
        "is-idle",
    ] {
        pill.remove_css_class(cls);
    }
    let s = &queue.statistics;
    let (label, class) = if queue.is_paused {
        (gettext("Paused"), "is-paused")
    } else if s.active > 0 {
        (gettext("Active"), "is-active")
    } else if s.failed > 0 {
        (gettext("Failed"), "is-failed")
    } else if s.waiting > 0 {
        (gettext("Waiting"), "is-waiting")
    } else {
        (gettext("Idle"), "is-idle")
    };
    pill.set_label(&label);
    pill.add_css_class(class);
}
