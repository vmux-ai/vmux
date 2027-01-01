use std::str::FromStr;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use ron::ser;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use vmux_api::terminal::CursorStyle;
use vmux_contract::layout::CloseRequiresConfirmation;
use vmux_contract::{GlobalStartupDir, LayoutStartupSet};
use vmux_manifest::manifest::{FeatureManifest, ParsedManifestSection};
use vmux_manifest::settings::{
    DefaultShell, MonospaceFont, RawRonFields, SettingsError, SettingsSection,
    SettingsSectionPlugin,
};

use crate::platform::DefaultShell as PlatformDefaultShell;
use crate::themes::{TerminalColorScheme, TerminalColorSchemes, TerminalColorSchemesManifest};
use crate::{ProcessExited, Terminal};

pub struct TerminalSettingsPlugin;

impl Plugin for TerminalSettingsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SettingsSectionPlugin::<TerminalSettings>::default())
            .add_systems(
                Startup,
                (
                    load_color_schemes,
                    sync_contracts.after(LayoutStartupSet::Window),
                ),
            )
            .add_systems(Update, (sync_contracts, sync_close_confirmation));
        let world = app.world_mut();
        if world
            .query::<&GlobalStartupDir>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Global startup directory"),
                GlobalStartupDir::default(),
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
    manifests.sort_by_key(|(name, _)| name.map(Name::as_str).unwrap_or_default());
    for (_, manifest) in manifests {
        let Ok(ParsedManifestSection(Some(parsed))) =
            ParsedManifestSection::<TerminalColorSchemesManifest>::try_from(&manifest.settings)
        else {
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
    mut startup_dirs: Query<&mut GlobalStartupDir>,
) {
    let Some(settings) = settings
        .iter()
        .next()
        .filter(|s| s.is_changed() || s.is_added())
    else {
        return;
    };
    if let Some(mut startup_dir) = startup_dirs.iter_mut().next()
        && startup_dir.0 != settings.startup_dir
    {
        startup_dir.0.clone_from(&settings.startup_dir);
    }
    let theme = TerminalTheme::from((&*settings, settings.default_theme.as_str()));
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
    added_terminals: Query<Entity, (Added<Terminal>, Without<ProcessExited>)>,
    unconfirmed: Query<
        Entity,
        (
            With<Terminal>,
            Without<ProcessExited>,
            Without<CloseRequiresConfirmation>,
        ),
    >,
    confirmed: Query<Entity, (With<Terminal>, With<CloseRequiresConfirmation>)>,
    mut commands: Commands,
) {
    let Some(settings) = settings.iter().next() else {
        return;
    };
    if !settings.is_changed() && !settings.is_added() && added_terminals.is_empty() {
        return;
    }
    if settings.confirm_close {
        for entity in &unconfirmed {
            commands.entity(entity).insert(CloseRequiresConfirmation);
        }
    } else {
        for entity in &confirmed {
            commands
                .entity(entity)
                .remove::<CloseRequiresConfirmation>();
        }
    }
}

pub const DEFAULT_HISTORY_LIMIT: usize = 10_000;
pub const MAX_HISTORY_LIMIT: usize = 100_000;

#[derive(Clone, Copy)]
struct CursorStyleField(CursorStyle);

impl<'de> Deserialize<'de> for CursorStyleField {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        CursorStyle::from_str(&value)
            .map(Self)
            .map_err(de::Error::custom)
    }
}

