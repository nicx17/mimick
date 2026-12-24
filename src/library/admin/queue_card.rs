//! Per-queue waveform card widget, status pill, and metric legend chips.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;

use crate::api_client::QueueInfo;
use crate::i18n::fill;
use crate::library::dialogs::popover_menu;

use super::queue_chart::{DrawParams, QueueHistory, QueueSample, draw_waveform, human_queue_name};
use super::queues::{QueuesState, empty_closure, reload};
use super::show_error;

pub(super) struct QueueCard {
    root: gtk::Box,
    pill: gtk::Label,
    switch: gtk::Switch,
    pub(super) canvas: gtk::DrawingArea,
    active_lbl: gtk::Label,
    waiting_lbl: gtk::Label,
    failed_lbl: gtk::Label,
    delayed_lbl: gtk::Label,
    done_lbl: gtk::Label,
    pub(super) history: Rc<RefCell<QueueHistory>>,
    paused: Rc<Cell<bool>>,
    suppress_switch: Rc<Cell<bool>>,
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
        let suppress_switch = Rc::new(Cell::new(false));
        let pill = gtk::Label::builder()
            .css_classes(["mimick-queue-pill"])
            .valign(gtk::Align::Center)
            .build();
        let switch = build_switch(state, &queue.name, queue.is_paused, &suppress_switch);
        let header = card_header(state, &queue.name, &pill, &switch);
        let canvas = build_canvas(&history, &paused, &state.slide, &state.pulse);
        let (metrics, active_lbl, waiting_lbl, failed_lbl, delayed_lbl, done_lbl) = build_metrics();
        root.append(&header);
        root.append(&canvas);
        root.append(&metrics);
        state.container.append(&root);
        Self {
            root,
            pill,
            switch,
            canvas,
            active_lbl,
            waiting_lbl,
            failed_lbl,
            delayed_lbl,
            done_lbl,
            history,
            paused,
            suppress_switch,
        }
    }

    pub(super) fn update(&self, queue: &QueueInfo) {
        let s = &queue.statistics;
        self.paused.set(queue.is_paused);
        self.history.borrow_mut().push(QueueSample {
            active: s.active.max(0) as f64,
            waiting: s.waiting.max(0) as f64,
            failed: s.failed.max(0) as f64,
        });
        self.suppress_switch.set(true);
        self.switch.set_active(!queue.is_paused);
        self.suppress_switch.set(false);
        update_status_pill(&self.pill, queue);
        self.active_lbl.set_label(&fill(
            gettext("Active {n}"),
            &[("n", &s.active.to_string())],
        ));
        self.waiting_lbl.set_label(&fill(
            gettext("Waiting {n}"),
            &[("n", &s.waiting.to_string())],
        ));
        self.failed_lbl.set_label(&fill(
            gettext("Failed {n}"),
            &[("n", &s.failed.to_string())],
        ));
        self.delayed_lbl.set_label(&fill(
            gettext("Delayed {n}"),
            &[("n", &s.delayed.to_string())],
        ));
        self.done_lbl.set_label(&fill(
            gettext("Done {n}"),
            &[("n", &s.completed.to_string())],
        ));
        self.root
            .set_opacity(if queue.is_paused { 0.78 } else { 1.0 });
        self.canvas.queue_draw();
    }
}

fn card_header(
    state: &QueuesState,
    name: &str,
    pill: &gtk::Label,
    switch: &gtk::Switch,
) -> libadwaita::WrapBox {
    let title = gtk::Label::builder()
        .label(human_queue_name(name))
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["heading"])
        .build();
    let controls = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(6)
        .valign(gtk::Align::Center)
        .build();
    controls.append(pill);
    controls.append(switch);
    controls.append(&queue_menu(state, name));
    let header = libadwaita::WrapBox::builder()
        .child_spacing(8)
        .line_spacing(6)
        .build();
    header.append(&title);
    header.append(&controls);
    header
}

fn build_switch(
    state: &QueuesState,
    name: &str,
    is_paused: bool,
    suppress: &Rc<Cell<bool>>,
) -> gtk::Switch {
    let switch = gtk::Switch::builder()
        .active(!is_paused)
        .tooltip_text(gettext("Run queue"))
        .valign(gtk::Align::Center)
        .build();
    let (state, name, suppress) = (state.clone(), name.to_string(), suppress.clone());
    switch.connect_active_notify(move |btn| {
        if suppress.get() {
            return;
        }
        let paused = !btn.is_active();
        let (state, name) = (state.clone(), name.clone());
        glib::MainContext::default().spawn_local(async move {
            if let Err(err) = state
                .ui
                .ctx
                .api_client
                .set_queue_paused(&name, paused)
                .await
            {
                show_error(&state.dialog, &gettext("Could Not Update Queue"), &err);
            }
            reload(&state);
        });
    });
    switch
}

fn build_canvas(
    history: &Rc<RefCell<QueueHistory>>,
    paused: &Rc<Cell<bool>>,
    slide: &Rc<Cell<f64>>,
    pulse: &Rc<Cell<f64>>,
) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_height(58)
        .hexpand(true)
        .css_classes(["mimick-queue-canvas"])
        .build();
    let (history, paused, slide, pulse) = (
        history.clone(),
        paused.clone(),
        slide.clone(),
        pulse.clone(),
    );
    area.set_draw_func(move |widget, cr, width, height| {
        let color = widget.color();
        let params = DrawParams {
            slide: slide.get(),
            pulse: pulse.get(),
            paused: paused.get(),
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

fn build_metrics() -> (
    libadwaita::WrapBox,
    gtk::Label,
    gtk::Label,
    gtk::Label,
    gtk::Label,
    gtk::Label,
) {
    let wrap = libadwaita::WrapBox::builder()
        .child_spacing(12)
        .line_spacing(4)
        .build();
    let active_lbl = metric_chip(&wrap, "mimick-queue-dot-active");
    let waiting_lbl = metric_chip(&wrap, "mimick-queue-dot-waiting");
    let failed_lbl = metric_chip(&wrap, "mimick-queue-dot-failed");
    let delayed_lbl = metric_chip(&wrap, "mimick-queue-dot-delayed");
    let done_lbl = metric_chip(&wrap, "mimick-queue-dot-done");
    (
        wrap,
        active_lbl,
        waiting_lbl,
        failed_lbl,
        delayed_lbl,
        done_lbl,
    )
}

fn metric_chip(parent: &libadwaita::WrapBox, dot_class: &str) -> gtk::Label {
    let dot = gtk::Box::builder()
        .width_request(7)
        .height_request(7)
        .valign(gtk::Align::Center)
        .css_classes(["mimick-queue-dot", dot_class])
        .build();
    let label = gtk::Label::builder()
        .css_classes(["caption", "numeric", "mimick-queue-metric"])
        .build();
    let chip = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(5)
        .build();
    chip.append(&dot);
    chip.append(&label);
    parent.append(&chip);
    label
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

fn queue_menu(state: &QueuesState, name: &str) -> gtk::MenuButton {
    let btn = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text(gettext("Queue actions"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let empty = empty_closure(state, name, false);
    let failed = empty_closure(state, name, true);
    popover_menu(
        &btn,
        vec![
            (gettext("Empty Waiting Jobs"), Box::new(empty)),
            (gettext("Clear Failed Jobs"), Box::new(failed)),
        ],
    );
    btn
}
