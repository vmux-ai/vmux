#[cfg(feature = "ecs")]
use bevy_app::{App, Plugin, Update};
#[cfg(feature = "ecs")]
use bevy_ecs::prelude::*;
#[cfg(feature = "ecs")]
use vmux_ecs::{AsyncIoTaskPlugin, AsyncIoTaskSet};

#[cfg(feature = "ecs")]
pub use model::{
    Backend, BackendKind, DefaultStore, DeleteRequest, Deleted, Failed, GetRequest, Loaded,
    MemoryEntries, Operation, OperationKind, Outcome, OutcomeKind, SetRequest, Stored,
};
pub use model::{Key, SecretError, Value};
pub use platform::{KeychainBytes, KeychainExists, KeychainStored};

#[cfg(feature = "ecs")]
mod collect;
#[cfg(feature = "ecs")]
mod dispatch;
mod model;
mod platform;

#[cfg(feature = "ecs")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SecretPlugin {
    pub default_backend: Backend,
}

#[cfg(feature = "ecs")]
impl SecretPlugin {
    pub fn memory() -> Self {
        Self {
            default_backend: Backend::from(BackendKind::Memory),
        }
    }

    pub fn keychain(namespace: impl Into<String>) -> Self {
        Self {
            default_backend: Backend {
                kind: BackendKind::OsKeychain,
                namespace: namespace.into(),
            },
        }
    }
}

#[cfg(feature = "ecs")]
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SecretSet {
    Retire,
    Admit,
    Collect,
}

#[cfg(feature = "ecs")]
impl Plugin for SecretPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(AsyncIoTaskPlugin::<model::KeychainTaskOutput, SecretError>::default())
            .add_message::<SetRequest>()
            .add_message::<GetRequest>()
            .add_message::<DeleteRequest>()
            .add_message::<Stored>()
            .add_message::<Loaded>()
            .add_message::<Deleted>()
            .add_message::<Failed>()
            .configure_sets(
                Update,
                (
                    SecretSet::Retire,
                    SecretSet::Admit,
                    AsyncIoTaskSet::of::<model::KeychainTaskOutput, SecretError>(),
                    SecretSet::Collect,
                )
                    .chain(),
            )
            .add_plugins((
                dispatch::DispatchPlugin,
                platform::PlatformSecretPlugin,
                collect::CollectPlugin,
            ));
        if app
            .world_mut()
            .query_filtered::<Entity, With<DefaultStore>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Default secret store"),
                DefaultStore,
                self.default_backend.clone(),
            ));
        }
    }
}
