use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::task::{Wake as TaskWake, Waker};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use tokio::sync::{mpsc, watch};
use vmux_api::remote::{Live, LiveDecisionSet, Observation as RemoteObservation, RemotePhase};
use vmux_contract::service::Remote;
use vmux_ecs::channel::{ChannelDrain, ChannelReceived};
use vmux_ecs::{AsyncTaskHandle, AsyncTaskOutcome, Revision};
use vmux_flag::flag::Decision;
use vmux_transport::DeviceId;
use vmux_transport::{Executor, Register, Wake};

use crate::AccountRelayCredential;
use crate::remote::authorization::RemoteAuthorizations;
use crate::remote::exposure::RemoteExposure;
use crate::remote::quic::{
    RemoteState, SessionEnded, SessionPublisher, SessionSenders, SessionStarted, UnentitledCleared,
};
use crate::storage::credential::CurrentAccountRelayCredential;
use crate::storage::file::RemoteFileRemoved;
use crate::wake::ServiceWake;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum RemoteUpdatePhase {
    Bootstrap,
    Sync,
    Dial,
}

pub(crate) struct RemotePlugin;

impl Plugin for RemotePlugin {
    fn build(&self, app: &mut App) {
        SessionSenders::add_channels(app);
        app.add_plugins((
            super::authorization::RemoteAuthPlugin,
            super::client_operation::ClientOperationPlugin,
        ))
        .configure_sets(
            PreUpdate,
            ChannelDrain::of::<SessionStarted>().before(ChannelDrain::of::<SessionEnded>()),
        )
        .add_observer(connect)
        .add_observer(disconnect)
        .configure_sets(
            Update,
            (
                RemoteUpdatePhase::Bootstrap,
                RemoteUpdatePhase::Sync,
                RemoteUpdatePhase::Dial,
            )
                .chain()
                .after(LiveDecisionSet),
        )
        .add_systems(
            Update,
            (start.after(Register), ApplyDeferred)
                .chain()
                .in_set(RemoteUpdatePhase::Bootstrap),
        )
        .add_systems(
            Update,
            (read, refresh, retire)
                .chain()
                .in_set(RemoteUpdatePhase::Sync),
        )
        .add_systems(
            Update,
            (dial, dispatch, observe)
                .chain()
                .in_set(RemoteUpdatePhase::Dial),
        );
    }
}

#[derive(Component)]
struct RemoteLiveness(watch::Sender<bool>);

#[derive(Component, Clone)]
#[component(immutable)]
struct DialCredential {
    device_id: DeviceId,
    relay_token: Arc<str>,
}

#[derive(Component, Clone)]
struct RemoteSessionPublisher(SessionPublisher);

#[derive(Component)]
struct Dialer;

#[derive(Component, Clone)]
#[component(immutable)]
struct DialLiveness(watch::Receiver<bool>);

#[derive(Component)]
struct Stopping;

#[derive(Component)]
struct Requested(bool);

#[derive(Component)]
struct UnentitledAssertion(String);

#[derive(Component)]
#[require(RemotePhase)]
struct Observation;

#[derive(Component)]
struct Epoch(uuid::Uuid);

#[derive(Component)]
pub(crate) struct ObservationSource(pub(crate) watch::Sender<RemoteObservation>);

#[derive(Component, Clone, Copy)]
struct RemoteSession;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct SessionId(usize);

struct DialerWaker(mpsc::UnboundedSender<()>);

impl TaskWake for DialerWaker {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.send(());
    }
}

fn retire(
    mut tasks: Populated<
        (
            Entity,
            &mut AsyncTaskHandle,
            &ChildOf,
            Option<&DialCredential>,
            Has<Stopping>,
        ),
        With<Dialer>,
    >,
    runtimes: Query<(
        &RemoteExposure,
        &RemoteLiveness,
        &RemoteSessionPublisher,
        Option<&AccountRelayCredential>,
        Option<&Wake>,
    )>,
    sessions: Query<&ChildOf, With<RemoteSession>>,
    mut commands: Commands,
) {
    for (entity, mut task, owner, state, stopping) in &mut tasks {
        let Ok((exposure, liveness, publisher, credential, wake)) = runtimes.get(owner.parent())
        else {
            continue;
        };
        let stale_credential = match (state, credential) {
            (Some(state), Some(current)) => {
                state.device_id != current.device_id
                    || state.relay_token.as_ref() != current.assertion
            }
            (Some(_), None) => true,
            (None, _) => false,
        };
        if (!exposure.0 || stale_credential) && !stopping {
            liveness.0.send_replace(false);
            commands.entity(entity).insert(Stopping);
        }
        let finished = match wake {
            Some(wake) => {
                let waker = Waker::from(Arc::new(DialerWaker(wake.0.clone())));
                AsyncTaskOutcome::try_from((&mut *task, &waker)).is_ok()
            }
            None => task.0.as_ref().is_none_or(|handle| handle.is_finished()),
        };
        if finished
            && !sessions
                .iter()
                .any(|session| session.parent() == owner.parent())
        {
            if stale_credential {
                let _ = UnentitledCleared::from(&publisher.0);
            } else if publisher.0.unentitled.load(Ordering::Acquire)
                && let Some(credential) = credential
            {
                commands
                    .entity(owner.parent())
                    .insert(UnentitledAssertion(credential.assertion.clone()));
            }
            commands.entity(entity).despawn();
        }
    }
}

