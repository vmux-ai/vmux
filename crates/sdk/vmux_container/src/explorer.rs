#[cfg(feature = "host")]
use bevy_ecs::prelude::Component;
use regex::{Regex, RegexBuilder};
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
use serde::{Deserialize, Serialize};

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub enum HttpRequestTab {
    #[default]
    Headers,
    Body,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub enum HttpResponseTab {
    #[default]
    Body,
    Headers,
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct HttpHistoryRow {
    pub method: String,
    pub url: String,
    pub status_code: Option<u16>,
    pub elapsed_ms: u64,
}

#[cfg_attr(feature = "host", derive(Component))]
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct HttpSnapshot {
    pub initialized: bool,
    pub method: String,
    pub url: String,
    pub headers_text: String,
    pub request_body: String,
    pub request_tab: HttpRequestTab,
    pub response_tab: HttpResponseTab,
    pub loading: bool,
    pub status_code: Option<u16>,
    pub response_headers: String,
    pub response_body: String,
    pub response_bytes: u64,
    pub elapsed_ms: u64,
    pub error: String,
    pub history: Vec<HttpHistoryRow>,
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct SqlTableSchema {
    pub name: String,
    pub columns: Vec<String>,
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct SqlHistoryRow {
    pub connection: String,
    pub query: String,
    pub row_count: u32,
    pub elapsed_ms: u64,
}

#[cfg_attr(feature = "host", derive(Component))]
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct SqlSnapshot {
    pub initialized: bool,
    pub connection: String,
    pub query: String,
    pub loading: bool,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub row_count: u32,
    pub elapsed_ms: u64,
    pub error: String,
    pub history: Vec<SqlHistoryRow>,
    pub tables: Vec<SqlTableSchema>,
}

#[cfg_attr(feature = "host", derive(Component))]
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct LogFilter {
    pub pattern: String,
}

pub struct LogHighlightPattern(pub Option<Regex>);

impl TryFrom<&str> for LogHighlightPattern {
    type Error = regex::Error;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let pattern = value.trim();
        if pattern.is_empty() {
            return Ok(Self(None));
        }
        RegexBuilder::new(pattern)
            .case_insensitive(true)
            .build()
            .map(|regex| Self(Some(regex)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_regex_matcher_filters_lines_and_rejects_invalid_patterns() {
        let compiled = LogHighlightPattern::try_from("50[0-9]").unwrap();
        let matched: Vec<&str> = "200 OK\n502 Bad Gateway\n504 Timeout\n"
            .lines()
            .filter(|line| compiled.0.as_ref().is_none_or(|regex| regex.is_match(line)))
            .collect();
        assert_eq!(matched, vec!["502 Bad Gateway", "504 Timeout"]);
        assert!(LogHighlightPattern::try_from("[unclosed").is_err());
    }
}
