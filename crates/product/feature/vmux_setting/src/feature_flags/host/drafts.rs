use std::collections::BTreeMap;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, Revision, UiEvent};

use super::client::{self, AdminHttpClient, Endpoint};
use super::{Context, Draft, FlagEntry, FlagStatus, Pending, PublicationAttempt, Selection};
use crate::feature_flags::administration::{Discard, Publish, Review, Save};
use crate::feature_flags::state::{
    DraftConfigurationEditRequest, DraftConfigurationInputRequest, DraftDiscardRequest,
    DraftEditRequest, DraftPublishRequest, DraftReviewRequest, DraftSaveRequest,
};
use vmux_flag::Now;
use vmux_flag::flag::{Configuration, ValidConfiguration, Value, ValueType};
use vmux_flag::http::{Credential, CredentialSource};

pub(super) struct DraftsPlugin;

impl Plugin for DraftsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(edit)
            .add_observer(input_configuration)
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
    mut flags: Query<(&Name, &ChildOf, &mut FlagEntry)>,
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
            break;
        }
    }
}

fn input_configuration(
    trigger: On<UiEvent<DraftConfigurationInputRequest>>,
    mut selections: Query<&mut Selection>,
) {
    let request = &trigger.event().payload;
    if let Ok(mut selection) = selections.get_mut(trigger.event().page)
        && selection.key == request.key
    {
        selection.configuration_input = Some(request.configuration.clone());
    }
}

fn configure(
    trigger: On<UiEvent<DraftConfigurationEditRequest>>,
    mut contexts: Query<&mut Context>,
    mut selections: Query<&mut Selection>,
    attempts: Query<&PublicationAttempt>,
    mut flags: Query<(&Name, &ChildOf, &mut FlagEntry)>,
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
        if ValueType::from(&flag.desired.value) != ValueType::from(&proposed.value) {
            context.error = "features-configuration-invalid".into();
            return;
        }
        flag.desired = proposed;
        flag.staged = true;
        context.error.clear();
        if let Ok(mut selection) = selections.get_mut(page)
            && selection.key == request.key
        {
            selection.configuration_input = None;
        }
        if !drafts.iter().any(|parent| parent.parent() == page) {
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
        break;
    }
}

fn save(
    trigger: On<UiEvent<DraftSaveRequest>>,
    mut contexts: Query<(&mut Context, Has<PublicationAttempt>)>,
    endpoints: Query<(&Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    drafts: Query<(&Name, &Revision, &ChildOf, &Draft)>,
    flags: Query<(&Name, &ChildOf, &FlagEntry)>,
    mut commands: Commands,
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
    let Ok((endpoint, source)) = endpoints.get(endpoint_entity) else {
        return;
    };
    if *context != *endpoint {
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
    let mut changes = BTreeMap::new();
    for (name, owner, flag) in &flags {
        if owner.parent() == page && FlagStatus::from(flag).unsaved {
            changes.insert(name.as_str().to_string(), flag.desired.clone());
        }
    }
    if changes.is_empty() {
        return;
    }
    let request = Save {
        operation_id: uuid::Uuid::new_v4().to_string(),
        draft_id: name.as_str().into(),
        expected_revision: revision.0,
        base_revision: draft.base,
        changes,
    };
    let operation = commands
        .spawn((
            OperationBundle::named("feature.admin"),
            ChildOf(page),
            Pending {
                endpoint: endpoint_entity,
                generation: context.generation,
                configuration: context.configuration,
                preserve: false,
                read_only: false,
            },
            request,
            client::Save(http),
        ))
        .id();
    context.pending = Some(operation);
    context.error.clear();
}

fn review(
    trigger: On<UiEvent<DraftReviewRequest>>,
    mut contexts: Query<(&mut Context, Has<PublicationAttempt>)>,
    endpoints: Query<(&Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    drafts: Query<(&Name, &Revision, &ChildOf, &Draft)>,
    flags: Query<(&ChildOf, &FlagEntry)>,
    mut commands: Commands,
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
    let Ok((endpoint, source)) = endpoints.get(endpoint_entity) else {
        return;
    };
    if *context != *endpoint {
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
    let request = Review {
        operation_id: uuid::Uuid::new_v4().to_string(),
        draft_id: request.draft_id.clone(),
        expected_revision: request.expected_revision,
        base_revision: request.base_revision,
    };
    let operation = commands
        .spawn((
            OperationBundle::named("feature.admin"),
            ChildOf(page),
            Pending {
                endpoint: endpoint_entity,
                generation: context.generation,
                configuration: context.configuration,
                preserve: false,
                read_only: false,
            },
            request,
            client::Review(http),
        ))
        .id();
    context.pending = Some(operation);
    context.error.clear();
}

fn publish(
    trigger: On<UiEvent<DraftPublishRequest>>,
    mut contexts: Query<(&mut Context, Option<&PublicationAttempt>)>,
    endpoints: Query<(&Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    drafts: Query<(&Name, &Revision, &ChildOf, &Draft)>,
    flags: Query<(&ChildOf, &FlagEntry)>,
    mut commands: Commands,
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
    let Ok((endpoint, source)) = endpoints.get(endpoint_entity) else {
        return;
    };
    if *context != *endpoint {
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
        None => Publish {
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
            OperationBundle::named("feature.admin"),
            ChildOf(page),
            Pending {
                endpoint: endpoint_entity,
                generation: context.generation,
                configuration: context.configuration,
                preserve: false,
                read_only: false,
            },
            publication,
            client::Publish(http),
        ))
        .id();
    context.pending = Some(operation);
    context.error.clear();
}

fn discard(
    trigger: On<UiEvent<DraftDiscardRequest>>,
    mut contexts: Query<(&mut Context, Has<PublicationAttempt>)>,
    endpoints: Query<(&Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    drafts: Query<(Entity, &Name, &Revision, &ChildOf), With<Draft>>,
    mut flags: Query<(&ChildOf, &mut FlagEntry)>,
    mut commands: Commands,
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
    let Ok((endpoint, source)) = endpoints.get(endpoint_entity) else {
        return;
    };
    if *context != *endpoint {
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
    let request = Discard {
        operation_id: uuid::Uuid::new_v4().to_string(),
        draft_id: request.draft_id.clone(),
        expected_revision: request.expected_revision,
    };
    let operation = commands
        .spawn((
            OperationBundle::named("feature.admin"),
            ChildOf(page),
            Pending {
                endpoint: endpoint_entity,
                generation: context.generation,
                configuration: context.configuration,
                preserve: false,
                read_only: false,
            },
            request,
            client::Discard(http),
        ))
        .id();
    context.pending = Some(operation);
    context.error.clear();
}
