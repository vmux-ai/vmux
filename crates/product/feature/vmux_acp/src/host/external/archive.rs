use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::session::provider::Source;
use vmux_contract::session::{ProviderArchiveCompleted, ProviderArchiveWriteRequest};

use super::{SourceKind, SourcePaths};
use crate::host::acp::environment::{AcpEnvConfig, ProcessAcpEnv};

mod refresh;
#[cfg(test)]
mod tests;
mod write;

pub(super) struct ArchivePlugin;

impl Plugin for ArchivePlugin {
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
    profiles: Query<'w, 's, vmux_ecs::profile::ActiveProfileQuery>,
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

    fn context(&self) -> vmux_contract::session::provider::NativeContext {
        let current = self.profiles.single().ok();
        vmux_contract::session::provider::NativeContext::capture(
            current.as_ref().map(|profile| profile.entity),
            current.as_ref().map(|profile| &profile.profile.0),
            current.as_ref().map(|profile| &profile.directories.0),
        )
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct ContextReads<'w, 's> {
    sources: Query<'w, 's, (), With<Source>>,
    contexts: Query<'w, 's, Option<&'static vmux_contract::session::provider::NativeContext>>,
    profiles: Query<'w, 's, vmux_ecs::profile::ActiveProfileQuery>,
}

impl ContextReads<'_, '_> {
    fn matches(&self, operation: Entity, source: Entity) -> bool {
        let current = self.profiles.single().ok();
        self.sources.contains(source)
            && self
                .contexts
                .get(operation)
                .ok()
                .flatten()
                .is_none_or(|context| {
                    *context
                        == vmux_contract::session::provider::NativeContext::capture(
                            current.as_ref().map(|profile| profile.entity),
                            current.as_ref().map(|profile| &profile.profile.0),
                            current.as_ref().map(|profile| &profile.directories.0),
                        )
                })
    }
}
