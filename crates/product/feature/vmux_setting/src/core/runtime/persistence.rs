use super::SettingsLoadSet;
use crate::schema::{FieldSpec, SectionSpec};
use crate::{AutoRejectCookiesSetting, SearchEngineSetting};
use bevy_app::{App, Plugin, PreStartup, Startup, Update};
use bevy_ecs::message::MessageReader;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};
use tracing::{debug, error, info, warn};
use vmux_ecs::watch::{FileWatch, FileWatchEvent, FileWatchEventKind};
use vmux_feature::manifest::{FeatureManifest, FeatureManifestOps};
use vmux_layout::settings::{ConfirmCloseSettings, LayoutSettings, ResolvedLocale};
use vmux_path::PathIdentity;

use super::save::{SettingsSavePlugin, SettingsSaveSet};
use super::terminal::PartialTerminalSettings;
use super::{
    AgentSettings, AppSettings, AppearanceSettings, BookmarkDefaults, EditorSettings,
    RecordingSettings, SettingsDefaults, ShortcutSettings, SpaceOverrides, SpaceProject,
    UpdateChannel,
};

#[cfg(test)]
mod tests;

#[derive(Message, Clone, Copy, Debug, Default)]
pub struct SettingsReloaded;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SettingsPersistenceSet;

pub(super) struct SettingsPersistencePlugin;

impl Plugin for SettingsPersistencePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SettingsSavePlugin)
            .add_message::<SettingsReloaded>()
            .add_systems(PreStartup, register_manifests)
            .add_systems(Startup, compose_defaults.before(SettingsLoadSet))
            .add_systems(Startup, load_settings.in_set(SettingsLoadSet))
            .add_systems(
                Update,
                reload_settings_on_change
                    .in_set(SettingsPersistenceSet)
                    .after(SettingsSaveSet),
            )
            .add_systems(
                Update,
                (
                    sync_search_engine,
                    sync_resolved_locale,
                    sync_layout_and_confirm_close,
                ),
            );
    }
}

#[derive(Component, Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SettingsManifest {
    #[serde(default)]
    #[cfg_attr(not(feature = "host"), allow(dead_code))]
    pub sections: Vec<SectionSpec>,
    #[serde(default)]
    #[cfg_attr(not(feature = "host"), allow(dead_code))]
    pub fields: Vec<FieldSpec>,
    #[serde(default)]
    pub(super) defaults: PartialAppSettings,
    #[serde(default)]
    terminal_color_schemes: Vec<crate::themes::TerminalColorSchemeRon>,
}

#[derive(Component)]
pub(super) struct SettingsPath(pub(super) std::path::PathBuf);

#[derive(Clone, Debug, Deserialize, Default)]
pub(super) struct PartialAppSettings {
    #[serde(default)]
    pub(super) browser: Option<super::terminal::PartialBrowserSettings>,
    #[serde(default)]
    layout: Option<LayoutSettings>,
    #[serde(default)]
    pub(super) shortcuts: Option<ShortcutSettings>,
    #[serde(default)]
    pub(super) terminal: Option<PartialTerminalSettings>,
    #[serde(default)]
    auto_update: Option<bool>,
    #[serde(default)]
    update_channel: Option<UpdateChannel>,
    #[serde(default)]
    agent: Option<AgentSettings>,
    #[serde(default)]
    spaces: Option<std::collections::BTreeMap<String, SpaceOverrides>>,
    #[serde(default)]
    projects: Option<Vec<SpaceProject>>,
    #[serde(default)]
    recording: Option<RecordingSettings>,
    #[serde(default)]
    editor: Option<EditorSettings>,
    #[serde(default)]
    pub(super) appearance: Option<AppearanceSettings>,
}

