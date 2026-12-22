use crate::{
    lang::t,
    model::{Providers, SOURCES, Source, cents},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;

/// Daily limit per provider until the user chooses another one, in USD.
const DEFAULT_BUDGET: f64 = 10.;
const CONFIG_LIMIT: u64 = 256 * 1024;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Es,
    En,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Settings {
    /// Providers in use. At least one is always on.
    pub providers: Providers<bool>,
    pub budgets: Providers<f64>,
    pub monthly_budgets: Providers<f64>,
    pub alert_thresholds: Vec<f64>,
    pub daily_notifications: bool,
    /// Ask GitHub for new versions.
    pub check_updates: bool,
    pub theme: Theme,
    pub language: Language,
}

/// What the Save button changes. Theme and language apply on their own.
#[derive(Deserialize)]
pub struct Changes {
    pub providers: Providers<bool>,
    pub budgets: Providers<f64>,
    pub monthly_budgets: Providers<f64>,
    pub alert_thresholds: Option<Vec<f64>>,
    pub daily_notifications: bool,
    pub check_updates: bool,
    pub autostart: Option<bool>,
}

fn thresholds(mut values: Vec<f64>) -> Option<Vec<f64>> {
    if values.is_empty() || !values.iter().all(|v| *v > 0.0 && *v <= 10.0) {
        return None;
    }
    values.sort_by(f64::total_cmp);
    values.dedup();
    Some(values)
}

fn amount(v: &Value, max: f64) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| *n > 0. && *n <= max)
}

// Zero is a valid limit: it means unlimited.
fn limit(v: &Value, max: f64) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| (0. ..=max).contains(n))
}

fn unreadable(e: io::Error) -> String {
    format!(
        "{}: {e}",
        t("No se puede leer config.json", "Cannot read config.json")
    )
}

fn unsaved(e: io::Error) -> String {
    format!(
        "{}: {e}",
        t("No se puede guardar config.json", "Cannot save config.json")
    )
}

fn read(path: &Path) -> Result<Value, String> {
    let file = match crate::files::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(json!({})),
        Err(e) => return Err(unreadable(e)),
    };
    let mut data = Vec::new();
    file.take(CONFIG_LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(unreadable)?;
    if data.len() as u64 > CONFIG_LIMIT {
        return Err(t(
            "config.json supera los 256 KiB.",
            "config.json exceeds 256 KiB.",
        )
        .into());
    }
    serde_json::from_slice::<Value>(&data)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| {
            t(
                "config.json no es válido. Corregí el archivo antes de guardar.",
                "Invalid config.json. Fix the file before saving.",
            )
            .into()
        })
}

fn encode(raw: &Value) -> Result<String, String> {
    let data = serde_json::to_string_pretty(raw).map_err(|e| e.to_string())? + "\n";
    if data.len() as u64 > CONFIG_LIMIT {
        return Err(t(
            "No se puede guardar un config.json de más de 256 KiB.",
            "Cannot save config.json larger than 256 KiB.",
        )
        .into());
    }
    Ok(data)
}

pub fn refresh_seconds(path: &Path) -> u64 {
    read(path)
        .ok()
        .and_then(|raw| raw["refresh_seconds"].as_u64())
        .filter(|n| matches!(n, 0 | 5 | 15 | 30))
        .unwrap_or(30)
}

pub fn set_refresh_seconds(path: &Path, seconds: u64) -> Result<(), String> {
    let mut raw = read(path)?;
    raw["refresh_seconds"] = json!(seconds);
    let data = encode(&raw)?;
    atomic_write(path, data.as_bytes()).map_err(unsaved)
}

impl Default for Settings {
    fn default() -> Self {
        Self::parse(&json!({}))
    }
}

impl Settings {
    pub fn load(path: &Path) -> Result<Self, String> {
        read(path).map(|raw| Self::parse(&raw))
    }

    /// The provider in use when the other one is turned off.
    pub fn only(&self) -> Option<Source> {
        match (self.providers.antigravity, self.providers.claude) {
            (true, false) => Some(Source::Antigravity),
            (false, true) => Some(Source::Claude),
            _ => None,
        }
    }

    fn parse(raw: &Value) -> Self {
        let fallback = amount(&raw["daily_budget_usd"], 100_000.).unwrap_or(DEFAULT_BUDGET);
        let mut budgets = Providers::default();
        let mut monthly_budgets = Providers::default();
        let mut providers = Providers::default();
        for p in SOURCES {
            providers[p] = raw["providers"][p.key()] != false;
            budgets[p] = limit(&raw["budgets"][p.key()], 100_000.).unwrap_or(fallback);
            monthly_budgets[p] = amount(&raw["monthly_budgets"][p.key()], 3_000_000.).unwrap_or(0.);
        }
        if !SOURCES.iter().any(|&p| providers[p]) {
            providers = Providers {
                antigravity: true,
                claude: true,
            };
        }
        let alert_thresholds = serde_json::from_value(raw["alert_thresholds"].clone())
            .ok()
            .and_then(thresholds)
            .unwrap_or_else(|| vec![0.8, 1.]);
        Self {
            providers,
            budgets,
            monthly_budgets,
            alert_thresholds,
            daily_notifications: raw["daily_notifications"] != false,
            check_updates: raw["check_updates"] != false,
            theme: serde_json::from_value(raw["theme"].clone()).unwrap_or_default(),
            language: serde_json::from_value(raw["language"].clone()).unwrap_or_default(),
        }
    }

