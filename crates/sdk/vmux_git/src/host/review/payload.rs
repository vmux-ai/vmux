use std::fmt::Write as _;

use crate::review::GitReviewDraftComment;

pub(super) struct GitHubReviewPayload<'a> {
    pub(super) pr_number: &'a str,
    pub(super) event: &'a str,
    pub(super) summary: &'a str,
    pub(super) comments: &'a [GitReviewDraftComment],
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
        let mut payload = String::from("{\"body\":");
        Self::push_json_string(&mut payload, summary);
        payload.push_str(",\"event\":");
        Self::push_json_string(&mut payload, event);
        payload.push_str(",\"comments\":[");
        for (index, comment) in self.comments.iter().enumerate() {
            if index > 0 {
                payload.push(',');
            }
            let side = if comment.side.eq_ignore_ascii_case("LEFT") {
                "LEFT"
            } else {
                "RIGHT"
            };
            payload.push_str("{\"path\":");
            Self::push_json_string(&mut payload, &comment.path);
            let _ = write!(payload, ",\"line\":{},\"side\":", comment.line);
            Self::push_json_string(&mut payload, side);
            payload.push_str(",\"body\":");
            Self::push_json_string(&mut payload, &comment.body);
            payload.push('}');
        }
        payload.push_str("]}");
        Ok((pr_number, payload))
    }

    fn push_json_string(out: &mut String, text: &str) {
        out.push('"');
        for ch in text.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => {
                    let _ = write!(out, "\\u{:04x}", c as u32);
                }
                c => out.push(c),
            }
        }
        out.push('"');
    }
}
