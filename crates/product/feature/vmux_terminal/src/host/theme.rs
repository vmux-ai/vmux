use std::hash::{Hash, Hasher};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_cef::prelude::*;
use vmux_ecs::page::{HandlesPaneFontZoom, PageReady, PaneFontZoomChange, PaneFontZoomRequest};
use vmux_ecs::{PipelinePlugin, PresentSet};
use vmux_feature::settings::SettingsSaveRequest;

use crate::settings::{TerminalSettings, TerminalTheme};
use crate::themes::{TerminalColorScheme, TerminalColorSchemes};
use crate::{Terminal, event::TermThemeEvent};

pub struct TerminalThemePlugin;

impl Plugin for TerminalThemePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((PipelinePlugin, crate::contract::TerminalContractPlugin))
            .add_systems(
                PostUpdate,
                (font_size, sync).chain().in_set(PresentSet::ProjectUi),
            );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalFontSizeChange {
    Increase,
    Decrease,
    Reset,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalFontSizeCommand {
    pub change: TerminalFontSizeChange,
}

impl TerminalFontSizeCommand {
    pub fn increase() -> Self {
        Self {
            change: TerminalFontSizeChange::Increase,
        }
    }

    pub fn decrease() -> Self {
        Self {
            change: TerminalFontSizeChange::Decrease,
        }
    }

    pub fn reset() -> Self {
        Self {
            change: TerminalFontSizeChange::Reset,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
struct AppliedTerminalTheme(u64);

struct ThemeSignature<'a>(&'a TerminalTheme);

impl ThemeSignature<'_> {
    fn compute(&self, colors: &TerminalColorScheme, follow_app_theme: bool) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        follow_app_theme.hash(&mut hasher);
        colors.foreground.hash(&mut hasher);
        colors.background.hash(&mut hasher);
        colors.cursor.hash(&mut hasher);
        colors.ansi.hash(&mut hasher);
        self.0.font_size.to_bits().hash(&mut hasher);
        self.0.line_height.to_bits().hash(&mut hasher);
        self.0.padding.to_bits().hash(&mut hasher);
        self.0.font_family.hash(&mut hasher);
        self.0.cursor_style.hash(&mut hasher);
        self.0.cursor_blink.hash(&mut hasher);
        hasher.finish()
    }
}

fn font_size(
    mut reader: MessageReader<TerminalFontSizeCommand>,
    mut pane_zoom_reader: MessageReader<PaneFontZoomRequest>,
    font_zoom_panes: Query<(), With<HandlesPaneFontZoom>>,
    mut terminal: Query<&mut TerminalSettings>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let Ok(mut terminal) = terminal.single_mut() else {
        return;
    };
    let mut changes: Vec<TerminalFontSizeChange> = reader.read().map(|cmd| cmd.change).collect();
    for request in pane_zoom_reader.read() {
        if !font_zoom_panes.contains(request.entity) {
            continue;
        }
        let change = match request.change {
            PaneFontZoomChange::Increase => TerminalFontSizeChange::Increase,
            PaneFontZoomChange::Decrease => TerminalFontSizeChange::Decrease,
            PaneFontZoomChange::Reset => TerminalFontSizeChange::Reset,
        };
        changes.push(change);
    }
    for change in changes {
        let name = terminal.default_theme.clone();
        let idx = match terminal.themes.iter().position(|theme| theme.name == name) {
            Some(idx) => idx,
            None => {
                let resolved = TerminalTheme::resolve_from(&terminal, &name);
                terminal.themes.push(resolved);
                terminal.themes.len() - 1
            }
        };
        let current = terminal.themes[idx].font_size;
        let next = match change {
            TerminalFontSizeChange::Increase => (current + 1.0).min(40.0),
            TerminalFontSizeChange::Decrease => (current - 1.0).max(6.0),
            TerminalFontSizeChange::Reset => 14.0,
        };
        if next == current {
            continue;
        }
        terminal.font_size = next;
        terminal.themes[idx].font_size = next;
        saves.write(SettingsSaveRequest);
    }
}

#[derive(SystemParam)]
struct TerminalThemeSources<'w, 's> {
    settings: Query<'w, 's, &'static TerminalSettings>,
    schemes: Option<Single<'w, 's, &'static TerminalColorSchemes>>,
    appearance: Option<Single<'w, 's, &'static vmux_contract::ResolvedColorScheme>>,
}

impl TerminalThemeSources<'_, '_> {
    fn resolve_scheme(
        schemes: &TerminalColorSchemes,
        name: &str,
        custom_themes: &[TerminalColorScheme],
    ) -> Option<TerminalColorScheme> {
        if let Some(theme) = custom_themes.iter().find(|theme| theme.name == name) {
            return Some(theme.clone());
        }
        if let Some(theme) = schemes.0.iter().find(|theme| theme.name == name) {
            return Some(theme.clone());
        }
        tracing::warn!("unknown terminal color scheme {name}; using the first registered scheme");
        schemes.0.first().cloned()
    }

    fn resolve(&self) -> Option<(TerminalTheme, TerminalColorScheme)> {
        let schemes = self.schemes.as_deref()?;
        let settings = self.settings.iter().next()?;
        let theme = TerminalTheme::resolve_from(settings, &settings.default_theme);
        let dark = self
            .appearance
            .as_deref()
            .map(|scheme| matches!(scheme.0, vmux_contract::ResolvedScheme::Dark))
            .unwrap_or(true);
        let colors = Self::resolve_scheme(schemes, "github-dark", &settings.custom_themes)?;
        let counterpart = match dark {
            true => colors.dark.as_deref(),
            false => colors.light.as_deref(),
        };
        let colors = match counterpart {
            Some(counterpart) => {
                Self::resolve_scheme(schemes, counterpart, &settings.custom_themes)
                    .unwrap_or(colors)
            }
            None => colors,
        };
        Some((theme, colors))
    }
}

fn sync(
    terminals: Populated<(Entity, Option<&AppliedTerminalTheme>), With<Terminal>>,
    newly_ready: Query<Entity, (With<Terminal>, Changed<PageReady>)>,
    If(browsers): If<NonSend<Browsers>>,
    sources: TerminalThemeSources,
    mut commands: Commands,
) {
    let follow_app_theme = true;
    let Some((theme, colors)) = sources.resolve() else {
        return;
    };
    let hash = ThemeSignature(&theme).compute(&colors, follow_app_theme);

    let mut targets = Vec::new();
    for (entity, applied) in &terminals {
        if (applied.map(|value| value.0) != Some(hash) || newly_ready.contains(entity))
            && browsers.can_emit_to(&entity)
        {
            targets.push(entity);
        }
    }
    if targets.is_empty() {
        return;
    }

    let event = TermThemeEvent {
        foreground: colors.foreground,
        background: colors.background,
        cursor: colors.cursor,
        ansi: colors.ansi,
        font_family: theme.font_family.clone(),
        font_size: theme.font_size,
        line_height: theme.line_height,
        padding: theme.padding,
        cursor_style: theme.cursor_style,
        cursor_blink: theme.cursor_blink,
        follow_app_theme,
    };

    for entity in targets {
        commands.entity(entity).insert(AppliedTerminalTheme(hash));
        commands.trigger(
            vmux_ecs::UiStateWrite::<vmux_ecs::event::TerminalUiState>::from_event(entity, &event),
        );
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::message::Messages;

    use super::*;

    struct ThemeFixture;

    impl ThemeFixture {
        fn terminal_theme(font_size: f32) -> TerminalTheme {
            TerminalTheme {
                name: "default".to_string(),
                color_scheme: "catppuccin-mocha".to_string(),
                font_family: "JetBrainsMono Nerd Font".to_string(),
                font_size,
                line_height: 1.2,
                padding: 4.0,
                cursor_style: vmux_api::terminal::CursorStyle::Block,
                cursor_blink: true,
                shell: "/bin/sh".to_string(),
            }
        }

        fn run_font_size(start: f32, command: TerminalFontSizeCommand) -> (f32, usize) {
            let settings = TerminalSettings {
                default_theme: "default".to_string(),
                themes: vec![Self::terminal_theme(start)],
                ..Default::default()
            };
            Self::run_with_settings(settings, command)
        }

        fn run_with_settings(
            settings: TerminalSettings,
            command: TerminalFontSizeCommand,
        ) -> (f32, usize) {
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                TerminalThemePlugin,
            ))
            .add_message::<SettingsSaveRequest>();
            app.world_mut().spawn(settings);
            app.world_mut()
                .resource_mut::<Messages<TerminalFontSizeCommand>>()
                .write(command);
            app.update();
            let size = <TerminalSettings as vmux_feature::settings::SettingsSection>::get_in(
                app.world_mut(),
            )
            .unwrap()
            .themes
            .iter()
            .find(|theme| theme.name == "default")
            .unwrap()
            .font_size;
            let saves = app
                .world_mut()
                .resource_mut::<Messages<SettingsSaveRequest>>()
                .drain()
                .count();
            (size, saves)
        }
    }

    #[test]
    fn font_size_materializes_missing_default_theme() {
        let settings = TerminalSettings {
            default_theme: "default".to_string(),
            themes: Vec::new(),
            ..Default::default()
        };
        let (size, saves) =
            ThemeFixture::run_with_settings(settings, TerminalFontSizeCommand::increase());
        assert_eq!(size, 15.0);
        assert_eq!(saves, 1);
    }

    #[test]
    fn font_size_increase_steps_up_and_persists() {
        let (size, writes) = ThemeFixture::run_font_size(14.0, TerminalFontSizeCommand::increase());
        assert_eq!(size, 15.0);
        assert_eq!(writes, 1);
    }

    #[test]
    fn font_size_decrease_steps_down_and_persists() {
        let (size, writes) = ThemeFixture::run_font_size(14.0, TerminalFontSizeCommand::decrease());
        assert_eq!(size, 13.0);
        assert_eq!(writes, 1);
    }

    #[test]
    fn font_size_increase_clamps_at_40() {
        let (size, _) = ThemeFixture::run_font_size(40.0, TerminalFontSizeCommand::increase());
        assert_eq!(size, 40.0);
    }

    #[test]
    fn font_size_decrease_clamps_at_6() {
        let (size, _) = ThemeFixture::run_font_size(6.0, TerminalFontSizeCommand::decrease());
        assert_eq!(size, 6.0);
    }

    #[test]
    fn font_size_reset_returns_to_14() {
        let (size, writes) = ThemeFixture::run_font_size(20.0, TerminalFontSizeCommand::reset());
        assert_eq!(size, 14.0);
        assert_eq!(writes, 1);
    }

    #[test]
    fn theme_signature_changes_with_font_size() {
        let colors = TerminalColorScheme {
            name: "test".to_string(),
            light: None,
            dark: None,
            foreground: [255, 255, 255].into(),
            background: [0, 0, 0].into(),
            cursor: [255, 255, 255].into(),
            ansi: [[0, 0, 0]; 16].into(),
        };
        let small = ThemeFixture::terminal_theme(14.0);
        let large = ThemeFixture::terminal_theme(15.0);
        assert_ne!(
            ThemeSignature(&small).compute(&colors, true),
            ThemeSignature(&large).compute(&colors, true)
        );
        assert_ne!(
            ThemeSignature(&small).compute(&colors, true),
            ThemeSignature(&small).compute(&colors, false)
        );
    }
}
