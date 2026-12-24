use std::collections::BTreeMap;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{Revision, UiEvent};
use vmux_job::JobRequest;

use super::client::{self, Endpoint};
use super::{Context, Draft, Flag, FlagStatus, Pending, PublicationAttempt};
use crate::flag::{Configuration, ValidConfiguration, Value};
use crate::state::{
    DraftConfigurationEditRequest, DraftDiscardRequest, DraftEditRequest, DraftPublishRequest,
    DraftReviewRequest, DraftSaveRequest,
};

pub(super) struct DraftsPlugin;

impl Plugin for DraftsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(edit)
            .add_observer(configure)
            .add_observer(save)
            .add_observer(review)
            .add_observer(publish)
            .add_observer(discard);
    }
}

fn edit(
    trigger: On<UiEvent<DraftEditRequest>>,
    mut contexts: Query<&mut Context>,
    attempts: Query<&PublicationAttempt>,
    mut flags: Query<(&Name, &ChildOf, &mut Flag)>,
    drafts: Query<&ChildOf, With<Draft>>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok(context) = contexts.get_mut(page) else {
        return;
    };
    if !context.capabilities.edit || context.pending.is_some() || attempts.contains(page) {
        return;
    }
    let request = &trigger.event().payload;
    for (name, owner, mut flag) in &mut flags {
        if owner.parent() == page && name.as_str() == request.key {
            if !matches!(flag.desired.value, Value::Boolean(_)) {
                return;
            }
            flag.desired.value = Value::Boolean(request.enabled);
            flag.staged = true;
            if !drafts.iter().any(|owner| owner.parent() == page) {
                commands.spawn(Draft::local(page, context.revision));
            }
            break;
        }
    }
}

fn configure(
    trigger: On<UiEvent<DraftConfigurationEditRequest>>,
    mut contexts: Query<&mut Context>,
    attempts: Query<&PublicationAttempt>,
    mut flags: Query<(&Name, &ChildOf, &mut Flag)>,
    drafts: Query<&ChildOf, With<Draft>>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok(mut context) = contexts.get_mut(page) else {
        return;
    };
    if !context.capabilities.edit || context.pending.is_some() || attempts.contains(page) {
        return;
    }
    let request = &trigger.event().payload;
    if request.configuration.len() > 65536 {
        context.error = "features-configuration-invalid".into();
        return;
    }
    let proposed = match serde_json::from_str::<Configuration>(&request.configuration) {
        Ok(proposed) if ValidConfiguration::try_from(&proposed).is_ok() => proposed,
        _ => {
            context.error = "features-configuration-invalid".into();
            return;
        }
    };
    for (name, parent, mut flag) in &mut flags {
        if parent.parent() != page || name.as_str() != request.key {
            continue;
        }
        if flag.desired.value.value_type() != proposed.value.value_type() {
            context.error = "features-configuration-invalid".into();
            return;
        }
        flag.desired = proposed;
        flag.staged = true;
        context.error.clear();
        if !drafts.iter().any(|parent| parent.parent() == page) {
            commands.spawn(Draft::local(page, context.revision));
        }
        break;
    }
}

