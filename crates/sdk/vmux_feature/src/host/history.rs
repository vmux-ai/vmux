use bevy::prelude::*;
use bevy_app::{App, Plugin};
use vmux_ecs::UiEvent;
use vmux_job::JobRequest;

use super::{Context, Draft, Flag, History, Pending, PublicationAttempt, RollbackAttempt};
use crate::driver::native::{self, Endpoint, EndpointOps};
use crate::state::FlagRollbackRequest;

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
    mut flags: Query<(&Name, &ChildOf, &mut Flag)>,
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
        .is_some_and(|endpoint| EndpointOps(endpoint).typed())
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
    commands.spawn(Draft::local(page, context.revision));
}

fn restore(
    trigger: On<UiEvent<FlagRollbackRequest>>,
    mut contexts: Query<(&mut Context, Option<&RollbackAttempt>)>,
    endpoints: Query<&Endpoint>,
    history: Query<(&ChildOf, &History)>,
    drafts: Query<&ChildOf, With<Draft>>,
    access: crate::access::Access,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok((mut context, attempt)) = contexts.get_mut(page) else {
        return;
    };
    let Some(provider) = context.endpoint else {
        return;
    };
    let Ok(endpoint) = endpoints.get(provider) else {
        return;
    };
    if !native::EndpointOps(endpoint).typed()
        || !super::ContextOps(&context).matches(endpoint)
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
    let captured = match access.capture(provider, endpoint) {
        Ok(endpoint) => endpoint,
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
        _ => crate::administration::Rollback {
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
            Pending::write(page, &context),
            request.clone(),
            JobRequest(native::Rollback {
                endpoint: captured,
                request,
            }),
        ))
        .id();
    context.pending = Some(operation);
    context.error.clear();
}
