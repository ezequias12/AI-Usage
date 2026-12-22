use crate::{
    lang::t,
    model::{Providers, SOURCES, Source, cents, shown},
    scanner::Index,
    settings::Settings,
};
use chrono::{Days, Local, NaiveDate};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    Ok,
    Warn,
    Over,
    #[default]
    Stale,
}

/// Days shown in the tray popup, including today.
const WEEK: u64 = 7;

/// What the tray knows. The default is a tray that has nothing to show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub status: Status,
    /// Why there is no data, if that is the case.
    pub message: String,
    pub updated: String,
    /// The provider in use when the other one is turned off.
    pub only: Option<Source>,
    pub spent: Providers<f64>,
    /// Daily limits. Zero means unlimited.
    pub caps: Providers<f64>,
    /// Highest alert threshold below the limit itself, or zero.
    pub warn: f64,
    /// Oldest first. The last one is today.
    pub days: Vec<(NaiveDate, Providers<f64>)>,
}

impl Reading {
    /// Fraction of the budget used by the provider closest to its limit.
    pub fn used(&self) -> Option<f64> {
        shown(self.only)
            .filter(|&p| self.caps[p] > 0.)
            .map(|p| self.spent[p] / self.caps[p])
            .reduce(f64::max)
    }

    /// Text of the provider in the tray menu.
    pub fn line(&self, p: Source) -> String {
        let (name, spent, cap) = (p.short(), self.spent[p], self.caps[p]);
        let today = t("hoy", "today");
        if cap > 0. {
            format!("{name} {today}: ${spent:.2} / ${cap:.2}")
        } else {
            let unlimited = t("sin límite", "no limit");
            format!("{name} {today}: ${spent:.2} · {unlimited}")
        }
    }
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
    let start = day - Days::new(WEEK - 1);
    let events = index
        .scan(start, day, settings.only())
        .map_err(|e| e.to_string())?;
    let mut days: Vec<_> = start
        .iter_days()
        .take(WEEK as usize)
        .map(|d| (d, Providers::<f64>::default()))
        .collect();
    for e in events {
        let i = (e.local.date_naive() - start).num_days() as usize;
        days[i].1[e.source] += e.usd;
    }
    for (_, spent) in &mut days {
        for p in SOURCES {
            spent[p] = cents(spent[p]);
        }
    }
    let spent = days[WEEK as usize - 1].1.clone();
    let mut status = Status::Ok;
    let mut messages = Vec::new();
    for p in shown(settings.only()) {
        let (name, total, cap) = (p.short(), spent[p], settings.budgets[p]);
        if cap <= 0. {
            continue;
        }
        let ratio = total / cap;
        if ratio >= 1. {
            status = Status::Over;
        } else if settings.alert_thresholds.iter().any(|&t| ratio >= t) {
            status = status.max(Status::Warn);
        }
        for threshold in alerts.crossed(day, p, ratio, settings) {
            let reason = if threshold >= 1. {
                t("superó su límite diario", "is over its daily budget").into()
            } else {
                let percent = threshold * 100.;
                t(
                    format!("llegó al {percent:.0}% de su límite diario"),
                    format!("reached {percent:.0}% of its daily budget"),
                )
            };
            let of = t("de", "of");
            messages.push(format!("{name} {reason}: ${total:.2} {of} ${cap:.2}"));
        }
    }
    let below = settings.alert_thresholds.iter().filter(|&&t| t < 1.);
    Ok((
        Reading {
            status,
            message: String::new(),
            updated: now.format("%H:%M").to_string(),
            only: settings.only(),
            spent,
            caps: settings.budgets.clone(),
            warn: below.copied().fold(0., f64::max),
            days,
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
