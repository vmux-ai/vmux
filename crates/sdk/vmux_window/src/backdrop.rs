#[cfg(feature = "native")]
use bevy_app::{App, Plugin, Startup};
#[cfg(feature = "native")]
use bevy_ecs::prelude::{
    Commands, Entity, Insert, IntoScheduleConfigs, Name, On, Populated, Query, Res, Single, With,
    Without,
};
use bevy_ecs::prelude::{Component, Resource};
#[cfg(feature = "native")]
use bevy_ecs::system::NonSendMarker;

#[cfg(feature = "native")]
use crate::platform::{PlatformQuery, WindowBackdropApply};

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
pub enum WindowAppearance {
    Light,
    #[default]
    Dark,
    System,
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
#[component(immutable)]
pub struct WindowBackdropConfig {
    pub style: WindowGlassStyle,
    pub appearance: WindowAppearance,
    pub corners: WindowCornerStyle,
    pub frameless: bool,
    pub caption_color: Option<SurfaceRgb>,
    pub fallback_background: SurfaceRgb,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct BackdropEnvConfig {
    pub wayland_display: Option<String>,
    pub display: Option<String>,
    pub xdg_session_type: Option<String>,
    pub xdg_current_desktop: Option<String>,
    pub desktop_session: Option<String>,
    pub hyprland_instance_signature: Option<String>,
    pub swaysock: Option<String>,
    pub kde_full_session: Option<String>,
    pub gtk_theme: Option<String>,
    pub qt_style_override: Option<String>,
    pub colorfgbg: Option<String>,
    pub config_appearance: SystemAppearance,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DetectedSystemAppearance(pub SystemAppearance);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowBackdropState(pub BackdropOutcome);

#[cfg(feature = "native")]
#[derive(Default, Clone, Copy, Debug)]
pub struct WindowBackdropPlugin;

#[cfg(feature = "native")]
impl Plugin for WindowBackdropPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<BackdropEnvConfig>() {
            app.insert_resource(BackdropEnvConfig::from(PlatformQuery(())));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<DetectedSystemAppearance>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Detected system appearance"),
                DetectedSystemAppearance::default(),
            ));
        }
        app.add_observer(apply)
            .add_systems(Startup, (detect_appearance, apply_initial).chain());
    }
}

#[cfg(feature = "native")]
fn detect_appearance(
    env: Res<BackdropEnvConfig>,
    mut detected: Single<&mut DetectedSystemAppearance>,
) {
    detected.0 = SystemAppearance::from(&*env);
}

#[cfg(feature = "native")]
fn apply(
    trigger: On<Insert<WindowBackdropConfig>>,
    _main_thread: NonSendMarker,
    env: Res<BackdropEnvConfig>,
    windows: Query<&WindowBackdropConfig>,
    mut commands: Commands,
) {
    let entity = trigger.entity;
    let Ok(config) = windows.get(entity) else {
        return;
    };
    let outcome = BackdropOutcome::from(WindowBackdropApply {
        window_entity: entity,
        config: *config,
        env: &env,
    });
    commands
        .entity(entity)
        .try_insert(WindowBackdropState(outcome));
}

#[cfg(feature = "native")]
fn apply_initial(
    _main_thread: NonSendMarker,
    env: Res<BackdropEnvConfig>,
    windows: Populated<(Entity, &WindowBackdropConfig), Without<WindowBackdropState>>,
    mut commands: Commands,
) {
    for (entity, config) in &windows {
        let outcome = BackdropOutcome::from(WindowBackdropApply {
            window_entity: entity,
            config: *config,
            env: &env,
        });
        commands
            .entity(entity)
            .try_insert(WindowBackdropState(outcome));
    }
}
