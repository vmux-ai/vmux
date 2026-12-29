use std::path::Path;

use serde_json::Value;

use crate::platform::{ConfiguredCommand, GhExecutable, PlatformQuery};
use crate::review::ReviewRemoteComment;

use vmux_job::blocking::CancelToken;

use super::cli::GitHubCli;

pub(super) struct SyncedGitHubPr {
    pub(super) pr_number: u64,
    pub(super) title: String,
    pub(super) url: String,
    pub(super) state: String,
    pub(super) comments: Vec<ReviewRemoteComment>,
}

impl TryFrom<(&[u8], &[u8])> for SyncedGitHubPr {
    type Error = String;

    fn try_from((pr_view_bytes, comments_bytes): (&[u8], &[u8])) -> Result<Self, Self::Error> {
        let value: Value = serde_json::from_slice(pr_view_bytes)
            .map_err(|error| format!("invalid gh pr view JSON: {error}"))?;
        let pr_number = value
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
        let mut comments = Vec::new();
        if !comments_bytes.iter().all(u8::is_ascii_whitespace) {
            let stream = serde_json::Deserializer::from_slice(comments_bytes).into_iter::<Value>();
            for page in stream {
                let page =
                    page.map_err(|error| format!("invalid GitHub comments JSON: {error}"))?;
                let Some(entries) = page.as_array() else {
                    continue;
                };
                for entry in entries {
                    let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or("");
                    let path = text("path");
                    let line = entry
                        .get("line")
                        .or_else(|| entry.get("original_line"))
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as u32;
                    let body = text("body").trim();
                    if path.is_empty() || line == 0 || body.is_empty() {
                        continue;
                    }
                    let side = if text("side").eq_ignore_ascii_case("LEFT") {
                        "LEFT"
                    } else {
                        "RIGHT"
                    };
                    comments.push(ReviewRemoteComment {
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
                        url: text("html_url").to_string(),
                        created_at: text("created_at").to_string(),
                    });
                }
            }
        }
        Ok(Self {
            pr_number,
            title: str_field("title"),
            url: str_field("url"),
            state: str_field("state"),
            comments,
        })
    }
}

pub(super) struct GitHubPrSync<'a>(pub(super) &'a Path);

impl GitHubPrSync<'_> {
    pub(super) fn run(
        &self,
        pr: Option<u64>,
        cancel: CancelToken,
    ) -> Result<SyncedGitHubPr, String> {
        let mut view =
            crate::storage::LocalCommand::command(GhExecutable::from(PlatformQuery(())).0);
        let _ = ConfiguredCommand::from(&mut view);
        view.current_dir(self.0)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .arg("pr")
            .arg("view");
        if let Some(num) = pr {
            view.arg(num.to_string());
        }
        view.args(["--json", "number,title,url,state"]);
        let view_bytes = GitHubCli::run_with_stdin(view, None, GitHubCli::TIMEOUT, &cancel)?;
        let header = SyncedGitHubPr::try_from((view_bytes.as_slice(), &[][..]))?;
        let endpoint = format!(
            "repos/{{owner}}/{{repo}}/pulls/{}/comments",
            header.pr_number
        );
        let mut comments =
            crate::storage::LocalCommand::command(GhExecutable::from(PlatformQuery(())).0);
        let _ = ConfiguredCommand::from(&mut comments);
        comments
            .current_dir(self.0)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(["api", &endpoint, "--paginate"]);
        let comments_bytes =
            GitHubCli::run_with_stdin(comments, None, GitHubCli::TIMEOUT, &cancel)?;
        SyncedGitHubPr::try_from((view_bytes.as_slice(), comments_bytes.as_slice()))
    }
}

#[cfg(test)]
mod tests {
    use super::SyncedGitHubPr;

    #[test]
    fn parses_github_pr_view_and_paginated_review_comments() {
        let pr_json = br#"{"number":1956,"title":"Add E2E QA","url":"https://github.com/vmux-ai/vmux/pull/1956","state":"OPEN"}"#;
        let comments_json = br#"[{"id":101,"path":"src/router.rs","line":42,"side":"RIGHT","body":"Cap backoff here","html_url":"https://github.com/o/r/pull/1#discussion_r101","created_at":"2026-12-12T10:00:00Z","user":{"login":"alice"}}][{"id":102,"path":"src/cache.rs","original_line":18,"side":"LEFT","body":"Check eviction","html_url":"https://github.com/o/r/pull/1#discussion_r102","created_at":"2026-12-12T10:05:00Z","user":{"login":"bob"}}]"#;
        let synced =
            SyncedGitHubPr::try_from((pr_json.as_slice(), comments_json.as_slice())).unwrap();
        assert_eq!(synced.pr_number, 1956);
        assert_eq!(synced.title, "Add E2E QA");
        assert_eq!(synced.url, "https://github.com/vmux-ai/vmux/pull/1956");
        assert_eq!(synced.state, "OPEN");
        assert_eq!(synced.comments.len(), 2);
        assert_eq!(synced.comments[0].author, "alice");
        assert_eq!(synced.comments[0].line, 42);
        assert_eq!(synced.comments[0].side, "RIGHT");
        assert_eq!(synced.comments[1].author, "bob");
        assert_eq!(synced.comments[1].line, 18);
        assert_eq!(synced.comments[1].side, "LEFT");
    }
}
