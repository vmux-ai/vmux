use super::super::key::KeyCanceled;
use super::super::process::VaultWake;
use super::{
    AutomaticMerge, AwaitingChildren, BaselineFile, CapturedLocal, FieldRoot, KeepLocalEntry,
    MergingReconcileSession, OpaqueConflict, ParentField, PendingJsonMerge, PendingLocalTextMerge,
    PendingRonMerge, PendingTomlMerge, PendingUnionTextMerge, ProposedMutation, ReconcileApplying,
    ReconcileCanceling, ReconcileDone, ReconcileEntry, ReconcileInputs, ReconcileMerging,
    ReconcilePhase, ReconcileSession, ReconcileSpawning, ReconcileValidating, ReconcileVerifying,
    RelativePath, RemoteFile, RequireValidRon, ResolvedRon, RonField, RonFieldKey,
    UnclassifiedEntry,
};
use crate::storage::{EntryKind, LocalEntry};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use ron::ser::{self, PrettyConfig};
use serde::de::IgnoredAny;
use std::collections::BTreeSet;
use std::path::Path;
use std::str;
use std::sync::atomic::Ordering;
use std::task::Waker;
use vmux_ecs::OperationTarget;

pub(super) struct IntakePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Classify,
    Ron,
}

impl Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Classify, Step::Ron)
                .chain()
                .in_set(ReconcilePhase::Intake),
        )
        .add_systems(
            Update,
            (
                (cancel, spawn_entries, classify_entries)
                    .chain()
                    .in_set(Step::Classify),
                (
                    start_ron_merge,
                    expand_ron_fields,
                    assemble_ron_fields,
                    finish_ron_merge,
                )
                    .chain()
                    .in_set(Step::Ron),
            ),
        );
    }
}

fn cancel(
    sessions: Populated<
        (Entity, &OperationTarget, &VaultWake),
        (
            With<ReconcileSession>,
            Without<ReconcileDone>,
            Without<ReconcileCanceling>,
        ),
    >,
    owners: Query<Option<&KeyCanceled>>,
    mut commands: Commands,
) {
    for (session, target, wake) in &sessions {
        let canceled = match owners.get(target.entity()) {
            Ok(Some(flag)) => flag.0.load(Ordering::Acquire),
            Ok(None) => false,
            Err(_) => true,
        };
        if canceled {
            commands
                .entity(session)
                .remove::<(
                    ReconcileSpawning,
                    ReconcileMerging,
                    ReconcileValidating,
                    ReconcileVerifying,
                    ReconcileApplying,
                )>()
                .insert(ReconcileCanceling);
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
        }
    }
}

