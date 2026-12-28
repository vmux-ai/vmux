use std::str::FromStr;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_contract::LayoutStartupSet;
use vmux_feature::manifest::FeatureManifest;
use vmux_feature::settings::{
    DefaultShell, MonospaceFont, RawRonFields, SettingsError, SettingsSection,
    SettingsSectionPlugin,
};

use crate::platform::DefaultShell as PlatformDefaultShell;
use crate::themes::{TerminalColorScheme, TerminalColorSchemes, TerminalColorSchemesManifest};

pub struct TerminalSettingsPlugin;

impl Plugin for TerminalSettingsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SettingsSectionPlugin::<TerminalSettings>::default())
            .add_systems(Startup, load_color_schemes)
            .add_systems(Startup, sync_contracts.after(LayoutStartupSet::Window))
            .add_systems(Update, (sync_contracts, sync_close_confirmation));
        let world = app.world_mut();
        if world
            .query::<&vmux_contract::GlobalStartupDir>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Global startup directory"),
                vmux_contract::GlobalStartupDir::default(),
            ));
        }
        if world
            .query::<&TerminalColorSchemes>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Terminal color schemes"),
                TerminalColorSchemes::default(),
            ));
        }
    }
}

fn load_color_schemes(
    manifests: Query<(Option<&Name>, &FeatureManifest)>,
    mut schemes: Single<&mut TerminalColorSchemes>,
) {
    let mut manifests = manifests.iter().collect::<Vec<_>>();
    manifests.sort_by(|left, right| {
        left.0
            .map(Name::as_str)
            .unwrap_or_default()
            .cmp(right.0.map(Name::as_str).unwrap_or_default())
    });
    for (_, manifest) in manifests {
        let Ok(Some(parsed)) = manifest.settings.parse::<TerminalColorSchemesManifest>() else {
            continue;
        };
        for scheme in parsed.terminal_color_schemes {
            let scheme = TerminalColorScheme::from(scheme);
            if let Some(current) = schemes.0.iter_mut().find(|c| c.name == scheme.name) {
                *current = scheme;
            } else {
                schemes.0.push(scheme);
            }
        }
    }
    schemes.0.sort_by(|left, right| left.name.cmp(&right.name));
}

fn sync_contracts(
    settings: Query<Ref<TerminalSettings>>,
    mut default_shells: Query<&mut DefaultShell>,
    mut fonts: Query<&mut MonospaceFont>,
    mut startup_dirs: Query<&mut vmux_contract::GlobalStartupDir>,
) {
    let Some(settings) = settings.iter().next() else {
        return;
    };
    if !settings.is_changed() && !settings.is_added() {
        return;
    }
    if let Some(mut startup_dir) = startup_dirs.iter_mut().next()
        && startup_dir.0 != settings.startup_dir
    {
        startup_dir.0.clone_from(&settings.startup_dir);
    }
    let theme = TerminalTheme::resolve_from(&settings, &settings.default_theme);
    if let Some(mut default_shell) = default_shells.iter_mut().next()
        && default_shell.0 != theme.shell
    {
        default_shell.0.clone_from(&theme.shell);
    }
    if let Some(mut font) = fonts.iter_mut().next() {
        let next = MonospaceFont {
            font_family: theme.font_family.clone(),
            font_size: theme.font_size,
            line_height: theme.line_height,
        };
        if *font != next {
            *font = next;
        }
    }
}

fn sync_close_confirmation(
    settings: Query<Ref<TerminalSettings>>,
    added_terminals: Query<Entity, (Added<crate::Terminal>, Without<crate::ProcessExited>)>,
    unconfirmed: Query<
        Entity,
        (
            With<crate::Terminal>,
            Without<crate::ProcessExited>,
            Without<vmux_contract::layout::CloseRequiresConfirmation>,
        ),
    >,
    confirmed: Query<
        Entity,
        (
            With<crate::Terminal>,
            With<vmux_contract::layout::CloseRequiresConfirmation>,
        ),
    >,
    mut commands: Commands,
) {
    let Some(settings) = settings.iter().next() else {
        return;
    };
    let settings_changed = settings.is_changed() || settings.is_added();
    if !settings_changed && added_terminals.is_empty() {
        return;
    }
    if settings.confirm_close {
        for entity in &unconfirmed {
            commands
                .entity(entity)
                .insert(vmux_contract::layout::CloseRequiresConfirmation);
        }
    } else {
        for entity in &confirmed {
            commands
                .entity(entity)
                .remove::<vmux_contract::layout::CloseRequiresConfirmation>();
        }
    }
}

