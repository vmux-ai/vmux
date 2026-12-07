use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::Result;

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct ScenarioCatalog {
    pub defaults: ScenarioDefaults,
    pub agents: Vec<AgentSpec>,
    pub demos: Vec<DemoSpec>,
    #[serde(default)]
    pub screenshots: Vec<ScreenshotSpec>,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct ScenarioDefaults {
    pub target_duration_sec: f64,
    pub max_width: u32,
    pub profile: String,
    pub appearance_mode: String,
    pub appearance_preset: String,
    pub locale: String,
    pub desktop_binary: String,
    pub cli_binary: String,
    pub internal_scheme: String,
    #[serde(default)]
    pub forbidden_url_patterns: Vec<String>,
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
pub(crate) struct PaneSpec {
    pub url: String,
    pub kind: String,
}

#[derive(Clone, Debug, Deserialize)]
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
    pub terminal_command: Option<String>,
    #[serde(default)]
    pub preserve_terminal: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct DemoSpec {
    pub slug: String,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub use_repo_cwd: bool,
    #[serde(default)]
    pub boot_vm: bool,
    #[serde(default)]
    pub seed_note: Option<SeedNote>,
    pub steps: Vec<StepSpec>,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct ScreenshotSpec {
    pub slug: String,
    pub url: String,
    pub kind: String,
    pub output: String,
    #[serde(default)]
    pub wait_sec: f64,
}

pub(crate) fn extract_demos_ron_slugs(text: &str) -> BTreeSet<String> {
    let mut slugs = BTreeSet::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("slug:") {
            let value = rest.trim().trim_end_matches(',').trim_matches('"');
            if !value.is_empty() {
                slugs.insert(value.to_owned());
            }
        }
    }
    slugs
}

pub(crate) fn validate_catalog(
    catalog: &ScenarioCatalog,
    ron_slugs: &BTreeSet<String>,
) -> Result<()> {
    let mut errors = Vec::new();
    let agent_ids: BTreeSet<&str> = catalog.agents.iter().map(|a| a.id.as_str()).collect();
    let mut agent_counts: BTreeMap<&str, usize> = BTreeMap::new();

    for demo in &catalog.demos {
        validate_demo(
            demo,
            &agent_ids,
            ron_slugs,
            &catalog.defaults.forbidden_url_patterns,
            &mut agent_counts,
            &mut errors,
        );
    }

    let total_agentic: usize = agent_counts.values().sum();
    if total_agentic >= agent_ids.len() && !agent_ids.is_empty() {
        for id in &agent_ids {
            let count = agent_counts.get(id).copied().unwrap_or(0);
            if count == 0 {
                errors.push(format!(
                    "multi-agent balance violation: unused provider '{id}'"
                ));
            } else if count * 100 > total_agentic * 45 {
                errors.push(format!(
                    "multi-agent balance violation: '{id}' used in {count}/{total_agentic} demos (>45%)"
                ));
            }
        }
    }

    if !errors.is_empty() {
        return Err(format!(
            "Demo scenario validation failed:\n- {}",
            errors.join("\n- ")
        )
        .into());
    }
    Ok(())
}

fn validate_demo<'a>(
    demo: &'a DemoSpec,
    agent_ids: &BTreeSet<&str>,
    ron_slugs: &BTreeSet<String>,
    forbidden: &[String],
    agent_counts: &mut BTreeMap<&'a str, usize>,
    errors: &mut Vec<String>,
) {
    let slug = &demo.slug;
    if let Some(agent) = demo.agent.as_deref() {
        if !agent_ids.contains(agent) {
            errors.push(format!("[{slug}] unknown agent '{agent}'"));
        } else {
            *agent_counts.entry(agent).or_default() += 1;
        }
    }
    if !ron_slugs.is_empty() && !ron_slugs.contains(slug) {
        errors.push(format!("[{slug}] missing from demos manifest"));
    }
    if demo.steps.is_empty() {
        errors.push(format!("[{slug}] has no steps"));
        return;
    }

    let mut urls = Vec::new();
    let mut actions = BTreeSet::new();
    let mut terminal_had_command = false;

    for (idx, step) in demo.steps.iter().enumerate() {
        actions.insert(step.action.as_str());
        if let Some(url) = step.url.as_deref() {
            urls.push(url);
        }
        let has_terminal = step.panes.iter().any(|pane| pane.kind == "terminal");
        let has_cmd = step
            .terminal_command
            .as_deref()
            .is_some_and(|cmd| !cmd.trim().is_empty());
        if has_cmd {
            terminal_had_command = true;
        }
        if has_terminal && !has_cmd {
            errors.push(format!(
                "[{slug}] step {} opens terminal without terminal_command (Zero Idle Panes rule)",
                idx + 1
            ));
        }
        if step.preserve_terminal && !terminal_had_command {
            errors.push(format!(
                "[{slug}] step {} preserves terminal before any command ran",
                idx + 1
            ));
        }
        for pane in &step.panes {
            urls.push(pane.url.as_str());
        }
    }

    for url in &urls {
        for pat in forbidden {
            if url.contains(pat.as_str()) {
                errors.push(format!("[{slug}] uses forbidden URL pattern '{pat}'"));
            }
        }
    }
    if slug == "containers" {
        if !demo.boot_vm {
            errors.push("[containers] must set boot_vm: true".into());
        }
        if !urls
            .iter()
            .any(|url| url.contains("127.0.0.1:8080") || url.contains("localhost:8080"))
        {
            errors.push("[containers] must verify live localhost:8080 in Browser".into());
        }
    }
    if slug == "shopping"
        && !urls
            .iter()
            .any(|url| url.contains("/shop/buy-") || url.contains("checkout"))
    {
        errors.push("[shopping] must open a real product buy/checkout screen".into());
    }
    if slug == "layout" {
        for req in ["create_space", "add_tab", "open_in_new_stack"] {
            if !actions.contains(req) {
                errors.push(format!("[layout] must include '{req}' action"));
            }
        }
    }
}