impl PartialAppSettings {
    fn needs_project_ids(&self) -> bool {
        if let Some(projects) = &self.projects {
            for project in projects {
                if project.id.is_empty() {
                    return true;
                }
            }
        }
        if let Some(spaces) = &self.spaces {
            for space in spaces.values() {
                if space.startup_dir.is_some() {
                    return true;
                }
                for project in &space.projects {
                    if project.id.is_empty() {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub(super) fn apply_to(&self, settings: &mut AppSettings) {
        if let Some(browser) = &self.browser {
            browser.apply_to(&mut settings.browser);
        }
        if let Some(layout) = &self.layout {
            settings.layout.clone_from(layout);
        }
        if let Some(shortcuts) = &self.shortcuts {
            settings.shortcuts.clone_from(shortcuts);
        }
        if let Some(terminal) = &self.terminal {
            terminal.apply_to(&mut settings.terminal);
        }
        if let Some(auto_update) = self.auto_update {
            settings.auto_update = auto_update;
        }
        if let Some(update_channel) = self.update_channel {
            settings.update_channel = update_channel;
        }
        if let Some(agent) = &self.agent {
            settings.agent.clone_from(agent);
        }
        settings.agent.normalize();
        if let Some(spaces) = &self.spaces {
            settings.spaces.clone_from(spaces);
        }
        for overrides in settings.spaces.values_mut() {
            overrides.normalize();
        }
        if let Some(projects) = &self.projects {
            settings.projects.clone_from(projects);
        }
        super::AppSettingsProjectsMut(settings).normalize_projects();
        if let Some(recording) = &self.recording {
            settings.recording.clone_from(recording);
        }
        if let Some(editor) = &self.editor {
            settings.editor.clone_from(editor);
        }
        if let Some(appearance) = &self.appearance {
            settings.appearance.clone_from(appearance);
        }
    }
}

fn register_manifests(
    manifests: Query<(Entity, &FeatureManifest), Added<FeatureManifest>>,
    mut commands: Commands,
) {
    for (entity, manifest) in &manifests {
        match FeatureManifestOps(manifest).settings::<SettingsManifest>() {
            Ok(Some(settings)) => {
                commands.entity(entity).insert(settings);
            }
            Ok(None) => {}
            Err(error) => {
                error!("settings: feature manifest is invalid: {error}");
            }
        }
    }
}

fn compose_defaults(
    manifests: Query<(Option<&Name>, &FeatureManifest, Option<&SettingsManifest>)>,
    mut defaults: ResMut<SettingsDefaults>,
    mut color_schemes: ResMut<crate::themes::TerminalColorSchemes>,
) {
    let mut manifests = manifests.iter().collect::<Vec<_>>();
    manifests.sort_by(|left, right| {
        left.0
            .map(Name::as_str)
            .unwrap_or_default()
            .cmp(right.0.map(Name::as_str).unwrap_or_default())
    });
    let mut settings = AppSettings::default();
    let mut bookmarks = Vec::new();
    for (_, feature, manifest) in manifests {
        if let Some(manifest) = manifest {
            manifest.defaults.apply_to(&mut settings);
            crate::themes::TerminalColorSchemeRegistryMut(&mut color_schemes)
                .extend(manifest.terminal_color_schemes.clone());
        }
        for page in &feature.pages {
            if let Some(order) = page.bookmark {
                bookmarks.push((order, page.url.clone()));
            }
        }
    }
    bookmarks.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    settings.browser.bookmarks = bookmarks.into_iter().map(|(_, url)| url).collect();
    defaults.0 = settings;
}

fn load_settings(
    defaults: Res<SettingsDefaults>,
    profile: vmux_ecs::profile::CurrentProfile,
    mut commands: Commands,
    mut runtime: Single<(Entity, &mut LastSelfWriteHash)>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let config_path = profile.paths().map(|paths| paths.settings());
    let mut migrate_projects = false;
    if let Some(path) = config_path.as_ref()
        && let Ok(source) = crate::driver::SettingsFileIo::read_text(path)
    {
        runtime.1.0 = Some(SelfWriteDigest(source.as_bytes()).compute());
        if let Ok(partial) = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str::<PartialAppSettings>(&source)
        {
            migrate_projects = partial.needs_project_ids();
        }
    }
    let (settings, config_path) = match config_path {
        Some(path) => crate::driver::SettingsFileIo::read_and_path(&defaults.0, path),
        None => (defaults.0.clone(), None),
    };
    if migrate_projects {
        saves.write(SettingsSaveRequest);
    }
    let locale = vmux_ui::i18n::Locale::requested(Some(&settings.appearance.locale));
    let locales = profile.paths().map(|paths| paths.config().join("locales"));
    crate::driver::SettingsFileIo::load_locale(&locale, locales.as_deref());
    locale.make_current();

    commands.insert_resource(settings.layout.clone());
    commands.insert_resource(ResolvedLocale(locale));
    commands.insert_resource(ConfirmCloseSettings {
        enabled: settings
            .terminal
            .as_ref()
            .is_none_or(|terminal| terminal.confirm_close),
    });
    commands.insert_resource(BookmarkDefaults::from(&settings));
    commands.insert_resource(settings);

    if let Some(path) = config_path {
        let watch_dir = path.parent().map(std::path::Path::to_path_buf);
        commands
            .entity(runtime.0)
            .insert(SettingsPath(path.clone()));
        if let Some(dir) = watch_dir {
            info!("Watching {} for changes", path.display());
            commands
                .entity(runtime.0)
                .insert(FileWatch::non_recursive(dir));
        }
    }
}

fn reload_settings_on_change(
    path: Option<Single<&SettingsPath>>,
    mut events: MessageReader<FileWatchEvent>,
    defaults: Res<SettingsDefaults>,
    mut settings: ResMut<AppSettings>,
    mut layout_settings: ResMut<LayoutSettings>,
    mut confirm_close: ResMut<ConfirmCloseSettings>,
    mut resolved_locale: ResMut<ResolvedLocale>,
    mut last_hash: Single<&mut LastSelfWriteHash>,
    debounce: Option<Single<&SettingsSaveDebounce>>,
    mut reloaded: Option<MessageWriter<SettingsReloaded>>,
) {
    let Some(path) = path else {
        events.clear();
        return;
    };
    if debounce.is_some_and(|pending| pending.due.is_some()) {
        events.clear();
        return;
    }
    let resolved_file = PathIdentity::resolve(&path.0).into_path_buf();
    let resolved_dir = path
        .0
        .parent()
        .map(|parent| PathIdentity::resolve(parent).into_path_buf());
    let mut changed = false;
    for event in events.read() {
        if event.error.is_some() {
            continue;
        }
        if event.need_rescan {
            if event.paths.is_empty()
                || event.paths.iter().any(|candidate| {
                    let resolved = PathIdentity::resolve(candidate);
                    resolved_file.starts_with(resolved.as_path())
                        || resolved.as_path().starts_with(&resolved_file)
                        || resolved_dir.as_deref().is_some_and(|dir| {
                            dir.starts_with(resolved.as_path())
                                || resolved.as_path().starts_with(dir)
                        })
                })
            {
                changed = true;
            }
            continue;
        }
        if !matches!(
            event.kind,
            FileWatchEventKind::Created
                | FileWatchEventKind::Modified
                | FileWatchEventKind::Renamed
        ) {
            continue;
        }
        if event.paths.iter().any(|candidate| {
            let resolved = PathIdentity::resolve(candidate);
            resolved.as_path() == resolved_file
                || resolved_dir
                    .as_deref()
                    .is_some_and(|dir| resolved.as_path() == dir)
        }) {
            changed = true;
        }
    }
    if !changed {
        return;
    }

    match crate::driver::SettingsFileIo::read_text(&path.0) {
        Ok(text) => {
            let current_hash = SelfWriteDigest(text.as_bytes()).compute();
            if last_hash.0 == Some(current_hash) {
                debug!("settings: skipping reload (matches last self-write)");
                return;
            }
            match AppSettings::parse_with_defaults(&text, &defaults.0) {
                Ok(new_settings) => {
                    info!("Settings reloaded from {}", path.0.display());
                    let locale =
                        vmux_ui::i18n::Locale::requested(Some(&new_settings.appearance.locale));
                    let locales = path.0.parent().map(|dir| dir.join("locales"));
                    crate::driver::SettingsFileIo::load_locale(&locale, locales.as_deref());
                    locale.make_current();
                    resolved_locale.0 = locale;
                    *layout_settings = new_settings.layout.clone();
                    confirm_close.enabled = new_settings
                        .terminal
                        .as_ref()
                        .is_none_or(|terminal| terminal.confirm_close);
                    *settings = new_settings;
                    last_hash.0 = Some(current_hash);
                    if let Some(reloaded) = reloaded.as_mut() {
                        reloaded.write(SettingsReloaded);
                    }
                }
                Err(e) => {
                    warn!("Settings reload failed (parse error): {e}");
                }
            }
        }
        Err(e) => {
            warn!("Settings reload failed (read error): {e}");
        }
    }
}

fn sync_search_engine(
    settings: Option<Res<AppSettings>>,
    mut runtime: Single<(&mut SearchEngineSetting, &mut AutoRejectCookiesSetting)>,
) {
    let Some(settings) = settings else {
        return;
    };
    let (search_engine, auto_reject) = &mut *runtime;
    if search_engine.0 != settings.browser.search_engine {
        search_engine.0.clone_from(&settings.browser.search_engine);
    }
    if auto_reject.0 != settings.browser.auto_reject_cookies {
        auto_reject.0 = settings.browser.auto_reject_cookies;
    }
}

fn sync_resolved_locale(
    settings: Option<Res<AppSettings>>,
    profile: vmux_ecs::profile::CurrentProfile,
    mut resolved_locale: Option<ResMut<ResolvedLocale>>,
) {
    let Some(settings) = settings else {
        return;
    };
    if !settings.is_changed() {
        return;
    }
    let Some(resolved_locale) = resolved_locale.as_mut() else {
        return;
    };
    let next = vmux_ui::i18n::Locale::requested(Some(&settings.appearance.locale));
    if resolved_locale.0 == next {
        return;
    }
    let locales = profile.paths().map(|paths| paths.config().join("locales"));
    crate::driver::SettingsFileIo::load_locale(&next, locales.as_deref());
    next.make_current();
    resolved_locale.0 = next;
}

fn sync_layout_and_confirm_close(
    settings: Option<Res<AppSettings>>,
    mut layout: Option<ResMut<LayoutSettings>>,
    mut confirm_close: Option<ResMut<ConfirmCloseSettings>>,
) {
    let Some(settings) = settings else {
        return;
    };
    if !settings.is_changed() {
        return;
    }
    if let Some(layout) = layout.as_mut() {
        **layout = settings.layout.clone();
    }
    if let Some(confirm_close) = confirm_close.as_mut() {
        let enabled = settings
            .terminal
            .as_ref()
            .is_none_or(|terminal| terminal.confirm_close);
        if confirm_close.enabled != enabled {
            confirm_close.enabled = enabled;
        }
    }
}

impl AppSettings {
    pub fn parse_with_defaults(
        text: &str,
        defaults: &AppSettings,
    ) -> Result<AppSettings, ron::error::SpannedError> {
        ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str::<PartialAppSettings>(text)
            .map(|partial| {
                let mut settings = defaults.clone();
                partial.apply_to(&mut settings);
                settings
            })
    }
}

pub(in crate::core::runtime) struct AppSettingsPathParser<'a>(
    #[allow(dead_code)] pub(in crate::core::runtime) &'a AppSettings,
);

impl AppSettingsPathParser<'_> {
    pub(in crate::core::runtime) fn parse_path_steps(
        path: &str,
    ) -> Result<Vec<(Option<String>, Option<usize>)>, String> {
        let mut out = Vec::new();
        for raw in path.split('.') {
            if raw.is_empty() {
                return Err(format!("empty segment in path: {path}"));
            }
            let (name, mut rest) = match raw.find('[') {
                Some(open) => raw.split_at_checked(open).unwrap_or((raw, "")),
                None => (raw, ""),
            };
            if name.is_empty() {
                return Err(format!("missing field name before '[' in {raw}"));
            }
            out.push((Some(name.to_string()), None));
            while !rest.is_empty() {
                let Some(after_open) = rest.strip_prefix('[') else {
                    return Err(format!("unexpected text after ']' in {raw}: {rest}"));
                };
                let (idx_str, after_close) = after_open
                    .split_once(']')
                    .ok_or_else(|| format!("unclosed '[' in {raw}"))?;
                let idx: usize = idx_str
                    .parse()
                    .map_err(|_| format!("non-integer index '[{idx_str}]' in {raw}"))?;
                out.push((None, Some(idx)));
                rest = after_close;
            }
        }
        Ok(out)
    }
}

#[derive(Component, Default, Debug)]
pub struct LastSelfWriteHash(pub Option<u64>);

pub(super) struct SelfWriteDigest<'a>(pub(super) &'a [u8]);

impl SelfWriteDigest<'_> {
    pub(super) fn compute(self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.0.hash(&mut hasher);
        hasher.finish()
    }
}

#[derive(Message, Debug, Clone)]
pub(super) struct SettingsWriteRequest {
    pub ron_bytes: String,
}

#[derive(Message, Debug, Clone)]
pub struct SettingsSaveRequest;

#[derive(Component, Default)]
pub(super) struct SettingsSaveDebounce {
    pub due: Option<Instant>,
}

impl SettingsSaveDebounce {
    pub(super) const DEBOUNCE: Duration = Duration::from_millis(400);
}
