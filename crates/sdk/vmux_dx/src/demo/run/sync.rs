use std::collections::BTreeMap;

use ron::extensions::Extensions;
use serde::{Deserialize, Serialize};

use super::telemetry::DemoTelemetry;

#[derive(Deserialize)]
struct ManifestFile {
    #[serde(default)]
    hero: Option<ManifestDemoEntry>,
    #[serde(default)]
    use_cases: Vec<ManifestDemoEntry>,
    #[serde(default)]
    features: Vec<ManifestDemoEntry>,
    #[serde(default)]
    feature_demos: Vec<ManifestDemoEntry>,
    #[serde(default)]
    demos: Vec<ManifestDemoEntry>,
}

#[derive(Deserialize)]
struct ManifestDemoEntry {
    slug: String,
    #[serde(default)]
    chapters: Vec<ron::Value>,
    #[serde(default)]
    ui_fingerprint: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ManifestSummary {
    pub chapter_counts: BTreeMap<String, usize>,
    pub ui_fingerprints: BTreeMap<String, String>,
}

impl From<&str> for ManifestSummary {
    fn from(text: &str) -> Self {
        if let Ok(parsed) = ron::Options::default()
            .with_default_extension(Extensions::IMPLICIT_SOME)
            .from_str::<ManifestFile>(text)
        {
            let mut chapter_counts = BTreeMap::new();
            let mut ui_fingerprints = BTreeMap::new();
            for demo in parsed
                .hero
                .into_iter()
                .chain(parsed.use_cases)
                .chain(parsed.features)
                .chain(parsed.feature_demos)
                .chain(parsed.demos)
                .filter(|demo| !demo.slug.trim().is_empty())
            {
                if let Some(fp) = demo.ui_fingerprint.filter(|s| !s.trim().is_empty()) {
                    ui_fingerprints.insert(demo.slug.clone(), fp);
                }
                chapter_counts.insert(demo.slug, demo.chapters.len());
            }
            if !chapter_counts.is_empty() {
                return Self {
                    chapter_counts,
                    ui_fingerprints,
                };
            }
        }
        let mut chapter_counts = BTreeMap::new();
        let mut ui_fingerprints = BTreeMap::new();
        let mut current_slug: Option<String> = None;
        let mut in_chapters = false;
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if let Some(rest) = line.strip_prefix("slug:") {
                let value = rest.trim().trim_end_matches(',').trim_matches('"');
                if !value.is_empty() {
                    current_slug = Some(value.to_owned());
                    chapter_counts.entry(value.to_owned()).or_insert(0);
                    in_chapters = false;
                }
            } else if let Some(rest) = line.strip_prefix("ui_fingerprint:") {
                let trimmed = rest.trim().trim_end_matches(',');
                let cleaned = trimmed
                    .strip_prefix("Some(\"")
                    .and_then(|s| s.strip_suffix("\")"))
                    .or_else(|| trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')));
                if let (Some(slug), Some(fp)) = (current_slug.as_deref(), cleaned)
                    && !fp.is_empty()
                {
                    ui_fingerprints.insert(slug.to_owned(), fp.to_owned());
                }
            } else if let Some(rest) = line.strip_prefix("chapters:") {
                in_chapters = !rest.trim().starts_with("[]");
            } else if in_chapters && line.starts_with(']') {
                in_chapters = false;
            } else if in_chapters
                && line.contains("start_sec:")
                && let Some(slug) = current_slug.as_deref()
                && let Some(count) = chapter_counts.get_mut(slug)
            {
                *count += 1;
            }
        }
        Self {
            chapter_counts,
            ui_fingerprints,
        }
    }
}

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
    #[serde(default)]
    pub ui_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telemetry: Option<DemoTelemetry>,
}

pub(crate) struct ManifestRewrite<'a> {
    pub source: &'a str,
    pub manifest: &'a [RecordedDemo],
}

impl From<ManifestRewrite<'_>> for String {
    fn from(ManifestRewrite { source, manifest }: ManifestRewrite<'_>) -> Self {
        let mut text = source.to_owned();
        for item in manifest {
            let needle = format!("slug: \"{}\",", item.slug);
            let mut offset = 0usize;
            let mut start_idx = None;
            for line in text.split_inclusive('\n') {
                if line.trim() == needle {
                    start_idx = Some(offset);
                    break;
                }
                offset += line.len();
            }
            let Some(start_idx) = start_idx else {
                continue;
            };
            let mut end_idx = text.len();
            let mut lines = text
                .get(start_idx..)
                .unwrap_or_default()
                .split_inclusive('\n');
            if let Some(first) = lines.next() {
                let slug_indent = first.len() - first.trim_start().len();
                let mut cursor = start_idx + first.len();
                for line in lines {
                    let indent = line.len() - line.trim_start().len();
                    let trimmed = line.trim_start();
                    if trimmed.starts_with("links:")
                        || trimmed.starts_with("variants:")
                        || trimmed.starts_with("slug:")
                        || (trimmed.starts_with(')') && indent < slug_indent)
                    {
                        end_idx = cursor;
                        break;
                    }
                    cursor += line.len();
                }
            }
            let Some(block) = text.get(start_idx..end_idx) else {
                continue;
            };
            let updated = Self::from(EntryRewrite { item, block });
            text.replace_range(start_idx..end_idx, &updated);
        }
        text
    }
}

