use crate::{
    Dashboard, Preferences,
    instance::Instance,
    lang::{self, t},
    model::Source,
    monitor::Reading,
    popup::{self, Hover},
    scanner::Index,
    settings::{self, Language, Settings, Theme},
    startup,
    tray::{self, Tray},
    update::{self, Release},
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
        on_ui(|app| {
            if let Some(hover) = &app.hover {
                hover.update(&reading);
            }
        });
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

pub fn update_found(release: Option<Release>) {
    let _ = slint::invoke_from_event_loop(move || {
        on_ui(|app| {
            if !app.updating && app.stored().check_updates {
                app.release = release;
                app.show_update(String::new());
            }
        })
    });
}

pub fn update_progress(percent: u8) {
    let _ = slint::invoke_from_event_loop(move || {
        on_ui(|app| {
            if let Some(ui) = &app.window {
                ui.set_update_progress(percent.into());
            }
        })
    });
}

pub fn update_installed(result: Result<(), String>) {
    let _ = slint::invoke_from_event_loop(move || {
        on_ui(|app| match result {
            Ok(()) => {
                app.restart = true;
                app.action("quit");
            }
            Err(e) => {
                app.updating = false;
                app.show_update(e);
            }
        })
    });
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
    hover: Option<Hover>,
    hover_timer: Timer,
    /// A click closes the popup until the pointer leaves the icon.
    dismissed: bool,
    /// A newer version, once found.
    release: Option<Release>,
    updating: bool,
    update_timer: Timer,
    /// Start the new version after leaving the event loop.
    restart: bool,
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
            hover: None,
            hover_timer: Timer::default(),
            dismissed: false,
            release: None,
            updating: false,
            update_timer: Timer::default(),
            restart: false,
        }
    }

    /// An unreadable configuration is reported elsewhere. The look falls back.
    fn stored(&self) -> Settings {
        Settings::load(&self.config).unwrap_or_default()
    }

    /// Saves the theme and the language. The window has already changed when
    /// this runs.
    fn appearance(&mut self) {
        let Some(ui) = &self.window else { return };
        let dark = ui.global::<crate::Theme>().get_dark();
        let english = ui.global::<crate::Lang>().get_english();
        let theme = if dark { Theme::Dark } else { Theme::Light };
        let language = if english { Language::En } else { Language::Es };
        let result = Settings::load(&self.config).and_then(|mut s| {
            s.theme = theme;
            s.language = language;
            s.save(&self.config)
        });
        ui.set_settings_error(result.err().unwrap_or_default().into());
        if english != lang::english() {
            lang::set(language);
            self.refresh();
        }
    }

    fn check_updates(&self) {
        if self.stored().check_updates {
            update::check();
        }
    }

    fn show_update(&self, error: String) {
        if let Some(ui) = &self.window {
            let version = self.release.as_ref().map(|r| r.version.as_str());
            ui.set_new_version(version.unwrap_or_default().into());
            ui.set_updating(self.updating);
            ui.set_update_error(error.into());
        }
    }

    /// Each change in Settings arrives here on its own.
    fn settings(&mut self, prefs: Preferences) -> Result<(), String> {
        let Some(ui) = &self.window else {
            return Ok(());
        };
        let autostarts = prefs.startup;
        let changes = view::changes(prefs, ui.get_prefs().startup)?;
        let original = Settings::load(&self.config)?;
        let mut updated = original.clone();
        let autostart = changes.autostart;
        updated.apply(changes)?;
        if updated == original && autostart.is_none() {
            ui.set_settings_error(Default::default());
            return Ok(());
        }
        updated.save(&self.config)?;
        if let Some(enabled) = autostart
            && let Err(e) = startup::set(enabled)
        {
            original.save(&self.config)?;
            return Err(format!(
                "{}: {e}",
                t(
                    "No se pudo cambiar el inicio con Windows",
                    "Unable to change Windows startup"
                )
            ));
        }
        if let Some(only) = updated.only() {
            // Filters may still point to the provider that was turned off.
            self.query.source = None;
            self.query.session.take_if(|(p, _)| *p != only);
        }
        ui.set_only(updated.only().map_or("", Source::key).into());
        ui.set_prefs(view::preferences(&updated, autostarts));
        ui.set_settings_error(Default::default());
        if !updated.check_updates && !self.updating {
            self.release = None;
            self.show_update(String::new());
        } else if !original.check_updates {
            update::check();
        }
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
            ui.set_error(
                t(
                    "El lector no responde. Reiniciá AI Usage.",
                    "Scanner unavailable. Restart AI Usage.",
                )
                .into(),
            );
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
            let settings = self.stored();
            ui.global::<crate::Theme>()
                .set_dark(settings.theme == Theme::Dark);
            ui.global::<crate::Lang>().set_english(lang::english());
            ui.set_only(settings.only().map_or("", Source::key).into());
            ui.set_version(update::VERSION.into());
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
            self.show_update(String::new());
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
        if let Some(ui) = &self.window
            && !ui.get_settings_pending().is_empty()
        {
            // Closed before the pause that saves the last edit.
            let _ = self.settings(ui.get_settings_draft());
        }
        if let Some(ui) = self.window.take() {
            let _ = ui.hide();
        }
        let _ = self.worker.send(Request::Closed);
    }

    fn close_hover(&mut self) {
        self.hover_timer.stop();
        self.hover = None;
    }

    /// Waits a moment before opening so that crossing the taskbar does not
    /// flash the popup, then keeps checking that the pointer is still there.
    fn watch_hover(&mut self) {
        if self.dismissed || self.hover_timer.running() {
            return;
        }
        self.hover_timer
            .start(TimerMode::Repeated, Duration::from_millis(150), || {
                let tray = TRAY.with_borrow(|tray| {
                    let tray = tray.as_ref()?;
                    let icon = tray.rect().filter(popup::pointer_over)?;
                    Some((icon, tray.reading().clone()))
                });
                on_ui(|app| match tray {
                    None => app.close_hover(),
                    Some((icon, reading)) if app.hover.is_none() => {
                        app.hover = Hover::open(icon, &reading, app.stored().theme)
                            .inspect_err(|e| eprintln!("Popup unavailable: {e}"))
                            .ok();
                    }
                    Some(_) => {}
                });
            });
    }

    fn action(&mut self, action: &str) {
        match action {
            "enter" => {
                self.dismissed = false;
                self.watch_hover();
            }
            "hover" => self.watch_hover(),
            "leave" => self.dismissed = false,
            "dismiss" => {
                self.dismissed = true;
                self.close_hover();
            }
            "show" | "expand" | "compact" | "about" => {
                if let Err(e) = self.show(action == "compact") {
                    tray::notify(&format!(
                        "{}: {e}",
                        t("No se pudo abrir el panel", "Could not open dashboard")
                    ));
                }
                if action == "about"
                    && let Some(ui) = &self.window
                {
                    ui.set_about_open(true);
                }
            }
            "close" => self.close(),
            "refresh" => self.refresh(),
            "appearance" => self.appearance(),
            "update" => {
                if !self.updating
                    && let Some(release) = self.release.clone()
                {
                    self.updating = true;
                    self.show_update(String::new());
                    update::install(release);
                }
            }
            "clear-session" => self.filter(|q| q.session = None),
            "quit" => {
                self.close_hover();
                self.close();
                let _ = slint::quit_event_loop();
            }
            "startup" => {
                if let Err(e) = startup::set(!startup::enabled()) {
                    tray::notify(&format!(
                        "{}: {e}",
                        t(
                            "No se pudo cambiar el inicio con Windows",
                            "Could not change Windows startup"
                        )
                    ));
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

/// Returns whether an update is waiting to be started.
pub fn run(config: PathBuf, index: Index, mode: &str) -> Result<bool, Box<dyn std::error::Error>> {
    let (hidden, compact) = (mode == "--tray", mode == "--compact");
    let mut instance = Instance::acquire(hidden || mode == update::RESTARTED, compact)?;
    if mode == update::RESTARTED {
        // The previous version is still closing.
        for _ in 0..50 {
            if instance.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
            instance = Instance::acquire(true, false)?;
        }
    }
    let Some(instance) = instance else {
        return Ok(false);
    };
    if let Err(error) = crate::startup::register_notifications() {
        eprintln!("Notifications unavailable: {error}");
    }
    let welcome = startup::prepare(&config).unwrap_or_else(|error| {
        eprintln!("Windows startup unavailable: {error}");
        false
    });
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(popup::window_attributes)
        .select()?;
    TRAY.set(Some(Tray::install(
        &Settings::load(&config).unwrap_or_default(),
    )?));
    let app = App::new(config.clone(), worker::start(config, index));
    update::clean();
    app.check_updates();
    app.update_timer.start(
        TimerMode::Repeated,
        Duration::from_secs(6 * 60 * 60),
        || on_ui(|app| app.check_updates()),
    );
    APP.set(Some(app));
    instance.listen();
    if welcome {
        tray::notify(t(
            "Se va a iniciar con Windows. Podés cambiarlo en Ajustes.",
            "It will start with Windows. You can change this in Settings.",
        ));
    }
    if !hidden {
        post(if compact { "compact" } else { "show" });
    }
    slint::run_event_loop_until_quit()?;
    let restart = APP.take().is_some_and(|app| app.restart);
    TRAY.set(None);
    Ok(restart)
}

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod tests;
