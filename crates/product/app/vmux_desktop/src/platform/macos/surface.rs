use bevy::prelude::*;

#[cfg(target_os = "macos")]
pub(crate) struct MacosSurfacePlugin;

#[cfg(target_os = "macos")]
impl Plugin for MacosSurfacePlugin {
    #[cfg_attr(not(feature = "native-glass"), allow(unused_variables))]
    fn build(&self, app: &mut App) {
        #[cfg(feature = "native-glass")]
        app.add_plugins((super::glass::GlassPlugin, super::splash::SplashPlugin));
    }
}
