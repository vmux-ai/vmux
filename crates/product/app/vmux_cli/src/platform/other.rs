#[cfg(all(not(unix), feature = "runtime"))]
use std::fs::OpenOptions;
#[cfg(feature = "runtime")]
use std::io;

#[cfg(feature = "runtime")]
use bevy_app::{App, Plugin, Update};
#[cfg(feature = "runtime")]
use bevy_ecs::prelude::*;
#[cfg(feature = "runtime")]
use vmux_ecs::cli::{CliInvocation, CliOutcome};

#[cfg(not(unix))]
use super::InteractiveSelection;
#[cfg(all(not(unix), feature = "runtime"))]
use super::NonblockingReadFlags;

#[cfg(not(unix))]
impl From<(&str, &[String])> for InteractiveSelection {
    fn from(_: (&str, &[String])) -> Self {
        Self(None)
    }
}

#[cfg(all(not(unix), feature = "runtime"))]
impl From<&mut OpenOptions> for NonblockingReadFlags {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

#[cfg(feature = "runtime")]
pub(crate) struct PlatformCliPlugin;

#[cfg(feature = "runtime")]
impl Plugin for PlatformCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, open_app);
    }
}

#[cfg(feature = "runtime")]
fn open_app(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "app.open" {
            continue;
        }
        let result = Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "launching the Vmux app is not supported on this platform yet",
        ));
        commands.entity(entity).insert(CliOutcome::from(result));
    }
}