pub const DEFAULT_HISTORY_LIMIT: usize = 10_000;
pub const MAX_HISTORY_LIMIT: usize = 100_000;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, Component)]
#[serde(default)]
pub struct TerminalSettings {
    pub shell: Option<String>,
    pub font_family: Option<String>,
    pub font_size: f32,
    pub line_height: f32,
    pub padding: f32,
    #[serde(
        deserialize_with = "TerminalTheme::deserialize_cursor_style",
        serialize_with = "TerminalTheme::serialize_cursor_style"
    )]
    pub cursor_style: vmux_api::terminal::CursorStyle,
    pub cursor_blink: bool,
    pub default_theme: String,
    pub themes: Vec<TerminalTheme>,
    pub custom_themes: Vec<TerminalColorScheme>,
    pub confirm_close: bool,
    pub remain_on_exit: bool,
    pub startup_dir: Option<String>,
    pub history_limit: usize,
    pub osc52_clipboard: bool,
    pub monitor_activity: bool,
    pub monitor_silence_secs: u64,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            shell: None,
            font_family: None,
            font_size: TerminalTheme::default_font_size(),
            line_height: TerminalTheme::default_line_height(),
            padding: TerminalTheme::default_padding(),
            cursor_style: TerminalTheme::default_cursor_style(),
            cursor_blink: TerminalTheme::default_cursor_blink(),
            default_theme: "default".to_string(),
            themes: Vec::new(),
            custom_themes: Vec::new(),
            confirm_close: true,
            remain_on_exit: false,
            startup_dir: None,
            history_limit: DEFAULT_HISTORY_LIMIT,
            osc52_clipboard: true,
            monitor_activity: false,
            monitor_silence_secs: 0,
        }
    }
}

impl SettingsSection for TerminalSettings {
    const KEY: Option<&'static str> = Some("terminal");

    fn normalize(&mut self) {
        self.history_limit = self.history_limit.min(MAX_HISTORY_LIMIT);
    }

    fn validate_update(&mut self, path: &str) -> Result<(), SettingsError> {
        self.normalize();
        let default_name = self.default_theme.clone();
        if let Some(theme) = self.themes.iter_mut().find(|t| t.name == default_name) {
            match path {
                "terminal.font_size" => theme.font_size = self.font_size,
                "terminal.line_height" => theme.line_height = self.line_height,
                "terminal.padding" => theme.padding = self.padding,
                "terminal.cursor_style" => theme.cursor_style = self.cursor_style,
                "terminal.cursor_blink" => theme.cursor_blink = self.cursor_blink,
                _ => {}
            }
        }
        Ok(())
    }

