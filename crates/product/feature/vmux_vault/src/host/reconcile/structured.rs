use super::super::process::VaultWake;
use super::{
    AutomaticMerge, AwaitingChildren, BaselineFile, CapturedLocal, FieldRoot, JsonField,
    JsonFieldKey, MergingReconcileSession, OpaqueConflict, ParentField, PendingJsonMerge,
    PendingTomlMerge, ProposedMutation, ReconcileEntry, ReconcilePhase, ReconcileSession,
    RemoteFile, ResolvedJson, ResolvedToml, TomlField, TomlFieldKey,
};
use crate::storage::EntryKind;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::BTreeSet;
use std::task::Waker;
use vmux_ecs::OperationTarget;

pub(super) struct StructuredPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Toml,
    Json,
}

impl Plugin for StructuredPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Toml, Step::Json)
                .chain()
                .in_set(ReconcilePhase::Structured),
        )
        .add_systems(
            Update,
            (
                (
                    start_toml_merge,
                    expand_toml_fields,
                    assemble_toml_fields,
                    finish_toml_merge,
                )
                    .chain()
                    .in_set(Step::Toml),
                (
                    start_json_merge,
                    expand_json_fields,
                    assemble_json_fields,
                    finish_json_merge,
                )
                    .chain()
                    .in_set(Step::Json),
            ),
        );
    }
}

