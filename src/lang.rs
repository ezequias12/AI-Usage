//! Interface language. Both texts are written side by side at the point of use,
//! so a missing translation cannot compile. `ui/common.slint` does the same.
use crate::settings::Language;
use chrono::{Datelike, NaiveDate};

#[cfg(not(test))]
mod state {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    static ENGLISH: AtomicBool = AtomicBool::new(false);
    pub fn get() -> bool {
        ENGLISH.load(Relaxed)
    }
    pub fn set(on: bool) {
        ENGLISH.store(on, Relaxed);
    }
}
// Tests run in parallel, so each one has its own language.
#[cfg(test)]
mod state {
    use std::cell::Cell;
    thread_local!(static ENGLISH: Cell<bool> = const { Cell::new(false) });
    pub fn get() -> bool {
        ENGLISH.get()
    }
    pub fn set(on: bool) {
        ENGLISH.set(on);
    }
}

pub fn set(language: Language) {
    state::set(language == Language::En);
}

pub fn english() -> bool {
    state::get()
}

pub fn t<T>(es: T, en: T) -> T {
    if english() { en } else { es }
}

const MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];
const WEEKDAYS: [&str; 7] = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"];

/// `21 dic 2026` or `Dec 21, 2026`.
pub fn date(d: NaiveDate) -> String {
    if english() {
        d.format("%b %-d, %Y").to_string()
    } else {
        format!("{} {}", d.day(), short_month(d))
    }
}

/// `21/12` or `12-21`.
pub fn day_month(d: NaiveDate) -> String {
    d.format(t("%d/%m", "%m-%d")).to_string()
}

/// `Diciembre 2026` or `December 2026`.
pub fn month(d: NaiveDate) -> String {
    if english() {
        return d.format("%B %Y").to_string();
    }
    let name = MONTHS[d.month0() as usize];
    format!("{}{} {}", name[..1].to_uppercase(), &name[1..], d.year())
}

/// `dic 2026` or `Dec 2026`.
pub fn short_month(d: NaiveDate) -> String {
    if english() {
        d.format("%b %Y").to_string()
    } else {
        format!("{} {}", &MONTHS[d.month0() as usize][..3], d.year())
    }
}

/// `lun` or `Mon`.
pub fn weekday(d: NaiveDate) -> String {
    if english() {
        d.format("%a").to_string()
    } else {
        WEEKDAYS[d.weekday().num_days_from_monday() as usize].into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates_follow_the_language_and_spanish_is_the_default() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        let all = || [date(d), day_month(d), month(d), short_month(d), weekday(d)];
        assert_eq!(
            all(),
            ["23 dic 2026", "23/12", "Diciembre 2026", "dic 2026", "mié"]
        );
        set(Language::En);
        assert_eq!(
            all(),
            ["Dec 23, 2026", "12-23", "December 2026", "Dec 2026", "Wed"]
        );
    }
}
