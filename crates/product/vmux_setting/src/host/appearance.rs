use bevy_app::prelude::*;
use bevy_ecs::message::MessageWriter;
use bevy_ecs::prelude::*;
use bevy_window::{WindowTheme, WindowThemeChanged};
pub use vmux_ecs::{ColorSchemeChanged, ResolvedColorScheme, ResolvedScheme};

pub(crate) struct AppearancePlugin;

impl Plugin for AppearancePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn)
            .add_message::<WindowThemeChanged>()
            .add_message::<ColorSchemeChanged>()
            .add_systems(Update, (track_window_theme, resolve).chain());
    }
}

fn spawn(mut commands: Commands) {
    commands.spawn((
        Name::new("System appearance"),
        SystemAppearance::default(),
        ResolvedColorScheme::default(),
    ));
}

#[derive(Component, Default, Clone, Copy, Debug)]
pub struct SystemAppearance(pub Option<ResolvedScheme>);

fn track_window_theme(
    mut reader: PopulatedMessageReader<WindowThemeChanged>,
    mut system: Single<&mut SystemAppearance>,
) {
    for ev in reader.read() {
        let scheme = match ev.theme {
            WindowTheme::Light => ResolvedScheme::Light,
            WindowTheme::Dark => ResolvedScheme::Dark,
        };
        if system.0 != Some(scheme) {
            system.0 = Some(scheme);
        }
    }
}

fn resolve(
    If(appearance): If<Single<Ref<crate::AppearanceSettings>>>,
    system: Single<Ref<SystemAppearance>>,
    mut resolved: Single<&mut ResolvedColorScheme>,
    mut changed: MessageWriter<ColorSchemeChanged>,
) {
    if !appearance.is_changed() && !system.is_changed() {
        return;
    }
    let next = ResolvedScheme::from((appearance.mode, system.0));
    if resolved.0 != next {
        resolved.0 = next;
        changed.write(ColorSchemeChanged(next));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ColorScheme;

    #[test]
    fn explicit_modes_ignore_os() {
        assert_eq!(
            ResolvedScheme::from((ColorScheme::Light, Some(ResolvedScheme::Dark))),
            ResolvedScheme::Light
        );
        assert_eq!(
            ResolvedScheme::from((ColorScheme::Dark, Some(ResolvedScheme::Light))),
            ResolvedScheme::Dark
        );
    }

    #[test]
    fn device_follows_os_and_defaults_dark() {
        assert_eq!(
            ResolvedScheme::from((ColorScheme::Device, Some(ResolvedScheme::Light))),
            ResolvedScheme::Light
        );
        assert_eq!(
            ResolvedScheme::from((ColorScheme::Device, Some(ResolvedScheme::Dark))),
            ResolvedScheme::Dark
        );
        assert_eq!(
            ResolvedScheme::from((ColorScheme::Device, None)),
            ResolvedScheme::Dark
        );
    }
}
