use std::mem;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::reflect::AppTypeRegistry;
use vmux_contract::ProfileId;
use vmux_ecs::record::{Captured, StoredComponent};
use vmux_ecs::{Loading, Revision, Uuid as Id};

use super::{
    Creation, EnsureDirectory, Initializing, MutationCompleted, Sent, Target, WriteRequest, Writing,
};
use crate::account::Set;
use crate::catalog::{Error, Root};
use crate::profile::{Binding, Failure, FailureKind, SyncEnabled};
#[cfg(feature = "profile-sync")]
use crate::sync::{CheckpointChange, ExpectedScope};

pub(super) struct DispatchPlugin;

impl bevy_app::Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (propose, write).chain().in_set(Set::Write));
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
struct Capture {
    entity: Entity,
    parent: &'static ChildOf,
    id: &'static Id,
    target: &'static Target,
    captured: &'static mut Captured,
    name: Option<&'static Name>,
    directory: Option<&'static ProfileId>,
    revision: Option<&'static Revision>,
    ensure: Option<&'static EnsureDirectory>,
    creation: Has<Creation>,
    initializing: Has<Initializing>,
    binding: Option<&'static Binding>,
    sync: Option<&'static SyncEnabled>,
    #[cfg(feature = "profile-sync")]
    scope: Option<&'static ExpectedScope>,
    #[cfg(feature = "profile-sync")]
    checkpoint: Option<&'static CheckpointChange>,
}

#[derive(Component)]
struct Writable;

fn propose(
    mut captures: Populated<Capture, (Without<Sent>, Without<Writable>)>,
    registry: Res<AppTypeRegistry>,
    mut commands: Commands,
) {
    let registry = registry.read();
    for mut capture in &mut captures {
        if capture.initializing || capture.creation {
            commands.entity(capture.entity).insert(Writable);
            continue;
        }
        let (target, name, binding, sync) =
            (capture.target, capture.name, capture.binding, capture.sync);
        let Some(revision) = capture.revision.map(|revision| revision.0) else {
            capture.captured.0 = Err("missing mutation revision".into());
            commands.entity(capture.entity).insert(Writable);
            continue;
        };
        let mut value = mem::replace(&mut capture.captured.0, Err("capture consumed".into()));
        if let Ok(records) = &mut value {
            let mut failure = None;
            for record in records {
                if record.id != target.0 {
                    if binding.is_some_and(|binding| !crate::BindingState::from(binding).linked) {
                        match record
                            .revision
                            .checked_add(1)
                            .filter(|revision| *revision <= i64::MAX as u64)
                        {
                            Some(next) => record.revision = next,
                            None => {
                                failure = Some("profile revision exhausted".into());
                                break;
                            }
                        }
                        match StoredComponent::try_from((&*registry, &SyncEnabled(false))) {
                            Ok(encoded) => {
                                if let Some(slot) =
                                    record.components.iter_mut().find(|c| c.key == encoded.key)
                                {
                                    *slot = encoded;
                                } else {
                                    record.components.push(encoded);
                                }
                            }
                            Err(error) => {
                                failure = Some(error.to_string());
                                break;
                            }
                        }
                    }
                    continue;
                }
                record.revision = revision;
                let encoded = if let Some(binding) = binding {
                    StoredComponent::try_from((&*registry, binding))
                        .map_err(|error| error.to_string())
                } else if let Some(sync) = sync {
                    StoredComponent::try_from((&*registry, sync)).map_err(|error| error.to_string())
                } else if let Some(name) = name {
                    StoredComponent::try_from((&*registry, name)).map_err(|error| error.to_string())
                } else {
                    Err("missing profile rename payload".into())
                };
                match encoded {
                    Ok(encoded) => {
                        if let Some(slot) =
                            record.components.iter_mut().find(|c| c.key == encoded.key)
                        {
                            *slot = encoded;
                        } else {
                            record.components.push(encoded);
                        }
                    }
                    Err(error) => {
                        failure = Some(error);
                        break;
                    }
                }
            }
            if let Some(error) = failure {
                value = Err(error);
            }
        }
        capture.captured.0 = value;
        commands.entity(capture.entity).insert(Writable);
    }
}

