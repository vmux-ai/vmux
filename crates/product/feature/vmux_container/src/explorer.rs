use regex::RegexBuilder;

#[vmux_api::contract(Copy, Default, Eq)]
pub enum HttpRequestTab {
    #[default]
    Headers,
    Body,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum HttpResponseTab {
    #[default]
    Body,
    Headers,
}

#[vmux_api::contract(Default, Eq)]
pub struct HttpHistoryRow {
    pub method: String,
    pub url: String,
    pub status_code: Option<u16>,
    pub elapsed_ms: u64,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct HttpExplorerUiState {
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

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct HttpExplorerTabRequest {
    pub request_tab: Option<HttpRequestTab>,
    pub response_tab: Option<HttpResponseTab>,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct HttpExplorerDraftRequest {
    pub method: String,
    pub url: String,
    pub headers_text: String,
    pub body: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct HttpExplorerSendRequest {
    pub method: String,
    pub url: String,
    pub headers_text: String,
    pub body: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct SqlTableSchema {
    pub name: String,
    pub columns: Vec<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct SqlHistoryRow {
    pub connection: String,
    pub query: String,
    pub row_count: u32,
    pub elapsed_ms: u64,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct SqlExplorerUiState {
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

#[vmux_api::ui_event(Default, Eq)]
pub struct SqlExplorerDraftRequest {
    pub connection: String,
    pub query: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SqlExplorerRunRequest {
    pub connection: String,
    pub query: String,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct ContainerLogFilterUiState {
    pub pattern: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct ContainerLogFilterRequest {
    pub pattern: String,
}

pub struct LogHighlightPattern<'a>(pub &'a str);

impl LogHighlightPattern<'_> {
    pub fn matching_lines(&self, text: &str) -> Result<Vec<String>, String> {
        let pattern = self.0.trim();
        if pattern.is_empty() {
            return Ok(text.lines().map(str::to_owned).collect());
        }
        let regex = RegexBuilder::new(pattern)
            .case_insensitive(true)
            .build()
            .map_err(|error| error.to_string())?;
        Ok(text
            .lines()
            .filter(|line| regex.is_match(line))
            .map(str::to_owned)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_regex_matcher_filters_lines_and_rejects_invalid_patterns() {
        let matched = LogHighlightPattern("50[0-9]")
            .matching_lines("200 OK\n502 Bad Gateway\n504 Timeout\n")
            .unwrap();
        assert_eq!(matched, vec!["502 Bad Gateway", "504 Timeout"]);
        assert!(
            LogHighlightPattern("[unclosed")
                .matching_lines("abc")
                .is_err()
        );
    }
}