    fn sparse_ron_entries(&self, default: &Self) -> Result<Vec<(String, String)>, SettingsError> {
        let json_err = |e: serde_json::Error| SettingsError::JsonCodecFailed(e.to_string());
        let ron_err = |e: ron::Error| SettingsError::RonSerializeFailed(e.to_string());
        let cur_json = serde_json::to_value(self).map_err(json_err)?;
        let def_json = serde_json::to_value(default).map_err(json_err)?;
        if cur_json == def_json {
            return Ok(Vec::new());
        }
        let mut fields = Vec::new();
        let pairs: [(&str, Result<String, ron::Error>); 16] = [
            ("shell", ron::ser::to_string(&self.shell)),
            ("font_family", ron::ser::to_string(&self.font_family)),
            ("font_size", ron::ser::to_string(&self.font_size)),
            ("line_height", ron::ser::to_string(&self.line_height)),
            ("padding", ron::ser::to_string(&self.padding)),
            (
                "cursor_style",
                ron::ser::to_string(&self.cursor_style.as_str()),
            ),
            ("cursor_blink", ron::ser::to_string(&self.cursor_blink)),
            ("default_theme", ron::ser::to_string(&self.default_theme)),
            ("custom_themes", ron::ser::to_string(&self.custom_themes)),
            ("confirm_close", ron::ser::to_string(&self.confirm_close)),
            ("remain_on_exit", ron::ser::to_string(&self.remain_on_exit)),
            ("startup_dir", ron::ser::to_string(&self.startup_dir)),
            ("history_limit", ron::ser::to_string(&self.history_limit)),
            (
                "osc52_clipboard",
                ron::ser::to_string(&self.osc52_clipboard),
            ),
            (
                "monitor_activity",
                ron::ser::to_string(&self.monitor_activity),
            ),
            (
                "monitor_silence_secs",
                ron::ser::to_string(&self.monitor_silence_secs),
            ),
        ];
        for (key, encoded) in pairs {
            if cur_json.get(key) != def_json.get(key) {
                let encoded = encoded.map_err(ron_err)?;
                fields.push(format!("{key}: {encoded}"));
            }
        }
        if cur_json.get("themes") != def_json.get("themes") {
            let mut items = Vec::new();
            for theme in &self.themes {
                let base = default
                    .themes
                    .iter()
                    .find(|d| d.name == theme.name)
                    .cloned()
                    .unwrap_or_default();
                let mut tf = vec![format!(
                    "name: {}",
                    ron::ser::to_string(&theme.name).map_err(ron_err)?
                )];
                let t_cur = serde_json::to_value(theme).map_err(json_err)?;
                let t_def = serde_json::to_value(&base).map_err(json_err)?;
                let full = ron::ser::to_string(theme).map_err(ron_err)?;
                let raw = RawRonFields::try_from(full.as_str()).map_err(|detail| {
                    SettingsError::InvalidRon {
                        section: "section 'terminal'".to_string(),
                        detail,
                    }
                })?;
                for key in [
                    "color_scheme",
                    "font_family",
                    "font_size",
                    "line_height",
                    "padding",
                    "cursor_style",
                    "cursor_blink",
                    "shell",
                ] {
                    if t_cur.get(key) != t_def.get(key)
                        && let Some(v) = raw.0.get(key)
                    {
                        tf.push(format!("{key}: {v}"));
                    }
                }
                items.push(format!("({})", tf.join(", ")));
            }
            fields.push(format!("themes: [{}]", items.join(", ")));
        }
        Ok(vec![(
            "terminal".to_string(),
            format!("({})", fields.join(", ")),
        )])
    }

    fn is_restricted_agent_path(path: &str) -> bool {
        path == "terminal"
            || path.starts_with("terminal.shell")
            || path.starts_with("terminal.themes")
    }

    fn restricted_agent_update(&self, after: &Self) -> bool {
        self.shell != after.shell || self.themes != after.themes
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct TerminalTheme {
    pub name: String,
    pub color_scheme: String,
    pub font_family: String,
    pub font_size: f32,
    pub line_height: f32,
    pub padding: f32,
    #[serde(
        deserialize_with = "TerminalTheme::deserialize_cursor_style",
        serialize_with = "TerminalTheme::serialize_cursor_style"
    )]
    pub cursor_style: vmux_api::terminal::CursorStyle,
    pub cursor_blink: bool,
    pub shell: String,
}

impl Default for TerminalTheme {
    fn default() -> Self {
        Self {
            name: "default".to_string(),
            color_scheme: "auto".to_string(),
            font_family: String::new(),
            font_size: Self::default_font_size(),
            line_height: Self::default_line_height(),
            padding: Self::default_padding(),
            cursor_style: Self::default_cursor_style(),
            cursor_blink: Self::default_cursor_blink(),
            shell: Self::default_shell(),
        }
    }
}

impl TerminalTheme {
    pub fn default_shell() -> String {
        PlatformDefaultShell::from(()).0
    }

    pub fn default_font_size() -> f32 {
        14.0
    }

    pub fn default_line_height() -> f32 {
        1.2
    }

