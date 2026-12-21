use std::path::Path;

use serde_json::Value;

use crate::review::GitReviewRemoteComment;

use super::cli::GitHubCli;

pub(super) struct SyncedGitHubPr {
    pub(super) pr_number: u64,
    pub(super) title: String,
    pub(super) url: String,
    pub(super) state: String,
    pub(super) comments: Vec<GitReviewRemoteComment>,
}

pub(super) struct GitHubPrSync<'a>(pub(super) &'a Path);

impl GitHubPrSync<'_> {
    pub(super) fn run(&self, pr_override: Option<u64>) -> Result<SyncedGitHubPr, String> {
        let cli = GitHubCli(self.0.to_path_buf());
        let pr_bytes = cli.fetch_pr_view_json(pr_override)?;
        let (pr_number, title, url, state) = Self::parse_pr_view(&pr_bytes)?;
        let comments_bytes = cli.fetch_pr_comments_json(pr_number)?;
        let comments = Self::parse_review_comments(&comments_bytes)?;
        Ok(SyncedGitHubPr {
            pr_number,
            title,
            url,
            state,
            comments,
        })
    }

    pub(super) fn parse_pr_view(bytes: &[u8]) -> Result<(u64, String, String, String), String> {
        let value: Value = serde_json::from_slice(bytes)
            .map_err(|error| format!("invalid gh pr view JSON: {error}"))?;
        let number = value
            .get("number")
            .and_then(Value::as_u64)
            .filter(|&n| n > 0)
            .ok_or_else(|| "no active GitHub PR found for current branch".to_string())?;
        let str_field = |key| {
            value
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        Ok((
            number,
            str_field("title"),
            str_field("url"),
            str_field("state"),
        ))
    }

    pub(super) fn parse_review_comments(
        bytes: &[u8],
    ) -> Result<Vec<GitReviewRemoteComment>, String> {
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let stream = serde_json::Deserializer::from_slice(bytes).into_iter::<Value>();
        for page in stream {
            let value = page.map_err(|error| format!("invalid GitHub comments JSON: {error}"))?;
            let Some(entries) = value.as_array() else {
                continue;
            };
            for entry in entries {
                let path = entry.get("path").and_then(Value::as_str).unwrap_or("");
                let line = entry
                    .get("line")
                    .and_then(Value::as_u64)
                    .or_else(|| entry.get("original_line").and_then(Value::as_u64))
                    .unwrap_or(0) as u32;
                let body = entry
                    .get("body")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                if path.is_empty() || line == 0 || body.is_empty() {
                    continue;
                }
                let side = if entry
                    .get("side")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.eq_ignore_ascii_case("LEFT"))
                {
                    "LEFT"
                } else {
                    "RIGHT"
                };
                out.push(GitReviewRemoteComment {
                    id: entry.get("id").and_then(Value::as_u64).unwrap_or(0),
                    author: entry
                        .get("user")
                        .and_then(|u| u.get("login"))
                        .and_then(Value::as_str)
                        .unwrap_or("github")
                        .to_string(),
                    path: path.to_string(),
                    line,
                    side: side.to_string(),
                    body: body.to_string(),
                    url: entry
                        .get("html_url")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    created_at: entry
                        .get("created_at")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                });
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::GitHubPrSync;

    #[test]
    fn parses_github_pr_view_and_paginated_review_comments() {
        let pr_json = br#"{"number":1956,"title":"Add E2E QA","url":"https://github.com/vmux-ai/vmux/pull/1956","state":"OPEN"}"#;
        let (num, title, url, state) = GitHubPrSync::parse_pr_view(pr_json).unwrap();
        assert_eq!(num, 1956);
        assert_eq!(title, "Add E2E QA");
        assert_eq!(url, "https://github.com/vmux-ai/vmux/pull/1956");
        assert_eq!(state, "OPEN");

        let comments_json = br#"[{"id":101,"path":"src/router.rs","line":42,"side":"RIGHT","body":"Cap backoff here","html_url":"https://github.com/o/r/pull/1#discussion_r101","created_at":"2026-12-12T10:00:00Z","user":{"login":"alice"}}][{"id":102,"path":"src/cache.rs","original_line":18,"side":"LEFT","body":"Check eviction","html_url":"https://github.com/o/r/pull/1#discussion_r102","created_at":"2026-12-12T10:05:00Z","user":{"login":"bob"}}]"#;
        let parsed = GitHubPrSync::parse_review_comments(comments_json).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].author, "alice");
        assert_eq!(parsed[0].line, 42);
        assert_eq!(parsed[0].side, "RIGHT");
        assert_eq!(parsed[1].author, "bob");
        assert_eq!(parsed[1].line, 18);
        assert_eq!(parsed[1].side, "LEFT");
    }
}
