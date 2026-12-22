use crate::{
    model::{Event, Providers, SOURCES, Source, cents, shown},
    settings::Settings,
};
use chrono::{DateTime, Datelike, Days, Local, Months, NaiveDate};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Default)]
struct Bucket<'a> {
    calls: u64,
    input: u64,
    output: u64,
    thinking: u64,
    read: u64,
    write: u64,
    usd: f64,
    sessions: HashSet<&'a str>,
}

impl<'a> Bucket<'a> {
    fn add(&mut self, event: &'a Event, count_sessions: bool) {
        let t = &event.tokens;
        self.calls += 1;
        self.input = self.input.saturating_add(t.input);
        self.output = self.output.saturating_add(t.output);
        self.thinking = self.thinking.saturating_add(t.thinking);
        self.read = self.read.saturating_add(t.read);
        self.write = self.write.saturating_add(t.write);
        self.usd += event.usd;
        if count_sessions {
            self.sessions.insert(&event.session);
        }
    }

    fn totals(&self) -> Value {
        json!({
            "calls":self.calls,"conversations":self.sessions.len(),
            "input_tokens":self.input,"output_tokens":self.output,"thinking_tokens":self.thinking,
            "cache_read_tokens":self.read,"cache_write_tokens":self.write,"est_usd":cents(self.usd)
        })
    }
}

#[derive(Default)]
struct Session<'a> {
    totals: Bucket<'a>,
    label: &'a str,
    models: BTreeSet<&'a str>,
    latest: Option<DateTime<Local>>,
}

pub struct Range {
    pub now: DateTime<Local>,
    pub target: NaiveDate,
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub scan_start: NaiveDate,
    pub filter: Option<Source>,
}

impl Range {
    pub fn new(
        now: DateTime<Local>,
        days: u32,
        date: Option<NaiveDate>,
        filter: Option<Source>,
    ) -> Result<Self, String> {
        let today = now.date_naive();
        let target = date.unwrap_or(today);
        if !(1900..=9999).contains(&target.year()) || (target - today).num_days().abs() > 3650 {
            return Err("Date outside supported range".into());
        }
        let end = today.max(target);
        let start = (end - Days::new(days.clamp(1, 365) as u64 - 1)).min(target);
        let scan_start = start.min(target.with_day(1).unwrap() - Months::new(2));
        Ok(Self {
            now,
            target,
            start,
            end,
            scan_start,
            filter,
        })
    }

    fn months(&self, events: &[&Event], settings: &Settings) -> Vec<Value> {
        let today = self.now.date_naive();
        (0..3)
            .map(|back| {
                let first = self.target.with_day(1).unwrap() - Months::new(back);
                let next = first + Months::new(1);
                let days = (next - first).num_days();
                let in_progress = (first..next).contains(&today);
                let elapsed = if in_progress {
                    today.day() as i64
                } else {
                    days
                };
                let mut raw = Providers::<f64>::default();
                for e in events {
                    if (first..next).contains(&e.local.date_naive()) {
                        raw[e.source] += e.usd;
                    }
                }
                let mut spent = json!({"total":cents(raw.antigravity+raw.claude)});
                let mut projected = json!({});
                let mut total = 0.;
                for p in SOURCES {
                    spent[p.key()] = json!(cents(raw[p]));
                    let value = cents(raw[p] / elapsed as f64 * days as f64);
                    projected[p.key()] = json!(value);
                    total += value;
                }
                projected["total"] = json!(cents(total));
                json!({"month":first.format("%Y-%m").to_string(),"in_progress":in_progress,
                "days_in_month":days,"days_elapsed":elapsed,"budget":settings.monthly_budgets,
                "spent":spent,"projected":projected})
            })
            .collect()
    }