    pub fn apply(&mut self, mut changes: Changes) -> Result<(), String> {
        if !SOURCES.iter().any(|&p| changes.providers[p]) {
            return Err(t(
                "Dejá activo al menos un proveedor.",
                "Keep at least one provider on.",
            )
            .into());
        }
        for p in SOURCES {
            let daily = changes.budgets[p];
            if (daily != 0. && !(0.01..=100_000.).contains(&daily))
                || !(0.0..=3_000_000.).contains(&changes.monthly_budgets[p])
            {
                return Err(format!(
                    "{} {}",
                    t("Límite no válido para", "Invalid budget for"),
                    p.label()
                ));
            }
            changes.budgets[p] = cents(daily);
            changes.monthly_budgets[p] = cents(changes.monthly_budgets[p]);
        }
        if let Some(ts) = changes.alert_thresholds {
            self.alert_thresholds = thresholds(ts).ok_or(t(
                "Porcentajes de aviso no válidos",
                "Invalid alert thresholds",
            ))?;
        }
        self.providers = changes.providers;
        self.budgets = changes.budgets;
        self.monthly_budgets = changes.monthly_budgets;
        self.daily_notifications = changes.daily_notifications;
        self.check_updates = changes.check_updates;
        Ok(())
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut raw = read(path)?;
        let map = raw.as_object_mut().expect("validated config object");
        map.remove("daily_budget_usd");
        map.extend(json!(self).as_object().unwrap().clone());
        let data = encode(&raw)?;
        atomic_write(path, data.as_bytes()).map_err(unsaved)
    }
}

pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut tmp = NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn upgrade_preserves_legacy_values_and_unknown_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        fs::write(
            &path,
            r#"{"daily_budget_usd":8,"budgets":{"claude":6},"theme":"dark","custom":1}"#,
        )
        .unwrap();
        let mut s = Settings::load(&path).unwrap();
        assert_eq!((s.budgets.antigravity, s.budgets.claude), (8., 6.));
        assert!(s.daily_notifications);
        s.daily_notifications = false;
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), s);
        assert_eq!(s.theme, Theme::Dark);
        assert_eq!(read(&path).unwrap()["theme"], "dark");
        assert_eq!(read(&path).unwrap()["custom"], 1);
        assert!(read(&path).unwrap().get("daily_budget_usd").is_none());
        fs::write(&path, "invalid").unwrap();
        assert!(s.save(&path).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "invalid");
    }

    #[test]
    fn new_users_get_the_light_theme_and_ten_dollars_per_provider() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        for content in [None, Some(r#"{"theme":"sepia"}"#)] {
            if let Some(content) = content {
                fs::write(&path, content).unwrap();
            }
            let s = Settings::load(&path).unwrap();
            assert_eq!(s.theme, Theme::Light);
            assert_eq!((s.budgets.antigravity, s.budgets.claude), (10., 10.));
        }
    }

    #[test]
    fn a_provider_can_be_turned_off_but_never_both() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut s = Settings::load(&path).unwrap();
        assert_eq!((s.only(), s.language), (None, Language::Es));
        let mut change = json!(s);
        change["providers"]["antigravity"] = json!(false);
        s.apply(serde_json::from_value(change.clone()).unwrap())
            .unwrap();
        s.language = Language::En;
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), s);
        assert_eq!(s.only(), Some(Source::Claude));
        // The limit of the hidden provider is kept for later.
        assert_eq!(s.budgets.antigravity, DEFAULT_BUDGET);
        change["providers"]["claude"] = json!(false);
        assert!(s.apply(serde_json::from_value(change).unwrap()).is_err());
        assert_eq!(s.only(), Some(Source::Claude));
        fs::write(
            &path,
            r#"{"providers":{"antigravity":false,"claude":false}}"#,
        )
        .unwrap();
        assert_eq!(Settings::load(&path).unwrap().only(), None);
    }

    #[test]
    fn validate_before_changing_settings() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::load(&dir.path().join("config.json")).unwrap();
        let before = s.clone();
        for (key, bad) in [
            ("alert_thresholds", json!([])),
            ("alert_thresholds", json!([0])),
            ("budgets", json!({"antigravity":0.004,"claude":4})),
            ("monthly_budgets", json!({"antigravity":1,"claude":-1})),
        ] {
            let mut change = json!(s);
            change[key] = bad;
            assert!(s.apply(serde_json::from_value(change).unwrap()).is_err());
            assert_eq!(s, before);
        }
        let mut change = json!(s);
        change["alert_thresholds"] = json!([1, 0.5, 1]);
        s.apply(serde_json::from_value(change).unwrap()).unwrap();
        assert_eq!(s.alert_thresholds, [0.5, 1.]);
    }

    #[test]
    fn zero_daily_budget_means_unlimited_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        fs::write(&path, r#"{"budgets":{"claude":0}}"#).unwrap();
        let mut s = Settings::load(&path).unwrap();
        assert_eq!(
            (s.budgets.antigravity, s.budgets.claude),
            (DEFAULT_BUDGET, 0.)
        );
        let mut change = json!(s);
        change["budgets"]["antigravity"] = json!(0);
        s.apply(serde_json::from_value(change).unwrap()).unwrap();
        assert_eq!(
            s.budgets,
            Providers {
                antigravity: 0.,
                claude: 0.
            }
        );
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap().budgets.antigravity, 0.);
    }
}
