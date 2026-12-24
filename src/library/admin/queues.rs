//! Server Management → Queues & Jobs: live animated waveform cards and manual jobs.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::QueueInfo;
use crate::i18n::{fill, gettext_noop};
use crate::library::LibraryWindowUi;

use super::queue_card::QueueCard;
use super::{boxed_list, confirm, error_row, note_row, show_error};

const POLL_SECS: u64 = 2;

const MANUAL_JOBS: [(&str, &str); 8] = [
    ("backup-database", gettext_noop("Backup Database")),
    ("memory-create", gettext_noop("Create Memories")),
    ("person-cleanup", gettext_noop("Clean Up People")),
    ("tag-cleanup", gettext_noop("Clean Up Tags")),
    ("user-cleanup", gettext_noop("Clean Up Users")),
    (
        "integrity-missing-files",
        gettext_noop("Check Missing Files"),
    ),
    (
        "integrity-untracked-files",
        gettext_noop("Check Untracked Files"),
    ),
    (
        "integrity-checksum-mismatch",
        gettext_noop("Check Checksums"),
    ),
];

#[derive(Clone)]
pub(super) struct QueuesState {
    pub(super) ui: Rc<LibraryWindowUi>,
    pub(super) dialog: libadwaita::PreferencesDialog,
    pub(super) container: gtk::Box,
    status_list: gtk::ListBox,
    cards: Rc<RefCell<HashMap<String, QueueCard>>>,
    pub(super) slide: Rc<Cell<f64>>,
    pub(super) pulse: Rc<Cell<f64>>,
    slide_anim: Rc<RefCell<Option<libadwaita::TimedAnimation>>>,
    pulse_anim: Rc<RefCell<Option<libadwaita::TimedAnimation>>>,
    poll_source: Rc<RefCell<Option<glib::SourceId>>>,
    live_toggle: gtk::ToggleButton,
}

pub(super) fn page(
    ui: &Rc<LibraryWindowUi>,
    dialog: &libadwaita::PreferencesDialog,
) -> libadwaita::PreferencesPage {
    let page = libadwaita::PreferencesPage::builder()
        .title(gettext("Queues"))
        .icon_name("view-refresh-symbolic")
        .build();
    let (header, live_toggle, refresh) = build_header_controls();
    let status_list = boxed_list();
    status_list.append(&note_row(&gettext("Loading…")));
    let container = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .build();
    let queues_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Background Queues"))
        .description(gettext("Live throughput sampled every 2 seconds."))
        .header_suffix(&header)
        .build();
    queues_group.add(&status_list);
    queues_group.add(&container);
    page.add(&queues_group);
    page.add(&build_manual_jobs(ui, dialog));
    let state = QueuesState {
        ui: ui.clone(),
        dialog: dialog.clone(),
        container,
        status_list,
        cards: Rc::default(),
        slide: Rc::new(Cell::new(1.0)),
        pulse: Rc::new(Cell::new(0.0)),
        slide_anim: Rc::default(),
        pulse_anim: Rc::default(),
        poll_source: Rc::default(),
        live_toggle,
    };
    wire_controls(&state, &refresh);
    reload(&state);
    start_polling(&state);
    page
}

