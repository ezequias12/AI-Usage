use crate::{
    desktop, icon,
    lang::{self, t},
    model::{Providers, SOURCES, Source, shown},
    monitor::{Reading, Status},
    settings::Settings,
    startup,
};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, Rect, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};
use winrt_toast_reborn::{Toast, ToastManager};

pub fn notify(message: &str) {
    let manager = ToastManager::new("local.aiusage.telemetry");
    let mut toast = Toast::new();
    toast.text1("AI Usage").text2(message);
    if let Err(error) = manager.show(&toast) {
        eprintln!("Notification unavailable: {error}");
    }
}

/// Everything that changes the look of the icon.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    status: Status,
    /// Percentage of the budget, in steps too small to notice.
    used: u8,
    light_taskbar: bool,
    size: u32,
}

impl Look {
    fn current(reading: &Reading) -> Self {
        let light = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
            .and_then(|k| k.get_value::<u32, _>("SystemUsesLightTheme"));
        // Without limits there is nothing to measure, so the needle rests halfway.
        let used = reading.used().unwrap_or(0.5).clamp(0., 1.);
        Self {
            status: reading.status,
            used: (used * 50.).round() as u8 * 2,
            light_taskbar: light.is_ok_and(|v| v != 0),
            // SAFETY: no pointers involved.
            size: unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as u32,
        }
    }

    /// White or black like the system icons. Color is reserved for warnings.
    fn ink(self) -> icon::Rgba {
        match (self.status, self.light_taskbar) {
            (Status::Stale, _) => [128, 128, 128, 255],
            (Status::Over, false) => [255, 110, 110, 255],
            (Status::Over, true) => [196, 43, 28, 255],
            (Status::Warn, false) => [251, 191, 36, 255],
            (Status::Warn, true) => [157, 93, 0, 255],
            (Status::Ok, false) => [255, 255, 255, 255],
            (Status::Ok, true) => [27, 27, 31, 255],
        }
    }

    fn icon(self) -> Result<Icon, tray_icon::BadIcon> {
        let pixels = icon::gauge(self.ink(), self.used as f32 / 100., self.size);
        Icon::from_rgba(pixels, self.size, self.size)
    }
}

pub struct Tray {
    icon: TrayIcon,
    menu: Menu,
    lines: Providers<MenuItem>,
    startup: CheckMenuItem,
    /// The rest of the entries, in the order of `labels`.
    entries: [MenuItem; 5],
    english: bool,
    only: Option<Source>,
    look: Look,
    last: Reading,
}

fn labels() -> [&'static str; 5] {
    [
        t("Abrir panel", "Open dashboard"),
        t("Vista compacta", "Compact view"),
        t("Actualizar ahora", "Refresh now"),
        t("Acerca de AI Usage", "About AI Usage"),
        t("Salir", "Quit"),
    ]
}

fn startup_label() -> &'static str {
    t("Iniciar con Windows", "Start with Windows")
}

impl Tray {
    fn translate(&mut self) {
        self.english = lang::english();
        for (entry, label) in self.entries.iter().zip(labels()) {
            entry.set_text(label);
        }
        self.startup.set_text(startup_label());
        for p in SOURCES {
            self.lines[p].set_text(self.last.line(p));
        }
    }

    /// Leave only the providers in use at the top of the menu.
    fn show_lines(&mut self, only: Option<Source>) -> Result<(), tray_icon::menu::Error> {
        for p in shown(self.only) {
            self.menu.remove(&self.lines[p])?;
        }
        for (i, p) in shown(only).enumerate() {
            self.menu.insert(&self.lines[p], i)?;
        }
        self.only = only;
        Ok(())
    }

    pub fn update(&mut self, reading: Reading) -> Result<(), Box<dyn std::error::Error>> {
        let look = Look::current(&reading);
        if look != self.look {
            self.icon.set_icon(Some(look.icon()?))?;
            self.look = look;
        }
        if reading.status != Status::Stale && self.only != reading.only {
            self.show_lines(reading.only)?;
        }
        if self.last != reading {
            if reading.status != Status::Stale {
                for p in SOURCES {
                    self.lines[p].set_text(reading.line(p));
                }
            }
            self.last = reading;
        }
        if self.english != lang::english() {
            self.translate();
        }
        let enabled = startup::enabled();
        if self.startup.is_checked() != enabled {
            self.startup.set_checked(enabled);
        }
        Ok(())
    }

    pub fn reading(&self) -> &Reading {
        &self.last
    }

    pub fn rect(&self) -> Option<Rect> {
        self.icon.rect()
    }

    pub fn install(settings: &Settings) -> Result<Self, Box<dyn std::error::Error>> {
        let item = |id: &str, label: &str, enabled| MenuItem::with_id(id, label, enabled, None);
        let lines = Providers {
            antigravity: item("agy", "AGY…", false),
            claude: item("claude", "Claude…", false),
        };
        let startup =
            CheckMenuItem::with_id("startup", startup_label(), true, startup::enabled(), None);
        let labels = labels();
        let ids = ["show", "compact", "refresh", "about", "quit"];
        let entries = std::array::from_fn(|i| item(ids[i], labels[i], true));
        let [show, compact, refresh, about, quit] = &entries;
        let menu = Menu::with_items(&[
            &lines.antigravity,
            &lines.claude,
            &PredefinedMenuItem::separator(),
            show,
            compact,
            refresh,
            &startup,
            about,
            &PredefinedMenuItem::separator(),
            quit,
        ])?;
        let last = Reading::default();
        let look = Look::current(&last);
        let icon = TrayIconBuilder::new()
            .with_icon(look.icon()?)
            .with_menu(Box::new(menu.clone()))
            .with_menu_on_left_click(false)
            .build()?;
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(|event: MenuEvent| {
            desktop::post(event.id().as_ref())
        })));
        // The popup replaces the native tooltip, which cannot hold a chart.
        TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| match event {
            TrayIconEvent::Enter { .. } => desktop::post("enter"),
            TrayIconEvent::Move { .. } => desktop::post("hover"),
            TrayIconEvent::Leave { .. } => desktop::post("leave"),
            TrayIconEvent::Click {
                button,
                button_state,
                ..
            } => {
                desktop::post("dismiss");
                if button == MouseButton::Left && button_state == MouseButtonState::Up {
                    desktop::post("show");
                }
            }
            _ => {}
        }));
        let mut tray = Self {
            icon,
            menu,
            lines,
            startup,
            entries,
            english: lang::english(),
            only: None,
            look,
            last,
        };
        tray.show_lines(settings.only())?;
        Ok(tray)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn color_marks_warnings_and_is_readable_on_both_taskbars() {
        let mut inks = std::collections::HashSet::new();
        for status in [Status::Ok, Status::Warn, Status::Over] {
            for light_taskbar in [false, true] {
                let look = Look {
                    status,
                    light_taskbar,
                    used: 50,
                    size: 16,
                };
                assert!(look.icon().is_ok());
                inks.insert(look.ink());
            }
        }
        assert_eq!(inks.len(), 6);
    }
}
