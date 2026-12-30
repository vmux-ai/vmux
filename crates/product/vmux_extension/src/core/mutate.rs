use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationState, Revision};

use crate::snapshot::{ExtensionGrants, GrantsCovered};

use super::model::{Association, Grants, Id, Installed, Loaded, ProfileId, Root, Scope};
use super::mutate_install::MutateInstallPlugin;
use super::pipeline::{Accepting, Prepared};
use super::{CatalogSnapshot, Grant, Pending, Pin, Queued, Toggle, Uninstall, Writing};

pub(super) struct MutatePlugin;

impl Plugin for MutatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MutateInstallPlugin)
            .add_observer(toggle)
            .add_observer(pin)
            .add_observer(uninstall)
            .add_observer(grant);
    }
}

fn toggle(
    event: On<Accepting>,
    inputs: Query<
        (&Toggle, &Id, &Scope, &ProfileId, &OperationState),
        (With<Pending>, With<Queued>),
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
    let operation = event.entity;
    let Ok((request, id, scope, profile, state)) = inputs.get(operation) else {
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
    let profile = profile.0.clone();

    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(error) => {
            commands.trigger(Prepared::from((operation, base, error)));
            return;
        }
    };
    let mut next = snapshot.clone();
    let Some(entry) = next.entries.iter_mut().find(|entry| entry.id == id.0) else {
        commands.trigger(Prepared::from((
            operation,
            base,
            "extension association not found".into(),
        )));
        return;
    };
    if !entry.profile_enabled.contains_key(&profile) {
        commands.trigger(Prepared::from((
            operation,
            base,
            "extension association not found".into(),
        )));
        return;
    }
    let current_grants = entry
        .approved_grants
        .get(&profile)
        .cloned()
        .unwrap_or_default();
    if request.enabled
        && !GrantsCovered::from((
            &current_grants,
            entry.permissions.as_slice(),
            entry.host_permissions.as_slice(),
        ))
        .0
    {
        if !request.approve_permissions {
            commands.trigger(Prepared::from((
                operation,
                base,
                "extension permissions require approval".into(),
            )));
            return;
        }
        entry.approved_grants.insert(
            profile.clone(),
            ExtensionGrants {
                permissions: entry.permissions.clone(),
                host_permissions: entry.host_permissions.clone(),
            },
        );
    }
    entry.profile_enabled.insert(profile, request.enabled);
    let result = <()>::try_from(&next).map(|()| next);
    commands.trigger(Prepared {
        entity: operation,
        base,
        before: snapshot,
        result,
    });
}

fn pin(
    event: On<Accepting>,
    inputs: Query<(&Pin, &Id, &Scope, &ProfileId, &OperationState), (With<Pending>, With<Queued>)>,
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
    let Ok((request, id, scope, profile, state)) = inputs.get(operation) else {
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
    let profile = profile.0.clone();

    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(error) => {
            commands.trigger(Prepared::from((operation, base, error)));
            return;
        }
    };
    let mut next = snapshot.clone();
    let Some(entry) = next.entries.iter_mut().find(|entry| entry.id == id.0) else {
        commands.trigger(Prepared::from((
            operation,
            base,
            "extension package not found".into(),
        )));
        return;
    };
    if !entry.profile_enabled.contains_key(&profile) {
        commands.trigger(Prepared::from((
            operation,
            base,
            "extension association not found".into(),
        )));
        return;
    }
    if entry.profile_pinned.get(&profile).copied().unwrap_or(false) != request.0 {
        entry.profile_pinned.insert(profile, request.0);
    }
    let result = <()>::try_from(&next).map(|()| next);
    commands.trigger(Prepared {
        entity: operation,
        base,
        before: snapshot,
        result,
    });
}

fn uninstall(
    event: On<Accepting>,
    inputs: Query<
        (&Id, &Scope, &ProfileId, &OperationState),
        (With<Uninstall>, With<Pending>, With<Queued>),
    >,
    roots: Query<(
        &Root,
        &Scope,
        &Revision,
        Has<Loaded>,
        Has<Writing>,
        Option<&CatalogSnapshot>,
    )>,
    packages: Query<(&Id, &ChildOf)>,
    associations: Query<(Entity, &ProfileId, &ChildOf), (With<Association>, Without<Installed>)>,
    mut commands: Commands,
) {
    let operation = event.entity;
    let Ok((id, scope, profile, state)) = inputs.get(operation) else {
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
    let ticket = &scope.0;
    let profile = profile.0.clone();
    for (entity, found, parent) in &associations {
        if found.0 == profile
            && packages
                .get(parent.parent())
                .is_ok_and(|(found, parent)| found.0 == id.0 && parent.parent() == ticket.owner)
        {
            commands.entity(entity).despawn();
        }
    }
    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(error) => {
            commands.trigger(Prepared::from((operation, base, error)));
            return;
        }
    };
    let mut next = snapshot.clone();
    if let Some(entry) = next.entries.iter_mut().find(|entry| entry.id == id.0) {
        entry.profile_enabled.remove(&profile);
        entry.profile_pinned.remove(&profile);
        entry.approved_grants.remove(&profile);
        if entry.profile_enabled.is_empty() {
            next.entries.retain(|entry| entry.id != id.0);
        }
    }
    let result = <()>::try_from(&next).map(|()| next);
    commands.trigger(Prepared {
        entity: operation,
        base,
        before: snapshot,
        result,
    });
}

fn grant(
    event: On<Accepting>,
    inputs: Query<
        (&Id, &Grants, &Scope, &ProfileId, &OperationState),
        (With<Grant>, With<Pending>, With<Queued>),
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
    let operation = event.entity;
    let Ok((id, grants, scope, profile, state)) = inputs.get(operation) else {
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
    let profile = profile.0.clone();

    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(error) => {
            commands.trigger(Prepared::from((operation, base, error)));
            return;
        }
    };
    let mut next = snapshot.clone();
    let Some(entry) = next.entries.iter_mut().find(|entry| entry.id == id.0) else {
        commands.trigger(Prepared::from((
            operation,
            base,
            "extension package not found".into(),
        )));
        return;
    };
    if !entry.profile_enabled.contains_key(&profile) {
        commands.trigger(Prepared::from((
            operation,
            base,
            "extension association not found".into(),
        )));
        return;
    }
    for permission in &grants.0.permissions {
        if !entry.permissions.contains(permission)
            && !entry.optional_permissions.contains(permission)
        {
            commands.trigger(Prepared::from((
                operation,
                base,
                "permission is not declared by the extension".into(),
            )));
            return;
        }
    }
    for permission in &grants.0.host_permissions {
        if !entry.host_permissions.contains(permission)
            && !entry.optional_host_permissions.contains(permission)
        {
            commands.trigger(Prepared::from((
                operation,
                base,
                "host permission is not declared by the extension".into(),
            )));
            return;
        }
    }
    entry
        .approved_grants
        .insert(profile.clone(), grants.0.clone());
    if !GrantsCovered::from((
        &grants.0,
        entry.permissions.as_slice(),
        entry.host_permissions.as_slice(),
    ))
    .0
    {
        entry.profile_enabled.insert(profile, false);
    }
    let result = <()>::try_from(&next).map(|()| next);
    commands.trigger(Prepared {
        entity: operation,
        base,
        before: snapshot,
        result,
    });
}
