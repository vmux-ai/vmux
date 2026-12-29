use serde_json::{Map, Value};

use crate::review::ReviewDraftComment;

pub(super) struct GitHubReviewPayload<'a> {
    pub(super) pr_number: &'a str,
    pub(super) event: &'a str,
    pub(super) summary: &'a str,
    pub(super) comments: &'a [ReviewDraftComment],
}

impl GitHubReviewPayload<'_> {
    pub(super) fn build(&self) -> Result<(u64, String), String> {
        let pr_number = self
            .pr_number
            .trim()
            .trim_start_matches('#')
            .parse::<u64>()
            .ok()
            .filter(|&number| number > 0)
            .ok_or_else(|| "Enter a valid positive PR number".to_string())?;
        let event = match self.event.trim().to_ascii_uppercase().as_str() {
            "" | "COMMENT" => "COMMENT",
            "APPROVE" => "APPROVE",
            "REQUEST_CHANGES" => "REQUEST_CHANGES",
            other => return Err(format!("Unsupported review event: {other}")),
        };
        let summary = self.summary.trim();
        if summary.is_empty() && self.comments.is_empty() && event != "APPROVE" {
            return Err("Add a review summary or at least one inline comment".to_string());
        }
        let mut comments = Vec::with_capacity(self.comments.len());
        for comment in self.comments {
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
        let payload = serde_json::to_string(&Value::Object(object))
            .map_err(|error| format!("failed to serialize GitHub review payload: {error}"))?;
        Ok((pr_number, payload))
    }
}
