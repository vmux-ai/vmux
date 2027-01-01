use std::sync::Arc;
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{OperationBundle, Revision};
use vmux_job::JobSet;
use zeroize::Zeroizing;

use super::{
    Authentication, Candidate, Credential, CredentialSource, Endpoint, Fetch, Pending,
    PollDeadline, PollState, PollWake, RequireAuthorization,
};
use crate::runtime::{Lease, Now};
use crate::{Generation, Provider, Set};

pub(super) struct PollingPlugin;

impl bevy_app::Plugin for PollingPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<PollWake>::default())
            .add_observer(remove)
            .add_systems(
                Update,
                (reset, authorization, poll, schedule_deadlines)
                    .chain()
                    .in_set(Set::Prepare)
                    .before(JobSet::Submit),
            );
    }
}

fn authorization(
    mut providers: Query<
        (
            Entity,
            &Name,
            &Revision,
            &mut Generation,
            &mut Lease,
            &mut PollState,
            Option<&CredentialSource>,
            Has<RequireAuthorization>,
            Option<&Authentication>,
        ),
        (With<Provider>, With<Endpoint>),
    >,
    credentials: Query<(&Credential, &Revision)>,
    contexts: Query<&crate::flag::Context>,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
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
            if credential.as_ref().expires_at <= now
                || credential.as_ref().environment != environment.as_str()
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
                || authentication.contexts.iter().any(|(scope, _)| {
                    !contexts.get(*scope).is_ok_and(|context| {
                        authentication
                            .contexts
                            .iter()
                            .any(|(item_scope, item_context)| {
                                item_scope == scope && item_context == context
                            })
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
    trigger: On<Remove<Endpoint>>,
    mut providers: Query<(&PollState, &mut Lease)>,
    mut commands: Commands,
) {
    let entity = trigger.entity;
    let Ok((poll, mut lease)) = providers.get_mut(entity) else {
        return;
    };
    if let Some(pending) = poll.pending {
        commands.entity(pending).try_despawn();
    }
    lease.available = false;
    commands.entity(entity).try_remove::<(
        PollState,
        Candidate,
        PollDeadline,
        Deadline<PollWake>,
        Authentication,
    )>();
}

fn reset(
    mut providers: Populated<
        (&mut Generation, &mut Lease, &mut Revision, Ref<Name>),
        (
            With<Provider>,
            With<Endpoint>,
            Or<(Changed<Endpoint>, Changed<Name>)>,
        ),
    >,
) {
    for (mut generation, mut lease, mut revision, environment) in &mut providers {
        generation.0 = generation.0.saturating_add(1);
        lease.available = false;
        if environment.is_changed() {
            revision.0 = 0;
        }
    }
}

fn poll(
    mut providers: Query<(Entity, &Name, &Endpoint, &Generation, &mut PollState), With<Provider>>,
    credentials: Query<(&Credential, &Revision)>,
    definitions: Query<(&ChildOf, &crate::Definition)>,
    contexts: Query<&crate::flag::Context>,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (provider, environment, endpoint, generation, mut state) in &mut providers {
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
            state.next_at = now.saturating_add(60);
        }
        if state.pending.is_none() && now >= state.next_at {
            let mut captured = Vec::new();
            for (owner, definition) in &definitions {
                if owner.parent() != provider
                    || captured
                        .iter()
                        .any(|(scope, _): &(Entity, crate::flag::Context)| {
                            *scope == definition.scope
                        })
                {
                    continue;
                }
                if let Ok(context) = contexts.get(definition.scope) {
                    captured.push((definition.scope, context.clone()));
                }
            }
            let operation = Fetch {
                url: endpoint.0.clone(),
                environment: environment.as_str().to_string(),
                etag: state.etag.clone(),
                credential: credential.map(|credential| {
                    Arc::new(Zeroizing::new(format!(
                        "Bearer {}",
                        credential.lease.token.as_ref()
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
                    operation,
                ))
                .id();
            state.pending = Some(task);
        }
    }
}

fn schedule_deadlines(
    mut providers: Query<
        (
            Entity,
            &Lease,
            &PollState,
            Option<&mut PollDeadline>,
            Has<Deadline<PollWake>>,
        ),
        (With<Provider>, With<Endpoint>),
    >,
    credentials: Query<&Credential>,
    now: Query<&Now>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (provider, lease, state, deadline, has_deadline) in &mut providers {
        let mut at = state.next_at;
        if state.pending.is_some() {
            at = now.saturating_add(5);
        }
        if lease.available {
            at = at.min(lease.valid_until);
        }
        if let Some((source, _)) = state.credential
            && let Ok(credential) = credentials.get(source)
        {
            at = at.min(credential.as_ref().expires_at);
        }
        if at <= now {
            if let Some(mut deadline) = deadline {
                deadline.0 = at;
            }
            if has_deadline {
                commands.entity(provider).remove::<Deadline<PollWake>>();
            }
        } else {
            let delay = Duration::from_secs(at - now);
            match deadline {
                Some(mut deadline) => {
                    if deadline.0 != at || !has_deadline {
                        deadline.0 = at;
                        commands
                            .entity(provider)
                            .insert(Deadline::<PollWake>::from((&*clock, delay)));
                    }
                }
                None => {
                    commands.entity(provider).insert((
                        PollDeadline(at),
                        Deadline::<PollWake>::from((&*clock, delay)),
                    ));
                }
            }
        }
    }
}
