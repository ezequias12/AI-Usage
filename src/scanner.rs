//! Incremental in-memory index. Only parsed usage fields survive a scan.
use crate::{
    files,
    model::{Event, Source, Tokens},
    pricing,
};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const MAX_RECORD: u64 = 8 * 1024 * 1024;
const READ_SIZE: usize = 128 * 1024;
/// The dashboard covers the current month and the two before it.
const KEEP_DAYS: u64 = 100;

/// The fields that matter. Everything else, which is nearly all of a record, is
/// skipped without being copied.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Row {
    #[serde(rename = "type")]
    kind: Value,
    created_at: Value,
    input_tokens: Value,
    cache_read_tokens: Value,
    output_tokens: Value,
    thinking: Value,
    model: Value,
    timestamp: Value,
    message: Message,
    #[serde(rename = "requestedModel")]
    requested_model: Value,
    effort: Value,
    #[serde(rename = "perTurnEffort")]
    turn_effort: Value,
    #[serde(rename = "requestId")]
    request: Value,
    #[serde(rename = "sessionId")]
    session: Value,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Message {
    id: Value,
    model: Value,
    usage: Value,
}

fn string(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.is_empty())
}

fn count(value: &Value) -> u64 {
    value
        .as_u64()
        .or_else(|| string(value)?.parse().ok())
        .unwrap_or(0)
}

fn local_time(value: &Value) -> Option<DateTime<Local>> {
    let s = string(value)?;
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Local));
    }
    let dt = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    Some(dt.and_utc().with_timezone(&Local))
}

fn name(path: &Path) -> &str {
    path.file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
}

fn parse_event(path: &Path, source: Source, line: &[u8]) -> Option<Event> {
    let marker = match source {
        Source::Antigravity => "PLANNER_RESPONSE",
        Source::Claude => "assistant",
    };
    let line = std::str::from_utf8(line).ok()?;
    if !line.contains(marker) {
        return None;
    }
    let row: Row = serde_json::from_str(line).ok()?;
    if row.kind != marker {
        return None;
    }
    let (local, session, label, request, model, tokens) = match source {
        Source::Antigravity => {
            let local = local_time(&row.created_at)?;
            let id = name(path.ancestors().nth(3)?);
            let tokens = Tokens {
                input: count(&row.input_tokens),
                read: count(&row.cache_read_tokens),
                output: count(&row.output_tokens),
                thinking: string(&row.thinking).map_or(0, |s| s.chars().count() as u64 / 4),
                ..Default::default()
            };
            (
                local,
                id,
                id.chars().take(8).collect(),
                None,
                string(&row.model).unwrap_or("unspecified").to_owned(),
                tokens,
            )
        }
        Source::Claude => {
            let local = local_time(&row.timestamp)?;
            let message = &row.message;
            let usage = &message.usage;
            if usage.as_object()?.is_empty() {
                return None;
            }
            let mut model = string(&message.model)
                .or_else(|| string(&row.requested_model))
                .unwrap_or("claude-unspecified")
                .to_owned();
            if let Some(effort) = string(&row.effort).or_else(|| string(&row.turn_effort)) {
                model.push_str(&format!(" ({effort})"));
            }
            let request = string(&row.request)
                .or_else(|| string(&message.id))
                .map(str::to_owned);
            let id = string(&row.session).or_else(|| path.file_stem()?.to_str())?;
            let parent = path.parent()?;
            let project = if name(parent) == "subagents" {
                name(parent.parent()?.parent()?)
            } else {
                name(parent)
            };
            let short = project.rsplit('-').next().unwrap_or(project);
            let label = format!("{}:{}", short, id.chars().take(6).collect::<String>());
            let tokens = Tokens {
                input: count(&usage["input_tokens"]),
                read: count(&usage["cache_read_input_tokens"]),
                write: count(&usage["cache_creation_input_tokens"]),
                write_hour: count(&usage["cache_creation"]["ephemeral_1h_input_tokens"]),
                output: count(&usage["output_tokens"]),
                thinking: count(&usage["output_tokens_details"]["thinking_tokens"]),
            };
            (local, id, label, request, model, tokens)
        }
    };
    let (usd, known_rate) = pricing::estimate(source, &model, &tokens);
    Some(Event {
        source,
        local,
        session: session.to_owned(),
        label,
        request,
        model,
        tokens,
        usd,
        known_rate,
    })
}

#[derive(Default)]
struct Log {
    modified: Option<SystemTime>,
    length: u64,
    // Check the boundary before following an append. An unterminated last
    // record must be reconsidered on the next write, even if valid JSON.
    boundary: Option<u64>,
    events: Vec<Event>,
    requests: HashMap<String, usize>,
}

// A cache fingerprint, never a copy of the last message or a trust decision.
fn boundary(file: &mut fs::File, length: u64) -> io::Result<Option<u64>> {
    let mut buffer = [0; 128];
    let tail = &mut buffer[..length.min(128) as usize];
    file.seek(SeekFrom::Start(length - tail.len() as u64))?;
    file.read_exact(tail)?;
    if !tail.ends_with(b"\n") {
        return Ok(None);
    }
    let mut hasher = DefaultHasher::new();
    tail.hash(&mut hasher);
    Ok(Some(hasher.finish()))
}

