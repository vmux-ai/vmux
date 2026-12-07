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

impl ScenarioCatalog {
    pub(crate) fn extract_ron_slugs(text: &str) -> BTreeSet<String> {
        let mut slugs = BTreeSet::new();
        for line in text.lines() {
            if let Some(rest) = line.trim().strip_prefix("slug:") {
                let value = rest.trim().trim_end_matches(',').trim_matches('"');
                if !value.is_empty() {
                    slugs.insert(value.to_owned());
                }
            }
        }
        slugs
    }

    pub(crate) fn settings_ron(&self) -> String {
        let mut acp_lines = Vec::new();
        for agent in &self.agents {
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
        format!(
            "(\n    appearance: (\n        mode: {},\n        preset: {},\n        locale: \"{}\",\n    ),\n    agent: (\n        acp: [\n{}\n        ],\n    ),\n)\n",
            self.defaults.appearance_mode,
            self.defaults.appearance_preset,
            self.defaults.locale,
            acp_lines.join("\n")
        )
    }

    pub(crate) fn validate(&self, ron_slugs: &BTreeSet<String>) -> Result<()> {
        let mut errors = Vec::new();
        let agent_ids: BTreeSet<&str> = self.agents.iter().map(|a| a.id.as_str()).collect();
        let mut agent_counts: BTreeMap<&str, usize> = BTreeMap::new();
        for demo in &self.demos {
            demo.validate(
                &agent_ids,
                ron_slugs,
                &self.defaults.forbidden_url_patterns,
                &mut agent_counts,
                &mut errors,
            );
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
        Ok(())
    }
}

impl DemoSpec {
    fn validate<'a>(
        &'a self,
        agent_ids: &BTreeSet<&str>,
        ron_slugs: &BTreeSet<String>,
        forbidden: &[String],
        agent_counts: &mut BTreeMap<&'a str, usize>,
        errors: &mut Vec<String>,
    ) {
        let slug = &self.slug;
        if let Some(agent) = self.agent.as_deref() {
            if !agent_ids.contains(agent) {
                errors.push(format!("[{slug}] unknown agent '{agent}'"));
            } else {
                *agent_counts.entry(agent).or_default() += 1;
            }
        }
        if !ron_slugs.is_empty() && !ron_slugs.contains(slug) {
            errors.push(format!("[{slug}] missing from demos manifest"));
        }
        if self.steps.is_empty() {
            errors.push(format!("[{slug}] has no steps"));
            return;
        }
        let mut urls = Vec::new();
        let mut actions = BTreeSet::new();
        let mut terminal_had_command = false;
        for (idx, step) in self.steps.iter().enumerate() {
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
                errors.push(format!("[{slug}] step {} opens idle terminal", idx + 1));
            }
            if step.preserve_terminal && !terminal_had_command {
                errors.push(format!("[{slug}] step {} preserves idle terminal", idx + 1));
            }
            for pane in &step.panes {
                urls.push(pane.url.as_str());
            }
        }
        for url in &urls {
            for pat in forbidden {
                if url.contains(pat.as_str()) {
                    errors.push(format!("[{slug}] uses forbidden URL '{pat}'"));
                }
            }
        }
        if slug == "containers"
            && (!self.boot_vm || !urls.iter().any(|u| u.contains("127.0.0.1:8080")))
        {
            errors.push("[containers] requires boot_vm and live 127.0.0.1:8080".into());
        }
        if slug == "shopping" && !urls.iter().any(|u| u.contains("/shop/buy-")) {
            errors.push("[shopping] requires real product buy/checkout URL".into());
        }
        if slug == "layout" {
            for req in ["create_space", "add_tab", "open_in_new_stack"] {
                if !actions.contains(req) {
                    errors.push(format!("[layout] missing '{req}' action"));
                }
            }
        }
    }
}
