use std::io;
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::docker::{Id, RunState};
use crate::http::{Response, UnixHttp};

use super::{
    BatchSet, Cancellation, Completion, Effect, Entry, EntryView, Failure, Finished, Identifier,
    NextCandidate, Observation, ObservationReady, ObservationRow, Poll, ReadError, RetryAt,
    RetryableReadError, RootData, Scope, Stage,
};

pub(super) struct ExecutePlugin;

impl Plugin for ExecutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (inspect, advance, apply, finish)
                .chain()
                .in_set(BatchSet::Execute),
        );
    }
}

fn inspect(
    roots: Query<RootData, With<Scope>>,
    entries: Query<EntryView, With<Entry>>,
    observations: Query<ObservationRow, With<Entry>>,
    cancellations: Query<&Cancellation, With<Scope>>,
    mut commands: Commands,
) {
    let Ok(root) = roots.single() else {
        return;
    };
    if *root.stage != Stage::Execute {
        return;
    }
    let Some(candidate) = NextCandidate::from((&entries, root.entity)).0 else {
        return;
    };
    let Ok(row) = entries.get(candidate) else {
        return;
    };
    let Some(links) = row.links else {
        return;
    };
    let cancellation = cancellations.get(root.entity).ok();
    for (target, _) in &links.0 {
        if Instant::now() >= root.deadline.0
            || cancellation.is_some_and(|cancellation| <()>::try_from(&cancellation.0).is_err())
        {
            return;
        }
        let Ok(obs) = observations.get(*target) else {
            continue;
        };
        if obs.failure.is_some()
            || obs
                .poll
                .is_some_and(|poll| poll.candidate == candidate && Instant::now() < poll.next)
        {
            continue;
        }
        let Ok(target_row) = entries.get(*target) else {
            continue;
        };
        let entity = &mut commands.entity(*target);
        match RunState::try_from((&root.endpoint.0, target_row.id.0.as_str())) {
            Ok(state) => {
                entity.insert(Observation(state)).remove::<ReadError>();
            }
            Err(error) => {
                let error = ReadError::from(error);
                entity.remove::<Observation>();
                if RetryableReadError::from(&error).0 {
                    entity.remove::<ReadError>();
                } else {
                    entity.insert(error);
                }
            }
        }
        entity.insert(Poll {
            candidate,
            next: Instant::now() + Duration::from_millis(200),
        });
    }
}

fn advance(
    roots: Query<RootData, With<Scope>>,
    entries: Query<EntryView, With<Entry>>,
    observations: Query<ObservationRow, With<Entry>>,
    mut commands: Commands,
) {
    let Ok(root) = roots.single() else {
        return;
    };
    if *root.stage != Stage::Execute {
        return;
    }
    let Some(candidate) = NextCandidate::from((&entries, root.entity)).0 else {
        return;
    };
    let Ok(row) = entries.get(candidate) else {
        return;
    };
    commands.entity(candidate).remove::<Effect>();
    let Some(links) = row.links else {
        return;
    };
    for (target, condition) in &links.0 {
        let Ok(obs) = observations.get(*target) else {
            continue;
        };
        let Ok(target_row) = entries.get(*target) else {
            continue;
        };
        let name = target_row.name;
        let result = if obs.failure.is_some() {
            Err(format!("dependency {name} failed to start"))
        } else if let Some(error) = obs.read_error {
            Err(format!("dependency {name}: {}", error.message))
        } else if let Some(observation) = obs.observation {
            ObservationReady::try_from((observation, *condition))
                .map(|ready| ready.0)
                .map_err(|error| format!("dependency {name}: {error}"))
        } else {
            Ok(false)
        };
        match result {
            Ok(true) => {}
            Ok(false) if Instant::now() < root.deadline.0 => return,
            Ok(false) => {
                commands
                    .entity(candidate)
                    .insert((
                        Finished,
                        Failure(format!(
                            "dependency {name}: container dependency did not become ready"
                        )),
                    ))
                    .remove::<RetryAt>();
                return;
            }
            Err(error) => {
                commands
                    .entity(candidate)
                    .insert((Finished, Failure(error)))
                    .remove::<RetryAt>();
                return;
            }
        }
    }
    commands.entity(candidate).insert(Effect);
}

fn apply(
    roots: Query<RootData, With<Scope>>,
    effects: Query<(Entity, &Identifier, &ChildOf, Option<&RetryAt>), With<Effect>>,
    cancellations: Query<&Cancellation, With<Scope>>,
    mut commands: Commands,
) {
    let Ok(root) = roots.single() else {
        return;
    };
    if *root.stage != Stage::Execute {
        return;
    }
    let cancellation = cancellations.get(root.entity).ok();
    for (entity, id, parent, retry) in &effects {
        if parent.parent() != root.entity {
            continue;
        }
        if cancellation.is_some_and(|cancellation| <()>::try_from(&cancellation.0).is_err()) {
            return;
        }
        if Instant::now() >= root.deadline.0 {
            commands.entity(entity).remove::<Effect>().insert((
                Finished,
                Failure("container start did not complete before its deadline".into()),
            ));
            continue;
        }
        if retry.is_some_and(|retry| Instant::now() < retry.0) {
            continue;
        }
        let start_result = Id::try_from(id.0.as_str()).and_then(|valid_id| {
            let http = UnixHttp {
                socket: root.endpoint.0.0.socket.clone(),
                timeout: Duration::from_secs(30),
            };
            let path = format!("/containers/{}/start", valid_id.0);
            let response = Response::try_from((&http, path.as_str(), [].as_slice()))?;
            if response.status == 304 {
                return Ok(());
            }
            Vec::<u8>::try_from(response)?;
            Ok(())
        });
        if let Err(error) = start_result {
            let error = ReadError::from(error);
            if RetryableReadError::from(&error).0 {
                commands
                    .entity(entity)
                    .insert(RetryAt(Instant::now() + Duration::from_millis(200)));
                continue;
            }
            commands.entity(entity).insert(Failure(error.message));
        }
        commands
            .entity(entity)
            .remove::<(Effect, RetryAt)>()
            .insert(Finished);
    }
}

fn finish(
    mut roots: Query<RootData, With<Scope>>,
    entries: Query<EntryView, With<Entry>>,
    observations: Query<ObservationRow, With<Entry>>,
    mut commands: Commands,
) {
    let Ok(mut root) = roots.single_mut() else {
        return;
    };
    if *root.stage != Stage::Execute || NextCandidate::from((&entries, root.entity)).0.is_some() {
        return;
    }
    let mut errors = Vec::new();
    for row in &entries {
        if row.parent.parent() != root.entity || row.position.is_none() {
            continue;
        }
        if let Ok(obs) = observations.get(row.entity)
            && let Some(failure) = obs.failure
        {
            errors.push((
                row.rank.map_or(usize::MAX, |rank| rank.0),
                format!("{}: {}", row.name, failure.0),
            ));
        }
    }
    errors.sort_by_key(|(rank, _)| *rank);
    let result = if errors.is_empty() {
        Ok(())
    } else {
        let mut messages = Vec::new();
        for (_, error) in errors {
            messages.push(error);
        }
        Err((io::ErrorKind::Other, messages.join("\n")))
    };
    commands.entity(root.entity).insert(Completion(result));
    *root.stage = Stage::Done;
}
