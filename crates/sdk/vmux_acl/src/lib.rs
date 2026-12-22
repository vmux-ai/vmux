use std::collections::{BTreeMap, BTreeSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

pub use policy::{
    AclAuditEvent, AclDecision, AclEvaluated, CapabilityGrant, CapabilityId, CheckFsReadAccess,
    CheckFsWriteAccess, CheckIpcAccess, CheckNetworkAccess, CheckShellOpenAccess,
    CheckShellRevealAccess, CheckShellTrashAccess, DenialReason, FsScope, IpcScope, NetworkScope,
    OriginPattern, RegisterCapabilityRequest, RevokeCapabilityRequest, ShellScope, SubjectContext,
    WindowPattern,
};

mod evaluate;
mod matcher;
mod policy;

pub struct AclPlugin;

impl Plugin for AclPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RegisterCapabilityRequest>()
            .add_message::<RevokeCapabilityRequest>()
            .add_message::<CheckIpcAccess>()
            .add_message::<CheckFsReadAccess>()
            .add_message::<CheckFsWriteAccess>()
            .add_message::<CheckShellOpenAccess>()
            .add_message::<CheckShellRevealAccess>()
            .add_message::<CheckShellTrashAccess>()
            .add_message::<CheckNetworkAccess>()
            .add_message::<AclEvaluated>()
            .add_message::<AclAuditEvent>()
            .configure_sets(
                Update,
                (AclSet::Register, AclSet::Revoke, AclSet::Evaluate).chain(),
            )
            .add_systems(Update, register.in_set(AclSet::Register))
            .add_systems(Update, revoke.in_set(AclSet::Revoke))
            .add_plugins(evaluate::EvaluatePlugin);
    }
}

#[vmux_ecs::system_set]
pub enum AclSet {
    Register,
    Revoke,
    Evaluate,
}

fn register(
    mut requests: MessageReader<RegisterCapabilityRequest>,
    mut existing: Query<&mut CapabilityGrant>,
    mut commands: Commands,
) {
    let mut pending = BTreeMap::new();
    for request in requests.read() {
        pending.insert(request.grant.id.clone(), request.grant.clone());
    }
    if pending.is_empty() {
        return;
    }
    for mut grant in &mut existing {
        if let Some(updated) = pending.remove(&grant.id) {
            *grant = updated;
        }
    }
    for grant in pending.into_values() {
        commands.spawn(grant);
    }
}

fn revoke(
    mut requests: MessageReader<RevokeCapabilityRequest>,
    existing: Query<(Entity, &CapabilityGrant)>,
    mut commands: Commands,
) {
    let mut revoked = BTreeSet::new();
    for request in requests.read() {
        revoked.insert(request.id.clone());
    }
    if revoked.is_empty() {
        return;
    }
    for (entity, grant) in &existing {
        if revoked.contains(&grant.id) {
            commands.entity(entity).despawn();
        }
    }
}