impl Serialize for CursorStyleField {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.as_ref())
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, Component)]
#[serde(from = "TerminalSettingsSerde", into = "TerminalSettingsSerde")]
pub struct TerminalSettings {
    pub shell: Option<String>,
    pub font_family: Option<String>,
    pub font_size: f32,
    pub line_height: f32,
    pub padding: f32,
    pub cursor_style: CursorStyle,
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

#[derive(Deserialize, Serialize)]
#[serde(default)]
struct TerminalSettingsSerde {
    shell: Option<String>,
    font_family: Option<String>,
    font_size: f32,
    line_height: f32,
    padding: f32,
    cursor_style: CursorStyleField,
    cursor_blink: bool,
    default_theme: String,
    themes: Vec<TerminalTheme>,
    custom_themes: Vec<TerminalColorScheme>,
    confirm_close: bool,
    remain_on_exit: bool,
    startup_dir: Option<String>,
    history_limit: usize,
    osc52_clipboard: bool,
    monitor_activity: bool,
    monitor_silence_secs: u64,
}

impl Default for TerminalSettingsSerde {
    fn default() -> Self {
        Self {
            shell: None,
            font_family: None,
            font_size: TerminalTheme::DEFAULT_FONT_SIZE,
            line_height: TerminalTheme::DEFAULT_LINE_HEIGHT,
            padding: TerminalTheme::DEFAULT_PADDING,
            cursor_style: CursorStyleField(TerminalTheme::DEFAULT_CURSOR_STYLE),
            cursor_blink: TerminalTheme::DEFAULT_CURSOR_BLINK,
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

impl From<TerminalSettingsSerde> for TerminalSettings {
    fn from(raw: TerminalSettingsSerde) -> Self {
        Self {
            shell: raw.shell,
            font_family: raw.font_family,
            font_size: raw.font_size,
            line_height: raw.line_height,
            padding: raw.padding,
            cursor_style: raw.cursor_style.0,
            cursor_blink: raw.cursor_blink,
            default_theme: raw.default_theme,
            themes: raw.themes,
            custom_themes: raw.custom_themes,
            confirm_close: raw.confirm_close,
            remain_on_exit: raw.remain_on_exit,
            startup_dir: raw.startup_dir,
            history_limit: raw.history_limit,
            osc52_clipboard: raw.osc52_clipboard,
            monitor_activity: raw.monitor_activity,
            monitor_silence_secs: raw.monitor_silence_secs,
        }
    }
}

impl From<TerminalSettings> for TerminalSettingsSerde {
    fn from(settings: TerminalSettings) -> Self {
        Self {
            shell: settings.shell,
            font_family: settings.font_family,
            font_size: settings.font_size,
            line_height: settings.line_height,
            padding: settings.padding,
            cursor_style: CursorStyleField(settings.cursor_style),
            cursor_blink: settings.cursor_blink,
            default_theme: settings.default_theme,
            themes: settings.themes,
            custom_themes: settings.custom_themes,
            confirm_close: settings.confirm_close,
            remain_on_exit: settings.remain_on_exit,
            startup_dir: settings.startup_dir,
            history_limit: settings.history_limit,
            osc52_clipboard: settings.osc52_clipboard,
            monitor_activity: settings.monitor_activity,
            monitor_silence_secs: settings.monitor_silence_secs,
        }
    }
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self::from(TerminalSettingsSerde::default())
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
        let full_self = ser::to_string(self).map_err(ron_err)?;
        let raw_self = RawRonFields::try_from(full_self.as_str()).map_err(|detail| {
            SettingsError::InvalidRon {
                section: "section 'terminal'".to_string(),
                detail,
            }
        })?;
        for key in "shell font_family font_size line_height padding cursor_style cursor_blink default_theme custom_themes confirm_close remain_on_exit startup_dir history_limit osc52_clipboard monitor_activity monitor_silence_secs"
            .split(' ')
        {
            if cur_json.get(key) != def_json.get(key)
                && let Some(encoded) = raw_self.0.get(key)
            {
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
                    ser::to_string(&theme.name).map_err(ron_err)?
                )];
                let t_cur = serde_json::to_value(theme).map_err(json_err)?;
                let t_def = serde_json::to_value(&base).map_err(json_err)?;
                let full = ser::to_string(theme).map_err(ron_err)?;
                let raw = RawRonFields::try_from(full.as_str()).map_err(|detail| {
                    SettingsError::InvalidRon {
                        section: "section 'terminal'".to_string(),
                        detail,
                    }
                })?;
                for key in "color_scheme font_family font_size line_height padding cursor_style cursor_blink shell"
                    .split(' ')
                {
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
#[serde(from = "TerminalThemeSerde", into = "TerminalThemeSerde")]
pub struct TerminalTheme {
    pub name: String,
    pub color_scheme: String,
    pub font_family: String,
    pub font_size: f32,
    pub line_height: f32,
    pub padding: f32,
    pub cursor_style: CursorStyle,
    pub cursor_blink: bool,
    pub shell: String,
}

#[derive(Deserialize, Serialize)]
#[serde(default)]
struct TerminalThemeSerde {
    name: String,
    color_scheme: String,
    font_family: String,
    font_size: f32,
    line_height: f32,
    padding: f32,
    cursor_style: CursorStyleField,
    cursor_blink: bool,
    shell: String,
}

impl Default for TerminalThemeSerde {
    fn default() -> Self {
        Self {
            name: "default".to_string(),
            color_scheme: "auto".to_string(),
            font_family: String::new(),
            font_size: TerminalTheme::DEFAULT_FONT_SIZE,
            line_height: TerminalTheme::DEFAULT_LINE_HEIGHT,
            padding: TerminalTheme::DEFAULT_PADDING,
            cursor_style: CursorStyleField(TerminalTheme::DEFAULT_CURSOR_STYLE),
            cursor_blink: TerminalTheme::DEFAULT_CURSOR_BLINK,
            shell: PlatformDefaultShell::from(()).0,
        }
    }
}

impl From<TerminalThemeSerde> for TerminalTheme {
    fn from(raw: TerminalThemeSerde) -> Self {
        Self {
            name: raw.name,
            color_scheme: raw.color_scheme,
            font_family: raw.font_family,
            font_size: raw.font_size,
            line_height: raw.line_height,
            padding: raw.padding,
            cursor_style: raw.cursor_style.0,
            cursor_blink: raw.cursor_blink,
            shell: raw.shell,
        }
    }
}

impl From<TerminalTheme> for TerminalThemeSerde {
    fn from(theme: TerminalTheme) -> Self {
        Self {
            name: theme.name,
            color_scheme: theme.color_scheme,
            font_family: theme.font_family,
            font_size: theme.font_size,
            line_height: theme.line_height,
            padding: theme.padding,
            cursor_style: CursorStyleField(theme.cursor_style),
            cursor_blink: theme.cursor_blink,
            shell: theme.shell,
        }
    }
}

impl Default for TerminalTheme {
    fn default() -> Self {
        Self::from(TerminalThemeSerde::default())
    }
}

impl TerminalTheme {
    const DEFAULT_FONT_SIZE: f32 = 14.0;
    const DEFAULT_LINE_HEIGHT: f32 = 1.2;
    const DEFAULT_PADDING: f32 = 4.0;
    const DEFAULT_CURSOR_STYLE: CursorStyle = CursorStyle::Block;
    const DEFAULT_CURSOR_BLINK: bool = true;
}

impl From<(&TerminalSettings, &str)> for TerminalTheme {
    fn from((settings, name): (&TerminalSettings, &str)) -> Self {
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
        if (settings.font_size - Self::DEFAULT_FONT_SIZE).abs() > f32::EPSILON {
            theme.font_size = settings.font_size;
        }
        if (settings.line_height - Self::DEFAULT_LINE_HEIGHT).abs() > f32::EPSILON {
            theme.line_height = settings.line_height;
        }
        if (settings.padding - Self::DEFAULT_PADDING).abs() > f32::EPSILON {
            theme.padding = settings.padding;
        }
        if settings.cursor_style != Self::DEFAULT_CURSOR_STYLE {
            theme.cursor_style = settings.cursor_style;
        }
        if settings.cursor_blink != Self::DEFAULT_CURSOR_BLINK {
            theme.cursor_blink = settings.cursor_blink;
        }
        theme
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_manifest::manifest::ManifestPlugin;
    use vmux_manifest::settings::RawRonFields;

    #[test]
    fn terminal_color_schemes_load_from_terminal_feature_manifest() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_manifest::RegistryPlugin,
            ManifestPlugin::new(crate::Feature::MANIFEST),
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
