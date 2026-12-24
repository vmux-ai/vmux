#[cfg(feature = "native")]
use bevy_app::{App, Plugin, Startup, Update};
#[cfg(feature = "native")]
use bevy_ecs::prelude::{Changed, Commands, Entity, Query};
use bevy_ecs::prelude::{Component, Resource};
#[cfg(feature = "native")]
use bevy_ecs::system::NonSendMarker;
use vmux_page::PageAppearance;

#[cfg(feature = "native")]
use crate::platform::{Host, WindowPlatform};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowGlassStyle {
    None,
    #[default]
    Mica,
    Acrylic,
    Tabbed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowCornerStyle {
    #[default]
    Default,
    Square,
    Round,
    RoundSmall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceRgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Default for SurfaceRgb {
    fn default() -> Self {
        Self {
            r: 24,
            g: 24,
            b: 27,
        }
    }
}

impl From<[f32; 3]> for SurfaceRgb {
    fn from([r, g, b]: [f32; 3]) -> Self {
        Self {
            r: (r.clamp(0.0, 1.0) * 255.0).round() as u8,
            g: (g.clamp(0.0, 1.0) * 255.0).round() as u8,
            b: (b.clamp(0.0, 1.0) * 255.0).round() as u8,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SystemAppearance {
    Light,
    #[default]
    Dark,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackdropOutcome {
    Applied,
    SolidFallback,
    #[default]
    Unsupported,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowBackdropConfig {
    pub style: WindowGlassStyle,
    pub appearance: PageAppearance,
    pub corners: WindowCornerStyle,
    pub frameless: bool,
    pub caption_color: Option<SurfaceRgb>,
    pub fallback_background: SurfaceRgb,
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DetectedSystemAppearance(pub SystemAppearance);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowBackdropState(pub BackdropOutcome);

#[cfg(feature = "native")]
#[derive(Default, Clone, Copy, Debug)]
pub struct WindowBackdropPlugin;

#[cfg(feature = "native")]
impl Plugin for WindowBackdropPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, detect_appearance)
            .add_systems(Update, apply_backdrop);
    }
}

#[cfg(feature = "native")]
fn detect_appearance(mut commands: Commands) {
    commands.insert_resource(DetectedSystemAppearance(Host::detect_system_appearance()));
}

#[cfg(feature = "native")]
fn apply_backdrop(
    _main_thread: NonSendMarker,
    windows: Query<(Entity, &WindowBackdropConfig), Changed<WindowBackdropConfig>>,
    mut commands: Commands,
) {
    for (entity, config) in &windows {
        let outcome = Host::apply_window_backdrop(entity, *config);
        commands.entity(entity).insert(WindowBackdropState(outcome));
    }
}
