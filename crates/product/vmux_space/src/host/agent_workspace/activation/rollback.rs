use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentRequestId, ClientMessage};
use vmux_contract::session::{Session, SessionId};
use vmux_ecs::Cwd;
use vmux_git::worktree::{ReleaseCheckout, RetainCheckout};
use vmux_transport::{ServiceConnected, ServiceRequest};

use super::super::{
    ObservedRebind, ReturnRebind, ReturningRebind, WaitingCheckout, WaitingRebind, WorkspaceFailure,
};
use super::ActivationPhase;

pub(super) struct RebindRollbackPlugin;

impl Plugin for RebindRollbackPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (begin, complete).chain().in_set(ActivationPhase::Rollback),
        );
    }
}

fn begin(
    mut requests: Query<(Entity, &mut WaitingRebind), With<ReturnRebind>>,
    sessions: Query<(&SessionId, &Cwd), With<Session>>,
    mut service: MessageWriter<ServiceRequest>,
    connections: Query<(Entity, Ref<ServiceConnected>)>,
    mut commands: Commands,
) {
    for (operation, mut waiting) in &mut requests {
        waiting.request_id = AgentRequestId::default();
        waiting.directory = sessions
            .get(waiting.session)
            .ok()
            .filter(|(sid, _)| sid.0 == waiting.sid)
            .map(|(_, cwd)| cwd.0.clone())
            .unwrap_or_else(|| waiting.previous.clone());
        waiting.returns += 1;
        waiting.connection = connections
            .single()
            .ok()
            .map(|(entity, connected)| (entity, connected.last_changed().get()));
        service.write(ServiceRequest(ClientMessage::RebindAcpWorkspaceWithReply {
            request_id: waiting.request_id,
            sid: waiting.sid.clone(),
            cwd: waiting.directory.to_string_lossy().into_owned(),
        }));
        commands
            .entity(operation)
            .insert(ReturningRebind)
            .remove::<ReturnRebind>();
    }
}

fn complete(
    requests: Query<
        (
            Entity,
            &WaitingRebind,
            &ObservedRebind,
            &Cwd,
            Option<&WaitingCheckout>,
        ),
        (With<ReturningRebind>, Without<Session>),
    >,
    mut sessions: Query<(&SessionId, &mut Cwd), With<Session>>,
    mut retained: MessageWriter<RetainCheckout>,
    mut releases: MessageWriter<ReleaseCheckout>,
    mut commands: Commands,
) {
    for (operation, waiting, observed, known, checkout) in &requests {
        let actual = if observed.error.is_some() {
            &known.0
        } else {
            &observed.directory
        };
        let desired = sessions
            .get(waiting.session)
            .ok()
            .filter(|(sid, _)| sid.0 == waiting.sid)
            .map(|(_, cwd)| cwd.0.clone())
            .unwrap_or_else(|| waiting.previous.clone());
        if observed.error.is_none() && actual != &desired && waiting.returns < 2 {
            commands
                .entity(operation)
                .insert((ReturnRebind, Cwd(actual.clone())))
                .remove::<(ObservedRebind, ReturningRebind)>();
            continue;
        }
        if let Ok((sid, mut cwd)) = sessions.get_mut(waiting.session)
            && sid.0 == waiting.sid
        {
            cwd.0 = actual.clone();
        }
        if let Some(checkout) = checkout
            && waiting
                .checkout_root
                .as_ref()
                .is_some_and(|root| actual.starts_with(root))
        {
            retained.write(RetainCheckout {
                operation: checkout.checkout,
                reason: "checkout retained because the native session still uses it after canceled activation".into(),
            });
        }
        if let Some(checkout) = checkout {
            releases.write(ReleaseCheckout {
                operation: checkout.checkout,
                owner: operation,
            });
        }
        if let Some(error) = &observed.error {
            commands.entity(operation).insert(WorkspaceFailure(format!(
                "native workspace rollback failed: {error}"
            )));
        }
        commands
            .entity(operation)
            .remove::<(WaitingRebind, ObservedRebind, ReturningRebind)>();
    }
}
