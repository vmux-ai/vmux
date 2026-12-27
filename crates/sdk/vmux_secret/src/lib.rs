use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{IoTaskPlugin, IoTaskSet};

pub use model::{
    Backend, BackendKind, DefaultStore, DeleteRequest, Deleted, Failed, GetRequest, Key, Loaded,
    MemoryEntries, Operation, OperationKind, Outcome, OutcomeKind, SecretError, SetRequest, Stored,
    Value,
};

mod collect;
mod dispatch;
mod model;
mod platform;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SecretPlugin {
    pub default_backend: Backend,
}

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

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SecretSet {
    Retire,
    Admit,
    Collect,
}

impl Plugin for SecretPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(IoTaskPlugin::<model::KeychainTaskOutput, SecretError>::default())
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
                    IoTaskSet::of::<model::KeychainTaskOutput, SecretError>(),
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
