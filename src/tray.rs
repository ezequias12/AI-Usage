use crate::{
    desktop,
    model::{Providers, SOURCES},
    monitor::{Reading, Status},
    startup,
};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use winrt_toast_reborn::{Toast, ToastManager};

pub fn notify(message: &str) {
    let manager = ToastManager::new("local.aiusage.telemetry");
    let mut toast = Toast::new();
    toast.text1("AI Usage").text2(message);
    if let Err(error) = manager.show(&toast) {
        eprintln!("Notification unavailable: {error}");
    }
}

fn badge(icon: &image::RgbaImage, status: Status) -> Vec<u8> {
    let (w, h) = (icon.width(), icon.height());
    let mut rgba = icon.as_raw().clone();
    let color = match status {
        Status::Ok => [52, 211, 153, 255],
        Status::Warn => [251, 191, 36, 255],
        Status::Over => [248, 113, 113, 255],
        Status::Stale => [148, 163, 184, 255],
    };
    let dark = [9, 9, 11, 255];
    let radius = w.min(h) as i32 / 4;
    for (i, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let dx = (i as u32 % w) as i32 - w as i32 + radius + 2;
        let dy = (i as u32 / w) as i32 - h as i32 + radius + 2;
        let d = dx * dx + dy * dy;
        let mark = status == Status::Over
            && dx.abs() <= radius / 7
            && ((-radius / 2..=radius / 6).contains(&dy)
                || (radius / 3..=radius / 2).contains(&dy));
        if d <= radius * radius {
            pixel.copy_from_slice(if mark || d > (radius * 9 / 10).pow(2) {
                &dark
            } else {
                &color
            });
        }
    }
    rgba
}

fn icon(status: Status) -> Result<Icon, Box<dyn std::error::Error>> {
    let logo = image::load_from_memory(include_bytes!("../app_icon.ico"))?.to_rgba8();
    Ok(Icon::from_rgba(
        badge(&logo, status),
        logo.width(),
        logo.height(),
    )?)
}

pub struct Tray {
    icon: TrayIcon,
    lines: Providers<MenuItem>,
    startup: CheckMenuItem,
    last: Option<Reading>,
}

impl Tray {
    pub fn update(&mut self, reading: Reading) -> Result<(), Box<dyn std::error::Error>> {
        if self
            .last
            .as_ref()
            .is_none_or(|r| r.status != reading.status)
        {
            self.icon.set_icon(Some(icon(reading.status)?))?;
        }
        if self.last.as_ref() != Some(&reading) {
            self.icon.set_tooltip(Some(&reading.tooltip))?;
            for p in SOURCES {
                if !reading.lines[p].is_empty() {
                    self.lines[p].set_text(&reading.lines[p]);
                }
            }
            self.last = Some(reading);
        }
        let enabled = startup::enabled();
        if self.startup.is_checked() != enabled {
            self.startup.set_checked(enabled);
        }
        Ok(())
    }

    pub fn install() -> Result<Self, Box<dyn std::error::Error>> {
        let item = |id: &str, label: &str, enabled| MenuItem::with_id(id, label, enabled, None);
        let lines = Providers {
            antigravity: item("agy", "AGY today…", false),
            claude: item("claude", "Claude today…", false),
        };
        let startup = CheckMenuItem::with_id(
            "startup",
            "Start with Windows",
            true,
            startup::enabled(),
            None,
        );
        let menu = Menu::with_items(&[
            &lines.antigravity,
            &lines.claude,
            &PredefinedMenuItem::separator(),
            &item("show", "Open dashboard", true),
            &item("compact", "Compact view", true),
            &item("refresh", "Refresh now", true),
            &startup,
            &item("about", "About AI Usage", true),
            &PredefinedMenuItem::separator(),
            &item("quit", "Quit", true),
        ])?;
        let icon = TrayIconBuilder::new()
            .with_tooltip("AI Usage · Reading logs…")
            .with_icon(icon(Status::Stale)?)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(|event: MenuEvent| {
            desktop::post(event.id().as_ref())
        })));
        TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                desktop::post("show");
            }
        }));
        Ok(Self {
            icon,
            lines,
            startup,
            last: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinct_badges_leave_the_logo_intact() {
        let icon = image::RgbaImage::new(64, 64);
        let mut pixels = std::collections::HashSet::new();
        for s in [Status::Ok, Status::Warn, Status::Over, Status::Stale] {
            let image = badge(&icon, s);
            assert_eq!(&image[..4], &[0; 4]);
            pixels.insert(image.to_vec());
        }
        assert_eq!(pixels.len(), 4);
    }
}
