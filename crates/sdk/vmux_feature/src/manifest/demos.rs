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

impl DemoManifest {
    pub fn validate(&self) -> Result<(), ManifestError> {
        let slug = self.slug.trim();
        if slug.is_empty()
            || !slug
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
        {
            return Err(ManifestError::InvalidDemo(format!(
                "demo '{}' has invalid slug",
                self.slug
            )));
        }
        if self.title.trim().is_empty() || self.lead.trim().is_empty() {
            return Err(ManifestError::InvalidDemo(format!(
                "demo '{}' requires title and lead",
                self.slug
            )));
        }
        if self.prompt.trim().is_empty() {
            return Err(ManifestError::InvalidDemo(format!(
                "demo '{}' requires a prompt",
                self.slug
            )));
        }
        if self.prompt.to_ascii_lowercase().contains("vmux.ai") {
            return Err(ManifestError::InvalidDemo(format!(
                "demo '{}' prompt must not use self-referential vmux.ai content",
                self.slug
            )));
        }
        if let Some(url) = self.try_url.as_deref() {
            let trimmed = url.trim();
            if trimmed.is_empty()
                || !trimmed.contains("://")
                || trimmed
                    .chars()
                    .any(|ch| ch.is_whitespace() || ch.is_control())
            {
                return Err(ManifestError::InvalidDemo(format!(
                    "demo '{}' has invalid try_url '{}'",
                    self.slug, url
                )));
            }
        }
        if self.chapters.is_empty() {
            return Err(ManifestError::InvalidDemo(format!(
                "demo '{}' requires at least one chapter",
                self.slug
            )));
        }
        for chapter in &self.chapters {
            if chapter.title.trim().is_empty() {
                return Err(ManifestError::InvalidDemo(format!(
                    "demo '{}' has empty chapter title",
                    self.slug
                )));
            }
        }
        Ok(())
    }
}