fn start(
    servers: Populated<
        (Entity, &Remote, &Wake),
        (With<RemoteAuthorizations>, Without<RemoteLiveness>),
    >,
    mut commands: Commands,
) {
    for (entity, remote, wake) in &servers {
        if remote.0.is_none() {
            continue;
        }
        let legacy = crate::RemotePaths::current();
        let _ = RemoteFileRemoved::try_from(legacy.relay_token().as_path());
        let requested = RemoteExposure::from(legacy.state().as_path());
        let exposure = RemoteExposure(false);
        let (liveness, _) = watch::channel(false);
        let (session_senders, session_channels) =
            SessionSenders::open_with_waker(Waker::from(ServiceWake(wake.0.clone())));
        let sessions = SessionPublisher::from((session_senders, wake.0.clone()));
        let epoch = uuid::Uuid::new_v4();
        let (observation, _) = watch::channel(RemoteObservation {
            epoch,
            revision: 0,
            phase: RemotePhase::Disabled,
        });
        commands.spawn((
            Name::new("Live runtime observation"),
            Observation,
            Epoch(epoch),
            Revision(0),
            RemotePhase::Disabled,
            ChildOf(entity),
        ));
        commands.entity(entity).insert((
            RemoteLiveness(liveness),
            RemoteSessionPublisher(sessions),
            session_channels,
            exposure,
            Requested(requested.0),
            ObservationSource(observation),
        ));
        if let Some(credential) = CurrentAccountRelayCredential::from(()).0 {
            commands.entity(entity).insert(credential);
        }
    }
}

fn read(
    mut requested: Populated<(
        Entity,
        &mut Requested,
        Option<&AccountRelayCredential>,
        &RemoteSessionPublisher,
    )>,
    mut commands: Commands,
) {
    let exposed = RemoteExposure::from(crate::RemotePaths::current().state().as_path()).0;
    let current = CurrentAccountRelayCredential::from(()).0;
    for (entity, mut requested, previous, publisher) in &mut requested {
        requested.0 = exposed;
        match (&current, previous) {
            (Some(next), Some(existing)) if existing == next => {}
            (Some(next), _) => {
                let _ = UnentitledCleared::from(&publisher.0);
                commands
                    .entity(entity)
                    .insert(next.clone())
                    .remove::<UnentitledAssertion>();
            }
            (None, Some(_)) => {
                let _ = UnentitledCleared::from(&publisher.0);
                commands
                    .entity(entity)
                    .remove::<AccountRelayCredential>()
                    .remove::<UnentitledAssertion>();
            }
            (None, None) => {}
        }
    }
}

fn refresh(
    mut runtimes: Populated<(
        Entity,
        &RemoteLiveness,
        &Requested,
        Has<AccountRelayCredential>,
        &RemoteSessionPublisher,
        &mut RemoteExposure,
    )>,
    decision: Query<&Decision<bool>, With<Live>>,
    mut commands: Commands,
) {
    let available = decision.single().is_ok_and(|decision| decision.value);
    for (entity, liveness, requested, has_credential, publisher, mut exposure) in &mut runtimes {
        let current = RemoteExposure(requested.0 && available && has_credential);
        if *exposure == current {
            continue;
        }
        *exposure = current;
        if !current.0 {
            liveness.0.send_replace(false);
            let _ = UnentitledCleared::from(&publisher.0);
            commands.entity(entity).remove::<UnentitledAssertion>();
        }
        tracing::info!(enabled = current.0, "remote quic: exposure changed");
    }
}

fn dial(
    runtimes: Populated<(
        Entity,
        &AccountRelayCredential,
        &RemoteExposure,
        Option<&UnentitledAssertion>,
    )>,
    active: Query<&ChildOf, With<Dialer>>,
    sessions: Query<&ChildOf, With<RemoteSession>>,
    decision: Query<&Decision<bool>, With<Live>>,
    mut commands: Commands,
) {
    for (entity, credential, exposure, unentitled) in &runtimes {
        if !exposure.0
            || active.iter().any(|owner| owner.parent() == entity)
            || sessions.iter().any(|owner| owner.parent() == entity)
            || unentitled.is_some_and(|refused| refused.0 == credential.assertion)
        {
            continue;
        }
        let Ok(decision) = decision.single() else {
            continue;
        };
        if !decision.value {
            continue;
        }
        let dial_credential = DialCredential {
            device_id: credential.device_id.clone(),
            relay_token: Arc::from(credential.assertion.as_str()),
        };
        let (liveness, receiver) = watch::channel(true);
        commands.entity(entity).insert(RemoteLiveness(liveness));
        commands.spawn((
            Name::new("remote dialer"),
            Dialer,
            ChildOf(entity),
            dial_credential,
            DialLiveness(receiver),
            decision.clone(),
        ));
    }
}

