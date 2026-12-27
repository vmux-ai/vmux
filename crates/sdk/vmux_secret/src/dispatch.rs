use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use tracing::warn;

use crate::SecretSet;
use crate::model::{
    Backend, BackendKind, DeleteRequest, Deleted, Failed, GetRequest, Key, Loaded, MemoryEntries,
    Operation, OperationKind, Outcome, OutcomeKind, SecretError, SetRequest, Stored,
};

pub(super) struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (admit_set, admit_get, admit_delete)
                .chain()
                .in_set(SecretSet::Admit),
        );
    }
}

fn admit_set(
    mut requests: MessageReader<SetRequest>,
    mut stores: Query<(&Backend, &mut MemoryEntries)>,
    mut commands: Commands,
    mut stored: MessageWriter<Stored>,
    mut failed: MessageWriter<Failed>,
) {
    for request in requests.read() {
        let store = request.store;
        let Ok((backend, mut memory)) = stores.get_mut(store) else {
            warn!(?store, "secret store entity is missing or lacks Backend");
            failed.write(Failed {
                store,
                key: request.key.clone(),
                error: SecretError::BackendUnavailable,
            });
            continue;
        };
        let key = match Key::try_from((backend, &request.key)) {
            Ok(key) => key,
            Err(error) => {
                warn!(
                    service = %request.key.service,
                    account = %request.key.account,
                    %error,
                    "rejected secret set request"
                );
                commands.spawn((
                    ChildOf(store),
                    Operation {
                        store,
                        key: request.key.clone(),
                        kind: OperationKind::Set,
                    },
                    Outcome {
                        kind: OutcomeKind::Failed,
                        value: None,
                        error: Some(error.clone()),
                    },
                ));
                failed.write(Failed {
                    store,
                    key: request.key.clone(),
                    error,
                });
                continue;
            }
        };
        if backend.kind == BackendKind::Memory {
            memory.0.insert(
                (key.service.clone(), key.account.clone()),
                request.value.clone(),
            );
            commands.spawn((
                ChildOf(store),
                Operation {
                    store,
                    key: key.clone(),
                    kind: OperationKind::Set,
                },
                Outcome {
                    kind: OutcomeKind::Stored,
                    value: None,
                    error: None,
                },
            ));
            stored.write(Stored { store, key });
        }
    }
}

fn admit_get(
    mut requests: MessageReader<GetRequest>,
    stores: Query<(&Backend, &MemoryEntries)>,
    mut commands: Commands,
    mut loaded: MessageWriter<Loaded>,
    mut failed: MessageWriter<Failed>,
) {
    for request in requests.read() {
        let store = request.store;
        let Ok((backend, memory)) = stores.get(store) else {
            warn!(?store, "secret store entity is missing or lacks Backend");
            failed.write(Failed {
                store,
                key: request.key.clone(),
                error: SecretError::BackendUnavailable,
            });
            continue;
        };
        let key = match Key::try_from((backend, &request.key)) {
            Ok(key) => key,
            Err(error) => {
                warn!(
                    service = %request.key.service,
                    account = %request.key.account,
                    %error,
                    "rejected secret get request"
                );
                commands.spawn((
                    ChildOf(store),
                    Operation {
                        store,
                        key: request.key.clone(),
                        kind: OperationKind::Get,
                    },
                    Outcome {
                        kind: OutcomeKind::Failed,
                        value: None,
                        error: Some(error.clone()),
                    },
                ));
                failed.write(Failed {
                    store,
                    key: request.key.clone(),
                    error,
                });
                continue;
            }
        };
        if backend.kind == BackendKind::Memory {
            let value = memory
                .0
                .get(&(key.service.clone(), key.account.clone()))
                .cloned();
            commands.spawn((
                ChildOf(store),
                Operation {
                    store,
                    key: key.clone(),
                    kind: OperationKind::Get,
                },
                Outcome {
                    kind: OutcomeKind::Loaded,
                    value: value.clone(),
                    error: None,
                },
            ));
            loaded.write(Loaded { store, key, value });
        }
    }
}

fn admit_delete(
    mut requests: MessageReader<DeleteRequest>,
    mut stores: Query<(&Backend, &mut MemoryEntries)>,
    mut commands: Commands,
    mut deleted: MessageWriter<Deleted>,
    mut failed: MessageWriter<Failed>,
) {
    for request in requests.read() {
        let store = request.store;
        let Ok((backend, mut memory)) = stores.get_mut(store) else {
            warn!(?store, "secret store entity is missing or lacks Backend");
            failed.write(Failed {
                store,
                key: request.key.clone(),
                error: SecretError::BackendUnavailable,
            });
            continue;
        };
        let key = match Key::try_from((backend, &request.key)) {
            Ok(key) => key,
            Err(error) => {
                warn!(
                    service = %request.key.service,
                    account = %request.key.account,
                    %error,
                    "rejected secret delete request"
                );
                commands.spawn((
                    ChildOf(store),
                    Operation {
                        store,
                        key: request.key.clone(),
                        kind: OperationKind::Delete,
                    },
                    Outcome {
                        kind: OutcomeKind::Failed,
                        value: None,
                        error: Some(error.clone()),
                    },
                ));
                failed.write(Failed {
                    store,
                    key: request.key.clone(),
                    error,
                });
                continue;
            }
        };
        if backend.kind == BackendKind::Memory {
            memory.0.remove(&(key.service.clone(), key.account.clone()));
            commands.spawn((
                ChildOf(store),
                Operation {
                    store,
                    key: key.clone(),
                    kind: OperationKind::Delete,
                },
                Outcome {
                    kind: OutcomeKind::Deleted,
                    value: None,
                    error: None,
                },
            ));
            deleted.write(Deleted { store, key });
        }
    }
}
