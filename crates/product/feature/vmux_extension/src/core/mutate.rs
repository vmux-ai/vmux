use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;

use crate::snapshot::{ExtEntry, ExtensionGrants};

use super::model::{
    Association, Grants, HostPermissions, Icon, Id, Installed, OptionalHostPermissions,
    OptionalPermissions, Permissions, Popup, ProfileId, PublicKey, SourceHash, Version,
};
use super::pipeline::{Accepting, Prepared, Proposals};
use super::{Grant, Install, Pin, Save, Toggle, Uninstall};

pub(super) struct MutatePlugin;

impl Plugin for MutatePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(toggle)
            .add_observer(pin)
            .add_observer(uninstall)
            .add_observer(install)
            .add_observer(grant)
            .add_observer(save);
    }
}

fn toggle(
    event: On<Accepting>,
    inputs: Query<(&Toggle, &Id)>,
    proposals: Proposals,
    mut commands: Commands,
) {
    let operation = event.entity;
    let Ok((request, id)) = inputs.get(operation) else {
        return;
    };
    let Some((_ticket, profile, base, snapshot)) = proposals.read(operation) else {
        return;
    };

    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(error) => {
            commands.trigger(Prepared::rejected(operation, base, error));
            return;
        }
    };
    let mut next = snapshot.clone();
    let Some(entry) = next.entries.iter_mut().find(|entry| entry.id == id.0) else {
        commands.trigger(Prepared::rejected(
            operation,
            base,
            "extension association not found".into(),
        ));
        return;
    };
    if !entry.installed_for(&profile) {
        commands.trigger(Prepared::rejected(
            operation,
            base,
            "extension association not found".into(),
        ));
        return;
    }
    if request.enabled
        && !entry
            .grants_for(&profile)
            .covers(&entry.permissions, &entry.host_permissions)
    {
        if !request.approve_permissions {
            commands.trigger(Prepared::rejected(
                operation,
                base,
                "extension permissions require approval".into(),
            ));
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
    let result = next.validate().map(|_| next);
    commands.trigger(Prepared {
        entity: operation,
        base,
        before: snapshot,
        result,
    });
}

fn pin(
    event: On<Accepting>,
    inputs: Query<(&Pin, &Id)>,
    proposals: Proposals,
    mut commands: Commands,
) {
    let operation = event.entity;
    let Ok((request, id)) = inputs.get(operation) else {
        return;
    };
    let Some((_ticket, profile, base, snapshot)) = proposals.read(operation) else {
        return;
    };

    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(error) => {
            commands.trigger(Prepared::rejected(operation, base, error));
            return;
        }
    };
    let mut next = snapshot.clone();
    let Some(entry) = next.entries.iter_mut().find(|entry| entry.id == id.0) else {
        commands.trigger(Prepared::rejected(
            operation,
            base,
            "extension package not found".into(),
        ));
        return;
    };
    if !entry.installed_for(&profile) {
        commands.trigger(Prepared::rejected(
            operation,
            base,
            "extension association not found".into(),
        ));
        return;
    }
    if entry.pinned_for(&profile) != request.0 {
        entry.profile_pinned.insert(profile, request.0);
    }
    let result = next.validate().map(|_| next);
    commands.trigger(Prepared {
        entity: operation,
        base,
        before: snapshot,
        result,
    });
}

fn uninstall(
    event: On<Accepting>,
    inputs: Query<&Id, With<Uninstall>>,
    proposals: Proposals,
    packages: Query<(&Id, &ChildOf)>,
    associations: Query<(Entity, &ProfileId, &ChildOf), (With<Association>, Without<Installed>)>,
    mut commands: Commands,
) {
    let operation = event.entity;
    let Ok(id) = inputs.get(operation) else {
        return;
    };
    let Some((ticket, profile, base, snapshot)) = proposals.read(operation) else {
        return;
    };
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
            commands.trigger(Prepared::rejected(operation, base, error));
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
    let result = next.validate().map(|_| next);
    commands.trigger(Prepared {
        entity: operation,
        base,
        before: snapshot,
        result,
    });
}