fn start_toml_merge(
    entries: Query<
        (
            Entity,
            &OperationTarget,
            &BaselineFile,
            &CapturedLocal,
            &RemoteFile,
        ),
        (With<ReconcileEntry>, With<PendingTomlMerge>),
    >,
    sessions: Query<&VaultWake, MergingReconcileSession>,
    mut commands: Commands,
) {
    for (entry, target, baseline, local, remote) in &entries {
        let Ok(wake) = sessions.get(target.entity()) else {
            continue;
        };
        commands.entity(entry).remove::<PendingTomlMerge>();
        let (Some(local_entry), Some(remote_entry)) = (&local.0, &remote.0) else {
            commands.entity(entry).insert(OpaqueConflict);
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        };
        let baseline_bytes = baseline
            .0
            .as_ref()
            .filter(|entry| entry.kind == EntryKind::File)
            .map(|entry| entry.data.as_slice())
            .unwrap_or_default();
        let parsed = (
            std::str::from_utf8(baseline_bytes)
                .ok()
                .and_then(|s| toml::from_str::<toml::Value>(s).ok()),
            std::str::from_utf8(&local_entry.data)
                .ok()
                .and_then(|s| toml::from_str::<toml::Value>(s).ok()),
            std::str::from_utf8(&remote_entry.data)
                .ok()
                .and_then(|s| toml::from_str::<toml::Value>(s).ok()),
        );
        match parsed {
            (Some(baseline), Some(local), Some(remote)) => {
                commands.spawn((
                    OperationTarget::new(entry),
                    FieldRoot,
                    TomlField {
                        baseline: Some(baseline),
                        local: Some(local),
                        remote: Some(remote),
                    },
                ));
            }
            _ => {
                commands.entity(entry).insert(OpaqueConflict);
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn expand_toml_fields(
    fields: Query<
        (Entity, &OperationTarget, &TomlField),
        (Without<ResolvedToml>, Without<AwaitingChildren>),
    >,
    entries: Query<&OperationTarget, With<ReconcileEntry>>,
    sessions: Query<&VaultWake, With<ReconcileSession>>,
    mut commands: Commands,
) {
    for (entity, owner_entry, field) in &fields {
        let resolved = if field.local == field.remote {
            Some(field.local.clone())
        } else if field.local == field.baseline {
            Some(field.remote.clone())
        } else if field.remote == field.baseline {
            Some(field.local.clone())
        } else {
            None
        };
        if let Some(value) = resolved {
            commands.entity(entity).insert(ResolvedToml(value));
        } else if let (Some(toml::Value::Table(local)), Some(toml::Value::Table(remote))) =
            (&field.local, &field.remote)
            && matches!(field.baseline, None | Some(toml::Value::Table(_)))
        {
            let empty = toml::map::Map::new();
            let baseline = match &field.baseline {
                Some(toml::Value::Table(table)) => table,
                _ => &empty,
            };
            let keys: BTreeSet<String> = baseline
                .keys()
                .chain(local.keys())
                .chain(remote.keys())
                .cloned()
                .collect();
            if keys.is_empty() {
                commands
                    .entity(entity)
                    .insert(ResolvedToml(Some(
                        toml::Value::Table(toml::map::Map::new()),
                    )));
            } else {
                for key in keys {
                    commands.spawn((
                        OperationTarget::new(owner_entry.entity()),
                        ParentField(entity),
                        TomlFieldKey(key.clone()),
                        TomlField {
                            baseline: baseline.get(&key).cloned(),
                            local: local.get(&key).cloned(),
                            remote: remote.get(&key).cloned(),
                        },
                    ));
                }
                commands.entity(entity).insert(AwaitingChildren);
            }
        } else {
            commands
                .entity(entity)
                .insert(ResolvedToml(field.local.clone()));
        }
        if let Ok(session_target) = entries.get(owner_entry.entity())
            && let Ok(wake) = sessions.get(session_target.entity())
        {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
        }
    }
}

fn assemble_toml_fields(
    parents: Query<(Entity, &OperationTarget), (With<TomlField>, With<AwaitingChildren>)>,
    children: Query<(Entity, &ParentField, &TomlFieldKey, Option<&ResolvedToml>), With<TomlField>>,
    entries: Query<&OperationTarget, With<ReconcileEntry>>,
    sessions: Query<&VaultWake, With<ReconcileSession>>,
    mut commands: Commands,
) {
    for (parent, owner_entry) in &parents {
        let mut ready = true;
        let mut table = toml::map::Map::new();
        let mut child_entities = Vec::new();
        for (child, link, key, resolved) in &children {
            if link.0 != parent {
                continue;
            }
            let Some(resolved) = resolved else {
                ready = false;
                break;
            };
            child_entities.push(child);
            if let Some(value) = &resolved.0 {
                table.insert(key.0.clone(), value.clone());
            }
        }
        if !ready {
            continue;
        }
        for child in child_entities {
            commands.entity(child).despawn();
        }
        commands
            .entity(parent)
            .remove::<AwaitingChildren>()
            .insert(ResolvedToml(Some(toml::Value::Table(table))));
        if let Ok(session_target) = entries.get(owner_entry.entity())
            && let Ok(wake) = sessions.get(session_target.entity())
        {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
        }
    }
}

fn finish_toml_merge(
    roots: Query<(Entity, &OperationTarget, &ResolvedToml), (With<TomlField>, With<FieldRoot>)>,
    entries: Query<(&OperationTarget, &CapturedLocal), With<ReconcileEntry>>,
    sessions: Query<&VaultWake, With<ReconcileSession>>,
    mut commands: Commands,
) {
    for (root, target, resolved) in &roots {
        commands.entity(root).despawn();
        let Ok((session_target, local)) = entries.get(target.entity()) else {
            continue;
        };
        let Some(local_entry) = &local.0 else {
            commands.entity(target.entity()).insert(OpaqueConflict);
            continue;
        };
        let serialized = resolved
            .0
            .as_ref()
            .and_then(|value| toml::to_string_pretty(value).ok().map(String::into_bytes));
        match serialized {
            Some(bytes) => {
                commands.entity(target.entity()).insert((
                    ProposedMutation(Some(local_entry.with_data(bytes))),
                    AutomaticMerge,
                ));
            }
            None => {
                commands.entity(target.entity()).insert(OpaqueConflict);
            }
        }
        if let Ok(wake) = sessions.get(session_target.entity()) {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
        }
    }
}

fn start_json_merge(
    entries: Query<
        (
            Entity,
            &OperationTarget,
            &BaselineFile,
            &CapturedLocal,
            &RemoteFile,
        ),
        (With<ReconcileEntry>, With<PendingJsonMerge>),
    >,
    sessions: Query<&VaultWake, MergingReconcileSession>,
    mut commands: Commands,
) {
    for (entry, target, baseline, local, remote) in &entries {
        let Ok(wake) = sessions.get(target.entity()) else {
            continue;
        };
        commands.entity(entry).remove::<PendingJsonMerge>();
        let (Some(local_entry), Some(remote_entry)) = (&local.0, &remote.0) else {
            commands.entity(entry).insert(OpaqueConflict);
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        };
        let baseline_bytes = match &baseline.0 {
            Some(entry) if entry.kind == EntryKind::File => entry.data.as_slice(),
            Some(_) => b"".as_slice(),
            None => b"{}".as_slice(),
        };
        let parsed = (
            serde_json::from_slice::<serde_json::Value>(baseline_bytes).ok(),
            serde_json::from_slice::<serde_json::Value>(&local_entry.data).ok(),
            serde_json::from_slice::<serde_json::Value>(&remote_entry.data).ok(),
        );
        match parsed {
            (Some(baseline), Some(local), Some(remote)) => {
                commands.spawn((
                    OperationTarget::new(entry),
                    FieldRoot,
                    JsonField {
                        baseline: Some(baseline),
                        local: Some(local),
                        remote: Some(remote),
                    },
                ));
            }
            _ => {
                commands.entity(entry).insert(OpaqueConflict);
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn expand_json_fields(
    fields: Query<
        (Entity, &OperationTarget, &JsonField),
        (Without<ResolvedJson>, Without<AwaitingChildren>),
    >,
    entries: Query<&OperationTarget, With<ReconcileEntry>>,
    sessions: Query<&VaultWake, With<ReconcileSession>>,
    mut commands: Commands,
) {
    for (entity, owner_entry, field) in &fields {
        let resolved = if field.local == field.remote {
            Some(field.local.clone())
        } else if field.local == field.baseline {
            Some(field.remote.clone())
        } else if field.remote == field.baseline {
            Some(field.local.clone())
        } else {
            None
        };
        if let Some(value) = resolved {
            commands.entity(entity).insert(ResolvedJson(value));
        } else if let (
            Some(serde_json::Value::Object(local)),
            Some(serde_json::Value::Object(remote)),
        ) = (&field.local, &field.remote)
            && matches!(field.baseline, None | Some(serde_json::Value::Object(_)))
        {
            let empty = serde_json::Map::new();
            let baseline = match &field.baseline {
                Some(serde_json::Value::Object(object)) => object,
                _ => &empty,
            };
            let keys: BTreeSet<String> = baseline
                .keys()
                .chain(local.keys())
                .chain(remote.keys())
                .cloned()
                .collect();
            if keys.is_empty() {
                commands
                    .entity(entity)
                    .insert(ResolvedJson(Some(serde_json::Value::Object(
                        serde_json::Map::new(),
                    ))));
            } else {
                for key in keys {
                    commands.spawn((
                        OperationTarget::new(owner_entry.entity()),
                        ParentField(entity),
                        JsonFieldKey(key.clone()),
                        JsonField {
                            baseline: baseline.get(&key).cloned(),
                            local: local.get(&key).cloned(),
                            remote: remote.get(&key).cloned(),
                        },
                    ));
                }
                commands.entity(entity).insert(AwaitingChildren);
            }
        } else {
            commands
                .entity(entity)
                .insert(ResolvedJson(field.local.clone()));
        }
        if let Ok(session_target) = entries.get(owner_entry.entity())
            && let Ok(wake) = sessions.get(session_target.entity())
        {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
        }
    }
}

fn assemble_json_fields(
    parents: Query<(Entity, &OperationTarget), (With<JsonField>, With<AwaitingChildren>)>,
    children: Query<(Entity, &ParentField, &JsonFieldKey, Option<&ResolvedJson>), With<JsonField>>,
    entries: Query<&OperationTarget, With<ReconcileEntry>>,
    sessions: Query<&VaultWake, With<ReconcileSession>>,
    mut commands: Commands,
) {
    for (parent, owner_entry) in &parents {
        let mut ready = true;
        let mut object = serde_json::Map::new();
        let mut child_entities = Vec::new();
        for (child, link, key, resolved) in &children {
            if link.0 != parent {
                continue;
            }
            let Some(resolved) = resolved else {
                ready = false;
                break;
            };
            child_entities.push(child);
            if let Some(value) = &resolved.0 {
                object.insert(key.0.clone(), value.clone());
            }
        }
        if !ready {
            continue;
        }
        for child in child_entities {
            commands.entity(child).despawn();
        }
        commands
            .entity(parent)
            .remove::<AwaitingChildren>()
            .insert(ResolvedJson(Some(serde_json::Value::Object(object))));
        if let Ok(session_target) = entries.get(owner_entry.entity())
            && let Ok(wake) = sessions.get(session_target.entity())
        {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
        }
    }
}

fn finish_json_merge(
    roots: Query<(Entity, &OperationTarget, &ResolvedJson), (With<JsonField>, With<FieldRoot>)>,
    entries: Query<(&OperationTarget, &CapturedLocal), With<ReconcileEntry>>,
    sessions: Query<&VaultWake, With<ReconcileSession>>,
    mut commands: Commands,
) {
    for (root, target, resolved) in &roots {
        commands.entity(root).despawn();
        let Ok((session_target, local)) = entries.get(target.entity()) else {
            continue;
        };
        let Some(local_entry) = &local.0 else {
            commands.entity(target.entity()).insert(OpaqueConflict);
            continue;
        };
        let serialized = resolved.0.as_ref().and_then(|value| {
            let mut bytes = serde_json::to_vec_pretty(value).ok()?;
            bytes.push(b'\n');
            Some(bytes)
        });
        match serialized {
            Some(bytes) => {
                commands.entity(target.entity()).insert((
                    ProposedMutation(Some(local_entry.with_data(bytes))),
                    AutomaticMerge,
                ));
            }
            None => {
                commands.entity(target.entity()).insert(OpaqueConflict);
            }
        }
        if let Ok(wake) = sessions.get(session_target.entity()) {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
        }
    }
}