fn save(
    trigger: On<UiEvent<DraftSaveRequest>>,
    mut contexts: Query<(&mut Context, Has<PublicationAttempt>)>,
    endpoints: Query<&Endpoint>,
    drafts: Query<(&Name, &Revision, &ChildOf, &Draft)>,
    flags: Query<(&Name, &ChildOf, &Flag)>,
    mut commands: Commands,
    access: crate::access::Access,
) {
    let page = trigger.event().page;
    let Ok((mut context, attempted)) = contexts.get_mut(page) else {
        return;
    };
    if !context.capabilities.edit || context.pending.is_some() || attempted {
        return;
    }
    let Some((name, revision, _, draft)) = drafts
        .iter()
        .find(|(_, _, owner, _)| owner.parent() == page)
    else {
        return;
    };
    if revision.0 != trigger.event().payload.expected_revision {
        return;
    }
    let Some(endpoint_entity) = context.endpoint else {
        return;
    };
    let Ok(endpoint) = endpoints.get(endpoint_entity) else {
        return;
    };
    if *context != *endpoint {
        return;
    }
    let captured = match access.capture(endpoint_entity, endpoint) {
        Ok(captured) => captured,
        Err(error) => {
            context.error = error;
            return;
        }
    };
    let mut changes = BTreeMap::new();
    for (name, owner, flag) in &flags {
        if owner.parent() == page && FlagStatus::from(flag).unsaved {
            changes.insert(name.as_str().to_string(), flag.desired.clone());
        }
    }
    if changes.is_empty() {
        return;
    }
    let request = crate::administration::Save {
        operation_id: uuid::Uuid::new_v4().to_string(),
        draft_id: name.as_str().into(),
        expected_revision: revision.0,
        base_revision: draft.base,
        changes,
    };
    let operation = commands
        .spawn((
            Pending::write(page, endpoint_entity, &context),
            JobRequest(client::Save {
                endpoint: captured,
                request: request.clone(),
            }),
        ))
        .id();
    context.pending = Some(operation);
    context.error.clear();
    commands.entity(operation).insert(request);
}

fn review(
    trigger: On<UiEvent<DraftReviewRequest>>,
    mut contexts: Query<(&mut Context, Has<PublicationAttempt>)>,
    endpoints: Query<&Endpoint>,
    drafts: Query<(&Name, &Revision, &ChildOf, &Draft)>,
    flags: Query<(&ChildOf, &Flag)>,
    mut commands: Commands,
    access: crate::access::Access,
) {
    let page = trigger.event().page;
    let Ok((mut context, attempted)) = contexts.get_mut(page) else {
        return;
    };
    if !context.capabilities.review
        || context.pending.is_some()
        || attempted
        || flags
            .iter()
            .any(|(owner, flag)| owner.parent() == page && FlagStatus::from(flag).unsaved)
    {
        return;
    }
    let request = &trigger.event().payload;
    let Some((name, revision, _, draft)) = drafts
        .iter()
        .find(|(_, _, owner, _)| owner.parent() == page)
    else {
        return;
    };
    if name.as_str() != request.draft_id
        || revision.0 != request.expected_revision
        || draft.base != request.base_revision
    {
        return;
    }
    let Some(endpoint_entity) = context.endpoint else {
        return;
    };
    let Ok(endpoint) = endpoints.get(endpoint_entity) else {
        return;
    };
    if *context != *endpoint {
        return;
    }
    let captured = match access.capture(endpoint_entity, endpoint) {
        Ok(captured) => captured,
        Err(error) => {
            context.error = error;
            return;
        }
    };
    let request = crate::administration::Review {
        operation_id: uuid::Uuid::new_v4().to_string(),
        draft_id: request.draft_id.clone(),
        expected_revision: request.expected_revision,
        base_revision: request.base_revision,
    };
    let operation = commands
        .spawn((
            Pending::write(page, endpoint_entity, &context),
            JobRequest(client::Review {
                endpoint: captured,
                request: request.clone(),
            }),
        ))
        .id();
    context.pending = Some(operation);
    context.error.clear();
    commands.entity(operation).insert(request);
}

