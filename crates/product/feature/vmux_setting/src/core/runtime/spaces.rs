use super::AppSettings;
use serde::{Deserialize, Serialize};
use vmux_ecs::event::{ProjectRow, ProjectRowKind};

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct SpaceProject {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkout: Option<String>,
    #[serde(default, skip_serializing)]
    parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl SpaceProject {
    pub(crate) fn from_parts(
        id: String,
        path: String,
        checkout: Option<String>,
        label: Option<String>,
    ) -> Self {
        Self {
            id,
            path,
            checkout,
            parent: None,
            label,
        }
    }

    pub fn identity(&self) -> &str {
        if self.id.is_empty() {
            &self.path
        } else {
            &self.id
        }
    }

    pub fn at(path: impl Into<String>) -> Self {
        Self {
            id: String::new(),
            path: path.into(),
            checkout: None,
            parent: None,
            label: None,
        }
    }

    pub fn checked_out(path: impl Into<String>, checkout: impl Into<String>) -> Self {
        let path = path.into();
        let checkout = checkout.into();
        Self {
            id: String::new(),
            checkout: (checkout != path).then_some(checkout),
            path,
            parent: None,
            label: None,
        }
    }

    pub fn in_use(&self) -> &str {
        self.checkout.as_deref().unwrap_or(self.path.as_str())
    }

    #[cfg(test)]
    pub(super) fn legacy_child(path: impl Into<String>, parent: impl Into<String>) -> Self {
        Self {
            parent: Some(parent.into()),
            ..Self::at(path)
        }
    }

    pub fn display_label(&self) -> &str {
        if let Some(label) = self.label.as_deref() {
            return label;
        }
        let trimmed = self.path.trim_end_matches('/');
        match trimmed.rsplit('/').next() {
            Some(name) if !name.is_empty() => name,
            _ => self.path.as_str(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SpaceOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
    #[serde(default)]
    pub startup_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<SpaceProject>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_project: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub offline_only: bool,
}

impl SpaceOverrides {
    pub fn normalize(&mut self) {
        if let Some(legacy) = self.startup_dir.take()
            && !legacy.trim().is_empty()
            && !self.projects.iter().any(|p| p.path == legacy)
        {
            self.projects.push(SpaceProject::at(legacy.clone()));
            if self.active_project.is_none() {
                self.active_project = Some(legacy);
            }
        }
        let mut roots = Vec::new();
        let mut nested = Vec::new();
        for project in std::mem::take(&mut self.projects) {
            match project.parent.is_some() {
                true => nested.push(project),
                false => roots.push(project),
            }
        }
        for project in nested {
            let Some(root) = project.parent.clone() else {
                continue;
            };
            match roots.iter_mut().find(|held| held.path == root) {
                Some(held) => {
                    if held.checkout.is_none() {
                        held.checkout = Some(project.path);
                    }
                }
                None => roots.push(SpaceProject::checked_out(root, project.path)),
            }
        }
        self.projects = roots;
    }

    pub fn project_rows(&self) -> Vec<ProjectRow> {
        let active = self.active_dir();
        let mut rows = Vec::with_capacity(self.projects.len());
        for project in &self.projects {
            let in_use = project.in_use();
            if rows.iter().any(|row: &ProjectRow| row.path == in_use) {
                continue;
            }
            rows.push(ProjectRow {
                path: in_use.to_string(),
                identity: project.identity().to_string(),
                label: project.display_label().to_string(),
                display_path: project.path.clone(),
                depth: 0,
                is_active: active == Some(in_use),
                is_worktree: project.checkout.is_some(),
                missing: !std::path::Path::new(in_use).is_dir(),
                branch: String::new(),
                kind: ProjectRowKind::Project,
                expanded: false,
            });
        }
        rows
    }

    pub fn active_dir(&self) -> Option<&str> {
        if let Some(active) = self.active_project.as_deref()
            && self.projects.iter().any(|held| held.in_use() == active)
        {
            return Some(active);
        }
        self.projects
            .first()
            .map(SpaceProject::in_use)
            .or(self.startup_dir.as_deref())
    }

    pub(super) fn forget_project(&mut self, path: &str) -> bool {
        let Some(at) = self
            .projects
            .iter()
            .position(|p| p.in_use() == path || p.path == path)
        else {
            return false;
        };
        let removed = self.projects.remove(at);
        if self
            .active_project
            .as_deref()
            .is_some_and(|a| a == removed.in_use() || a == removed.path)
        {
            self.active_project = self.projects.first().map(|p| p.in_use().to_string());
        }
        true
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AgentSettings {
    #[serde(default)]
    pub allow_run_placement_override: bool,
    #[serde(default = "AgentSettings::default_true")]
    pub follow_files: bool,
    #[serde(default = "AgentSettings::default_true")]
    pub tidy_files: bool,
    #[serde(default = "AgentSettings::default_tidy_files_max")]
    pub tidy_files_max: usize,
    #[serde(default)]
    pub tidy_files_auto: bool,
    #[serde(default = "AgentSettings::default_acp_agents")]
    pub acp: Vec<AcpAgentConfig>,
    #[serde(default)]
    pub effort: std::collections::BTreeMap<String, String>,
}

impl AgentSettings {
    pub fn effort_for(&self, key: &str) -> Option<&str> {
        self.effort
            .get(key)
            .map(|level| level.trim())
            .filter(|level| !level.is_empty())
    }

    pub(super) fn normalize(&mut self) {
        for config in &mut self.acp {
            config.normalize();
        }
    }

    fn default_true() -> bool {
        true
    }

    fn default_tidy_files_max() -> usize {
        5
    }

    fn default_acp_agents() -> Vec<AcpAgentConfig> {
        vec![
            AcpAgentConfig {
                id: "claude".to_string(),
                name: "Claude Code".to_string(),
                command: "npx".to_string(),
                args: vec![
                    "-y".to_string(),
                    "@zed-industries/claude-code-acp@latest".to_string(),
                ],
                env: vec![],
                cwd: None,
                version: None,
            },
            AcpAgentConfig {
                id: "codex".to_string(),
                name: "Codex".to_string(),
                command: "npx".to_string(),
                args: vec![
                    "-y".to_string(),
                    "@agentclientprotocol/codex-acp@latest".to_string(),
                ],
                env: vec![],
                cwd: None,
                version: None,
            },
            AcpAgentConfig {
                id: "gemini".to_string(),
                name: "Gemini CLI".to_string(),
                command: "npx".to_string(),
                args: vec![
                    "-y".to_string(),
                    "--".to_string(),
                    "@google/gemini-cli@latest".to_string(),
                    "--experimental-acp".to_string(),
                ],
                env: vec![],
                cwd: None,
                version: None,
            },
        ]
    }
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            allow_run_placement_override: false,
            follow_files: true,
            tidy_files: true,
            tidy_files_max: Self::default_tidy_files_max(),
            tidy_files_auto: false,
            acp: Self::default_acp_agents(),
            effort: std::collections::BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct AcpAgentConfig {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: Vec<(String, String)>,
    #[serde(default)]
    pub cwd: Option<std::path::PathBuf>,
    #[serde(default)]
    pub version: Option<String>,
}

impl AcpAgentConfig {
    pub(super) fn normalize(&mut self) {
        for arg in &mut self.args {
            if arg == "@zed-industries/codex-acp@latest" {
                *arg = "@agentclientprotocol/codex-acp@latest".to_string();
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirSource {
    Tab,
    Space,
    Global,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupDir {
    pub path: std::path::PathBuf,
    pub source: DirSource,
}

impl StartupDir {
    pub fn resolve(settings: &AppSettings, space_id: &str, tab_dir: Option<&str>) -> Option<Self> {
        if let Some(path) = Self::existing(tab_dir) {
            return Some(Self {
                path,
                source: DirSource::Tab,
            });
        }
        if let Some(space) = super::AppSettingsOps(settings).space(space_id)
            && let Some(path) = Self::resolve_space(space)
        {
            return Some(Self {
                path,
                source: DirSource::Space,
            });
        }
        let global_dir = settings
            .terminal
            .as_ref()
            .and_then(|t| t.startup_dir.as_deref());
        if let Some(path) = Self::existing(global_dir) {
            return Some(Self {
                path,
                source: DirSource::Global,
            });
        }
        None
    }

    fn resolve_space(space: &SpaceOverrides) -> Option<std::path::PathBuf> {
        if let Some(active) = space.active_dir() {
            if let Some(path) = Self::existing(Some(active)) {
                return Some(path);
            }
            if let Some(project) = space
                .projects
                .iter()
                .find(|project| project.in_use() == active || project.path == active)
                && let Some(path) = Self::existing(Some(project.path.as_str()))
            {
                return Some(path);
            }
        }
        for project in &space.projects {
            if let Some(path) = Self::existing(Some(project.in_use()))
                .or_else(|| Self::existing(Some(project.path.as_str())))
            {
                return Some(path);
            }
        }
        Self::existing(space.startup_dir.as_deref())
    }

    pub fn from_tab(tab_dir: &str) -> Result<Self, String> {
        let trimmed = tab_dir.trim();
        if trimmed.is_empty() {
            return Err("tab workspace directory is empty".to_string());
        }
        let path = std::path::PathBuf::from(trimmed);
        if !path.is_absolute() {
            return Err(format!(
                "tab workspace directory is not absolute: {}",
                path.display()
            ));
        }
        let path = path
            .canonicalize()
            .map_err(|error| format!("invalid tab workspace directory: {error}"))?;
        if !path.is_dir() {
            return Err(format!(
                "tab workspace path is not a directory: {}",
                path.display()
            ));
        }
        Ok(Self {
            path,
            source: DirSource::Tab,
        })
    }

    fn existing(dir: Option<&str>) -> Option<std::path::PathBuf> {
        let trimmed = dir.map(str::trim).filter(|s| !s.is_empty())?;
        let path = std::path::PathBuf::from(trimmed);
        if path.is_dir() { Some(path) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_dir_falls_back_to_project_root_when_worktree_checkout_is_missing() {
        let root = tempfile::tempdir().unwrap();
        let root_path = root.path().to_string_lossy().into_owned();
        let missing_wt = root
            .path()
            .join(".worktrees/deleted-branch")
            .to_string_lossy()
            .into_owned();
        let mut settings = AppSettings::default();
        settings.spaces.insert(
            "space-1".into(),
            SpaceOverrides {
                projects: vec![SpaceProject::checked_out(&root_path, &missing_wt)],
                active_project: Some(missing_wt),
                ..Default::default()
            },
        );
        let resolved = StartupDir::resolve(&settings, "space-1", None)
            .expect("must fall back to existing project root when checkout worktree is deleted");
        assert_eq!(resolved.path, root.path());
        assert_eq!(resolved.source, DirSource::Space);
    }
}
