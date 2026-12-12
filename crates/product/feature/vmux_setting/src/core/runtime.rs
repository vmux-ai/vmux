use crate::{AutoRejectCookiesSetting, SearchEngineSetting};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use persistence::{
    SettingsPersistencePlugin, SettingsPersistenceSet, SettingsSaveDebounce, SettingsWriteRequest,
};
use serde::{Deserialize, Serialize};
use vmux_ecs::event::{ProjectRow, ProjectRowKind};
use vmux_ecs::watch::FileWatchPlugin;

#[cfg(test)]
pub use editor::ExplorerSettings;
pub use editor::{
    AppearanceSettings, ColorScheme, EditorSettings, KeyComboDef, RecordingSettings, ShortcutDef,
    ShortcutEntry, ShortcutSettings,
};
#[cfg(feature = "host")]
pub(crate) use persistence::SettingsManifest;
pub use persistence::{LastSelfWriteHash, SettingsReloaded, SettingsSaveRequest};
pub use spaces::{
    AcpAgentConfig, AgentSettings, DirSource, SpaceOverrides, SpaceProject, StartupDir,
};
pub use sparse::AppSettingsSparse;
pub use terminal::{BookmarkFolderSettings, BrowserSettings, TerminalSettings, TerminalTheme};
pub use vmux_layout::settings::LayoutSettings;
#[cfg(test)]
pub use vmux_layout::settings::{
    FocusRingSettings, PaneSettings, SideSheetSettings, WindowSettings,
};

mod editor;
mod file;
mod path_update;
mod persistence;
mod save;
mod spaces;
mod sparse;
mod terminal;
#[cfg(test)]
mod tests;

pub struct SettingsRuntimePlugin;

impl Plugin for SettingsRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((FileWatchPlugin, SettingsPersistencePlugin))
            .add_message::<SettingsWriteRequest>()
            .add_message::<SettingsSaveRequest>()
            .add_message::<SettingsReloaded>()
            .init_resource::<BookmarkDefaults>()
            .init_resource::<SettingsDefaults>()
            .init_resource::<crate::themes::TerminalColorSchemes>()
            .configure_sets(
                Startup,
                SettingsLoadSet.before(vmux_layout::LayoutStartupSet::Window),
            )
            .add_systems(Startup, spawn_settings_runtime.before(SettingsLoadSet))
            .add_systems(
                Update,
                project_bookmark_defaults.after(SettingsPersistenceSet),
            );
    }
}

#[derive(Resource, Clone, Default)]
pub struct BookmarkDefaults {
    pub urls: Vec<String>,
    pub folders: Vec<BookmarkFolderSettings>,
}

impl From<&AppSettings> for BookmarkDefaults {
    fn from(settings: &AppSettings) -> Self {
        Self {
            urls: settings.browser.bookmarks.clone(),
            folders: settings.browser.bookmark_folders.clone(),
        }
    }
}

fn project_bookmark_defaults(settings: Res<AppSettings>, mut defaults: ResMut<BookmarkDefaults>) {
    if settings.is_changed() {
        *defaults = BookmarkDefaults::from(&*settings);
    }
}

