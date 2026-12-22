use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::ops::{Index, IndexMut};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Antigravity,
    Claude,
}

pub const SOURCES: [Source; 2] = [Source::Antigravity, Source::Claude];

/// Providers in use. `only` leaves out the other one.
pub fn shown(only: Option<Source>) -> impl Iterator<Item = Source> {
    SOURCES
        .into_iter()
        .filter(move |&p| only.is_none_or(|o| o == p))
}

impl Source {
    pub fn key(self) -> &'static str {
        match self {
            Self::Antigravity => "antigravity",
            Self::Claude => "claude",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Antigravity => "Antigravity",
            Self::Claude => "Claude",
        }
    }
    pub fn short(self) -> &'static str {
        match self {
            Self::Antigravity => "AGY",
            Self::Claude => "Claude",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Providers<T> {
    pub antigravity: T,
    pub claude: T,
}

impl<T> Index<Source> for Providers<T> {
    type Output = T;
    fn index(&self, source: Source) -> &T {
        match source {
            Source::Antigravity => &self.antigravity,
            Source::Claude => &self.claude,
        }
    }
}
impl<T> IndexMut<Source> for Providers<T> {
    fn index_mut(&mut self, source: Source) -> &mut T {
        match source {
            Source::Antigravity => &mut self.antigravity,
            Source::Claude => &mut self.claude,
        }
    }
}

#[derive(Default, Debug)]
pub struct Tokens {
    pub input: u64,
    pub write: u64,
    pub write_hour: u64,
    pub read: u64,
    pub output: u64,
    pub thinking: u64,
}

#[derive(Debug)]
pub struct Event {
    pub source: Source,
    pub local: DateTime<Local>,
    pub session: String,
    pub label: String,
    pub request: Option<String>,
    pub model: String,
    pub tokens: Tokens,
    pub usd: f64,
    pub known_rate: bool,
}

pub fn cents(value: f64) -> f64 {
    (value * 100.0).round_ties_even() / 100.0
}
