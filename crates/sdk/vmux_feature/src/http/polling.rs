use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Waker};
use std::time::Duration;

use async_io::Timer;
use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationBundle, Revision};
use vmux_job::{JobRequest, JobSet};
use zeroize::Zeroizing;

use super::{
    Authentication, Candidate, CredentialSource, Credentials, Deadline, Endpoint,
    EvaluationContext, Fetch, Pending, PollState, RequireAuthorization,
};
use crate::runtime::{Lease, Now};
use crate::{Generation, Provider, Set};

pub(super) struct PollingPlugin;

impl bevy_app::Plugin for PollingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (remove, reset, authorization, poll)
                .chain()
                .in_set(Set::Prepare)
                .before(JobSet::Submit),
        );
    }
}

type PollingProviders<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Name,
        &'static Endpoint,
        &'static Generation,
        &'static Lease,
        &'static mut PollState,
        Option<&'static mut Deadline>,
    ),
    With<Provider>,
>;

type CredentialProviders<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Name,
        &'static Revision,
        &'static mut Generation,
        &'static mut Lease,
        &'static mut PollState,
        Option<&'static CredentialSource>,
        Has<RequireAuthorization>,
        Option<&'static Authentication>,
    ),
    (With<Provider>, With<Endpoint>),
>;

type ChangedProviders<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Generation,
        &'static mut Lease,
        &'static mut Revision,
        Ref<'static, Name>,
    ),
    (
        With<Provider>,
        With<Endpoint>,
        Or<(Changed<Endpoint>, Changed<Name>)>,
    ),
>;

fn authorization(
    mut providers: CredentialProviders,
    credentials: Credentials,
    contexts: Query<&crate::flag::Context>,
    now: Res<Now>,
    mut commands: Commands,
) {
    for (
        provider,
        environment,
        revision,
        mut generation,
        mut lease,
        mut state,
        source,
        required,
        authentication,
    ) in &mut providers
    {
        let current = source.and_then(|source| {
            let (credential, revision) = credentials.get(source.0).ok()?;
            if super::CredentialOps(credential).expires_at() <= now.0
                || super::CredentialOps(credential).environment() != environment.as_str()
            {
                return None;
            }
            Some((source.0, revision.0))
        });
        let required = required || source.is_some();
        if state.credential != current || state.requires_authorization != required {
            generation.0 = generation.0.saturating_add(1);
            lease.available = false;
            state.credential = current;
            state.requires_authorization = required;
        }
        if let Some(authentication) = authentication
            && (authentication.generation != generation.0
                || authentication.revision != revision.0
                || current != Some((authentication.source, authentication.source_revision))
                || authentication.contexts.iter().any(|captured| {
                    !contexts.get(captured.scope).is_ok_and(|context| {
                        super::AuthenticationOps(authentication).permits(captured.scope, context)
                    })
                }))
        {
            commands.entity(provider).remove::<Authentication>();
            state.etag = None;
            state.next_at = 0;
        }
    }
}

fn remove(
    mut providers: Query<(Entity, &PollState, &mut Lease), Without<Endpoint>>,
    mut commands: Commands,
) {
    for (entity, poll, mut lease) in &mut providers {
        if let Some(pending) = poll.pending {
            commands.entity(pending).try_despawn();
        }
        lease.available = false;
        commands
            .entity(entity)
            .remove::<(PollState, Candidate, Deadline, Authentication)>();
    }
}

fn reset(mut providers: ChangedProviders) {
    for (mut generation, mut lease, mut revision, environment) in &mut providers {
        generation.0 = generation.0.saturating_add(1);
        lease.available = false;
        if environment.is_changed() {
            revision.0 = 0;
        }
    }
}

fn poll(
    mut providers: PollingProviders,
    credentials: Credentials,
    definitions: Query<(&ChildOf, &crate::Definition)>,
    contexts: Query<&crate::flag::Context>,
    now: Res<Now>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (provider, environment, endpoint, generation, lease, mut state, deadline) in &mut providers
    {
        if state.generation != generation.0 {
            if let Some(pending) = state.pending.take() {
                commands.entity(pending).try_despawn();
            }
            *state = PollState {
                generation: generation.0,
                credential: state.credential,
                requires_authorization: state.requires_authorization,
                ..Default::default()
            };
            commands
                .entity(provider)
                .remove::<(Candidate, Authentication)>();
        }
        let credential = state.credential.and_then(|(source, _)| {
            credentials
                .get(source)
                .ok()
                .map(|(credential, _)| credential)
        });
        if state.requires_authorization && credential.is_none() {
            state.next_at = now.0.saturating_add(60);
        }
        if state.pending.is_none() && now.0 >= state.next_at {
            let mut captured = Vec::new();
            for (owner, definition) in &definitions {
                if owner.parent() != provider
                    || captured
                        .iter()
                        .any(|item: &EvaluationContext| item.scope == definition.scope)
                {
                    continue;
                }
                if let Ok(context) = contexts.get(definition.scope) {
                    captured.push(EvaluationContext {
                        scope: definition.scope,
                        context: context.clone(),
                    });
                }
            }
            let operation = Fetch {
                endpoint: endpoint.clone(),
                environment: environment.as_str().to_string(),
                etag: state.etag.clone(),
                credential: credential.map(|credential| {
                    Arc::new(Zeroizing::new(format!(
                        "Bearer {}",
                        credential.lease.token.as_str()
                    )))
                }),
            };
            let task = commands
                .spawn((
                    OperationBundle::named("feature.fetch"),
                    ChildOf(provider),
                    Pending {
                        generation: generation.0,
                        conditional: state.etag.is_some(),
                        credential: state.credential,
                        contexts: captured,
                    },
                    operation.clone(),
                    JobRequest(operation),
                ))
                .id();
            state.pending = Some(task);
        }
        let mut at = state.next_at;
        if state.pending.is_some() {
            at = now.0.saturating_add(5);
        }
        if lease.available {
            at = at.min(lease.valid_until);
        }
        if let Some(credential) = credential {
            at = at.min(super::CredentialOps(credential).expires_at());
        }
        let mut context =
            Context::from_waker(wake.as_deref().map_or(Waker::noop(), |wake| &wake.0));
        let delay = Duration::from_secs(at.saturating_sub(now.0));
        if let Some(mut deadline) = deadline {
            if deadline.at != at {
                deadline.at = at;
                deadline.timer = Timer::after(delay);
            }
            if Pin::new(&mut deadline.timer).poll(&mut context).is_ready() && at > now.0 {
                deadline.timer = Timer::after(delay);
                let _ = Pin::new(&mut deadline.timer).poll(&mut context);
            }
        } else {
            let mut timer = Timer::after(delay);
            let _ = Pin::new(&mut timer).poll(&mut context);
            commands.entity(provider).insert(Deadline { at, timer });
        }
    }
}
