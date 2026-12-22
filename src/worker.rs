//! A single worker owns the log index. Tray scans and interactive queries
//! never block the window thread or compete for the scanner.
use crate::{
    desktop,
    lang::t,
    model::{Providers, Source},
    monitor::{self, Alerts, Reading, Status},
    report::{self, Range},
    scanner::Index,
    settings::Settings,
    tray,
};
use chrono::{Local, NaiveDate};
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::mpsc::{self, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

/// Time between tray scans while there is spending, and after a calm minute.
const ACTIVE: Duration = Duration::from_secs(5);
const RESTING: Duration = Duration::from_secs(15);
const CALM: u32 = 12;

#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub days: u32,
    pub date: Option<NaiveDate>,
    pub source: Option<Source>,
    pub session: Option<(Source, String)>,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            days: 14,
            date: None,
            source: None,
            session: None,
        }
    }
}

pub struct Response {
    pub report: Value,
    pub detail: Option<(String, Value)>,
}

impl Query {
    pub fn load(&self, index: &mut Index, settings: &Settings) -> Result<Response, String> {
        // A provider that is turned off is never read, whatever the filter says.
        let source = settings.only().or(self.source);
        let range = Range::new(Local::now(), self.days, self.date, source)?;
        let events = index
            .scan(range.scan_start, range.end, range.filter)
            .map_err(|e| e.to_string())?;
        let report = range.usage(&events, settings);
        let detail = self.session.as_ref().and_then(|(source, id)| {
            let row = report["top_conversations"]
                .as_array()?
                .iter()
                .find(|r| r["source"] == source.key() && r["conversation_id"] == *id)?;
            Some((
                row["label"].as_str()?.to_owned(),
                report::session(&events, range.target, *source, id),
            ))
        });
        Ok(Response { report, detail })
    }
}

pub enum Request {
    Report(u64, Query),
    Closed,
    RefreshTray,
}

pub fn start(config: PathBuf, mut index: Index) -> Sender<Request> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut alerts = Alerts::default();
        let mut next = Instant::now();
        let mut last: (Providers<f64>, Providers<f64>) = Default::default();
        let mut quiet = 0;
        loop {
            let mut request = None;
            let mut closed = false;
            let mut refresh = false;
            match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
                Ok(first) => {
                    // Keep only the last view when a user changes filters during a scan.
                    for message in std::iter::once(first).chain(rx.try_iter()) {
                        match message {
                            Request::Report(ticket, q) => {
                                request = Some((ticket, q));
                                closed = false;
                            }
                            Request::Closed => {
                                request = None;
                                closed = true;
                            }
                            Request::RefreshTray => refresh = true,
                        }
                    }
                }
            }
            if closed {
                index.trim();
            }
            if let Some((ticket, q)) = request {
                let result = Settings::load(&config).and_then(|s| q.load(&mut index, &s));
                desktop::deliver(ticket, result);
            }
            if refresh || Instant::now() >= next {
                let reading = match Settings::load(&config)
                    .and_then(|s| monitor::poll(&mut index, &s, &mut alerts))
                {
                    Ok((reading, messages)) => {
                        for message in messages {
                            tray::notify(&message);
                        }
                        reading
                    }
                    Err(e) => {
                        eprintln!("Monitor refresh failed: {e}");
                        Reading {
                            status: Status::Stale,
                            message: format!(
                                "{} {e}",
                                t("No se pudo actualizar.", "Refresh failed.")
                            ),
                            ..Default::default()
                        }
                    }
                };
                if (&reading.spent, &reading.caps) == (&last.0, &last.1) {
                    quiet += 1;
                } else {
                    quiet = 0;
                }
                next = Instant::now() + if quiet < CALM { ACTIVE } else { RESTING };
                last = (reading.spent.clone(), reading.caps.clone());
                desktop::update_tray(reading);
            }
        }
    });
    tx
}
