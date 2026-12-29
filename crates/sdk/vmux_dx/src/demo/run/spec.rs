use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::str::FromStr;

use ron::error::SpannedError;
use ron::extensions::Extensions;
use serde::Deserialize;

use super::batch::ScreenshotValidator;
use super::browser_actions::{BrowserStepValidator, DemoScenarioRules};
use super::knowledge_actions::KnowledgeStepValidator;
use super::quality::StepExpect;
pub(crate) use super::sync::ManifestSummary;
use super::telemetry::ResourceBudget;

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct ScenarioCatalog {
    pub defaults: ScenarioDefaults,
    pub agents: Vec<AgentSpec>,
    pub demos: Vec<DemoSpec>,
    #[serde(default)]
    pub screenshots: Vec<ScreenshotSpec>,
}

impl FromStr for ScenarioCatalog {
    type Err = SpannedError;

    fn from_str(source: &str) -> Result<Self, Self::Err> {
        ron::Options::default()
            .with_default_extension(Extensions::IMPLICIT_SOME)
            .from_str(source)
    }
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct ScenarioDefaults {
    pub target_duration_sec: f64,
    pub max_width: u32,
    pub profile: String,
    pub appearance_mode: String,
    pub appearance_preset: String,
    pub locale: String,
    #[serde(default)]
    pub r2_bucket: String,
    #[serde(default)]
    pub media_base_url: String,
    pub desktop_binary: String,
    pub cli_binary: String,
    pub internal_scheme: String,
    #[serde(default)]
    pub forbidden_url_patterns: Vec<String>,
    #[serde(default)]
    pub watch_paths: Vec<String>,
    #[serde(default)]
    pub wallpaper: Option<String>,
    #[serde(default)]
    pub resource_budget: Option<ResourceBudget>,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct AgentSpec {
    pub id: String,
    pub label: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct SeedNote {
    pub filename: String,
    pub content: String,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct BookmarkSeed {
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub folder: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct PaneSpec {
    pub url: String,
    pub kind: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct StepSpec {
    pub action: String,
    #[serde(default)]
    pub mark: bool,
    #[serde(default)]
    pub hold_sec: f64,
    #[serde(default)]
    pub max_wait_sec: f64,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default)]
    pub space_name: Option<String>,
    #[serde(default)]
    pub tab_name: Option<String>,
    #[serde(default)]
    pub weights: Vec<f64>,
    #[serde(default)]
    pub column_weights: Vec<f64>,
    #[serde(default)]
    pub panes: Vec<PaneSpec>,
    #[serde(default)]
    pub tab_panes: Vec<PaneSpec>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub direction: Option<String>,
    #[serde(default)]
    pub terminal_command: Option<String>,
    #[serde(default)]
    pub preserve_terminal: bool,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub match_text: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub submit: bool,
    #[serde(default)]
    pub scroll_delta: Option<i32>,
    #[serde(default)]
    pub scroll_to: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub capture_output: Option<String>,
    #[serde(default)]
    pub capture_slug: Option<String>,
    #[serde(default)]
    pub expect: Option<StepExpect>,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct DemoSpec {
    pub slug: String,
    #[serde(default)]
    pub space_name: Option<String>,
    #[serde(default)]
    pub search_engine: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub use_repo_cwd: bool,
    #[serde(default)]
    pub seed_git_repo: bool,
    #[serde(default)]
    pub boot_vm: bool,
    #[serde(default)]
    pub seed_note: Option<SeedNote>,
    #[serde(default)]
    pub bookmarks: Vec<BookmarkSeed>,
    #[serde(default)]
    pub watch_paths: Vec<String>,
    #[serde(default)]
    pub resource_budget: Option<ResourceBudget>,
    pub steps: Vec<StepSpec>,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct ScreenshotSpec {
    pub slug: String,
    #[serde(default)]
    pub space_name: Option<String>,
    pub url: String,
    #[serde(rename = "kind")]
    pub _kind: String,
    pub output: String,
    #[serde(default)]
    pub wait_sec: f64,
    #[serde(default)]
    pub pre_urls: Vec<String>,
    #[serde(default)]
    pub bookmark_folders: Vec<String>,
    #[serde(default)]
    pub bookmarks: Vec<BookmarkSeed>,
    #[serde(default)]
    pub seed_notes: Vec<SeedNote>,
    #[serde(default)]
    pub seed_tasks: Vec<SeedNote>,
    #[serde(default)]
    pub seed_git_repo: bool,
    #[serde(default)]
    pub terminal_command: Option<String>,
    #[serde(default)]
    pub command_bar_mode: Option<String>,
    #[serde(default)]
    pub settings: Vec<(String, String)>,
    #[serde(default)]
    pub split_url: Option<String>,
    #[serde(default)]
    pub split_kind: Option<String>,
    #[serde(default)]
    pub mcp_ron: Option<String>,
    #[serde(default)]
    pub seed_extensions: bool,
    #[serde(default)]
    pub seed_vault: bool,
    #[serde(default)]
    pub mock_http: bool,
    #[serde(default)]
    pub steps: Vec<StepSpec>,
    #[serde(default)]
    pub expect: Option<StepExpect>,
}

pub(crate) struct CatalogSettingsRon(pub(crate) String);

impl From<(&ScenarioCatalog, Option<&str>)> for CatalogSettingsRon {
    fn from((catalog, search_engine): (&ScenarioCatalog, Option<&str>)) -> Self {
        let mut acp_lines = Vec::new();
        for agent in &catalog.agents {
            let args_ron: Vec<String> = agent
                .args
                .iter()
                .map(|arg| serde_json::to_string(arg).unwrap_or_else(|_| "\"\"".into()))
                .collect();
            acp_lines.push(format!(
                "            (id: \"{}\", name: \"{}\", command: \"{}\", args: [{}]),",
                agent.id,
                agent.label,
                agent.command,
                args_ron.join(", ")
            ));
        }
        let engine = search_engine.unwrap_or("google");
        Self(format!(
            "(\n    appearance: (\n        mode: {},\n        preset: {},\n        locale: \"{}\",\n    ),\n    browser: (\n        search_engine: \"{}\",\n    ),\n    agent: (\n        acp: [\n{}\n        ],\n    ),\n)\n",
            catalog.defaults.appearance_mode,
            catalog.defaults.appearance_preset,
            catalog.defaults.locale,
            engine,
            acp_lines.join("\n")
        ))
    }
}

#[derive(Debug)]
pub(crate) struct ValidatedCatalog(());

impl TryFrom<(&ScenarioCatalog, &ManifestSummary)> for ValidatedCatalog {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((catalog, manifest): (&ScenarioCatalog, &ManifestSummary)) -> crate::Result<Self> {
        let mut errors = Vec::new();
        let agent_ids: BTreeSet<&str> = catalog.agents.iter().map(|a| a.id.as_str()).collect();
        for agent in &catalog.agents {
            if agent.command.starts_with("/Users/") || agent.command.starts_with("/home/") {
                errors.push(format!(
                    "agent '{}' uses non-portable personal path '{}'",
                    agent.id, agent.command
                ));
            }
        }
        let mut agent_counts: BTreeMap<&str, usize> = BTreeMap::new();
        let mut seen_slugs = BTreeSet::new();
        let mut external_host_owners: BTreeMap<String, &str> = BTreeMap::new();
        for demo in &catalog.demos {
            if demo.slug.trim().is_empty() {
                errors.push("demo entry has empty slug".into());
                continue;
            }
            if !seen_slugs.insert(demo.slug.as_str()) {
                errors.push(format!("[{}] duplicate demo slug", demo.slug));
            }
            errors.extend(SpaceNameError::from((demo.space_name.as_deref(), demo.slug.as_str())).0);
            let DemoValidation(used_agent, hosts, demo_errors) = DemoValidation::from((
                demo,
                &agent_ids,
                manifest,
                catalog.defaults.forbidden_url_patterns.as_slice(),
            ));
            if let Some(agent) = used_agent {
                *agent_counts.entry(agent).or_default() += 1;
            }
            for host in hosts {
                if let Some(prev) = external_host_owners.insert(host.clone(), demo.slug.as_str()) {
                    errors.push(format!(
                        "[{}] repeats external host '{host}' already used by '{prev}'",
                        demo.slug
                    ));
                }
            }
            errors.extend(demo_errors);
        }
        for slug in manifest.chapter_counts.keys() {
            if !seen_slugs.contains(slug.as_str()) {
                errors.push(format!(
                    "[{slug}] declared in demos manifest but missing from demo-scenarios.ron"
                ));
            }
        }
        let mut seen_shots = BTreeSet::new();
        for shot in &catalog.screenshots {
            errors.extend(Vec::from(ScreenshotValidator(shot, &mut seen_shots)));
            if shot.space_name.is_some() {
                errors.extend(
                    SpaceNameError::from((shot.space_name.as_deref(), shot.slug.as_str())).0,
                );
            }
        }
        let total: usize = agent_counts.values().sum();
        if total >= agent_ids.len() && !agent_ids.is_empty() {
            for id in &agent_ids {
                let count = agent_counts.get(id).copied().unwrap_or(0);
                if count == 0 {
                    errors.push(format!("multi-agent balance: unused provider '{id}'"));
                } else if count * 100 > total * 45 {
                    errors.push(format!(
                        "multi-agent balance: '{id}' used in {count}/{total}"
                    ));
                }
            }
        }
        if !errors.is_empty() {
            return Err(format!("Demo validation failed:\n- {}", errors.join("\n- ")).into());
        }
        Ok(Self(()))
    }
}

struct SpaceNameError(Option<String>);

impl From<(Option<&str>, &str)> for SpaceNameError {
    fn from((name, slug): (Option<&str>, &str)) -> Self {
        const PLANET_NAMES: &[&str] = &[
            "mercury", "venus", "earth", "mars", "jupiter", "saturn", "uranus", "neptune", "pluto",
            "ceres", "makemake", "eris", "haumea",
        ];
        match name.map(str::trim) {
            None | Some("") => Self(Some(format!("[{slug}] requires a meaningful space_name"))),
            Some(value) if PLANET_NAMES.contains(&value.to_ascii_lowercase().as_str()) => {
                Self(Some(format!(
                    "[{slug}] uses planet space_name '{value}'; choose a domain name instead"
                )))
            }
            Some(_) => Self(None),
        }
    }
}

struct DemoValidation<'a>(Option<&'a str>, BTreeSet<String>, Vec<String>);

impl<'a> From<(&'a DemoSpec, &BTreeSet<&str>, &ManifestSummary, &[String])> for DemoValidation<'a> {
    fn from(
        (demo, agent_ids, manifest, forbidden): (
            &'a DemoSpec,
            &BTreeSet<&str>,
            &ManifestSummary,
            &[String],
        ),
    ) -> Self {
        let slug = demo.slug.as_str();
        let mut errors = Vec::new();
        let mut used_agent = None;
        if let Some(agent) = demo.agent.as_deref() {
            if !agent_ids.contains(agent) {
                errors.push(format!("[{slug}] unknown agent '{agent}'"));
            } else {
                used_agent = Some(agent);
            }
        }
        if !manifest.chapter_counts.is_empty() {
            match manifest.chapter_counts.get(slug) {
                None => errors.push(format!("[{slug}] missing from demos manifest")),
                Some(&expected_chapters) => {
                    let scenario_chapters = 1 + demo.steps.iter().filter(|s| s.mark).count();
                    if expected_chapters > 0 && scenario_chapters != expected_chapters {
                        errors.push(format!(
                            "[{slug}] chapter parity mismatch: demos.ron declares {expected_chapters} chapters but scenario marks {scenario_chapters}"
                        ));
                    }
                }
            }
        }
        if demo.steps.is_empty() {
            errors.push(format!("[{slug}] has no steps"));
            return Self(used_agent, BTreeSet::new(), errors);
        }
        let mut urls = Vec::new();
        let mut actions = BTreeSet::new();
        let mut terminal_had_command = false;
        let mut has_session_prompt = false;
        for (idx, step) in demo.steps.iter().enumerate() {
            actions.insert(step.action.as_str());
            let StepValidation(step_urls, had_cmd, prompt, step_errors) =
                StepValidation::from((step, slug, idx + 1, terminal_had_command));
            urls.extend(step_urls);
            terminal_had_command |= had_cmd;
            has_session_prompt |= prompt;
            errors.extend(step_errors);
        }
        if demo.agent.is_some() && !has_session_prompt {
            errors.push(format!(
                "[{slug}] agentic demo requires start_session prompt"
            ));
        }
        if demo.agent.is_none() && actions.contains("start_session") {
            errors.push(format!(
                "[{slug}] non-agentic demo cannot call start_session"
            ));
        }
        let mut demo_hosts = BTreeSet::new();
        for url in &urls {
            for pat in forbidden {
                if url.contains(pat.as_str()) {
                    errors.push(format!("[{slug}] uses forbidden URL '{pat}'"));
                }
            }
            if let Some(rest) = url
                .strip_prefix("https://")
                .or_else(|| url.strip_prefix("http://"))
                && let Some(host) = rest.split('/').next()
            {
                let clean = host.trim_start_matches("www.").to_ascii_lowercase();
                if clean != "duckduckgo.com" && !clean.starts_with("127.0.0.1") {
                    demo_hosts.insert(clean);
                }
            }
        }
        errors.extend(Vec::from(DemoScenarioRules(demo, &urls, &actions)));
        Self(used_agent, demo_hosts, errors)
    }
}

struct StepValidation<'a>(Vec<&'a str>, bool, bool, Vec<String>);

impl<'a> From<(&'a StepSpec, &str, usize, bool)> for StepValidation<'a> {
    fn from((step, slug, step_num, prev_cmd): (&'a StepSpec, &str, usize, bool)) -> Self {
        let mut urls = Vec::new();
        let mut errors = Vec::new();
        let mut has_session_prompt = false;
        if !step.hold_sec.is_finite() || step.hold_sec <= 0.0 || step.hold_sec > 3600.0 {
            errors.push(format!(
                "[{slug}] step {step_num} requires positive hold_sec"
            ));
        }
        if !step.max_wait_sec.is_finite() || step.max_wait_sec < 0.0 || step.max_wait_sec > 3600.0 {
            errors.push(format!(
                "[{slug}] step {step_num} requires finite max_wait_sec in 0..=3600"
            ));
        }
        if step.action == "split_beside" && step.panes.is_empty() {
            errors.push(format!(
                "[{slug}] step {step_num} split_beside requires at least one pane"
            ));
        }
        if step.action == "start_session"
            && let Some(prompt) = step.prompt.as_deref()
            && !prompt.trim().is_empty()
        {
            has_session_prompt = true;
            let lower = prompt.to_ascii_lowercase();
            for banned in [
                "without calling tools",
                "without running any tools",
                "reply in english only",
                "no japanese",
                "short english bullets",
            ] {
                if lower.contains(banned) {
                    errors.push(format!(
                        "[{slug}] step {step_num} uses synthetic meta-prompt '{banned}'"
                    ));
                }
            }
        }
        if let Some(url) = step.url.as_deref() {
            urls.push(url);
        }
        let has_cmd = step
            .terminal_command
            .as_deref()
            .is_some_and(|cmd| !cmd.trim().is_empty());
        if step
            .terminal_command
            .as_deref()
            .is_some_and(|cmd| cmd.trim_start().starts_with("printf "))
        {
            errors.push(format!(
                "[{slug}] step {step_num} uses fake printf slogan instead of real terminal command"
            ));
        }
        if step.panes.iter().any(|pane| pane.kind == "terminal") && !has_cmd {
            errors.push(format!("[{slug}] step {step_num} opens idle terminal"));
        }
        if step.preserve_terminal && !(prev_cmd || has_cmd) {
            errors.push(format!("[{slug}] step {step_num} preserves idle terminal"));
        }
        errors.extend(Vec::from(BrowserStepValidator(step, slug, step_num)));
        errors.extend(Vec::from(KnowledgeStepValidator(step, slug, step_num)));
        for pane in &step.panes {
            urls.push(pane.url.as_str());
        }
        Self(urls, has_cmd, has_session_prompt, errors)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    fn sample_catalog(agent_cmd: &str, marked_steps: usize) -> ScenarioCatalog {
        let mut steps = vec![StepSpec {
            action: "start_session".into(),
            hold_sec: 1.5,
            max_wait_sec: 30.0,
            prompt: Some("Show live diff".into()),
            ..Default::default()
        }];
        for _ in 0..marked_steps {
            steps.push(StepSpec {
                action: "split_beside".into(),
                mark: true,
                hold_sec: 2.0,
                panes: vec![PaneSpec {
                    url: "vmux://git/".into(),
                    kind: "git".into(),
                }],
                ..Default::default()
            });
        }
        ScenarioCatalog {
            defaults: ScenarioDefaults {
                target_duration_sec: 20.0,
                max_width: 1440,
                profile: "gregor".into(),
                appearance_mode: "light".into(),
                appearance_preset: "default".into(),
                locale: "en-US".into(),
                r2_bucket: "vmux-media".into(),
                media_base_url: "https://cdn.example.com".into(),
                desktop_binary: "vmux_desktop".into(),
                cli_binary: "vmux".into(),
                internal_scheme: "vmux://".into(),
                forbidden_url_patterns: vec![],
                watch_paths: vec![],
                wallpaper: None,
                resource_budget: None,
            },
            agents: vec![
                AgentSpec {
                    id: "claude".into(),
                    label: "Claude Code".into(),
                    command: agent_cmd.into(),
                    args: vec![],
                },
                AgentSpec {
                    id: "codex".into(),
                    label: "Codex".into(),
                    command: "npx".into(),
                    args: vec![],
                },
            ],
            demos: vec![DemoSpec {
                slug: "demo-a".into(),
                space_name: Some("Work".into()),
                search_engine: None,
                agent: Some("claude".into()),
                use_repo_cwd: true,
                seed_git_repo: false,
                boot_vm: false,
                seed_note: None,
                bookmarks: vec![],
                watch_paths: vec![],
                resource_budget: None,
                steps,
            }],
            screenshots: vec![],
        }
    }

    #[test]
    fn manifest_summary_counts_chapters_and_enforces_parity() {
        let ron = r#"(
            use_cases: [
                (
                    slug: "demo-a",
                    chapters: [
                        (start_sec: 0.0, title: "One", detail: "First"),
                        (start_sec: 5.0, title: "Two", detail: "Second"),
                    ],
                ),
            ],
        )"#;
        let summary = ManifestSummary::parse_ron(ron);
        assert_eq!(summary.chapter_counts.get("demo-a"), Some(&2));
        assert!(ValidatedCatalog::try_from((&sample_catalog("npx", 1), &summary)).is_ok());

        let mismatch =
            ValidatedCatalog::try_from((&sample_catalog("npx", 2), &summary)).unwrap_err();
        assert!(mismatch.to_string().contains("chapter parity mismatch"));
    }

    #[test]
    fn validate_rejects_personal_paths_and_missing_scenarios() {
        let mut summary = ManifestSummary::default();
        summary.chapter_counts.insert("demo-a".into(), 2);
        summary.chapter_counts.insert("orphan-demo".into(), 2);
        let err = ValidatedCatalog::try_from((
            &sample_catalog("/Users/alice/.local/bin/agent", 1),
            &summary,
        ))
        .unwrap_err()
        .to_string();
        assert!(err.contains("non-portable personal path"), "{err}");
        assert!(err.contains("orphan-demo"), "{err}");
    }

    #[test]
    fn validate_rejects_empty_split_beside_and_non_finite_max_wait_sec() {
        let mut catalog = sample_catalog("npx", 1);
        catalog.demos[0].steps[0].action = "split_beside".into();
        catalog.demos[0].steps[0].panes.clear();
        catalog.demos[0].steps[0].max_wait_sec = f64::INFINITY;
        let mut summary = ManifestSummary::default();
        summary.chapter_counts.insert("demo-a".into(), 2);
        let err = ValidatedCatalog::try_from((&catalog, &summary))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("split_beside requires at least one pane"),
            "{err}"
        );
        assert!(err.contains("finite max_wait_sec"), "{err}");
    }

    #[test]
    fn repo_demo_scenarios_and_manifest_pass_gate1_validation() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let spec_raw =
            fs::read_to_string(root.join("website/demo-scenarios.ron")).expect("scenarios");
        let demos_raw = fs::read_to_string(root.join("website/demos.ron")).expect("demos");
        let catalog: ScenarioCatalog = spec_raw.parse().expect("parse scenarios");
        let manifest = ManifestSummary::parse_ron(&demos_raw);
        assert_eq!(manifest.chapter_counts.get("layout"), Some(&6));
        ValidatedCatalog::try_from((&catalog, &manifest)).expect("gate 1 validation");
        for shot in &catalog.screenshots {
            let expect = shot
                .expect
                .as_ref()
                .unwrap_or_else(|| panic!("screenshot '{}' missing QA expect block", shot.slug));
            assert!(
                expect.zero_errors || !expect.urls_contain.is_empty() || expect.needs_snapshot(),
                "screenshot '{}' has empty QA expect block",
                shot.slug
            );
        }
    }
}