fn spawn_settings_runtime(mut commands: Commands) {
    commands.spawn((
        Name::new("Settings runtime"),
        SearchEngineSetting("google".to_string()),
        AutoRejectCookiesSetting(true),
        LastSelfWriteHash::default(),
        SettingsSaveDebounce::default(),
    ));
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SettingsLoadSet;

#[derive(Clone, Debug, Deserialize, Serialize, Resource)]
pub struct AppSettings {
    #[serde(default = "BrowserSettings::default")]
    pub browser: BrowserSettings,
    #[serde(default)]
    pub layout: LayoutSettings,
    #[serde(default)]
    pub shortcuts: ShortcutSettings,
    #[serde(default)]
    pub terminal: Option<TerminalSettings>,
    #[serde(default = "AppSettingsOps::default_auto_update")]
    pub auto_update: bool,
    #[serde(default)]
    pub update_channel: UpdateChannel,
    #[serde(default = "AgentSettings::default")]
    pub agent: AgentSettings,
    #[serde(default)]
    pub spaces: std::collections::BTreeMap<String, SpaceOverrides>,
    #[serde(default)]
    pub projects: Vec<SpaceProject>,
    #[serde(default)]
    pub recording: RecordingSettings,
    #[serde(default)]
    pub editor: EditorSettings,
    #[serde(default)]
    pub appearance: AppearanceSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            browser: BrowserSettings::default(),
            layout: LayoutSettings::default(),
            shortcuts: ShortcutSettings::default(),
            terminal: None,
            auto_update: AppSettingsOps::default_auto_update(),
            update_channel: UpdateChannel::default(),
            agent: AgentSettings::default(),
            spaces: std::collections::BTreeMap::new(),
            projects: Vec::new(),
            recording: RecordingSettings::default(),
            editor: EditorSettings::default(),
            appearance: AppearanceSettings::default(),
        }
    }
}

#[derive(Resource, Clone, Default)]
pub(crate) struct SettingsDefaults(pub(crate) AppSettings);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Preview,
}

pub struct AppSettingsOps<'a>(pub &'a AppSettings);

impl<'a> AppSettingsOps<'a> {
    pub(crate) fn default_auto_update() -> bool {
        true
    }

    pub(super) fn normalize_space_key(key: &str) -> String {
        key.chars()
            .map(|c| if c == '/' { '-' } else { c })
            .collect::<String>()
            .to_lowercase()
    }

    pub fn shell(&self) -> String {
        self.0
            .terminal
            .as_ref()
            .map_or_else(TerminalTheme::default_shell, |t| {
                t.resolve_theme(&t.default_theme).shell
            })
    }

    pub fn space(&self, space_id: &str) -> Option<&'a SpaceOverrides> {
        self.0.spaces.get(space_id).or_else(|| {
            let target = Self::normalize_space_key(space_id);
            self.0
                .spaces
                .iter()
                .find(|(k, _)| Self::normalize_space_key(k) == target)
                .map(|(_, v)| v)
        })
    }

    pub fn startup_url(&self, space_id: &str, default_url: &str) -> String {
        let per_space = self
            .space(space_id)
            .and_then(|o| o.startup_url.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let chosen = per_space.unwrap_or_else(|| self.0.browser.startup_url.trim());
        if chosen.is_empty() || ["vmux://sessions/", "vmux://sessions"].contains(&chosen) {
            default_url.to_string()
        } else {
            chosen.to_string()
        }
    }

    pub fn startup_dir(&self, space_id: &str) -> Option<std::path::PathBuf> {
        StartupDir::resolve(self.0, space_id, None).map(|dir| dir.path)
    }

    pub fn startup_dir_source(&self, space_id: &str, tab_dir: Option<&str>) -> Option<DirSource> {
        StartupDir::resolve(self.0, space_id, tab_dir).map(|dir| dir.source)
    }

    pub fn project_rows(&self, space_id: &str) -> Vec<ProjectRow> {
        let mut rows = self
            .space(space_id)
            .map(SpaceOverrides::project_rows)
            .unwrap_or_default();
        for project in &self.0.projects {
            let in_use = project.in_use();
            if rows.iter().any(|row| row.path == in_use) {
                continue;
            }
            rows.push(ProjectRow {
                path: in_use.to_string(),
                identity: project.identity().to_string(),
                label: project.display_label().to_string(),
                display_path: project.path.clone(),
                depth: 0,
                is_active: false,
                is_worktree: project.checkout.is_some(),
                missing: !std::path::Path::new(in_use).is_dir(),
                branch: String::new(),
                kind: ProjectRowKind::Project,
                expanded: false,
            });
        }
        rows
    }

    pub fn workspace_dir(
        &self,
        space_id: &str,
        tab_dir: Option<&str>,
    ) -> Result<Option<std::path::PathBuf>, String> {
        match tab_dir {
            Some(tab_dir) => StartupDir::from_tab(tab_dir).map(|dir| Some(dir.path)),
            None => Ok(self.startup_dir(space_id)),
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self.0).unwrap_or_else(|_| "{}".to_string())
    }

    fn space_key(&self, space_id: &str) -> Option<String> {
        let target = Self::normalize_space_key(space_id);
        self.0
            .spaces
            .keys()
            .find(|k| Self::normalize_space_key(k) == target)
            .cloned()
    }

    pub fn project(&self, path: &str) -> Option<&'a SpaceProject> {
        self.0
            .projects
            .iter()
            .chain(self.0.spaces.values().flat_map(|s| &s.projects))
            .find(|p| p.path == path || p.in_use() == path || p.id == path)
    }
}