fn dispatch(
    requests: Populated<
        (Entity, &ChildOf, &DialCredential, &DialLiveness),
        Without<AsyncTaskHandle>,
    >,
    runtimes: Query<(
        &Executor,
        &RemoteAuthorizations,
        &Remote,
        &RemoteSessionPublisher,
        &RemoteExposure,
        Option<&AccountRelayCredential>,
    )>,
    decision: Query<&Decision<bool>, With<Live>>,
    mut commands: Commands,
) {
    let available = decision.single().is_ok_and(|decision| decision.value);
    for (entity, owner, state, liveness) in &requests {
        let Ok((executor, authorizations, remote, publisher, exposure, credential)) =
            runtimes.get(owner.parent())
        else {
            continue;
        };
        let stale_credential = credential.is_none_or(|current| {
            state.device_id != current.device_id || state.relay_token.as_ref() != current.assertion
        });
        let Some(remote) = remote.0.as_ref() else {
            commands.entity(entity).despawn();
            continue;
        };
        if !available || !exposure.0 || stale_credential {
            commands.entity(entity).despawn();
            continue;
        }
        let dial_state = RemoteState {
            device_id: state.device_id.clone(),
            relay_token: Arc::clone(&state.relay_token),
            authorizations: authorizations.clone(),
            remote: remote.clone(),
            sessions: publisher.0.clone(),
        };
        let dial_liveness = liveness.0.clone();
        let task = executor.0.spawn(async move {
            let sessions = dial_state.sessions.clone();
            super::quic_dialer::RemoteDialer {
                state: dial_state,
                liveness: dial_liveness,
            }
            .await;
            let _ = sessions.wake.send(());
        });
        commands.entity(entity).insert(AsyncTaskHandle::from(task));
    }
}

fn connect(
    mut received: On<ChannelReceived<SessionStarted>>,
    sessions: Query<(&SessionId, &ChildOf), With<RemoteSession>>,
    mut commands: Commands,
) {
    let server = received.entity;
    let Some(started) = received.event_mut().item.take() else {
        return;
    };
    if sessions
        .iter()
        .any(|(id, owner)| id.0 == started.id && owner.parent() == server)
    {
        return;
    }
    commands.spawn((
        Name::new(started.device.as_str().to_string()),
        RemoteSession,
        ChildOf(server),
        SessionId(started.id),
    ));
}

fn disconnect(
    mut received: On<ChannelReceived<SessionEnded>>,
    sessions: Query<(Entity, &SessionId, &ChildOf, &Name), With<RemoteSession>>,
    mut commands: Commands,
) {
    let server = received.entity;
    let Some(ended) = received.event_mut().item.take() else {
        return;
    };
    for (entity, id, owner, device) in &sessions {
        if id.0 == ended.id && owner.parent() == server {
            tracing::info!(device = %device.as_str(), "remote quic: session ended");
            commands.entity(entity).despawn();
        }
    }
}

fn observe(
    mut observations: Populated<
        (&ChildOf, &Epoch, &mut Revision, &mut RemotePhase),
        With<Observation>,
    >,
    runtimes: Query<(&RemoteExposure, &RemoteSessionPublisher, &ObservationSource)>,
    dialers: Query<&ChildOf, With<Dialer>>,
    sessions: Query<&ChildOf, With<RemoteSession>>,
) {
    for (parent, epoch, mut revision, mut current) in &mut observations {
        let runtime = parent.parent();
        let Ok((exposure, publisher, source)) = runtimes.get(runtime) else {
            continue;
        };
        let phase = if exposure.0 {
            if publisher.0.registered.load(Ordering::Acquire) {
                RemotePhase::Enabled
            } else if publisher.0.unentitled.load(Ordering::Acquire) {
                RemotePhase::Unentitled
            } else {
                RemotePhase::Starting
            }
        } else if dialers.iter().any(|parent| parent.parent() == runtime)
            || sessions.iter().any(|parent| parent.parent() == runtime)
        {
            RemotePhase::Stopping
        } else {
            RemotePhase::Disabled
        };
        if *current == phase {
            continue;
        }
        *current = phase;
        revision.0 = revision.0.saturating_add(1);
        source.0.send_replace(RemoteObservation {
            epoch: epoch.0,
            revision: revision.0,
            phase,
        });
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests;