fn write(
    mut captures: Populated<Capture, (Without<Sent>, With<Writable>)>,
    generations: Query<&Revision, With<Root>>,
    mut requests: MessageWriter<WriteRequest>,
    mut replies: MessageWriter<MutationCompleted>,
    mut commands: Commands,
    #[cfg(feature = "profile-sync")] sessions: Query<&crate::sync_runtime::SyncSession, With<Root>>,
) {
    for mut capture in &mut captures {
        let root = capture.parent.parent();
        let (entity, id, target) = (capture.entity, capture.id, capture.target);
        let (name, binding, sync) = (capture.name, capture.binding, capture.sync);
        let (creation, initializing) = (capture.creation, capture.initializing);
        #[cfg(feature = "profile-sync")]
        if capture.scope.is_some_and(|scope| {
            !sessions
                .get(root)
                .is_ok_and(|s| s.connection.is_some() && s.scope.as_ref() == Some(scope))
        }) {
            replies.write(MutationCompleted::from((
                root,
                id,
                Failure::from(FailureKind::AccountMismatch),
                creation,
            )));
            commands.entity(root).remove::<Writing>();
            commands.entity(entity).despawn();
            continue;
        }
        let Ok(generation) = generations.get(root) else {
            continue;
        };
        let value = mem::replace(&mut capture.captured.0, Err("capture consumed".into()));
        let intent = if initializing {
            Some(serde_json::json!({"initialize": target.0}).to_string())
        } else if creation {
            name.map(|l| serde_json::json!({"create": l.as_str()}).to_string())
        } else if let Some(binding) = binding {
            Some(serde_json::json!({"link": target.0, "binding": binding}).to_string())
        } else if let Some(sync) = sync {
            Some(serde_json::json!({"sync": target.0, "enabled": sync.0}).to_string())
        } else {
            name.map(|l| serde_json::json!({"rename": target.0, "name": l.as_str()}).to_string())
        };
        let directory = if creation {
            capture.directory.map(|dir| Some(dir.0.clone()))
        } else {
            Some(capture.ensure.map(|dir| dir.0.clone()))
        };
        let (records, operation_id, intent, directory) =
            match (value, id.0.parse(), intent, directory) {
                (Ok(records), Ok(operation_id), Some(intent), Some(directory)) => {
                    (records, operation_id, intent, directory)
                }
                (Err(error), ..) => {
                    let failure = Failure::from((FailureKind::Storage, error));
                    if initializing {
                        commands.entity(root).insert(Error(failure));
                    } else {
                        replies.write(MutationCompleted::from((root, id, failure, creation)));
                    }
                    commands.entity(root).remove::<(Writing, Loading)>();
                    commands.entity(entity).despawn();
                    continue;
                }
                _ => {
                    let failure =
                        Failure::from((FailureKind::Storage, "incomplete mutation payload".into()));
                    replies.write(MutationCompleted::from((root, id, failure, creation)));
                    commands.entity(root).remove::<(Writing, Loading)>();
                    commands.entity(entity).despawn();
                    continue;
                }
            };
        #[cfg(feature = "profile-sync")]
        let intent = if let (Some(scope), Some(checkpoint)) = (capture.scope, capture.checkpoint) {
            serde_json::json!({"profile_adopt": target.0, "name": name.map(|name| name.as_str()), "scope": scope, "checkpoint": checkpoint, "creation": creation}).to_string()
        } else {
            intent
        };
        requests.write(WriteRequest {
            entity,
            root,
            generation: generation.0,
            operation_id,
            intent,
            target_id: target.0,
            records,
            directory,
            exclusive: creation,
            #[cfg(feature = "profile-sync")]
            outbound: None,
            #[cfg(feature = "profile-sync")]
            scope: capture.scope.cloned(),
            #[cfg(feature = "profile-sync")]
            checkpoint: capture.checkpoint.cloned(),
        });
        commands.entity(entity).insert(Sent).remove::<Captured>();
    }
}
