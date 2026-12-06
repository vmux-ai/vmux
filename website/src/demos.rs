use std::sync::LazyLock;

use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum DemoGroup {
    Everyday,
    Developers,
}

impl DemoGroup {
    pub const ALL: &'static [Self] = &[Self::Everyday, Self::Developers];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Everyday => "uc-group-everyday",
            Self::Developers => "uc-group-developers",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct DemoChapter {
    pub start_sec: f64,
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct DemoLink {
    pub label: String,
    pub icon: String,
    pub href: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct DemoEntry {
    pub slug: String,
    pub icon_slug: String,
    pub group: DemoGroup,
    pub tags: Vec<String>,
    pub title: String,
    pub lead: String,
    pub prompt: String,
    pub video: String,
    pub poster: String,
    #[serde(default)]
    pub r2_key: Option<String>,
    #[serde(default)]
    pub poster_r2_key: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    pub duration_sec: f64,
    pub alt: String,
    pub chapters: Vec<DemoChapter>,
    #[serde(default)]
    pub links: Vec<DemoLink>,
}

impl DemoEntry {
    pub fn video_url(&self, media_base_url: &str) -> String {
        resolve_media_url(media_base_url, self.r2_key.as_deref(), &self.video)
    }

    pub fn poster_url(&self, media_base_url: &str) -> String {
        resolve_media_url(media_base_url, self.poster_r2_key.as_deref(), &self.poster)
    }

    pub fn matches_query(&self, query: &str) -> bool {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return true;
        }
        self.title.to_ascii_lowercase().contains(&needle)
            || self.lead.to_ascii_lowercase().contains(&needle)
            || self.prompt.to_ascii_lowercase().contains(&needle)
            || self.slug.to_ascii_lowercase().contains(&needle)
            || self
                .tags
                .iter()
                .any(|tag| tag.to_ascii_lowercase().contains(&needle))
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct DemoCatalog {
    pub media_base_url: String,
    pub hero: DemoEntry,
    pub use_cases: Vec<DemoEntry>,
    #[serde(default)]
    pub feature_demos: Vec<DemoEntry>,
}

impl DemoCatalog {
    pub fn effective_media_base_url(&self) -> &str {
        option_env!("VMUX_MEDIA_BASE_URL")
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(&self.media_base_url)
    }
}

static CATALOG: LazyLock<DemoCatalog> = LazyLock::new(|| {
    ron::from_str(include_str!("../demos.ron")).expect("valid website/demos.ron manifest")
});

pub fn catalog() -> &'static DemoCatalog {
    &CATALOG
}

pub fn resolve_media_url(media_base_url: &str, r2_key: Option<&str>, fallback: &str) -> String {
    match r2_key.map(str::trim).filter(|key| !key.is_empty()) {
        Some(key) => {
            let base = media_base_url.trim().trim_end_matches('/');
            let key = key.trim_start_matches('/');
            if base.is_empty() {
                format!("/{key}")
            } else {
                format!("{base}/{key}")
            }
        }
        None => fallback.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn demo_manifest_is_valid_realistic_and_monotonic() {
        let data = catalog();
        assert!(!data.use_cases.is_empty());
        let mut slugs = BTreeSet::new();
        for entry in std::iter::once(&data.hero).chain(data.use_cases.iter()) {
            assert!(
                slugs.insert(entry.slug.as_str()),
                "duplicate demo slug {}",
                entry.slug
            );
            assert!(
                entry.duration_sec > 0.0,
                "{} must have positive duration",
                entry.slug
            );
            assert!(
                !entry.chapters.is_empty(),
                "{} must declare at least one chapter",
                entry.slug
            );
            assert!(
                !entry.prompt.to_ascii_lowercase().contains("vmux.ai"),
                "{} prompt must not use self-referential vmux.ai content",
                entry.slug
            );
            let mut prev = -1.0f64;
            for chapter in &entry.chapters {
                assert!(
                    chapter.start_sec > prev && chapter.start_sec < entry.duration_sec,
                    "{} chapter '{}' start {} must be strictly monotonic and < {}",
                    entry.slug,
                    chapter.title,
                    chapter.start_sec,
                    entry.duration_sec
                );
                prev = chapter.start_sec;
            }
        }
    }

    #[test]
    fn resolves_r2_cdn_urls_and_local_fallbacks() {
        assert_eq!(
            resolve_media_url(
                "https://media.vmux.ai/",
                Some("/demos/make-a-pr-a1b2c3d4.mp4"),
                "/vmux-demo.mp4",
            ),
            "https://media.vmux.ai/demos/make-a-pr-a1b2c3d4.mp4"
        );
        assert_eq!(
            resolve_media_url("https://media.vmux.ai", None, "/vmux-demo.mp4"),
            "/vmux-demo.mp4"
        );
    }

    #[test]
    fn query_matching_filters_by_title_slug_and_tags() {
        let pr = catalog()
            .use_cases
            .iter()
            .find(|item| item.slug == "make-a-pr")
            .unwrap();
        assert!(pr.matches_query(""));
        assert!(pr.matches_query("worktree"));
        assert!(pr.matches_query("LINEAR"));
        assert!(!pr.matches_query("chickpeas"));
    }
}