    pub fn default_padding() -> f32 {
        4.0
    }

    pub fn default_cursor_style() -> vmux_api::terminal::CursorStyle {
        vmux_api::terminal::CursorStyle::Block
    }

    pub fn default_cursor_blink() -> bool {
        true
    }

    pub fn default_font_family() -> String {
        String::new()
    }

    fn deserialize_cursor_style<'de, D>(
        deserializer: D,
    ) -> Result<vmux_api::terminal::CursorStyle, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        vmux_api::terminal::CursorStyle::from_str(&value).map_err(serde::de::Error::custom)
    }

    fn serialize_cursor_style<S>(
        style: &vmux_api::terminal::CursorStyle,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(style.as_str())
    }

    pub fn resolve_from(settings: &TerminalSettings, name: &str) -> Self {
        let mut theme = settings
            .themes
            .iter()
            .find(|t| t.name == name)
            .cloned()
            .unwrap_or_else(|| Self {
                name: name.to_string(),
                ..Default::default()
            });
        if let Some(font_family) = &settings.font_family
            && !font_family.trim().is_empty()
        {
            theme.font_family.clone_from(font_family);
        }
        if let Some(shell) = &settings.shell
            && !shell.trim().is_empty()
        {
            theme.shell.clone_from(shell);
        }
        if (settings.font_size - Self::default_font_size()).abs() > f32::EPSILON {
            theme.font_size = settings.font_size;
        }
        if (settings.line_height - Self::default_line_height()).abs() > f32::EPSILON {
            theme.line_height = settings.line_height;
        }
        if (settings.padding - Self::default_padding()).abs() > f32::EPSILON {
            theme.padding = settings.padding;
        }
        if settings.cursor_style != Self::default_cursor_style() {
            theme.cursor_style = settings.cursor_style;
        }
        if settings.cursor_blink != Self::default_cursor_blink() {
            theme.cursor_blink = settings.cursor_blink;
        }
        theme
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_feature::manifest::FeaturePlugin;
    use vmux_feature::settings::RawRonFields;

    #[test]
    fn terminal_color_schemes_load_from_terminal_feature_manifest() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_feature::RegistryPlugin,
            FeaturePlugin::new(crate::Feature::MANIFEST),
            TerminalSettingsPlugin,
        ));
        app.update();
        let schemes = app
            .world_mut()
            .query::<&TerminalColorSchemes>()
            .single(app.world())
            .unwrap();
        assert!(
            schemes.0.len() >= 10,
            "expected built-in terminal color schemes from vmux_terminal/src/vmux.ron, found {}",
            schemes.0.len()
        );
        assert!(schemes.0.iter().any(|scheme| scheme.name == "tokyo-night"));
        assert!(schemes.0.iter().any(|scheme| scheme.name == "nord"));
    }

    #[test]
    fn partial_terminal_ron_preserves_default_themes_and_sparse_omits_default_fields() {
        let mut defaults = TerminalSettings::default();
        defaults.themes.push(TerminalTheme {
            name: "default".to_string(),
            color_scheme: "auto".to_string(),
            ..Default::default()
        });
        let mut current = defaults.clone();
        let fields = RawRonFields::try_from("(terminal: (confirm_close: false))").unwrap();
        current.apply_ron(&fields.0).unwrap();
        assert!(!current.confirm_close);
        assert_eq!(current.themes, defaults.themes);

        let entries = current.sparse_ron_entries(&defaults).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, "terminal");
        assert!(entries[0].1.contains("confirm_close: false"));
        assert!(!entries[0].1.contains("themes:"));
    }

    #[test]
    fn sparse_terminal_themes_omit_unchanged_fields_and_preserve_custom_font_family() {
        let mut defaults = TerminalSettings::default();
        defaults.themes.push(TerminalTheme::default());
        let mut current = defaults.clone();
        current.themes[0].font_family = "JetBrains Mono".to_string();
        let entries = current.sparse_ron_entries(&defaults).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].1.contains("JetBrains Mono"));
        assert!(!entries[0].1.contains("line_height"));
        assert!(!entries[0].1.contains("cursor_blink"));
    }
}