fn publish(
    trigger: On<UiEvent<DraftPublishRequest>>,
    mut contexts: Query<(&mut Context, Option<&PublicationAttempt>)>,
    endpoints: Query<&Endpoint>,
    drafts: Query<(&Name, &Revision, &ChildOf, &Draft)>,
    flags: Query<(&ChildOf, &Flag)>,
    mut commands: Commands,
    access: crate::access::Access,
) {
    let page = trigger.event().page;
    let Ok((mut context, attempt)) = contexts.get_mut(page) else {
        return;
    };
    if !context.capabilities.publish
        || context.pending.is_some()
        || flags
            .iter()
            .any(|(owner, flag)| owner.parent() == page && FlagStatus::from(flag).unsaved)
    {
        return;
    }
    let request = &trigger.event().payload;
    let Some((name, revision, _, draft)) = drafts
        .iter()
        .find(|(_, _, owner, _)| owner.parent() == page)
    else {
        return;
    };
    if name.as_str() != request.draft_id
        || revision.0 != request.expected_revision
        || draft.base != request.base_revision
        || draft.reviewed != Some(revision.0)
        || context.revision != draft.base
    {
        return;
    }
    let Some(endpoint_entity) = context.endpoint else {
        return;
    };
    let Ok(endpoint) = endpoints.get(endpoint_entity) else {
        return;
    };
    if *context != *endpoint {
        return;
    }
    let captured = match access.capture(endpoint_entity, endpoint) {
        Ok(captured) => captured,
        Err(error) => {
            context.error = error;
            return;
        }
    };
    let publication = match attempt {
        Some(attempt)
            if attempt.0.draft_id == request.draft_id
                && attempt.0.expected_revision == request.expected_revision
                && attempt.0.base_revision == request.base_revision =>
        {
            attempt.0.clone()
        }
        Some(_) => {
            context.error = "features-publication-pending".into();
            return;
        }
        None => crate::administration::Publish {
            operation_id: uuid::Uuid::new_v4().to_string(),
            draft_id: request.draft_id.clone(),
            expected_revision: request.expected_revision,
            base_revision: request.base_revision,
        },
    };
    commands
        .entity(page)
        .insert(PublicationAttempt(publication.clone()));
    let operation = commands
        .spawn((
            Pending::write(page, endpoint_entity, &context),
            JobRequest(client::Publish {
                endpoint: captured,
                request: publication.clone(),
            }),
        ))
        .id();
    context.pending = Some(operation);
    context.error.clear();
    commands.entity(operation).insert(publication);
}

fn discard(
    trigger: On<UiEvent<DraftDiscardRequest>>,
    mut contexts: Query<(&mut Context, Has<PublicationAttempt>)>,
    endpoints: Query<&Endpoint>,
    drafts: Query<(Entity, &Name, &Revision, &ChildOf), With<Draft>>,
    mut flags: Query<(&ChildOf, &mut Flag)>,
    mut commands: Commands,
    access: crate::access::Access,
) {
    let page = trigger.event().page;
    let Ok((mut context, attempted)) = contexts.get_mut(page) else {
        return;
    };
    if !context.capabilities.edit || context.pending.is_some() || attempted {
        return;
    }
    let request = &trigger.event().payload;
    let Some((entity, name, revision, _)) = drafts
        .iter()
        .find(|(_, _, _, owner)| owner.parent() == page)
    else {
        return;
    };
    if name.as_str() != request.draft_id || revision.0 != request.expected_revision {
        return;
    }
    if revision.0 == 0 {
        for (owner, mut flag) in &mut flags {
            if owner.parent() == page {
                flag.desired = flag.saved.clone();
                flag.staged = false;
            }
        }
        commands.entity(entity).despawn();
        return;
    }
    let Some(endpoint_entity) = context.endpoint else {
        return;
    };
    let Ok(endpoint) = endpoints.get(endpoint_entity) else {
        return;
    };
    if *context != *endpoint {
        return;
    }
    let captured = match access.capture(endpoint_entity, endpoint) {
        Ok(captured) => captured,
        Err(error) => {
            context.error = error;
            return;
        }
    };
    let request = crate::administration::Discard {
        operation_id: uuid::Uuid::new_v4().to_string(),
        draft_id: request.draft_id.clone(),
        expected_revision: request.expected_revision,
    };
    let operation = commands
        .spawn((
            Pending::write(page, endpoint_entity, &context),
            JobRequest(client::Discard {
                endpoint: captured,
                request: request.clone(),
            }),
        ))
        .id();
    context.pending = Some(operation);
    context.error.clear();
    commands.entity(operation).insert(request);
}
