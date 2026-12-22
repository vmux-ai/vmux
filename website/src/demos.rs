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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum DemoClient {
    Desktop,
    Tui,
    Cli,
    Mobile,
    Web,
    Service,
}

impl DemoClient {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop",
            Self::Tui => "TUI",
            Self::Cli => "CLI",
            Self::Mobile => "Mobile",
            Self::Web => "Web",
            Self::Service => "Service",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "desktop" => Ok(Self::Desktop),
            "tui" => Ok(Self::Tui),
            "cli" => Ok(Self::Cli),
            "mobile" | "ios" => Ok(Self::Mobile),
            "web" => Ok(Self::Web),
            "service" => Ok(Self::Service),
            other => Err(format!("unknown demo client '{other}'")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ClientDemoVariant {
    pub client: DemoClient,
    #[serde(default)]
    pub video: Option<String>,
    #[serde(default)]
    pub r2_key: Option<String>,
    #[serde(default)]
    pub poster: Option<String>,
    #[serde(default)]
    pub poster_r2_key: Option<String>,
    #[serde(default)]
    pub screenshot: Option<String>,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub preview_lines: Vec<String>,
    pub alt: String,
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
    #[serde(default)]
    pub agent: Option<String>,
    pub video: String,
    pub poster: String,
    #[serde(default)]
    pub r2_key: Option<String>,
    #[serde(default)]
    pub poster_r2_key: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub ui_fingerprint: Option<String>,
    pub duration_sec: f64,
    pub alt: String,
    pub chapters: Vec<DemoChapter>,
    #[serde(default)]
    pub variants: Vec<ClientDemoVariant>,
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
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return true;
        }
        self.title.to_lowercase().contains(&needle)
            || self.lead.to_lowercase().contains(&needle)
            || self.prompt.to_lowercase().contains(&needle)
            || self.slug.to_lowercase().contains(&needle)
            || self
                .tags
                .iter()
                .any(|tag| tag.to_lowercase().contains(&needle))
    }

    pub fn matches_localized_query(
        &self,
        query: &str,
        loc_title: &str,
        loc_lead: &str,
        loc_prompt: &str,
    ) -> bool {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return true;
        }
        self.matches_query(&needle)
            || loc_title.to_lowercase().contains(&needle)
            || loc_lead.to_lowercase().contains(&needle)
            || loc_prompt.to_lowercase().contains(&needle)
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

    pub fn find(&self, slug: &str) -> Option<&DemoEntry> {
        std::iter::once(&self.hero)
            .chain(self.use_cases.iter())
            .chain(self.feature_demos.iter())
            .find(|entry| entry.slug == slug)
    }

    pub fn find_recorded(&self, slug: &str) -> Option<&DemoEntry> {
        self.find(slug).filter(|entry| entry.is_recorded())
    }
}

impl DemoEntry {
    pub fn is_recorded(&self) -> bool {
        self.sha256.is_some() && !self.video.trim().is_empty()
    }
}

#[derive(Deserialize)]
struct FeatureRonPartial {
    #[serde(default)]
    demos: Vec<FeatureRonDemo>,
}

#[derive(Deserialize)]
struct FeatureRonDemo {
    slug: String,
    #[serde(default)]
    category: Option<DemoGroup>,
    #[serde(default)]
    tags: Vec<String>,
    title: String,
    lead: String,
    #[serde(default)]
    prompt: String,
    #[serde(default)]
    chapters: Vec<FeatureRonChapter>,
}

#[derive(Deserialize)]
struct FeatureRonChapter {
    title: String,
    detail: String,
}

