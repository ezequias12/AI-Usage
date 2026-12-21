use crate::{
    Dashboard, Preferences,
    instance::Instance,
    model::Source,
    monitor::Reading,
    scanner::Index,
    settings::{self, Settings},
    startup,
    tray::{self, Tray},
    view,
    worker::{self, Query, Request, Response},
};
use chrono::Local;
use slint::{
    ComponentHandle, LogicalSize, PhysicalPosition, PhysicalSize, Timer, TimerMode,
    winit_030::{WinitWindowAccessor, winit::window::ResizeDirection},
};
use std::{cell::RefCell, path::PathBuf, sync::mpsc::Sender, time::Duration};

thread_local! {
    // All window and tray handles belong to the event-loop thread.
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn on_ui(f: impl FnOnce(&mut App)) {
    APP.with_borrow_mut(|app| {
        if let Some(app) = app {
            f(app);
        }
    });
}

pub fn post(action: &str) {
    let action = action.to_owned();
    let _ = slint::invoke_from_event_loop(move || on_ui(|app| app.action(&action)));
}

pub fn update_tray(reading: Reading) {
    let _ = slint::invoke_from_event_loop(move || {
        TRAY.with_borrow_mut(|slot| {
            if let Some(tray) = slot
                && let Err(e) = tray.update(reading)
            {
                eprintln!("Tray update failed: {e}");
            }
        })
    });
}

pub fn deliver(ticket: u64, result: Result<Response, String>) {
    let _ = slint::invoke_from_event_loop(move || on_ui(|app| app.render(ticket, result)));
}

struct App {
    config: PathBuf,
    worker: Sender<Request>,
    timer: Timer,
    window: Option<Dashboard>,
    full_size: Option<(PhysicalSize, PhysicalPosition, bool)>,
    query: Query,
    ticket: u64,
    reveal: bool,
    interval: u64,
}

impl App {
    fn new(config: PathBuf, worker: Sender<Request>) -> Self {
        Self {
            interval: settings::refresh_seconds(&config),
            worker,
            config,
            timer: Timer::default(),
            window: None,
            full_size: None,
            query: Query::default(),
            ticket: 0,
            reveal: false,
        }
    }

    fn settings(&mut self, prefs: Preferences) -> Result<(), String> {
        let Some(ui) = &self.window else {
            return Ok(());
        };
        let changes = view::changes(prefs, ui.get_prefs().startup)?;
        let original = Settings::load(&self.config)?;
        let mut updated = original.clone();
        let autostart = changes.autostart;
        updated.apply(changes)?;
        updated.save(&self.config)?;
        if let Some(enabled) = autostart
            && let Err(e) = startup::set(enabled)
        {
            original.save(&self.config)?;
            return Err(format!("Unable to change Windows startup: {e}"));
        }
        ui.set_settings_open(false);
        self.refresh();
        Ok(())
    }

    fn refresh(&mut self) {
        let _ = self.worker.send(Request::RefreshTray);
        self.load();
    }

    fn load(&mut self) {
        let Some(ui) = &self.window else { return };
        self.ticket += 1;
        let query = if ui.get_compact() {
            Query::default()
        } else {
            self.query.clone()
        };
        ui.set_busy(true);
        ui.set_source(query.source.map_or("all", Source::key).into());
        ui.set_range(query.days as i32);
        if self
            .worker
            .send(Request::Report(self.ticket, query))
            .is_err()
        {
            ui.set_busy(false);
            ui.set_error("Scanner unavailable. Restart AI Usage.".into());
        }
    }

    fn render(&mut self, ticket: u64, result: Result<Response, String>) {
        let Some(ui) = &self.window else { return };
        if ticket != self.ticket {
            return;
        }
        ui.set_busy(false);
        match result {
            Err(e) => ui.set_error(e.into()),
            Ok(data) => {
                ui.set_error(Default::default());
                if !ui.get_compact() && data.detail.is_none() {
                    self.query.session = None;
                }
                view::render(
                    ui,
                    &data.report,
                    data.detail
                        .as_ref()
                        .map(|(name, detail)| (name.as_str(), detail)),
                );
                let selection = if !ui.get_compact()
                    && let Some((source, id)) = &self.query.session
                {
                    format!("{}/{id}", source.label())
                } else {
                    String::new()
                };
                ui.set_selection(selection.into());
                if self.reveal && data.detail.is_some() {
                    ui.invoke_show_session();
                }
                self.reveal = false;
            }
        }
    }

    fn filter(&mut self, change: impl FnOnce(&mut Query)) {
        let mut next = self.query.clone();
        change(&mut next);
        if self.query != next {
            if let Some(ui) = &self.window {
                ui.set_selection(Default::default());
            }
            self.query = next;
            self.reveal = self.query.session.is_some();
            self.load();
        }
    }

    fn schedule(&self) {
        self.timer.stop();
        if self.interval > 0 && self.window.is_some() {
            self.timer.start(
                TimerMode::Repeated,
                Duration::from_secs(self.interval),
                || {
                    on_ui(|app| {
                        if app
                            .window
                            .as_ref()
                            .is_some_and(|ui| !ui.get_busy() && !ui.window().is_minimized())
                        {
                            app.load();
                        }
                    })
                },
            );
        }
    }

    fn show(&mut self, compact: bool) -> Result<(), slint::PlatformError> {
        if self.window.is_none() {
            let ui = Dashboard::new()?;
            connect(&ui);
            ui.set_interval(self.interval as i32);
            ui.show()?;
            ui.window().with_winit_window(|win| {
                if let Some(monitor) = win.current_monitor() {
                    let size = monitor.size();
                    let scale = win.scale_factor() as f32;
                    let width = 1280_f32.min(size.width as f32 / scale * 0.94);
                    let height = 880_f32.min(size.height as f32 / scale * 0.9);
                    ui.window().set_size(LogicalSize::new(width, height));
                    let origin = monitor.position();
                    ui.window().set_position(PhysicalPosition::new(
                        origin.x + (size.width as i32 - (width * scale) as i32) / 2,
                        origin.y + (size.height as i32 - (height * scale) as i32) / 2,
                    ));
                }
            });
            self.window = Some(ui);
            self.schedule();
        }
        let ui = self.window.as_ref().unwrap();
        let win = ui.window();
        win.set_minimized(false);
        if ui.get_compact() != compact {
            if compact {
                let was_max = win.is_maximized();
                if was_max {
                    win.set_maximized(false);
                }
                let size = win.size();
                let pos = win.position();
                self.full_size = Some((size, pos, was_max));
                let scale = win.scale_factor();
                let w = (400. * scale) as i32;
                let h = (540. * scale) as i32;
                win.set_size(LogicalSize::new(400., 540.));
                win.set_position(PhysicalPosition::new(
                    pos.x + (size.width as i32 - w) / 2,
                    pos.y + (size.height as i32 - h) / 2,
                ));
            } else if let Some((size, pos, was_max)) = self.full_size.take() {
                win.set_maximized(false);
                win.set_position(pos);
                win.set_size(size);
                if was_max {
                    win.set_maximized(true);
                }
            }
            ui.set_report(Default::default());
            ui.set_selection(Default::default());
            ui.set_compact(compact);
            ui.invoke_reset_scroll();
        }
        win.with_winit_window(|win| win.focus_window());
        self.load();
        Ok(())
    }

    fn close(&mut self) {
        self.timer.stop();
        self.ticket += 1;
        self.full_size = None;
        self.query = Query::default();
        self.reveal = false;
        if let Some(ui) = self.window.take() {
            let _ = ui.hide();
        }
        let _ = self.worker.send(Request::Closed);
    }

    fn action(&mut self, action: &str) {
        match action {
            "show" | "expand" | "compact" | "about" => {
                if let Err(e) = self.show(action == "compact") {
                    tray::notify(&format!("Could not open dashboard: {e}"));
                }
                if action == "about"
                    && let Some(ui) = &self.window
                {
                    ui.set_about_open(true);
                }
            }
            "close" => self.close(),
            "refresh" => self.refresh(),
            "clear-session" => self.filter(|q| q.session = None),
            "quit" => {
                self.close();
                let _ = slint::quit_event_loop();
            }
            "startup" => {
                if let Err(e) = startup::set(!startup::enabled()) {
                    tray::notify(&format!("Could not change Windows startup: {e}"));
                }
                let _ = self.worker.send(Request::RefreshTray);
            }
            _ => {
                if let Some(ui) = &self.window {
                    let window = ui.window();
                    match action {
                        "minimize" => window.set_minimized(true),
                        "maximize" => window.set_maximized(!window.is_maximized()),
                        "settings" => match Settings::load(&self.config) {
                            Ok(settings) => {
                                ui.set_prefs(view::preferences(&settings, startup::enabled()));
                                ui.set_settings_error(Default::default());
                                ui.set_settings_open(true);
                            }
                            Err(e) => ui.set_error(e.into()),
                        },
                        _ => {}
                    }
                }
            }
        }
    }
}

fn source(name: &str) -> Option<Source> {
    match name {
        "Antigravity" | "antigravity" => Some(Source::Antigravity),
        "Claude" | "claude" => Some(Source::Claude),
        _ => None,
    }
}

fn connect(ui: &Dashboard) {
    ui.global::<crate::Plots>().on_curve(view::curve);
    ui.window().on_close_requested(|| {
        post("close");
        slint::CloseRequestResponse::KeepWindowShown
    });
    let weak = ui.as_weak();
    ui.on_action(move |action| {
        if action == "drag" {
            if let Some(ui) = weak.upgrade() {
                ui.window().with_winit_window(|w| {
                    let _ = w.drag_window();
                });
            }
        } else {
            post(&action);
        }
    });
    let weak = ui.as_weak();
    ui.on_resize(move |dir| {
        let direction = match dir.as_str() {
            "w" => ResizeDirection::West,
            "e" => ResizeDirection::East,
            "n" => ResizeDirection::North,
            "s" => ResizeDirection::South,
            "nw" => ResizeDirection::NorthWest,
            "ne" => ResizeDirection::NorthEast,
            "sw" => ResizeDirection::SouthWest,
            "se" => ResizeDirection::SouthEast,
            _ => return,
        };
        if let Some(ui) = weak.upgrade() {
            ui.window().with_winit_window(|w| {
                let _ = w.drag_resize_window(direction);
            });
        }
    });
    ui.on_choose_source(|s| {
        on_ui(|app| {
            app.filter(|q| {
                let new = source(&s);
                if new != q.source {
                    q.source = new;
                    q.session = None;
                }
            })
        })
    });
    ui.on_choose_date(|date| {
        on_ui(|app| {
            app.filter(|q| {
                let new = date
                    .parse()
                    .ok()
                    .filter(|d| *d != Local::now().date_naive());
                if q.date != new {
                    q.date = new;
                    q.session = None;
                }
            })
        })
    });
    ui.on_choose_range(|days| {
        on_ui(|app| {
            app.filter(|q| {
                q.days = days as u32;
                if q.date
                    .is_some_and(|d| (Local::now().date_naive() - d).num_days() >= days as i64)
                {
                    q.date = None;
                    q.session = None;
                }
            })
        })
    });
    ui.on_session(|name, id| {
        on_ui(|app| {
            if let Some(p) = source(&name)
                && !id.is_empty()
            {
                app.filter(|q| q.session = Some((p, id.to_string())));
            }
        })
    });
    ui.on_save(|prefs| {
        on_ui(|app| {
            if let Err(error) = app.settings(prefs)
                && let Some(ui) = &app.window
            {
                ui.set_settings_error(error.into());
            }
        })
    });
    ui.on_auto(|seconds| {
        on_ui(|app| {
            if let Some(ui) = &app.window
                && matches!(seconds, 0 | 5 | 15 | 30)
            {
                match settings::set_refresh_seconds(&app.config, seconds as u64) {
                    Ok(()) => {
                        app.interval = seconds as u64;
                        ui.set_interval(seconds);
                        app.schedule();
                    }
                    Err(e) => ui.set_error(e.into()),
                }
            }
        })
    });
}

pub fn run(
    config: PathBuf,
    index: Index,
    hidden: bool,
    compact: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let Some(instance) = Instance::acquire(hidden, compact)? else {
        return Ok(());
    };
    if let Err(error) = crate::startup::register_notifications() {
        eprintln!("Notifications unavailable: {error}");
    }
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select()?;
    TRAY.set(Some(Tray::install()?));
    APP.set(Some(App::new(config.clone(), worker::start(config, index))));
    instance.listen();
    if !hidden {
        post(if compact { "compact" } else { "show" });
    }
    slint::run_event_loop_until_quit()?;
    APP.set(None);
    TRAY.set(None);
    Ok(())
}

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod tests;
