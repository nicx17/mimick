//! Server Management → Queues & Jobs: Resources-style hero monitor, grid, and manual jobs.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gettextrs::gettext;
use glib::clone;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::QueueInfo;
use crate::i18n::{fill, gettext_noop};
use crate::library::LibraryWindowUi;

use super::queue_card::{HeroMonitor, QueueCard};
use super::queue_chart::POLL_SECS;
use super::{boxed_list, confirm, error_row, note_row, show_error};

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
    pub(super) ui: Weak<LibraryWindowUi>,
    pub(super) grid: gtk::FlowBox,
    hero: Rc<HeroMonitor>,
    status_list: gtk::ListBox,
    cards: Rc<RefCell<HashMap<String, QueueCard>>>,
    pub(super) slide: Rc<Cell<f64>>,
    slide_anim: Rc<RefCell<Option<libadwaita::TimedAnimation>>>,
    poll_source: Rc<RefCell<Option<glib::SourceId>>>,
    live_toggle: gtk::ToggleButton,
}

pub(super) struct QueuesTab {
    pub(super) root: gtk::ScrolledWindow,
    state: QueuesState,
}

impl Drop for QueuesTab {
    fn drop(&mut self) {
        stop_polling(&self.state);
    }
}

impl QueuesTab {
    pub(super) fn set_active(&self, active: bool) {
        if active {
            reload(&self.state);
            start_polling(&self.state);
        } else {
            stop_polling(&self.state);
        }
    }
}

pub(super) fn build(ui: &Rc<LibraryWindowUi>) -> QueuesTab {
    let (header, live_toggle, refresh) = build_header_controls();
    let status_list = boxed_list();
    status_list.append(&note_row(&gettext("Loading…")));
    let slide = Rc::new(Cell::new(1.0));
    let hero = Rc::new(HeroMonitor::build(&slide));
    let grid = build_queues_grid();
    let queues_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("System Activity"))
        .description(gettext("Live throughput sampled every 2 seconds."))
        .header_suffix(&header)
        .build();
    queues_group.add(&status_list);
    queues_group.add(&hero.root);
    let list_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Queues"))
        .build();
    list_group.add(&grid);
    let manual = build_manual_jobs(ui);
    let root = super::tab_scroller(&[
        queues_group.upcast_ref(),
        list_group.upcast_ref(),
        manual.upcast_ref(),
    ]);
    let state = QueuesState {
        ui: Rc::downgrade(ui),
        grid,
        hero,
        status_list,
        cards: Rc::default(),
        slide,
        slide_anim: Rc::default(),
        poll_source: Rc::default(),
        live_toggle,
    };
    let s_ref = state.clone();
    refresh.connect_clicked(move |_| reload(&s_ref));
    QueuesTab { root, state }
}

