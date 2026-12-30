use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationState, Revision};

use crate::snapshot::{ExtEntry, GrantsCovered};

use super::model::{
    HostPermissions, Icon, Id, Loaded, OptionalHostPermissions, OptionalPermissions, Permissions,
    Popup, ProfileId, PublicKey, Root, Scope, SourceHash, Version,
};
use super::pipeline::{Accepting, Prepared};
use super::{CatalogSnapshot, Install, Pending, Queued, Save, Writing};

pub(super) struct MutateInstallPlugin;

impl Plugin for MutateInstallPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(install).add_observer(save);
    }
}

fn install(
    event: On<Accepting>,
    inputs: Query<
        (
            &Id,
            &Name,
            &Version,
            &Popup,
            &Icon,
            &Permissions,
            &OptionalPermissions,
            &HostPermissions,
            &OptionalHostPermissions,
            &SourceHash,
            &PublicKey,
            &Scope,
            &ProfileId,
            &OperationState,
        ),
        (With<Install>, With<Pending>, With<Queued>),
    >,
    roots: Query<(
        &Root,
        &Scope,
        &Revision,
        Has<Loaded>,
        Has<Writing>,
        Option<&CatalogSnapshot>,
    )>,
    mut commands: Commands,
) {
    let op = event.entity;
    let Ok((id, name, ver, pop, ico, perm, opt, hosts, opt_h, hash, pk, scope, prof, state)) =
        inputs.get(op)
    else {
        return;
    };
    if !matches!(state, OperationState::Pending | OperationState::Running) {
        return;
    }
    let (base, snapshot) = match roots.get(scope.0.owner) {
        Ok((_, _, _, _, true, _)) => return,
        Ok((r, s, rev, true, false, snap)) if r.0 == scope.0.directory && s.0 == scope.0 => (
            *rev,
            snap.map(|s| s.index.clone())
                .unwrap_or_else(|| Err("extension store is not loaded".into())),
        ),
        Ok((_, _, rev, ..)) => (*rev, Err("extension store is unavailable".into())),
        Err(_) => (
            Revision::default(),
            Err("extension store is unavailable".into()),
        ),
    };
    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(error) => {
            commands.trigger(Prepared::from((op, base, error)));
            return;
        }
    };
    let mut next = snapshot.clone();
    let mut entry = ExtEntry {
        id: id.0.clone(),
        name: name.as_str().into(),
        version: ver.0.clone(),
        popup: pop.0.clone(),
        icon: ico.0.clone(),
        permissions: perm.0.clone(),
        optional_permissions: opt.0.clone(),
        host_permissions: hosts.0.clone(),
        optional_host_permissions: opt_h.0.clone(),
        source_hash: hash.0.clone(),
        public_key_b64: pk.0.clone(),
        ..Default::default()
    };
    if let Some(prev) = next.entries.iter().find(|p| p.id == id.0) {
        entry.profile_enabled.clone_from(&prev.profile_enabled);
        entry.profile_pinned.clone_from(&prev.profile_pinned);
        entry.approved_grants.clone_from(&prev.approved_grants);
    }
    entry.profile_enabled.entry(prof.0.clone()).or_insert(false);
    for (p, grants) in &mut entry.approved_grants {
        grants.permissions.retain(|permission| {
            entry.permissions.contains(permission)
                || entry.optional_permissions.contains(permission)
        });
        grants.host_permissions.retain(|permission| {
            entry.host_permissions.contains(permission)
                || entry.optional_host_permissions.contains(permission)
        });
        if !GrantsCovered::from((
            &*grants,
            entry.permissions.as_slice(),
            entry.host_permissions.as_slice(),
        ))
        .0
        {
            entry.profile_enabled.insert(p.clone(), false);
        }
    }
    for (p, enabled) in &mut entry.profile_enabled {
        let grants = entry.approved_grants.get(p).cloned().unwrap_or_default();
        if !GrantsCovered::from((
            &grants,
            entry.permissions.as_slice(),
            entry.host_permissions.as_slice(),
        ))
        .0
        {
            *enabled = false;
        }
    }
    if let Some(prev) = next.entries.iter_mut().find(|p| p.id == id.0) {
        *prev = entry;
    } else {
        next.entries.push(entry);
    }
    let result = <()>::try_from(&next).map(|()| next);
    commands.trigger(Prepared {
        entity: op,
        base,
        before: snapshot,
        result,
    });
}

fn save(
    event: On<Accepting>,
    inputs: Query<(&Scope, &OperationState), (With<Save>, With<Pending>, With<Queued>)>,
    roots: Query<(
        &Root,
        &Scope,
        &Revision,
        Has<Loaded>,
        Has<Writing>,
        Option<&CatalogSnapshot>,
    )>,
    mut commands: Commands,
) {
    let operation = event.entity;
    let Ok((scope, state)) = inputs.get(operation) else {
        return;
    };
    if !matches!(state, OperationState::Pending | OperationState::Running) {
        return;
    }
    let (base, snapshot) = match roots.get(scope.0.owner) {
        Ok((_, _, _, _, true, _)) => return,
        Ok((root, root_scope, revision, loaded, false, snap))
            if root.0 == scope.0.directory && root_scope.0 == scope.0 && loaded =>
        {
            (
                *revision,
                snap.map(|s| s.index.clone())
                    .unwrap_or_else(|| Err("extension store is not loaded".into())),
            )
        }
        Ok((_, _, revision, _, false, _)) => {
            (*revision, Err("extension store is unavailable".into()))
        }
        Err(_) => (
            Revision::default(),
            Err("extension store is unavailable".into()),
        ),
    };

    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(error) => {
            commands.trigger(Prepared::from((operation, base, error)));
            return;
        }
    };
    let next = snapshot.clone();

    let result = <()>::try_from(&next).map(|()| next);
    commands.trigger(Prepared {
        entity: operation,
        base,
        before: snapshot,
        result,
    });
}
