use crate::model::{Providers, SOURCES, cents};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;

const CONFIG_LIMIT: u64 = 256 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Settings {
    pub budgets: Providers<f64>,
    pub monthly_budgets: Providers<f64>,
    pub alert_thresholds: Vec<f64>,
    pub daily_notifications: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Changes {
    pub budgets: Providers<f64>,
    pub monthly_budgets: Providers<f64>,
    pub alert_thresholds: Option<Vec<f64>>,
    pub daily_notifications: bool,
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

fn read(path: &Path) -> Result<Value, String> {
    let file = match crate::files::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(json!({})),
        Err(e) => return Err(format!("Cannot read config.json: {e}")),
    };
    let mut data = Vec::new();
    file.take(CONFIG_LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("Cannot read config.json: {e}"))?;
    if data.len() as u64 > CONFIG_LIMIT {
        return Err("config.json exceeds 256 KiB.".into());
    }
    serde_json::from_slice::<Value>(&data)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| "Invalid config.json. Fix the file before saving.".into())
}

fn encode(raw: &Value) -> Result<String, String> {
    let data = serde_json::to_string_pretty(raw).map_err(|e| e.to_string())? + "\n";
    if data.len() as u64 > CONFIG_LIMIT {
        return Err("Cannot save config.json larger than 256 KiB.".into());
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
    atomic_write(path, data.as_bytes()).map_err(|e| format!("Cannot save auto-refresh: {e}"))
}

impl Settings {
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = read(path)?;
        let fallback = amount(&raw["daily_budget_usd"], 100_000.).unwrap_or(4.5);
        let mut budgets = Providers::default();
        let mut monthly_budgets = Providers::default();
        for p in SOURCES {
            budgets[p] = limit(&raw["budgets"][p.key()], 100_000.).unwrap_or(fallback);
            monthly_budgets[p] = amount(&raw["monthly_budgets"][p.key()], 3_000_000.).unwrap_or(0.);
        }
        let alert_thresholds = serde_json::from_value(raw["alert_thresholds"].clone())
            .ok()
            .and_then(thresholds)
            .unwrap_or_else(|| vec![0.8, 1.]);
        Ok(Self {
            budgets,
            monthly_budgets,
            alert_thresholds,
            daily_notifications: raw["daily_notifications"] != false,
        })
    }

    pub fn apply(&mut self, mut changes: Changes) -> Result<(), String> {
        for p in SOURCES {
            let daily = changes.budgets[p];
            if (daily != 0. && !(0.01..=100_000.).contains(&daily))
                || !(0.0..=3_000_000.).contains(&changes.monthly_budgets[p])
            {
                return Err(format!("Invalid budget for {}", p.label()));
            }
            changes.budgets[p] = cents(daily);
            changes.monthly_budgets[p] = cents(changes.monthly_budgets[p]);
        }
        if let Some(ts) = changes.alert_thresholds {
            self.alert_thresholds = thresholds(ts).ok_or("Invalid alert thresholds")?;
        }
        self.budgets = changes.budgets;
        self.monthly_budgets = changes.monthly_budgets;
        self.daily_notifications = changes.daily_notifications;
        Ok(())
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut raw = read(path)?;
        let map = raw.as_object_mut().expect("validated config object");
        map.remove("daily_budget_usd");
        map.extend(json!(self).as_object().unwrap().clone());
        let data = encode(&raw)?;
        atomic_write(path, data.as_bytes()).map_err(|e| format!("Cannot save config.json: {e}"))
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
            r#"{"daily_budget_usd":8,"budgets":{"claude":6},"theme":"dark"}"#,
        )
        .unwrap();
        let mut s = Settings::load(&path).unwrap();
        assert_eq!((s.budgets.antigravity, s.budgets.claude), (8., 6.));
        assert!(s.daily_notifications);
        s.daily_notifications = false;
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), s);
        assert_eq!(read(&path).unwrap()["theme"], "dark");
        assert!(read(&path).unwrap().get("daily_budget_usd").is_none());
        fs::write(&path, "invalid").unwrap();
        assert!(s.save(&path).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "invalid");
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
        assert_eq!((s.budgets.antigravity, s.budgets.claude), (4.5, 0.));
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