struct EntryRewrite<'a> {
    item: &'a RecordedDemo,
    block: &'a str,
}

impl From<EntryRewrite<'_>> for String {
    fn from(EntryRewrite { item, block }: EntryRewrite<'_>) -> Self {
        let mut out = Vec::new();
        let mut chapter_idx = 0usize;
        let has_agent_line = block
            .lines()
            .any(|line| line.trim_start().starts_with("agent:"));
        let has_fp_line = block
            .lines()
            .any(|line| line.trim_start().starts_with("ui_fingerprint:"));
        for line in block.lines() {
            let indent_len = line.len() - line.trim_start().len();
            let indent = line.get(..indent_len).unwrap_or_default();
            let trimmed = line.trim_start();
            if trimmed.starts_with("video:") {
                out.push(format!("{indent}video: \"/{}\",", item.r2_key));
            } else if trimmed.starts_with("poster:") {
                out.push(format!("{indent}poster: \"/{}\",", item.poster_r2_key));
            } else if trimmed.starts_with("r2_key:") {
                out.push(format!("{indent}r2_key: Some(\"{}\"),", item.r2_key));
            } else if trimmed.starts_with("poster_r2_key:") {
                out.push(format!(
                    "{indent}poster_r2_key: Some(\"{}\"),",
                    item.poster_r2_key
                ));
            } else if trimmed.starts_with("sha256:") {
                out.push(format!("{indent}sha256: Some(\"{}\"),", item.mp4_sha256));
                if !has_fp_line && let Some(fp) = item.ui_fingerprint.as_deref() {
                    out.push(format!("{indent}ui_fingerprint: Some(\"{fp}\"),"));
                }
            } else if trimmed.starts_with("ui_fingerprint:") {
                if let Some(fp) = item.ui_fingerprint.as_deref() {
                    out.push(format!("{indent}ui_fingerprint: Some(\"{fp}\"),"));
                } else {
                    out.push(line.to_owned());
                }
            } else if trimmed.starts_with("duration_sec:") {
                out.push(format!("{indent}duration_sec: {:.1},", item.duration_sec));
            } else if trimmed.starts_with("agent:") {
                if let Some(label) = item.agent_label.as_deref() {
                    out.push(format!("{indent}agent: Some(\"{label}\"),"));
                } else {
                    out.push(format!("{indent}agent: None,"));
                }
            } else if trimmed.starts_with("prompt:") {
                out.push(line.to_owned());
                if !has_agent_line && let Some(label) = item.agent_label.as_deref() {
                    out.push(format!("{indent}agent: Some(\"{label}\"),"));
                }
            } else if trimmed.starts_with("start_sec:") {
                let val = item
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_matches_exact_slug_line_and_ignores_icon_slug() {
        let source = concat!(
            "    hero: (\n",
            "        slug: \"hero\",\n",
            "        icon_slug: \"make-a-pr\",\n",
            "        prompt: \"hero prompt\",\n",
            "        agent: Some(\"Old\"),\n",
            "        video: \"/demos/hero-old.mp4\",\n",
            "        poster: \"/demos/hero-old.jpg\",\n",
            "        r2_key: Some(\"demos/hero-old.mp4\"),\n",
            "        poster_r2_key: Some(\"demos/hero-old.jpg\"),\n",
            "        sha256: Some(\"old\"),\n",
            "        duration_sec: 10.0,\n",
            "        links: [],\n",
            "    ),\n",
            "    use_cases: [\n",
            "        (\n",
            "            slug: \"make-a-pr\",\n",
            "            icon_slug: \"make-a-pr\",\n",
            "            prompt: \"pr prompt\",\n",
            "            video: \"/demos/pr-old.mp4\",\n",
            "            poster: \"/demos/pr-old.jpg\",\n",
            "            r2_key: Some(\"demos/pr-old.mp4\"),\n",
            "            poster_r2_key: Some(\"demos/pr-old.jpg\"),\n",
            "            sha256: Some(\"old\"),\n",
            "            duration_sec: 10.0,\n",
            "            links: [],\n",
            "        ),\n",
            "    ],\n",
        );
        let manifest = vec![
            RecordedDemo {
                slug: "hero".into(),
                raw_duration_sec: 22.1,
                duration_sec: 22.1,
                chapters_start_sec: vec![0.0],
                mp4_path: String::new(),
                mp4_bytes: 0,
                mp4_sha256: "herosha".into(),
                r2_key: "demos/hero-new.mp4".into(),
                poster_path: String::new(),
                poster_bytes: 0,
                poster_r2_key: "demos/hero-new.jpg".into(),
                audit_path: String::new(),
                agent_id: Some("mistral-vibe".into()),
                agent_label: Some("Mistral Vibe".into()),
                ui_fingerprint: Some("a1b2c3d4e5f60718".into()),
                telemetry: None,
            },
            RecordedDemo {
                slug: "make-a-pr".into(),
                raw_duration_sec: 22.0,
                duration_sec: 22.0,
                chapters_start_sec: vec![0.0],
                mp4_path: String::new(),
                mp4_bytes: 0,
                mp4_sha256: "prsha".into(),
                r2_key: "demos/make-a-pr-new.mp4".into(),
                poster_path: String::new(),
                poster_bytes: 0,
                poster_r2_key: "demos/make-a-pr-new.jpg".into(),
                audit_path: String::new(),
                agent_id: Some("codex".into()),
                agent_label: Some("Codex".into()),
                ui_fingerprint: None,
                telemetry: None,
            },
        ];
        let synced = String::from(ManifestRewrite {
            source,
            manifest: manifest.as_slice(),
        });
        assert!(synced.contains("ui_fingerprint: Some(\"a1b2c3d4e5f60718\"),"));
        assert!(synced.contains("slug: \"hero\",\n        icon_slug: \"make-a-pr\",\n        prompt: \"hero prompt\",\n        agent: Some(\"Mistral Vibe\"),\n        video: \"/demos/hero-new.mp4\","));
        assert!(synced.contains("slug: \"make-a-pr\",\n            icon_slug: \"make-a-pr\",\n            prompt: \"pr prompt\",\n            agent: Some(\"Codex\"),\n            video: \"/demos/make-a-pr-new.mp4\","));
    }

    #[test]
    fn sync_preserves_client_variant_media_fields() {
        let source = concat!(
            "        (\n",
            "            slug: \"git-review\",\n",
            "            prompt: \"review\",\n",
            "            video: \"/demos/git-old.mp4\",\n",
            "            poster: \"/demos/git-old.jpg\",\n",
            "            r2_key: Some(\"demos/git-old.mp4\"),\n",
            "            poster_r2_key: Some(\"demos/git-old.jpg\"),\n",
            "            sha256: Some(\"old\"),\n",
            "            duration_sec: 10.0,\n",
            "            variants: [\n",
            "                (\n",
            "                    client: Tui,\n",
            "                    video: Some(\"/demos/git-tui.mp4\"),\n",
            "                    r2_key: Some(\"demos/git-tui.mp4\"),\n",
            "                ),\n",
            "            ],\n",
            "            links: [],\n",
            "        ),\n",
        );
        let manifest = vec![RecordedDemo {
            slug: "git-review".into(),
            raw_duration_sec: 18.0,
            duration_sec: 18.0,
            chapters_start_sec: vec![0.0],
            mp4_path: String::new(),
            mp4_bytes: 0,
            mp4_sha256: "newsha".into(),
            r2_key: "demos/git-new.mp4".into(),
            poster_path: String::new(),
            poster_bytes: 0,
            poster_r2_key: "demos/git-new.jpg".into(),
            audit_path: String::new(),
            agent_id: None,
            agent_label: None,
            ui_fingerprint: None,
            telemetry: None,
        }];
        let synced = String::from(ManifestRewrite {
            source,
            manifest: manifest.as_slice(),
        });
        assert!(synced.contains("r2_key: Some(\"demos/git-new.mp4\"),"));
        assert!(synced.contains("video: Some(\"/demos/git-tui.mp4\"),"));
        assert!(synced.contains("r2_key: Some(\"demos/git-tui.mp4\"),"));
    }

    #[test]
    fn manifest_summary_parses_implicit_some_and_explicit_some_identically() {
        let explicit = ManifestSummary::from(
            r#"(
                hero: Some((
                    slug: "hero",
                    ui_fingerprint: Some("abc123"),
                    chapters: [(start_sec: 0.0)],
                )),
                features: [(
                    slug: "terminal",
                    ui_fingerprint: Some("def456"),
                    chapters: [(start_sec: 0.0), (start_sec: 4.0)],
                )],
            )"#,
        );
        let implicit = ManifestSummary::from(
            r#"(
                hero: (
                    slug: "hero",
                    ui_fingerprint: "abc123",
                    chapters: [(start_sec: 0.0)],
                ),
                features: [(
                    slug: "terminal",
                    ui_fingerprint: "def456",
                    chapters: [(start_sec: 0.0), (start_sec: 4.0)],
                )],
            )"#,
        );
        assert_eq!(explicit, implicit);
        assert_eq!(implicit.chapter_counts.get("hero"), Some(&1));
        assert_eq!(implicit.chapter_counts.get("terminal"), Some(&2));
        assert_eq!(
            implicit.ui_fingerprints.get("hero").map(String::as_str),
            Some("abc123")
        );
    }
}