static CATALOG: LazyLock<DemoCatalog> = LazyLock::new(|| {
    let ron_options = ron::Options::default()
        .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    let mut catalog: DemoCatalog = ron_options
        .from_str(include_str!("../demos.ron"))
        .expect("valid website/demos.ron manifest");
    for (crate_name, raw) in crate::generated::FEATURE_RON_DEMOS_SOURCES {
        let Ok(partial) = ron_options.from_str::<FeatureRonPartial>(raw) else {
            continue;
        };
        for demo in partial.demos {
            if catalog.find(&demo.slug).is_some() {
                continue;
            }
            let chapter_count = demo.chapters.len().max(1);
            let duration_sec = (chapter_count as f64 * 6.0).max(6.0);
            let chapters = demo
                .chapters
                .into_iter()
                .enumerate()
                .map(|(idx, ch)| DemoChapter {
                    start_sec: idx as f64 * 6.0,
                    title: ch.title,
                    detail: ch.detail,
                })
                .collect();
            let icon_slug = crate_name
                .strip_prefix("vmux_")
                .unwrap_or(crate_name)
                .to_string();
            catalog.feature_demos.push(DemoEntry {
                slug: demo.slug,
                icon_slug,
                group: demo.category.unwrap_or(DemoGroup::Everyday),
                tags: demo.tags,
                title: demo.title.clone(),
                lead: demo.lead,
                prompt: demo.prompt,
                agent: None,
                video: String::new(),
                poster: String::new(),
                r2_key: None,
                poster_r2_key: None,
                sha256: None,
                ui_fingerprint: None,
                duration_sec,
                alt: demo.title,
                chapters,
                variants: Vec::new(),
                links: Vec::new(),
            });
        }
    }
    catalog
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
        let shopping = catalog()
            .use_cases
            .iter()
            .find(|item| item.slug == "shopping")
            .unwrap();
        assert!(shopping.matches_query("MacBook"));
        assert!(shopping.matches_query("ai"));
        let bike = catalog()
            .use_cases
            .iter()
            .find(|item| item.slug == "build-a-bike")
            .unwrap();
        assert!(bike.matches_query("Blue Lug"));
        assert!(bike.matches_query("bike"));
        let snow = catalog()
            .use_cases
            .iter()
            .find(|item| item.slug == "snowboard-weekend")
            .unwrap();
        assert!(snow.matches_query("snowfall"));
        assert!(snow.matches_query("Niseko"));
    }

    #[derive(Deserialize)]
    struct ScenarioCatalog {
        agents: Vec<ScenarioAgent>,
        demos: Vec<ScenarioDemo>,
        screenshots: Vec<ScenarioShot>,
    }

    #[derive(Deserialize)]
    struct ScenarioAgent {
        id: String,
    }

    #[derive(Deserialize)]
    struct ScenarioDemo {
        slug: String,
        #[serde(default)]
        space_name: Option<String>,
        #[serde(default)]
        search_engine: Option<String>,
        #[serde(default)]
        agent: Option<String>,
        #[serde(default)]
        boot_vm: bool,
        #[serde(default)]
        bookmarks: Vec<ron::Value>,
        steps: Vec<ScenarioStep>,
    }

    #[derive(Deserialize)]
    struct ScenarioStep {
        action: String,
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        prompt: Option<String>,
        #[serde(default)]
        panes: Vec<ScenarioPane>,
        #[serde(default)]
        terminal_command: Option<String>,
        #[serde(default)]
        preserve_terminal: bool,
        #[serde(default)]
        weights: Vec<f64>,
        #[serde(default)]
        column_weights: Vec<f64>,
    }

    #[derive(Deserialize)]
    struct ScenarioPane {
        url: String,
        kind: String,
    }

    #[derive(Deserialize)]
    struct ScenarioShot {
        slug: String,
        output: String,
    }

    #[test]
    fn declarative_ron_scenarios_enforce_zero_idle_panes_and_agent_balance() {
        let spec: ScenarioCatalog = ron::from_str(include_str!("../demo-scenarios.ron"))
            .expect("valid website/demo-scenarios.ron");
        let data = catalog();
        let forbidden = [
            "google.com/search",
            "youtube.com/results",
            "consent.google.com",
            "consent.youtube.com",
        ];
        let forbidden_prompt_phrases = [
            "without calling tools",
            "without running any tools",
            "reply in english only",
            "no japanese",
            "short english bullets",
        ];
        let agent_ids: BTreeSet<&str> = spec.agents.iter().map(|a| a.id.as_str()).collect();
        let mut counts = std::collections::BTreeMap::<&str, usize>::new();
        let mut engine_counts = std::collections::BTreeMap::<&str, usize>::new();
        let mut external_host_owners = std::collections::BTreeMap::<String, &str>::new();
        let mut seen_r2_keys = std::collections::BTreeMap::<&str, &str>::new();
        for entry in std::iter::once(&data.hero)
            .chain(data.use_cases.iter())
            .chain(data.feature_demos.iter().filter(|d| d.sha256.is_some()))
        {
            if let Some(key) = entry.r2_key.as_deref()
                && let Some(prev) = seen_r2_keys.insert(key, entry.slug.as_str())
            {
                panic!(
                    "demo '{}' reuses placeholder r2_key '{}' already owned by '{}' — every manifest demo needs its own recorded video",
                    entry.slug, key, prev
                );
            }
        }
        const PLANETS: &[&str] = &[
            "mercury", "venus", "earth", "mars", "jupiter", "saturn", "uranus", "neptune", "pluto",
            "ceres", "makemake", "eris", "haumea",
        ];
        for demo in &spec.demos {
            let space = demo
                .space_name
                .as_deref()
                .map(str::trim)
                .unwrap_or_default();
            assert!(
                !space.is_empty() && !PLANETS.contains(&space.to_ascii_lowercase().as_str()),
                "demo '{}' must specify a meaningful non-planet space_name (got '{space}')",
                demo.slug
            );
            assert!(
                data.find(&demo.slug).is_some(),
                "scenario '{}' must exist in website/demos.ron",
                demo.slug
            );
            if let Some(engine) = demo.search_engine.as_deref() {
                *engine_counts.entry(engine).or_default() += 1;
            }
            if let Some(agent) = demo.agent.as_deref() {
                assert!(agent_ids.contains(agent), "unknown agent '{agent}'");
                *counts.entry(agent).or_default() += 1;
            }
            let mut ran_terminal = false;
            let mut urls = Vec::new();
            let mut actions = BTreeSet::new();
            for (idx, step) in demo.steps.iter().enumerate() {
                actions.insert(step.action.as_str());
                if let Some(prompt) = step.prompt.as_deref() {
                    let lower = prompt.to_ascii_lowercase();
                    for phrase in forbidden_prompt_phrases {
                        assert!(
                            !lower.contains(phrase),
                            "{} step {} uses synthetic meta-prompt phrase '{phrase}'",
                            demo.slug,
                            idx + 1
                        );
                    }
                }
                if let Some(url) = step.url.as_deref() {
                    urls.push(url);
                }
                let has_term = step.panes.iter().any(|p| p.kind == "terminal");
                let has_cmd = step
                    .terminal_command
                    .as_deref()
                    .is_some_and(|c| !c.trim().is_empty());
                if has_cmd {
                    ran_terminal = true;
                }
                if let Some(cmd) = step.terminal_command.as_deref() {
                    assert!(
                        !cmd.trim_start().starts_with("printf "),
                        "{} step {} uses fake printf slogan instead of a real terminal command",
                        demo.slug,
                        idx + 1
                    );
                }
                assert!(
                    !has_term || has_cmd,
                    "{} step {} opens terminal without terminal_command",
                    demo.slug,
                    idx + 1
                );
                assert!(
                    !step.preserve_terminal || ran_terminal,
                    "{} step {} preserves terminal before any command ran",
                    demo.slug,
                    idx + 1
                );
                for (field, pair) in [
                    ("weights", &step.weights),
                    ("column_weights", &step.column_weights),
                ] {
                    if let Some((&first, rest)) = pair.split_first() {
                        assert!(
                            first.is_finite()
                                && first > 0.0
                                && rest
                                    .iter()
                                    .all(|&w| w.is_finite() && w > 0.0 && (w - first).abs() < 1e-6),
                            "{} step {} must use equal 50:50 {field} (got {pair:?})",
                            demo.slug,
                            idx + 1
                        );
                    }
                }
                for p in &step.panes {
                    urls.push(p.url.as_str());
                }
            }
            let mut demo_hosts = BTreeSet::new();
            for url in &urls {
                for pat in forbidden {
                    assert!(
                        !url.contains(pat),
                        "{} uses consent-walled URL {url}",
                        demo.slug
                    );
                }
                if let Some(rest) = url
                    .strip_prefix("https://")
                    .or_else(|| url.strip_prefix("http://"))
                    && let Some(host) = rest.split('/').next()
                {
                    let clean = host.trim_start_matches("www.");
                    if clean != "duckduckgo.com" && !clean.starts_with("127.0.0.1") {
                        demo_hosts.insert(clean.to_ascii_lowercase());
                    }
                }
            }
            for host in demo_hosts {
                if let Some(prev_slug) = external_host_owners.insert(host.clone(), &demo.slug) {
                    panic!(
                        "external host '{host}' is repeated across demos '{prev_slug}' and '{}' — every demo must feature a distinct website",
                        demo.slug
                    );
                }
            }
            if demo.slug == "containers" {
                assert!(demo.boot_vm, "containers demo must set boot_vm: true");
                assert!(urls.iter().any(|u| u.contains("127.0.0.1:8080")));
            }
            if demo.slug == "shopping" {
                assert!(urls.iter().any(|u| u.contains("/shop/buy-")));
            }
            if demo.slug == "layout" {
                for req in ["create_space", "add_tab", "open_in_new_stack"] {
                    assert!(actions.contains(req), "layout demo must include '{req}'");
                }
            }
            if demo.slug == "browser" {
                for req in ["browser_fill", "browser_click"] {
                    assert!(
                        actions.contains(req),
                        "browser demo must use real interactive '{req}' step"
                    );
                }
            }
            if demo.slug != "bookmarks" {
                assert!(
                    demo.bookmarks.is_empty(),
                    "demo '{}' must not seed arbitrary bookmarks over default vmux:// pins",
                    demo.slug
                );
            }
            if demo.slug == "framework" {
                assert!(urls.iter().any(|u| u.contains("vmux://debug/")));
                assert!(urls.iter().any(|u| u.contains("vmux://ui/")));
                assert!(urls.iter().any(|u| u.contains("vmux://terminal/")));
            }
        }
        let total: usize = counts.values().sum();
        for id in &agent_ids {
            let n = counts.get(id).copied().unwrap_or(0);
            assert!(n >= 1, "agent '{id}' must be used in at least one demo");
            assert!(
                n * 100 <= total * 45,
                "agent '{id}' over-represented ({n}/{total})"
            );
        }
        let engine_total: usize = engine_counts.values().sum();
        for engine in ["duckduckgo", "brave", "bing", "google"] {
            let n = engine_counts.get(engine).copied().unwrap_or(0);
            assert!(
                n >= 1,
                "search engine '{engine}' must be represented in demo scenarios"
            );
            assert!(
                n * 100 <= engine_total * 45,
                "search engine '{engine}' over-represented ({n}/{engine_total})"
            );
        }
        assert!(
            spec.screenshots
                .iter()
                .any(|s| s.slug == "feature-simulator" && s.output.ends_with(".png"))
        );
        assert!(
            spec.screenshots
                .iter()
                .any(|s| s.slug == "feature-tools-acp" && s.output.ends_with(".png"))
        );
        assert!(
            spec.screenshots
                .iter()
                .any(|s| s.slug == "feature-http" && s.output.ends_with(".png"))
        );
        assert!(
            spec.screenshots
                .iter()
                .any(|s| s.slug == "feature-sql" && s.output.ends_with(".png"))
        );
    }

    #[test]
    fn build_script_discovers_feature_ron_demos_and_merges_them_into_catalog() {
        assert!(
            !crate::generated::FEATURE_RON_DEMOS_SOURCES.is_empty(),
            "website/build.rs must discover crates/**/src/vmux.ron demos"
        );
        let data = catalog();
        let ron_options = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
        for (_, raw) in crate::generated::FEATURE_RON_DEMOS_SOURCES {
            if let Ok(partial) = ron_options.from_str::<FeatureRonPartial>(raw) {
                for demo in partial.demos {
                    assert!(
                        data.find(&demo.slug).is_some(),
                        "vmux.ron demo '{}' must be merged into website catalog",
                        demo.slug
                    );
                }
            }
        }
        for entry in std::iter::once(&data.hero)
            .chain(data.use_cases.iter())
            .chain(data.feature_demos.iter())
        {
            if entry.sha256.is_none() {
                assert!(
                    entry.video.is_empty() && entry.r2_key.is_none(),
                    "unrecorded demo '{}' must not synthesize placeholder media URLs",
                    entry.slug
                );
            }
        }
    }
}
