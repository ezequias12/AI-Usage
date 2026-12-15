use crate::{
    model::{Providers, SOURCES, Source, cents},
    scanner::Index,
    settings::Settings,
};
use chrono::{Local, NaiveDate};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    Ok,
    Warn,
    Over,
    Stale,
}

#[derive(Debug, PartialEq)]
pub struct Reading {
    pub status: Status,
    pub tooltip: String,
    pub lines: Providers<String>,
}

#[derive(Default)]
pub struct Alerts {
    day: Option<NaiveDate>,
    fired: HashSet<(Source, u64)>,
}

impl Alerts {
    fn crossed(&mut self, day: NaiveDate, p: Source, ratio: f64, settings: &Settings) -> Vec<f64> {
        if self.day != Some(day) {
            self.day = Some(day);
            self.fired.clear();
        }
        let mut alerts = Vec::new();
        for &threshold in &settings.alert_thresholds {
            if ratio >= threshold
                && self.fired.insert((p, threshold.to_bits()))
                && settings.daily_notifications
            {
                alerts.push(threshold);
            }
        }
        alerts
    }
}

pub fn poll(
    index: &mut Index,
    settings: &Settings,
    alerts: &mut Alerts,
) -> Result<(Reading, Vec<String>), String> {
    let now = Local::now();
    let day = now.date_naive();
    let events = index.scan(day, day, None).map_err(|e| e.to_string())?;
    let mut spent = Providers::<f64>::default();
    for e in events {
        spent[e.source] += e.usd;
    }
    let mut status = Status::Ok;
    let mut tooltip = format!(
        "Today ~ ${:.2} · {}",
        cents(spent.antigravity) + cents(spent.claude),
        now.format("%H:%M")
    );
    let mut lines = Providers::default();
    let mut messages = Vec::new();
    for p in SOURCES {
        let name = p.short();
        let total = cents(spent[p]);
        let cap = settings.budgets[p];
        if cap <= 0. {
            tooltip.push_str(&format!("\n{name} ${total:.2} · no limit"));
            lines[p] = format!("{name} today: ${total:.2} · no limit");
            continue;
        }
        let ratio = total / cap;
        if ratio >= 1. {
            status = Status::Over;
        } else if settings.alert_thresholds.iter().any(|&t| ratio >= t) {
            status = status.max(Status::Warn);
        }
        for t in alerts.crossed(day, p, ratio, settings) {
            let reason = if t >= 1. {
                "is over its daily budget".into()
            } else {
                format!("reached {:.0}% of its daily budget", t * 100.)
            };
            messages.push(format!("{name} {reason}: ${total:.2} of ${cap:.2}"));
        }
        tooltip.push_str(&format!(
            "\n{name} ${total:.2} / ${cap:.2} · {:.0}%",
            ratio * 100.
        ));
        lines[p] = format!("{name} today: ${total:.2} / ${cap:.2}");
    }
    tooltip = tooltip.chars().take(127).collect();
    Ok((
        Reading {
            status,
            tooltip,
            lines,
        },
        messages,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn warnings_are_per_provider_per_day_and_muting_consumes_crossings() {
        let tmp = tempfile::tempdir().unwrap();
        let mut s = Settings::load(&tmp.path().join("config.json")).unwrap();
        let mut alerts = Alerts::default();
        let today = Local::now().date_naive();
        let p = Source::Claude;
        assert_eq!(alerts.crossed(today, p, 0.8, &s), [0.8]);
        assert_eq!(alerts.crossed(today, p, 1.1, &s), [1.]);
        assert!(alerts.crossed(today, p, 1.2, &s).is_empty());
        assert_eq!(
            alerts.crossed(today, Source::Antigravity, 1.1, &s),
            [0.8, 1.]
        );
        let next = today.succ_opt().unwrap();
        s.daily_notifications = false;
        assert!(alerts.crossed(next, p, 2., &s).is_empty());
        s.daily_notifications = true;
        assert!(alerts.crossed(next, p, 2., &s).is_empty());
        assert_eq!(
            alerts.crossed(next.succ_opt().unwrap(), p, 1., &s),
            [0.8, 1.]
        );
    }
}
