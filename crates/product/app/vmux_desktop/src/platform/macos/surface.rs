use bevy_app::prelude::*;

#[cfg(target_os = "macos")]
pub(crate) struct MacosSurfacePlugin;

#[cfg(target_os = "macos")]
impl Plugin for MacosSurfacePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(not(feature = "native-glass"))]
        let _ = app;
        #[cfg(feature = "native-glass")]
        app.add_plugins((super::glass::GlassPlugin, super::splash::SplashPlugin));
    }
}