fn grant(
    event: On<Accepting>,
    inputs: Query<(&Id, &Grants), With<Grant>>,
    proposals: Proposals,
    mut commands: Commands,
) {
    let operation = event.entity;
    let Ok((id, grants)) = inputs.get(operation) else {
        return;
    };
    let Some((_ticket, profile, base, snapshot)) = proposals.read(operation) else {
        return;
    };

    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(error) => {
            commands.trigger(Prepared::rejected(operation, base, error));
            return;
        }
    };
    let mut next = snapshot.clone();
    let Some(entry) = next.entries.iter_mut().find(|entry| entry.id == id.0) else {
        commands.trigger(Prepared::rejected(
            operation,
            base,
            "extension package not found".into(),
        ));
        return;
    };
    if !entry.installed_for(&profile) {
        commands.trigger(Prepared::rejected(
            operation,
            base,
            "extension association not found".into(),
        ));
        return;
    }
    for permission in &grants.0.permissions {
        if !entry.permissions.contains(permission)
            && !entry.optional_permissions.contains(permission)
        {
            commands.trigger(Prepared::rejected(
                operation,
                base,
                "permission is not declared by the extension".into(),
            ));
            return;
        }
    }
    for permission in &grants.0.host_permissions {
        if !entry.host_permissions.contains(permission)
            && !entry.optional_host_permissions.contains(permission)
        {
            commands.trigger(Prepared::rejected(
                operation,
                base,
                "host permission is not declared by the extension".into(),
            ));
            return;
        }
    }
    entry
        .approved_grants
        .insert(profile.clone(), grants.0.clone());
    if !grants.0.covers(&entry.permissions, &entry.host_permissions) {
        entry.profile_enabled.insert(profile, false);
    }
    let result = next.validate().map(|_| next);
    commands.trigger(Prepared {
        entity: operation,
        base,
        before: snapshot,
        result,
    });
}

fn save(
    event: On<Accepting>,
    inputs: Query<(), With<Save>>,
    proposals: Proposals,
    mut commands: Commands,
) {
    let operation = event.entity;
    let Ok(()) = inputs.get(operation) else {
        return;
    };
    let Some((_ticket, _profile, base, snapshot)) = proposals.read(operation) else {
        return;
    };

    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(error) => {
            commands.trigger(Prepared::rejected(operation, base, error));
            return;
        }
    };
    let next = snapshot.clone();

    let result = next.validate().map(|_| next);
    commands.trigger(Prepared {
        entity: operation,
        base,
        before: snapshot,
        result,
    });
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
        ),
        With<Install>,
    >,
    proposals: Proposals,
    mut commands: Commands,
) {
    let operation = event.entity;
    let Ok((
        id,
        name,
        version,
        popup,
        icon,
        permissions,
        optional,
        hosts,
        optional_hosts,
        hash,
        public_key,
    )) = inputs.get(operation)
    else {
        return;
    };
    let Some((_ticket, profile, base, snapshot)) = proposals.read(operation) else {
        return;
    };

    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(error) => {
            commands.trigger(Prepared::rejected(operation, base, error));
            return;
        }
    };
    let mut next = snapshot.clone();
    let mut entry = ExtEntry {
        id: id.0.clone(),
        name: name.as_str().into(),
        version: version.0.clone(),
        popup: popup.0.clone(),
        icon: icon.0.clone(),
        permissions: permissions.0.clone(),
        optional_permissions: optional.0.clone(),
        host_permissions: hosts.0.clone(),
        optional_host_permissions: optional_hosts.0.clone(),
        source_hash: hash.0.clone(),
        public_key_b64: public_key.0.clone(),
        ..Default::default()
    };
    if let Some(previous) = next.entries.iter().find(|previous| previous.id == id.0) {
        entry.profile_enabled.clone_from(&previous.profile_enabled);
        entry.profile_pinned.clone_from(&previous.profile_pinned);
        entry.approved_grants.clone_from(&previous.approved_grants);
    }
    entry.profile_enabled.entry(profile).or_insert(false);
    for (profile, grants) in &mut entry.approved_grants {
        grants.retain_declared(
            &entry.permissions,
            &entry.optional_permissions,
            &entry.host_permissions,
            &entry.optional_host_permissions,
        );
        if !grants.covers(&entry.permissions, &entry.host_permissions) {
            entry.profile_enabled.insert(profile.clone(), false);
        }
    }
    for (profile, enabled) in &mut entry.profile_enabled {
        if !entry
            .approved_grants
            .get(profile)
            .cloned()
            .unwrap_or_default()
            .covers(&entry.permissions, &entry.host_permissions)
        {
            *enabled = false;
        }
    }
    if let Some(previous) = next.entries.iter_mut().find(|previous| previous.id == id.0) {
        *previous = entry;
    } else {
        next.entries.push(entry);
    }
    let result = next.validate().map(|_| next);
    commands.trigger(Prepared {
        entity: operation,
        base,
        before: snapshot,
        result,
    });
}