fn build_queues_grid() -> gtk::FlowBox {
    gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(1)
        .max_children_per_line(2)
        .column_spacing(12)
        .row_spacing(12)
        .build()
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

fn start_polling(state: &QueuesState) {
    if state.poll_source.borrow().is_some() {
        return;
    }
    let state_poll = state.clone();
    let source = glib::timeout_add_local(Duration::from_secs(POLL_SECS), move || {
        if state_poll.ui.strong_count() == 0 {
            return glib::ControlFlow::Break;
        }
        if state_poll.live_toggle.is_active() {
            reload(&state_poll);
        }
        glib::ControlFlow::Continue
    });
    *state.poll_source.borrow_mut() = Some(source);
}

fn stop_polling(state: &QueuesState) {
    if let Some(id) = state.poll_source.borrow_mut().take() {
        id.remove();
    }
    if let Some(anim) = state.slide_anim.borrow_mut().take() {
        anim.pause();
    }
}

pub(super) fn reload(state: &QueuesState) {
    let Some(ui) = state.ui.upgrade() else {
        return;
    };
    let state = state.clone();
    glib::MainContext::default().spawn_local(async move {
        match ui.ctx.api_client.fetch_queues().await {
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
    state.hero.update(queues);
    {
        let mut cards = state.cards.borrow_mut();
        for queue in queues {
            let card = cards
                .entry(queue.name.clone())
                .or_insert_with(|| QueueCard::build(state, queue));
            card.update(queue);
        }
    }
    trigger_slide_animation(state);
}

fn should_animate_waveforms(state: &QueuesState) -> bool {
    if !state.live_toggle.is_active() {
        return false;
    }
    let motion_enabled = gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations());
    if !motion_enabled {
        return false;
    }
    !state.hero.is_quiet() || state.cards.borrow().values().any(QueueCard::has_activity)
}

fn trigger_slide_animation(state: &QueuesState) {
    if let Some(prev) = state.slide_anim.borrow_mut().take() {
        prev.pause();
    }
    if !should_animate_waveforms(state) {
        state.slide.set(1.0);
        state.hero.canvas.queue_draw();
        for card in state.cards.borrow().values() {
            card.canvas.queue_draw();
        }
        return;
    }
    let (slide, cards, hero) = (state.slide.clone(), state.cards.clone(), state.hero.clone());
    let target = libadwaita::CallbackAnimationTarget::new(move |value| {
        slide.set(value);
        hero.canvas.queue_draw();
        for card in cards.borrow().values() {
            card.canvas.queue_draw();
        }
    });
    let anim = libadwaita::TimedAnimation::builder()
        .widget(&state.grid)
        .value_from(0.0)
        .value_to(1.0)
        .duration((POLL_SECS * 1000) as u32)
        .easing(libadwaita::Easing::Linear)
        .target(&target)
        .build();
    anim.play();
    *state.slide_anim.borrow_mut() = Some(anim);
}

pub(super) fn toggle_pause(state: &QueuesState, name: &str, paused: bool) {
    let Some(ui) = state.ui.upgrade() else {
        return;
    };
    let (state, name) = (state.clone(), name.to_string());
    glib::MainContext::default().spawn_local(async move {
        if let Err(err) = ui.ctx.api_client.set_queue_paused(&name, paused).await {
            show_error(&ui.window, &gettext("Could Not Update Queue"), &err);
        }
        reload(&state);
    });
}

pub(super) fn trigger_start(state: &QueuesState, name: &str, force: bool) {
    let Some(ui) = state.ui.upgrade() else {
        return;
    };
    if force {
        let (s_c, name_c) = (state.clone(), name.to_string());
        confirm(
            &ui.window,
            &fill(gettext("Run all {name} jobs?"), &[("name", name)]),
            &gettext("This re-processes every item in this queue and may take a long time."),
            &gettext("Run"),
            true,
            move || spawn_start_job(&s_c, &name_c, true),
        );
    } else {
        spawn_start_job(state, name, false);
    }
}

fn spawn_start_job(state: &QueuesState, name: &str, force: bool) {
    let Some(ui) = state.ui.upgrade() else {
        return;
    };
    let (state, name) = (state.clone(), name.to_string());
    glib::MainContext::default().spawn_local(async move {
        match ui.ctx.api_client.start_queue_job(&name, force).await {
            Ok(()) => ui
                .toasts
                .add_toast(libadwaita::Toast::new(&gettext("Job queued"))),
            Err(err) => show_error(&ui.window, &gettext("Could Not Start Job"), &err),
        }
        reload(&state);
    });
}

pub(super) fn prompt_empty(state: &QueuesState, name: &str, include_failed: bool) {
    let Some(ui) = state.ui.upgrade() else {
        return;
    };
    let (s_c, name_c) = (state.clone(), name.to_string());
    confirm(
        &ui.window,
        &fill(gettext("Clear queue {name}?"), &[("name", name)]),
        &if include_failed {
            gettext("This removes waiting and failed jobs in this queue.")
        } else {
            gettext("This removes waiting jobs in this queue.")
        },
        &gettext("Clear"),
        true,
        move || {
            let Some(ui) = s_c.ui.upgrade() else {
                return;
            };
            let (state, name) = (s_c.clone(), name_c.clone());
            glib::MainContext::default().spawn_local(async move {
                if let Err(err) = ui.ctx.api_client.empty_queue(&name, include_failed).await {
                    show_error(&ui.window, &gettext("Could Not Clear Queue"), &err);
                }
                reload(&state);
            });
        },
    );
}

fn build_manual_jobs(ui: &Rc<LibraryWindowUi>) -> libadwaita::PreferencesGroup {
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
        run.connect_clicked(clone!(
            #[weak]
            ui,
            move |_| {
                let ui = ui.clone();
                glib::MainContext::default().spawn_local(async move {
                    match ui.ctx.api_client.create_manual_job(id).await {
                        Ok(()) => ui
                            .toasts
                            .add_toast(libadwaita::Toast::new(&gettext("Job queued"))),
                        Err(err) => show_error(&ui.window, &gettext("Could Not Start Job"), &err),
                    }
                });
            }
        ));
        let row = libadwaita::ActionRow::builder()
            .title(gettext(label))
            .use_markup(false)
            .build();
        row.add_suffix(&run);
        group.add(&row);
    }
    group
}