fn spawn_entries(
    mut sessions: Populated<
        (Entity, &VaultWake, &mut ReconcileInputs),
        (
            With<ReconcileSession>,
            With<ReconcileSpawning>,
            Without<ReconcileCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (session, wake, mut inputs) in &mut sessions {
        let paths: BTreeSet<String> = inputs
            .baseline
            .keys()
            .chain(inputs.local.keys())
            .chain(inputs.remote.keys())
            .cloned()
            .collect();
        for path in paths {
            let baseline = inputs.baseline.remove(&path);
            let local = inputs.local.remove(&path);
            let remote = inputs.remote.remove(&path);
            commands.spawn((
                ReconcileEntry,
                OperationTarget::new(session),
                RelativePath(path),
                BaselineFile(baseline),
                CapturedLocal(local),
                RemoteFile(remote),
                UnclassifiedEntry,
            ));
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
        commands
            .entity(session)
            .remove::<(ReconcileInputs, ReconcileSpawning)>()
            .insert(ReconcileMerging);
    }
}

fn classify_entries(
    entries: Query<
        (
            Entity,
            &OperationTarget,
            &RelativePath,
            &BaselineFile,
            &CapturedLocal,
            &RemoteFile,
        ),
        (With<ReconcileEntry>, With<UnclassifiedEntry>),
    >,
    sessions: Query<&VaultWake, MergingReconcileSession>,
    mut commands: Commands,
) {
    for (entity, target, path, baseline, local, remote) in &entries {
        let Ok(wake) = sessions.get(target.entity()) else {
            continue;
        };
        commands.entity(entity).remove::<UnclassifiedEntry>();
        let local_changed = local.0.as_ref() != baseline.0.as_ref();
        let remote_changed = remote.0.as_ref() != baseline.0.as_ref();
        if local_changed && remote_changed && local.0.as_ref() != remote.0.as_ref() {
            match (local.0.as_ref(), remote.0.as_ref()) {
                (Some(local_entry), Some(remote_entry))
                    if local_entry.kind == EntryKind::File
                        && remote_entry.kind == EntryKind::File =>
                {
                    let baseline_bytes = baseline
                        .0
                        .as_ref()
                        .filter(|entry| entry.kind == EntryKind::File)
                        .map(|entry| entry.data.as_slice())
                        .unwrap_or_default();
                    let utf8 = str::from_utf8(baseline_bytes).is_ok()
                        && str::from_utf8(&local_entry.data).is_ok()
                        && str::from_utf8(&remote_entry.data).is_ok();
                    let extension = Path::new(&path.0)
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    match extension.as_str() {
                        "md" | "markdown" if utf8 => {
                            commands.entity(entity).insert(PendingUnionTextMerge);
                        }
                        "ron" if utf8 => {
                            commands.entity(entity).insert(PendingRonMerge);
                        }
                        "toml" => {
                            commands.entity(entity).insert(PendingTomlMerge);
                        }
                        "json" => {
                            commands.entity(entity).insert(PendingJsonMerge);
                        }
                        _ => {
                            commands.entity(entity).insert(OpaqueConflict);
                        }
                    }
                }
                _ => {
                    commands.entity(entity).insert(OpaqueConflict);
                }
            }
        } else if remote_changed && !local_changed {
            commands
                .entity(entity)
                .insert(ProposedMutation(remote.0.clone()));
        } else {
            commands.entity(entity).insert(KeepLocalEntry);
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn start_ron_merge(
    entries: Query<
        (
            Entity,
            &OperationTarget,
            &BaselineFile,
            &CapturedLocal,
            &RemoteFile,
        ),
        (With<ReconcileEntry>, With<PendingRonMerge>),
    >,
    sessions: Query<&VaultWake, MergingReconcileSession>,
    mut commands: Commands,
) {
    for (entry, target, baseline, local, remote) in &entries {
        let Ok(wake) = sessions.get(target.entity()) else {
            continue;
        };
        commands.entity(entry).remove::<PendingRonMerge>();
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
            str::from_utf8(baseline_bytes)
                .ok()
                .and_then(|s| ron::from_str::<ron::Value>(s).ok()),
            str::from_utf8(&local_entry.data)
                .ok()
                .and_then(|s| ron::from_str::<ron::Value>(s).ok()),
            str::from_utf8(&remote_entry.data)
                .ok()
                .and_then(|s| ron::from_str::<ron::Value>(s).ok()),
        );
        match parsed {
            (Some(baseline), Some(local), Some(remote)) => {
                commands.spawn((
                    OperationTarget::new(entry),
                    FieldRoot,
                    RonField {
                        baseline: Some(baseline),
                        local: Some(local),
                        remote: Some(remote),
                    },
                ));
            }
            _ => {
                commands
                    .entity(entry)
                    .insert((PendingLocalTextMerge, RequireValidRon));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn expand_ron_fields(
    fields: Query<
        (Entity, &OperationTarget, &RonField),
        (Without<ResolvedRon>, Without<AwaitingChildren>),
    >,
    entries: Query<&OperationTarget, With<ReconcileEntry>>,
    sessions: Query<&VaultWake, With<ReconcileSession>>,
    mut commands: Commands,
) {
    for (entity, owner_entry, field) in &fields {
        let resolved = if super::RonValueMatch(field.local.as_ref())
            == super::RonValueMatch(field.remote.as_ref())
        {
            Some(field.local.clone())
        } else if super::RonValueMatch(field.local.as_ref())
            == super::RonValueMatch(field.baseline.as_ref())
        {
            Some(field.remote.clone())
        } else if super::RonValueMatch(field.remote.as_ref())
            == super::RonValueMatch(field.baseline.as_ref())
        {
            Some(field.local.clone())
        } else {
            None
        };
        if let Some(value) = resolved {
            commands.entity(entity).insert(ResolvedRon(value));
        } else if let (Some(ron::Value::Map(local)), Some(ron::Value::Map(remote))) =
            (&field.local, &field.remote)
            && matches!(field.baseline, None | Some(ron::Value::Map(_)))
        {
            let empty = ron::Map::new();
            let baseline = match &field.baseline {
                Some(ron::Value::Map(map)) => map,
                _ => &empty,
            };
            let keys: BTreeSet<ron::Value> = baseline
                .keys()
                .chain(local.keys())
                .chain(remote.keys())
                .cloned()
                .collect();
            if keys.is_empty() {
                commands
                    .entity(entity)
                    .insert(ResolvedRon(Some(ron::Value::Map(ron::Map::new()))));
            } else {
                for key in keys {
                    commands.spawn((
                        OperationTarget::new(owner_entry.entity()),
                        ParentField(entity),
                        RonFieldKey(key.clone()),
                        RonField {
                            baseline: baseline
                                .iter()
                                .find_map(|(candidate, value)| (candidate == &key).then_some(value))
                                .cloned(),
                            local: local
                                .iter()
                                .find_map(|(candidate, value)| (candidate == &key).then_some(value))
                                .cloned(),
                            remote: remote
                                .iter()
                                .find_map(|(candidate, value)| (candidate == &key).then_some(value))
                                .cloned(),
                        },
                    ));
                }
                commands.entity(entity).insert(AwaitingChildren);
            }
        } else {
            commands
                .entity(entity)
                .insert(ResolvedRon(field.local.clone()));
        }
        if let Ok(session_target) = entries.get(owner_entry.entity())
            && let Ok(wake) = sessions.get(session_target.entity())
        {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
        }
    }
}

fn assemble_ron_fields(
    parents: Query<(Entity, &OperationTarget), (With<RonField>, With<AwaitingChildren>)>,
    children: Query<(Entity, &ParentField, &RonFieldKey, Option<&ResolvedRon>), With<RonField>>,
    entries: Query<&OperationTarget, With<ReconcileEntry>>,
    sessions: Query<&VaultWake, With<ReconcileSession>>,
    mut commands: Commands,
) {
    for (parent, owner_entry) in &parents {
        let mut ready = true;
        let mut map = ron::Map::new();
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
                map.insert(key.0.clone(), value.clone());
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
            .insert(ResolvedRon(Some(ron::Value::Map(map))));
        if let Ok(session_target) = entries.get(owner_entry.entity())
            && let Ok(wake) = sessions.get(session_target.entity())
        {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
        }
    }
}

fn finish_ron_merge(
    roots: Query<(Entity, &OperationTarget, &ResolvedRon), (With<RonField>, With<FieldRoot>)>,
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
            let mut bytes = ser::to_string_pretty(value, PrettyConfig::new())
                .ok()?
                .into_bytes();
            bytes.push(b'\n');
            let source = str::from_utf8(&bytes).ok()?;
            ron::from_str::<IgnoredAny>(source).ok()?;
            Some(bytes)
        });
        match serialized {
            Some(bytes) => {
                commands.entity(target.entity()).insert((
                    ProposedMutation(Some(LocalEntry::from((local_entry, bytes)))),
                    AutomaticMerge,
                ));
            }
            None => {
                commands
                    .entity(target.entity())
                    .insert((PendingLocalTextMerge, RequireValidRon));
            }
        }
        if let Ok(wake) = sessions.get(session_target.entity()) {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
        }
    }
}
