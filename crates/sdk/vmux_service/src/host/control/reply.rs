use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_api::control::CredentialOutcome;
use vmux_ecs::Revision;

use super::bridge::{HelloInput, OfferInput, WithdrawInput};
use super::{ControlSource, HelloReply, Installed, LeaseReply, ReplySet, Session};

pub(super) struct ReplyPlugin;

impl bevy_app::Plugin for ReplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (hello, offer, withdraw).chain().in_set(ReplySet));
    }
}

fn hello(
    mut inputs: Populated<(Entity, &mut HelloInput, &mut HelloReply)>,
    sessions: Query<&Session>,
    mut commands: Commands,
) {
    for (entity, mut input, mut reply) in &mut inputs {
        if reply.value.refusal.is_none()
            && !reply.client.is_some_and(|client| {
                sessions
                    .get(client)
                    .is_ok_and(|session| Some(session.nonce) == reply.value.nonce)
            })
        {
            reply.value.nonce = None;
            reply.value.refusal = Some(CredentialOutcome::Stale);
        }
        if let Some(sender) = input.reply.take() {
            let _ = sender.send(reply.value.clone());
        }
        commands.entity(entity).despawn();
    }
}

fn offer(
    mut inputs: Populated<(Entity, &ChildOf, &mut OfferInput, &mut LeaseReply)>,
    sources: Query<(&Installed, &Revision), With<ControlSource>>,
    mut commands: Commands,
) {
    for (entity, parent, mut input, mut reply) in &mut inputs {
        if reply.0.outcome == CredentialOutcome::Applied
            && !sources
                .get(parent.parent())
                .is_ok_and(|(installed, revision)| {
                    installed.operation == reply.0.operation_id
                        && revision.0 == reply.0.revision
                        && !installed.withdrawn
                })
        {
            reply.0.outcome = CredentialOutcome::Stale;
        }
        if let Some(sender) = input.reply.take() {
            let _ = sender.send(reply.0.clone());
        }
        commands.entity(entity).despawn();
    }
}

fn withdraw(
    mut inputs: Populated<(Entity, &ChildOf, &mut WithdrawInput, &mut LeaseReply)>,
    sources: Query<(&Installed, &Revision), With<ControlSource>>,
    mut commands: Commands,
) {
    for (entity, parent, mut input, mut reply) in &mut inputs {
        if reply.0.outcome == CredentialOutcome::Applied
            && !sources
                .get(parent.parent())
                .is_ok_and(|(installed, revision)| {
                    installed.operation == reply.0.operation_id
                        && revision.0 == reply.0.revision
                        && installed.withdrawn
                })
        {
            reply.0.outcome = CredentialOutcome::Stale;
        }
        if let Some(sender) = input.reply.take() {
            let _ = sender.send(reply.0.clone());
        }
        commands.entity(entity).despawn();
    }
}
