use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_session::provider::Source;
use vmux_session::{ProviderArchiveCompleted, ProviderArchiveWriteRequest};

use super::{SourceKind, SourcePaths};
use crate::host::acp::environment::{AcpEnvConfig, ProcessAcpEnv};

mod refresh;
#[cfg(test)]
mod tests;
mod write;

pub(super) struct ArchivePlugin;

impl bevy_app::prelude::Plugin for ArchivePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ProviderArchiveWriteRequest>()
            .add_message::<ProviderArchiveCompleted>()
            .add_plugins((write::WritePlugin, refresh::RefreshPlugin));
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct RefreshRequested;

#[derive(bevy_ecs::system::SystemParam)]
struct StorageReads<'w, 's> {
    paths: Option<Single<'w, 's, &'static SourcePaths>>,
    env: Option<Res<'w, AcpEnvConfig>>,
    sources: Query<'w, 's, (Entity, &'static SourceKind), With<Source>>,
    profile: vmux_ecs::profile::CurrentProfile<'w, 's>,
}

impl StorageReads<'_, '_> {
    fn paths(&self) -> Option<SourcePaths> {
        self.paths
            .as_ref()
            .map(|paths| (***paths).clone())
            .or_else(|| {
                let env = self
                    .env
                    .as_deref()
                    .cloned()
                    .unwrap_or_else(|| AcpEnvConfig::from(ProcessAcpEnv));
                SourcePaths::try_from(&env).ok()
            })
    }

    fn source(&self, requested: SourceKind) -> Option<Entity> {
        self.sources
            .iter()
            .find_map(|(entity, kind)| (*kind == requested).then_some(entity))
    }

    fn context(&self) -> vmux_session::provider::NativeContext {
        vmux_session::provider::NativeContext::capture(
            self.profile.entity(),
            self.profile.profile(),
            self.profile.paths(),
        )
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct ContextReads<'w, 's> {
    sources: Query<'w, 's, (), With<Source>>,
    contexts: Query<'w, 's, Option<&'static vmux_session::provider::NativeContext>>,
    profile: vmux_ecs::profile::CurrentProfile<'w, 's>,
}

impl ContextReads<'_, '_> {
    fn matches(&self, operation: Entity, source: Entity) -> bool {
        self.sources.contains(source)
            && self
                .contexts
                .get(operation)
                .ok()
                .flatten()
                .is_none_or(|context| {
                    *context
                        == vmux_session::provider::NativeContext::capture(
                            self.profile.entity(),
                            self.profile.profile(),
                            self.profile.paths(),
                        )
                })
    }
}