struct AppSettingsUpdate<'a>(&'a mut AppSettings);

impl AppSettingsUpdate<'_> {
    fn finalize(self, path: &str) -> Result<(), String> {
        if path.starts_with("shortcuts") {
            let leader = self.0.shortcuts.leader.to_key_combo().ok_or_else(|| {
                format!("unsupported shortcut key '{}'", self.0.shortcuts.leader.key)
            })?;
            for entry in &self.0.shortcuts.bindings {
                if entry.binding.to_shortcut_with_leader(&leader).is_none() {
                    return Err(format!(
                        "unsupported shortcut binding for '{}'",
                        entry.command
                    ));
                }
            }
        }
        if let Some(terminal) = self.0.terminal.as_mut() {
            let default_name = terminal.default_theme.clone();
            if let Some(theme) = terminal.themes.iter_mut().find(|t| t.name == default_name) {
                match path {
                    "terminal.font_size" => theme.font_size = terminal.font_size,
                    "terminal.line_height" => theme.line_height = terminal.line_height,
                    "terminal.padding" => theme.padding = terminal.padding,
                    "terminal.cursor_style" => theme.cursor_style = terminal.cursor_style,
                    "terminal.cursor_blink" => theme.cursor_blink = terminal.cursor_blink,
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

pub struct AppSettingsMut<'a>(pub &'a mut AppSettings);

impl AppSettingsMut<'_> {
    pub fn apply_update(&mut self, path: &str, value: serde_json::Value) -> Result<(), String> {
        let mut value_json =
            serde_json::to_value(&*self.0).map_err(|e| format!("settings to JSON failed: {e}"))?;
        path_update::AppSettingsPath::set_at_path(&mut value_json, path, value)?;
        let mut new_settings: AppSettings = serde_json::from_value(value_json)
            .map_err(|e| format!("invalid value for path '{path}': {e}"))?;
        AppSettingsUpdate(&mut new_settings).finalize(path)?;
        new_settings.agent.normalize();
        AppSettingsProjectsMut(&mut new_settings).normalize_projects();
        *self.0 = new_settings;
        Ok(())
    }

    pub fn remember_space_project(&mut self, space_id: &str, mut project: SpaceProject) -> bool {
        if let Some(known) = AppSettingsOps(self.0).project(&project.path) {
            project.id.clone_from(&known.id);
            project.label.clone_from(&known.label);
        }
        if project.id.is_empty() {
            project.id = uuid::Uuid::new_v4().to_string();
        }
        let known = AppSettingsProjectsMut(self.0).remember_known_project(&project);
        let key = AppSettingsOps(self.0)
            .space_key(space_id)
            .unwrap_or_else(|| space_id.to_string());
        let overrides = self.0.spaces.entry(key).or_default();
        let in_use = project.in_use().to_string();
        let mut folded = false;
        if project.checkout.is_some()
            && let Some(at) = overrides
                .projects
                .iter()
                .position(|held| held.path == in_use)
        {
            overrides.projects.remove(at);
            folded = true;
        }
        let listed = match overrides
            .projects
            .iter_mut()
            .find(|held| held.path == project.path)
        {
            Some(held) => {
                let moved = held.checkout != project.checkout;
                held.checkout = project.checkout.clone();
                held.id.clone_from(&project.id);
                held.label.clone_from(&project.label);
                moved
            }
            None => {
                overrides.projects.push(project);
                true
            }
        };
        let promoted = overrides.active_project.as_deref() != Some(in_use.as_str());
        if promoted {
            overrides.active_project = Some(in_use);
        }
        known || listed || promoted || folded
    }

    pub fn activate_space_project(&mut self, space_id: &str, path: &str) -> bool {
        let Some(key) = AppSettingsOps(self.0).space_key(space_id) else {
            return false;
        };
        let Some(overrides) = self.0.spaces.get_mut(&key) else {
            return false;
        };
        let Some(p) = overrides
            .projects
            .iter()
            .find(|p| p.in_use() == path || p.path == path)
        else {
            return false;
        };
        let in_use = p.in_use().to_string();
        if overrides.active_project.as_deref() == Some(in_use.as_str()) {
            return false;
        }
        overrides.active_project = Some(in_use);
        true
    }

    pub fn forget_space_project(&mut self, space_id: &str, path: &str) -> bool {
        let Some(key) = AppSettingsOps(self.0).space_key(space_id) else {
            return false;
        };
        self.0
            .spaces
            .get_mut(&key)
            .is_some_and(|overrides| overrides.forget_project(path))
    }
}

pub struct AppSettingsProjectsMut<'a>(pub &'a mut AppSettings);

impl AppSettingsProjectsMut<'_> {
    const KNOWN_PROJECT_LIMIT: usize = 50;

    pub fn normalize_projects(&mut self) {
        let mut canonical = std::collections::BTreeMap::<String, SpaceProject>::new();
        for project in self
            .0
            .projects
            .iter()
            .chain(self.0.spaces.values().flat_map(|space| &space.projects))
        {
            let held = canonical
                .entry(project.path.clone())
                .or_insert_with(|| project.clone());
            if held.id.is_empty() && !project.id.is_empty() {
                held.id.clone_from(&project.id);
            }
            if held.label.is_none() {
                held.label.clone_from(&project.label);
            }
        }
        for held in canonical.values_mut() {
            if held.id.is_empty() {
                held.id = uuid::Uuid::new_v4().to_string();
            }
        }
        for project in self.all_projects_mut() {
            let Some(held) = canonical.get(&project.path) else {
                continue;
            };
            project.id.clone_from(&held.id);
            project.label.clone_from(&held.label);
        }
        for project in canonical.into_values() {
            if !self.0.projects.iter().any(|held| held.id == project.id) {
                self.0.projects.push(project);
            }
        }
    }

    fn all_projects_mut(&mut self) -> impl Iterator<Item = &mut SpaceProject> {
        self.0.projects.iter_mut().chain(
            self.0
                .spaces
                .values_mut()
                .flat_map(|space| &mut space.projects),
        )
    }

    pub fn rename_project(&mut self, id: &str, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        let mut changed = false;
        for project in self.all_projects_mut() {
            if project.id == id && project.label.as_deref() != Some(name) {
                project.label = Some(name.to_string());
                changed = true;
            }
        }
        changed
    }

    pub fn associate_project(&mut self, path: &str, id: &str) -> bool {
        let mut changed = false;
        for project in self.all_projects_mut() {
            if project.path == path && project.id != id {
                project.id = id.to_string();
                changed = true;
            }
        }
        changed
    }

    fn remember_known_project(&mut self, project: &SpaceProject) -> bool {
        match self.0.projects.iter().position(|p| p.path == project.path) {
            Some(0) => false,
            Some(at) => {
                let existing = self.0.projects.remove(at);
                self.0.projects.insert(0, existing);
                true
            }
            None => {
                self.0.projects.insert(0, project.clone());
                let mut removable = 0;
                let referenced: std::collections::HashSet<&str> = self
                    .0
                    .spaces
                    .values()
                    .flat_map(|space| space.projects.iter().map(|project| project.path.as_str()))
                    .collect();
                self.0.projects.retain(|project| {
                    if project.label.is_some() || referenced.contains(project.path.as_str()) {
                        return true;
                    }
                    removable += 1;
                    removable <= Self::KNOWN_PROJECT_LIMIT
                });
                true
            }
        }
    }
}