impl Log {
    fn refresh(&mut self, path: &Path, source: Source, metadata: &fs::Metadata) -> io::Result<()> {
        let modified = metadata.modified()?;
        let length = metadata.len();
        if self.modified == Some(modified) && self.length == length {
            return Ok(());
        }
        let mut file = files::open(path)?;
        let mut offset = 0;
        if length > self.length
            && self.boundary.is_some()
            && boundary(&mut file, self.length)? == self.boundary
        {
            offset = self.length;
        }
        file.seek(SeekFrom::Start(offset))?;
        let mut reader = BufReader::with_capacity(READ_SIZE, (&mut file).take(length - offset));
        let mut additions = Vec::new();
        let mut line = Vec::new();
        loop {
            line.clear();
            let n = (&mut reader)
                .take(MAX_RECORD + 1)
                .read_until(b'\n', &mut line)?;
            if n == 0 {
                break;
            }
            if n as u64 > MAX_RECORD {
                // Never parse the remainder of an oversized record as a separate event.
                if !line.ends_with(b"\n") {
                    reader.skip_until(b'\n')?;
                }
            } else if let Some(event) = parse_event(path, source, &line) {
                additions.push(event);
            }
        }
        if reader.into_inner().limit() != 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Log truncated during scan",
            ));
        }
        let boundary = boundary(&mut file, length)?;
        if offset == 0 {
            self.requests.clear();
            self.events.clear();
        }
        for event in additions {
            if let Some(id) = event.request.as_ref() {
                if let Some(&idx) = self.requests.get(id) {
                    self.events[idx] = event;
                    continue;
                }
                self.requests.insert(id.clone(), self.events.len());
            }
            self.events.push(event);
        }
        self.length = length;
        self.modified = Some(modified);
        self.boundary = boundary;
        Ok(())
    }
}

pub struct Index {
    home: PathBuf,
    logs: BTreeMap<PathBuf, Log>,
}

fn entries(dir: &Path) -> io::Result<impl Iterator<Item = io::Result<fs::DirEntry>>> {
    let items = match fs::read_dir(dir) {
        Ok(items) => Some(items),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => return Err(err),
    };
    Ok(items.into_iter().flatten())
}

fn directory(base: &Path, names: &[&str]) -> io::Result<Option<PathBuf>> {
    let mut path = base.to_owned();
    for name in names {
        path.push(name);
        if !files::metadata(&path)?.is_some_and(|m| m.is_dir()) {
            return Ok(None);
        }
    }
    Ok(Some(path))
}

fn claude_files(root: PathBuf, paths: &mut Vec<(PathBuf, Source)>) -> io::Result<()> {
    let mut pending = vec![root];
    while let Some(dir) = pending.pop() {
        for item in entries(&dir)? {
            let item = item?;
            let kind = item.file_type()?;
            let path = item.path();
            if kind.is_dir() && files::metadata(&path)?.is_some_and(|m| m.is_dir()) {
                pending.push(path);
            } else if kind.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("jsonl"))
            {
                paths.push((path, Source::Claude));
            }
        }
    }
    Ok(())
}

fn antigravity_files(brain: &Path, paths: &mut Vec<(PathBuf, Source)>) -> io::Result<()> {
    for item in entries(brain)? {
        let item = item?;
        if item.file_type()?.is_dir()
            && files::metadata(&item.path())?.is_some_and(|m| m.is_dir())
            && let Some(logs) = directory(&item.path(), &[".system_generated", "logs"])?
        {
            paths.push((logs.join("transcript.jsonl"), Source::Antigravity));
        }
    }
    Ok(())
}

impl Index {
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.to_owned(),
            logs: BTreeMap::new(),
        }
    }

    /// Logs stay in memory, so opening the dashboard again reads nothing twice.
    /// This forgets the ones that only an old date needed.
    pub fn trim(&mut self) {
        let oldest = SystemTime::now() - Duration::from_secs(KEEP_DAYS * 24 * 60 * 60);
        self.logs
            .retain(|_, log| log.modified.is_some_and(|m| m >= oldest));
    }

    pub fn scan(
        &mut self,
        start: NaiveDate,
        end: NaiveDate,
        filter: Option<Source>,
    ) -> io::Result<Vec<&Event>> {
        let mut paths = Vec::new();
        if filter != Some(Source::Claude) {
            for root in [
                &[".gemini", "antigravity", "brain"][..],
                &[".gemini", "antigravity-cli", "brain"][..],
            ] {
                if let Some(brain) = directory(&self.home, root)? {
                    antigravity_files(&brain, &mut paths)?;
                }
            }
            if let Some(orca) =
                directory(&self.home, &["AppData", "Roaming", "orca", "agy-sessions"])?
            {
                for item in entries(&orca)? {
                    let item = item?;
                    if item.file_type()?.is_dir()
                        && files::metadata(&item.path())?.is_some_and(|m| m.is_dir())
                        && let Some(brain) = directory(&item.path(), &["brain"])?
                    {
                        antigravity_files(&brain, &mut paths)?;
                    }
                }
            }
        }
        if filter != Some(Source::Antigravity)
            && let Some(projects) = directory(&self.home, &[".claude", "projects"])?
        {
            claude_files(projects, &mut paths)?;
        }
        let mut active = HashSet::new();
        let cutoff = start.pred_opt().unwrap_or(start);
        for (path, source) in paths {
            let Some(metadata) = files::metadata(&path)?.filter(|m| m.is_file()) else {
                continue;
            };
            if DateTime::<Local>::from(metadata.modified()?).date_naive() < cutoff {
                continue;
            }
            self.logs
                .entry(path.clone())
                .or_default()
                .refresh(&path, source, &metadata)?;
            active.insert(path);
        }
        let mut seen = HashSet::new();
        let mut events = Vec::new();
        // A request may also be copied into another file when a session resumes.
        // The first path wins, with its last streamed chunk.
        for (path, log) in &self.logs {
            if !active.contains(path) {
                continue;
            }
            for event in &log.events {
                if event.request.as_ref().is_some_and(|id| !seen.insert(id)) {
                    continue;
                }
                if (start..=end).contains(&event.local.date_naive()) {
                    events.push(event);
                }
            }
        }
        Ok(events)
    }
}
