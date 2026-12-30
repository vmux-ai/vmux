use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, Revision};
use vmux_job::{BlockingTaskFailed, JobSet};

use super::io::{Open, OpenOutcome, SubmittedOwner};
use super::{
    Artifact, Bind, Binding, DurableRevision, Environment, Handle, Installation, LastOperation,
    Location, Opening, Ready, Restored, Retained, Store, StoreFailure,
};
use crate::FlagDeclarations;
use crate::cache_document::Envelope;
use crate::flag::{Context, OfflinePolicy, Retention, RetentionStatus, Source, SubjectKind};
use crate::runtime::{Lease, Now};
use crate::snapshot::ValidDocument;
use crate::{Definition, Generation, Provider, Receive, Set};

pub(super) struct StorePlugin;

impl bevy_app::Plugin for StorePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(reset)
            .add_systems(
                Update,
                (open, ApplyDeferred)
                    .chain()
                    .in_set(Bind)
                    .after(Set::Clock)
                    .before(Set::Prepare),
            )
            .add_systems(
                Update,
                (opened, restore, retention)
                    .chain()
                    .after(JobSet::Apply)
                    .before(Set::Accept),
            );
    }
}

fn open(
    stores: Populated<
        (Entity, &Location),
        (
            With<Store>,
            Without<Opening>,
            Without<Ready>,
            Without<StoreFailure>,
        ),
    >,
    mut commands: Commands,
) {
    for (store, location) in &stores {
        commands.entity(store).insert(Opening);
        commands.spawn((
            OperationBundle::named("flags.cache.open"),
            ChildOf(store),
            Open {
                path: location.0.clone(),
            },
        ));
    }
}

fn reset(
    trigger: On<Insert<Binding>>,
    mut providers: Query<(&mut Generation, &mut Lease), With<Provider>>,
    mut commands: Commands,
) {
    let entity = trigger.entity;
    let Ok((mut generation, mut lease)) = providers.get_mut(entity) else {
        return;
    };
    generation.0 = generation.0.saturating_add(1);
    lease.available = false;
    commands.entity(entity).try_remove::<Restored>();
}

fn opened(
    mut inputs: Populated<
        (
            Entity,
            &ChildOf,
            &SubmittedOwner,
            Option<&mut OpenOutcome>,
            Option<&BlockingTaskFailed<OpenOutcome>>,
        ),
        Or<(With<OpenOutcome>, With<BlockingTaskFailed<OpenOutcome>>)>,
    >,
    stores: Query<(), With<Store>>,
    mut commands: Commands,
) {
    for (entity, owner, accepted, outcome, failed) in &mut inputs {
        let store = owner.parent();
        if !stores.contains(store) || accepted.0 != Some(owner.parent()) {
            commands.entity(entity).despawn();
            continue;
        }
        let outcome = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("consumed cache open".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => Err("consumed cache open".into()),
        };
        commands.entity(entity).despawn();
        commands.entity(store).remove::<Opening>();
        let opened = match outcome {
            Ok(opened) => opened,
            Err(error) => {
                commands.entity(store).insert(StoreFailure(error));
                continue;
            }
        };
        commands.entity(store).insert(Handle(opened.writer));
        let envelope = match opened.bytes {
            Some(bytes) => Envelope::try_from(bytes.as_slice()),
            None => Ok(Envelope::default()),
        };
        let envelope = match envelope {
            Ok(envelope) => envelope,
            Err(error) => {
                commands.entity(store).insert(StoreFailure(error));
                continue;
            }
        };
        for snapshot in envelope.snapshots {
            let bytes = serde_json::to_vec(&snapshot.document).expect("validated cached snapshot");
            commands.spawn((
                Name::new(snapshot.document.environment),
                ChildOf(store),
                Artifact {
                    identity: snapshot.identity,
                    bytes,
                },
            ));
        }
        for record in envelope.retained {
            commands.spawn((
                Name::new(record.flag),
                ChildOf(store),
                Retained,
                Environment(record.environment),
                Installation(record.installation),
                Revision(record.revision),
                DurableRevision(record.revision),
            ));
        }
        for assignment in envelope.assignments {
            commands.spawn((
                Name::new(assignment.flag.clone()),
                ChildOf(store),
                assignment,
            ));
        }
        commands.entity(store).insert((
            Revision(envelope.sequence),
            LastOperation(envelope.operation),
            Ready,
        ));
    }
}

fn restore(
    providers: Query<(Entity, &Name, &Generation, &Binding, Option<&Restored>), With<Provider>>,
    stores: Query<(), With<Ready>>,
    artifacts: Query<(&Name, &ChildOf, &Artifact)>,
    now: Query<&Now>,
    mut received: MessageWriter<Receive>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (provider, environment, generation, binding, restored) in &providers {
        if !stores.contains(binding.store)
            || restored.is_some_and(|restored| restored.generation == generation.0)
        {
            continue;
        }
        for (name, owner, artifact) in &artifacts {
            if owner.parent() != binding.store
                || name.as_str() != environment.as_str()
                || artifact.identity != binding.identity
            {
                continue;
            }
            if let Ok(document) = crate::snapshot::Document::try_from(artifact.bytes.as_slice())
                && ValidDocument::try_from((&document, environment.as_str(), now)).is_ok()
            {
                received.write(Receive {
                    receipt: None,
                    provider,
                    generation: generation.0,
                    document,
                    source: Source::Cache,
                });
            }
        }
        commands.entity(provider).insert(Restored {
            generation: generation.0,
        });
    }
}

fn retention(
    definitions: Query<(Entity, &ChildOf, &Definition, Option<&Retention>)>,
    providers: Query<(&Name, &Binding), With<Provider>>,
    stores: Query<(Has<Ready>, Has<StoreFailure>), With<Store>>,
    sources: Query<&FlagDeclarations>,
    scopes: Query<&Context>,
    records: Query<(&Name, &Environment, &Installation, &Revision, &ChildOf), With<Retained>>,
    mut commands: Commands,
) {
    for (entity, owner, definition, existing) in &definitions {
        let Ok((environment, binding)) = providers.get(owner.parent()) else {
            continue;
        };
        let Ok(source) = sources.get(definition.source) else {
            continue;
        };
        let Some(declaration) = source.0.get(definition.index) else {
            continue;
        };
        if declaration.offline != OfflinePolicy::RetainOff {
            continue;
        }
        let status = match stores.get(binding.store) {
            Ok((true, false)) => {
                let context = scopes.get(definition.scope);
                if !context.is_ok_and(|context| {
                    context.subject.kind == SubjectKind::Installation
                        && context.subject.key == binding.installation
                        && crate::flag::ValidContext::try_from(context).is_ok()
                }) {
                    Retention::FAILED
                } else {
                    let mut status = Retention::ABSENT;
                    for (flag, namespace, installation, revision, owner) in &records {
                        if owner.parent() == binding.store
                            && flag.as_str() == declaration.key
                            && namespace.0 == environment.as_str()
                            && installation.0 == binding.installation
                        {
                            status = Retention {
                                status: RetentionStatus::Off,
                                revision: Some(revision.0),
                            };
                            break;
                        }
                    }
                    status
                }
            }
            Ok((_, true)) | Err(_) => Retention::FAILED,
            _ => Retention::RESTORING,
        };
        if existing != Some(&status) {
            commands.entity(entity).insert(status);
        }
    }
}
