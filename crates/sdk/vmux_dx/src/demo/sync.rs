use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct RecordedDemo {
    pub slug: String,
    pub raw_duration_sec: f64,
    pub duration_sec: f64,
    pub chapters_start_sec: Vec<f64>,
    pub mp4_path: String,
    pub mp4_bytes: u64,
    pub mp4_sha256: String,
    pub r2_key: String,
    pub poster_path: String,
    pub poster_bytes: u64,
    pub poster_r2_key: String,
    pub audit_path: String,
    pub agent_id: Option<String>,
    pub agent_label: Option<String>,
}

impl RecordedDemo {
    pub(crate) fn sync_demos_ron_text(source: &str, manifest: &[Self]) -> String {
        let mut text = source.to_owned();
        for item in manifest {
            let needle = format!("slug: \"{}\",", item.slug);
            let Some(start_idx) = text.find(&needle) else {
                continue;
            };
            let rest = &text[start_idx..];
            let Some(links_rel) = rest.find("links:") else {
                continue;
            };
            let end_idx = start_idx + links_rel;
            let updated = item.rewrite_entry_block(&text[start_idx..end_idx]);
            text.replace_range(start_idx..end_idx, &updated);
        }
        text
    }

    fn rewrite_entry_block(&self, block: &str) -> String {
        let mut out = Vec::new();
        let mut chapter_idx = 0usize;
        let has_agent_line = block
            .lines()
            .any(|line| line.trim_start().starts_with("agent:"));
        for line in block.lines() {
            let indent_len = line.len() - line.trim_start().len();
            let indent = &line[..indent_len];
            let trimmed = line.trim_start();
            if trimmed.starts_with("video:") {
                out.push(format!("{indent}video: \"/{}\",", self.r2_key));
            } else if trimmed.starts_with("poster:") {
                out.push(format!("{indent}poster: \"/{}\",", self.poster_r2_key));
            } else if trimmed.starts_with("r2_key:") {
                out.push(format!("{indent}r2_key: Some(\"{}\"),", self.r2_key));
            } else if trimmed.starts_with("poster_r2_key:") {
                out.push(format!(
                    "{indent}poster_r2_key: Some(\"{}\"),",
                    self.poster_r2_key
                ));
            } else if trimmed.starts_with("sha256:") {
                out.push(format!("{indent}sha256: Some(\"{}\"),", self.mp4_sha256));
            } else if trimmed.starts_with("duration_sec:") {
                out.push(format!("{indent}duration_sec: {:.1},", self.duration_sec));
            } else if trimmed.starts_with("agent:") {
                if let Some(label) = self.agent_label.as_deref() {
                    out.push(format!("{indent}agent: Some(\"{label}\"),"));
                } else {
                    out.push(format!("{indent}agent: None,"));
                }
            } else if trimmed.starts_with("prompt:") {
                out.push(line.to_owned());
                if !has_agent_line && let Some(label) = self.agent_label.as_deref() {
                    out.push(format!("{indent}agent: Some(\"{label}\"),"));
                }
            } else if trimmed.starts_with("start_sec:") {
                let val = self
                    .chapters_start_sec
                    .get(chapter_idx)
                    .copied()
                    .unwrap_or(0.0);
                chapter_idx += 1;
                out.push(format!("{indent}start_sec: {val:.1},"));
            } else {
                out.push(line.to_owned());
            }
        }
        let mut joined = out.join("\n");
        if block.ends_with('\n') {
            joined.push('\n');
        }
        joined
    }
}
