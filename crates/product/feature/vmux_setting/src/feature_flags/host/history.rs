use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, Revision, UiEvent};
use vmux_flag::Now;
use vmux_flag::http::{Credential, CredentialSource};

use super::client::{self, AdminHttpClient, Endpoint, EndpointSummary};
use super::{Context, Draft, FlagEntry, History, Pending, PublicationAttempt, RollbackAttempt};
use crate::feature_flags::administration::Rollback;
use crate::feature_flags::state::FlagRollbackRequest;

pub(super) struct HistoryPlugin;

impl Plugin for HistoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(rollback).add_observer(restore);
    }
}

fn rollback(
    trigger: On<UiEvent<FlagRollbackRequest>>,
    contexts: Query<(&Context, Has<PublicationAttempt>)>,
    endpoints: Query<&Endpoint>,
    history: Query<(&ChildOf, &History)>,
    mut flags: Query<(&Name, &ChildOf, &mut FlagEntry)>,
    drafts: Query<&ChildOf, With<Draft>>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok((context, attempted)) = contexts.get(page) else {
        return;
    };
    if context
        .endpoint
        .and_then(|endpoint| endpoints.get(endpoint).ok())
        .is_some_and(|e| EndpointSummary::from(e).typed)
    {
        return;
    }
    if !context.capabilities.edit
        || context.pending.is_some()
        || attempted
        || drafts.iter().any(|owner| owner.parent() == page)
    {
        return;
    }
    let Some((_, history)) = history.iter().find(|(owner, history)| {
        owner.parent() == page && history.0.revision == trigger.event().payload.revision
    }) else {
        return;
    };
    for (name, owner, mut flag) in &mut flags {
        if owner.parent() == page
            && let Some(value) = history.0.flags.get(name.as_str())
        {
            flag.desired = value.clone();
            flag.staged = true;
        }
    }
    commands.spawn((
        Name::new(uuid::Uuid::new_v4().to_string()),
        Revision(0),
        ChildOf(page),
        Draft {
            base: context.revision,
            reviewed: None,
        },
    ));
}

fn restore(
    trigger: On<UiEvent<FlagRollbackRequest>>,
    mut contexts: Query<(&mut Context, Option<&RollbackAttempt>)>,
    endpoints: Query<(&Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    history: Query<(&ChildOf, &History)>,
    drafts: Query<&ChildOf, With<Draft>>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok((mut context, attempt)) = contexts.get_mut(page) else {
        return;
    };
    let Some(provider) = context.endpoint else {
        return;
    };
    let Ok((endpoint, source)) = endpoints.get(provider) else {
        return;
    };
    if !EndpointSummary::from(endpoint).typed
        || *context != *endpoint
        || !context.capabilities.publish
        || context.pending.is_some()
        || drafts.iter().any(|parent| parent.parent() == page)
    {
        return;
    }
    let revision = trigger.event().payload.revision;
    if revision == context.revision
        || !history
            .iter()
            .any(|(parent, entry)| parent.parent() == page && entry.0.revision == revision)
    {
        return;
    }
    let now = now.single().map_or(0, |now| now.0);
    let credential = source.and_then(|source| credentials.get(source.0).ok());
    let http = match AdminHttpClient::try_from((endpoint, source, credential, now)) {
        Ok(http) => http,
        Err(error) => {
            context.error = error;
            return;
        }
    };
    let request = match attempt {
        Some(attempt)
            if attempt.endpoint == provider
                && attempt.configuration == context.configuration
                && attempt.request.base_revision == context.revision
                && attempt.request.target_revision == revision =>
        {
            attempt.request.clone()
        }
        _ => Rollback {
            operation_id: uuid::Uuid::new_v4().to_string(),
            base_revision: context.revision,
            target_revision: revision,
        },
    };
    commands.entity(page).insert(RollbackAttempt {
        endpoint: provider,
        configuration: context.configuration,
        request: request.clone(),
    });
    let operation = commands
        .spawn((
            OperationBundle::named("feature.admin"),
            ChildOf(page),
            Pending {
                endpoint: provider,
                generation: context.generation,
                configuration: context.configuration,
                preserve: false,
                read_only: false,
            },
            request,
            client::Rollback(http),
        ))
        .id();
    context.pending = Some(operation);
    context.error.clear();
}