    pub fn usage(&self, events: &[&Event], settings: &Settings) -> Value {
        let mut days = BTreeMap::<_, (Bucket, Providers<Bucket>)>::new();
        let mut period = Bucket::default();
        let mut by_source = Providers::<Bucket>::default();
        let mut target = Providers::<Bucket>::default();
        let mut models = BTreeMap::<_, Bucket>::new();
        let mut sessions = BTreeMap::<_, Session>::new();
        let mut unknown = BTreeSet::new();

        for &e in events {
            let day = e.local.date_naive();
            if !(self.start..=self.end).contains(&day) {
                continue;
            }
            let p = e.source;
            let (all, sources) = days.entry(day).or_default();
            all.add(e, true);
            sources[p].add(e, false);
            by_source[p].add(e, true);
            period.add(e, false);
            if day != self.target {
                continue;
            }
            target[p].add(e, true);
            // Claude Code logs free placeholders under a made-up model name.
            if !e.known_rate && e.usd > 0. {
                unknown.insert(format!("{}:{}", p.key(), e.model));
            }
            models
                .entry((p, &e.model, e.known_rate))
                .or_default()
                .add(e, false);
            let session = sessions.entry((p, &e.session)).or_default();
            session.totals.add(e, false);
            session.label = &e.label;
            session.models.insert(&e.model);
            session.latest = session.latest.max(Some(e.local));
        }

        let mut trend = Vec::new();
        let mut total = 0.;
        let mut target_day = Value::Null;
        for date in self.start.iter_days().take_while(|d| *d <= self.end) {
            let (bucket, sources) = days.remove(&date).unwrap_or_default();
            let mut row = bucket.totals();
            row["date"] = json!(date);
            for p in SOURCES {
                row[format!("{}_usd", p.key())] = json!(cents(sources[p].usd));
                row[format!("{}_calls", p.key())] = json!(sources[p].calls);
            }
            total += cents(bucket.usd);
            if date == self.target {
                target_day = row.clone();
            }
            trend.push(row);
        }
        let mut period_totals = period.totals();
        period_totals
            .as_object_mut()
            .unwrap()
            .remove("conversations");
        period_totals["est_usd"] = json!(cents(total));
        period_totals["days"] = json!(trend.len());
        let mut target_sources = json!({});
        for p in SOURCES {
            period_totals[p.key()] = by_source[p].totals();
            target_sources[p.key()] = target[p].totals();
        }
        let mut models: Vec<_> = models.into_iter().collect();
        models.sort_by(|a, b| b.1.usd.total_cmp(&a.1.usd));
        let by_model: Vec<_> = models
            .into_iter()
            .map(|((source, model, known), bucket)| {
                let mut row = bucket.totals();
                row["source"] = json!(source);
                row["model"] = json!(model);
                row["known_rate"] = json!(known);
                row
            })
            .collect();
        let mut sessions: Vec<_> = sessions.into_iter().collect();
        sessions.sort_by(|a, b| b.1.totals.usd.total_cmp(&a.1.totals.usd));
        let top: Vec<_> = sessions
            .into_iter()
            .take(15)
            .map(|((source, id), session)| {
                let mut row = session.totals.totals();
                row["source"] = json!(source);
                row["conversation_id"] = json!(id);
                row["label"] = json!(session.label);
                row["models"] = json!(session.models);
                row["last_activity"] = json!(session.latest.unwrap().format("%H:%M").to_string());
                row
            })
            .collect();

        json!({
            "generated_at":self.now.format("%Y-%m-%d %H:%M:%S").to_string(),
            "target_date":self.target,"source_filter":self.filter.map_or("all",Source::key),
            "providers": shown(settings.only()).map(|p|json!({"key":p,"label":p.label(),"short":p.short()})).collect::<Vec<_>>(),
            "daily_budget_usd":cents(shown(settings.only()).map(|p|settings.budgets[p]).sum()),
            "budgets":settings.budgets,"monthly_budgets":settings.monthly_budgets,
            "alert_thresholds":settings.alert_thresholds,"unknown_rate_models":unknown,
            "months":self.months(events,settings),"target_day":target_day,
            "target_sources":target_sources,"by_model":by_model,"top_conversations":top,
            "daily_trend":trend,"period_totals":period_totals
        })
    }
}

pub fn session(events: &[&Event], date: NaiveDate, source: Source, id: &str) -> Value {
    let mut buckets = BTreeMap::<_, Bucket>::new();
    for &e in events {
        if e.source == source && e.session == id && e.local.date_naive() == date {
            let hour = e.local.format("%H:00").to_string();
            buckets.entry((hour, &e.model)).or_default().add(e, false);
        }
    }
    let mut buckets: Vec<_> = buckets.into_iter().collect();
    buckets.sort_by(|((h, _), a), ((k, _), b)| h.cmp(k).then_with(|| b.usd.total_cmp(&a.usd)));
    let mut calls = 0;
    let mut total = 0.;
    let rows: Vec<_> = buckets
        .into_iter()
        .map(|((hour, model), b)| {
            calls += b.calls;
            total += cents(b.usd);
            json!({"hour":hour,"model":model,"calls":b.calls,"in_tok":b.input,
            "out_tok":b.output,"think_tok":b.thinking,"cache_write_tok":b.write,
            "cache_read_tok":b.read,"usd":cents(b.usd)})
        })
        .collect();
    json!({"source":source,"conversation_id":id,"date":date,"rows":rows,"total_usd":cents(total),"calls":calls})
}