fn build_header_controls() -> (gtk::Box, gtk::ToggleButton, gtk::Button) {
    let live = gtk::ToggleButton::builder()
        .label(gettext("Live"))
        .active(true)
        .tooltip_text(gettext("Auto-refresh queue waveforms"))
        .valign(gtk::Align::Center)
        .css_classes(["flat", "mimick-live-toggle"])
        .build();
    let refresh = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text(gettext("Refresh queues"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let header = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(4)
        .build();
    header.append(&live);
    header.append(&refresh);
    (header, live, refresh)
}

fn wire_controls(state: &QueuesState, refresh: &gtk::Button) {
    let s_ref = state.clone();
    refresh.connect_clicked(move |_| reload(&s_ref));
    let s_closed = state.clone();
    state.dialog.connect_closed(move |_| {
        if let Some(id) = s_closed.poll_source.borrow_mut().take() {
            id.remove();
        }
        if let Some(anim) = s_closed.slide_anim.borrow_mut().take() {
            anim.pause();
        }
        if let Some(anim) = s_closed.pulse_anim.borrow_mut().take() {
            anim.pause();
        }
        s_closed.cards.borrow_mut().clear();
    });
}

fn start_polling(state: &QueuesState) {
    let weak = Rc::new(state.clone());
    let source = glib::timeout_add_local(Duration::from_secs(POLL_SECS), move || {
        if weak.live_toggle.is_active() {
            reload(&weak);
        }
        glib::ControlFlow::Continue
    });
    *state.poll_source.borrow_mut() = Some(source);
}

pub(super) fn reload(state: &QueuesState) {
    let state = state.clone();
    glib::MainContext::default().spawn_local(async move {
        match state.ui.ctx.api_client.fetch_queues().await {
            Ok(queues) => apply_queues(&state, &queues),
            Err(err) => {
                state.status_list.remove_all();
                state.status_list.set_visible(true);
                state.status_list.append(&error_row(&err, "queue.read"));
            }
        }
    });
}

fn apply_queues(state: &QueuesState, queues: &[QueueInfo]) {
    state.status_list.remove_all();
    if queues.is_empty() {
        state.status_list.set_visible(true);
        state
            .status_list
            .append(&note_row(&gettext("No queues returned.")));
        return;
    }
    state.status_list.set_visible(false);
    let mut any_active = false;
    {
        let mut cards = state.cards.borrow_mut();
        for queue in queues {
            if queue.statistics.active > 0 {
                any_active = true;
            }
            let card = cards
                .entry(queue.name.clone())
                .or_insert_with(|| QueueCard::build(state, queue));
            card.update(queue);
        }
    }
    trigger_slide_animation(state);
    sync_pulse_animation(state, any_active);
}

fn trigger_slide_animation(state: &QueuesState) {
    if let Some(prev) = state.slide_anim.borrow_mut().take() {
        prev.pause();
    }
    let (slide, cards) = (state.slide.clone(), state.cards.clone());
    let target = libadwaita::CallbackAnimationTarget::new(move |value| {
        slide.set(value);
        for card in cards.borrow().values() {
            card.canvas.queue_draw();
        }
    });
    let anim = libadwaita::TimedAnimation::builder()
        .widget(&state.container)
        .value_from(0.0)
        .value_to(1.0)
        .duration(850)
        .easing(libadwaita::Easing::EaseOutCubic)
        .target(&target)
        .build();
    anim.play();
    *state.slide_anim.borrow_mut() = Some(anim);
}

fn sync_pulse_animation(state: &QueuesState, any_active: bool) {
    if !any_active {
        if let Some(anim) = state.pulse_anim.borrow_mut().take() {
            anim.pause();
        }
        state.pulse.set(0.0);
        return;
    }
    if state.pulse_anim.borrow().is_some() {
        return;
    }
    let (pulse, cards, slide_anim) = (
        state.pulse.clone(),
        state.cards.clone(),
        state.slide_anim.clone(),
    );
    let target = libadwaita::CallbackAnimationTarget::new(move |value| {
        pulse.set(value);
        let sliding = slide_anim
            .borrow()
            .as_ref()
            .is_some_and(|a| a.state() == libadwaita::AnimationState::Playing);
        if sliding {
            return;
        }
        for card in cards.borrow().values() {
            if card.history.borrow().has_active() {
                card.canvas.queue_draw();
            }
        }
    });
    let anim = libadwaita::TimedAnimation::builder()
        .widget(&state.container)
        .value_from(0.0)
        .value_to(1.0)
        .duration(1400)
        .easing(libadwaita::Easing::EaseInOutSine)
        .repeat_count(0)
        .alternate(true)
        .target(&target)
        .build();
    anim.play();
    *state.pulse_anim.borrow_mut() = Some(anim);
}

pub(super) fn empty_closure(
    state: &QueuesState,
    name: &str,
    include_failed: bool,
) -> impl Fn() + 'static {
    let (state, name) = (state.clone(), name.to_string());
    move || {
        let (s_c, name_c) = (state.clone(), name.clone());
        confirm(
            &state.dialog,
            &fill(gettext("Clear queue {name}?"), &[("name", &name)]),
            &if include_failed {
                gettext("This removes waiting and failed jobs in this queue.")
            } else {
                gettext("This removes waiting jobs in this queue.")
            },
            &gettext("Clear"),
            true,
            move || {
                let (state, name) = (s_c.clone(), name_c.clone());
                glib::MainContext::default().spawn_local(async move {
                    if let Err(err) = state
                        .ui
                        .ctx
                        .api_client
                        .empty_queue(&name, include_failed)
                        .await
                    {
                        show_error(&state.dialog, &gettext("Could Not Clear Queue"), &err);
                    }
                    reload(&state);
                });
            },
        );
    }
}

fn build_manual_jobs(
    ui: &Rc<LibraryWindowUi>,
    dialog: &libadwaita::PreferencesDialog,
) -> libadwaita::PreferencesGroup {
    let group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Manual Jobs"))
        .description(gettext(
            "Trigger maintenance and integrity jobs immediately.",
        ))
        .build();
    for (id, label) in MANUAL_JOBS {
        let run = gtk::Button::builder()
            .label(gettext("Run"))
            .valign(gtk::Align::Center)
            .build();
        let (ui_j, dlg_j) = (ui.clone(), dialog.clone());
        run.connect_clicked(move |_| {
            let (ui, dlg) = (ui_j.clone(), dlg_j.clone());
            glib::MainContext::default().spawn_local(async move {
                match ui.ctx.api_client.create_manual_job(id).await {
                    Ok(()) => ui
                        .toasts
                        .add_toast(libadwaita::Toast::new(&gettext("Job queued"))),
                    Err(err) => show_error(&dlg, &gettext("Could Not Start Job"), &err),
                }
            });
        });
        let row = libadwaita::ActionRow::builder()
            .title(gettext(label))
            .use_markup(false)
            .build();
        row.add_suffix(&run);
        group.add(&row);
    }
    group
}
