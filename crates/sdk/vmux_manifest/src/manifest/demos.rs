use serde::{Deserialize, Serialize};

use super::ManifestError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub enum DemoCategory {
    Everyday,
    Developers,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DemoChapterManifest {
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DemoManifest {
    pub slug: String,
    pub category: DemoCategory,
    #[serde(default)]
    pub tags: Vec<String>,
    pub title: String,
    pub lead: String,
    pub prompt: String,
    #[serde(default)]
    pub try_url: Option<String>,
    pub chapters: Vec<DemoChapterManifest>,
}

pub(super) struct ValidDemoManifest;

impl TryFrom<&DemoManifest> for ValidDemoManifest {
    type Error = ManifestError;

    fn try_from(demo: &DemoManifest) -> Result<Self, Self::Error> {
        let slug = demo.slug.trim();
        if slug.is_empty()
            || !slug
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
        {
            return Err(ManifestError::InvalidDemo(format!(
                "demo '{}' has invalid slug",
                demo.slug
            )));
        }
        if demo.title.trim().is_empty() || demo.lead.trim().is_empty() {
            return Err(ManifestError::InvalidDemo(format!(
                "demo '{}' requires title and lead",
                demo.slug
            )));
        }
        if demo.prompt.trim().is_empty() {
            return Err(ManifestError::InvalidDemo(format!(
                "demo '{}' requires a prompt",
                demo.slug
            )));
        }
        if demo.prompt.to_ascii_lowercase().contains("vmux.ai") {
            return Err(ManifestError::InvalidDemo(format!(
                "demo '{}' prompt must not use self-referential vmux.ai content",
                demo.slug
            )));
        }
        if let Some(url) = demo.try_url.as_deref() {
            let trimmed = url.trim();
            if trimmed.is_empty()
                || !trimmed.contains("://")
                || trimmed
                    .chars()
                    .any(|ch| ch.is_whitespace() || ch.is_control())
            {
                return Err(ManifestError::InvalidDemo(format!(
                    "demo '{}' has invalid try_url '{}'",
                    demo.slug, url
                )));
            }
        }
        if demo.chapters.is_empty() {
            return Err(ManifestError::InvalidDemo(format!(
                "demo '{}' requires at least one chapter",
                demo.slug
            )));
        }
        for chapter in &demo.chapters {
            if chapter.title.trim().is_empty() {
                return Err(ManifestError::InvalidDemo(format!(
                    "demo '{}' has empty chapter title",
                    demo.slug
                )));
            }
        }
        Ok(Self)
    }
}
