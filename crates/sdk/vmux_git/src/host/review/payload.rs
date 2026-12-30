use serde_json::{Map, Value};

use crate::review::ReviewDraftComment;

pub(super) struct GitHubReviewPayload<'a> {
    pub(super) pr_number: &'a str,
    pub(super) event: &'a str,
    pub(super) summary: &'a str,
    pub(super) comments: &'a [ReviewDraftComment],
}

impl TryFrom<GitHubReviewPayload<'_>> for (u64, String) {
    type Error = String;

    fn try_from(payload: GitHubReviewPayload<'_>) -> Result<Self, Self::Error> {
        let pr_number = payload
            .pr_number
            .trim()
            .trim_start_matches('#')
            .parse::<u64>()
            .ok()
            .filter(|&number| number > 0)
            .ok_or_else(|| "Enter a valid positive PR number".to_string())?;
        let event = match payload.event.trim().to_ascii_uppercase().as_str() {
            "" | "COMMENT" => "COMMENT",
            "APPROVE" => "APPROVE",
            "REQUEST_CHANGES" => "REQUEST_CHANGES",
            other => return Err(format!("Unsupported review event: {other}")),
        };
        let summary = payload.summary.trim();
        if summary.is_empty() && payload.comments.is_empty() && event != "APPROVE" {
            return Err("Add a review summary or at least one inline comment".to_string());
        }
        let mut comments = Vec::with_capacity(payload.comments.len());
        for comment in payload.comments {
            let side = if comment.side.eq_ignore_ascii_case("LEFT") {
                "LEFT"
            } else {
                "RIGHT"
            };
            let mut entry = Map::new();
            entry.insert("path".to_string(), Value::String(comment.path.clone()));
            entry.insert("line".to_string(), Value::from(comment.line));
            entry.insert("side".to_string(), Value::String(side.to_string()));
            entry.insert("body".to_string(), Value::String(comment.body.clone()));
            comments.push(Value::Object(entry));
        }
        let mut object = Map::new();
        object.insert("body".to_string(), Value::String(summary.to_string()));
        object.insert("event".to_string(), Value::String(event.to_string()));
        object.insert("comments".to_string(), Value::Array(comments));
        let json = serde_json::to_string(&Value::Object(object))
            .map_err(|error| format!("failed to serialize GitHub review payload: {error}"))?;
        Ok((pr_number, json))
    }
}
