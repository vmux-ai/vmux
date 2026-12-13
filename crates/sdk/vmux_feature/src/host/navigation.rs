use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{PageMetadata, UiEvent, UiPageReady};
use vmux_job::{JobRequest, JobSet};

use super::{
    Context, Declarations, Flag, OwnedPageValues, Pending, PublicationAttempt, ReadRequested,
    Selection,
};
use crate::administration::Capabilities;
use crate::driver::native::{self, Endpoint};
use crate::state::{
    FeatureSelectRequest, FeaturesFilterRequest, FeaturesOpenRequest, FlagAuditRequest,
};

pub(super) struct NavigationPlugin;

impl Plugin for NavigationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, load.before(JobSet::Submit))
            .add_observer(page_ready)
            .add_observer(open)
            .add_observer(filter)
            .add_observer(select)
            .add_observer(audit);
    }
}

fn load(
    mut requests: MessageReader<ReadRequested>,
    mut contexts: Query<&mut Context>,
    endpoints: Query<&Endpoint>,
    owned: OwnedPageValues,
    access: crate::access::Access,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok(mut context) = contexts.get_mut(request.page) else {
            continue;
        };
        if context.pending.is_some()
            || context.endpoint != Some(request.endpoint)
            || context.generation != request.generation
        {
            continue;
        }
        let Ok(endpoint) = endpoints.get(request.endpoint) else {
            continue;
        };
        let captured = match access.capture(request.endpoint, endpoint) {
            Ok(captured) => captured,
            Err(error) => {
                context.loaded = true;
                context.error = error;
                context.capabilities = Capabilities::default();
                continue;
            }
        };
        if !context.loaded || context.configuration != native::EndpointOps(endpoint).fingerprint() {
            for (entity, owner) in &owned {
                if owner.parent() == request.page {
                    commands.entity(entity).despawn();
                }
            }
            context.loaded = false;
            context.revision = 0;
            context.capabilities = Capabilities::default();
            context.audit_before = None;
        }
        context.configuration = native::EndpointOps(endpoint).fingerprint();
        context.environment = endpoint.environment.clone();
        let operation = commands
            .spawn(Pending::read(request.page, request.endpoint, &context))
            .id();
        if native::EndpointOps(endpoint).writable() {
            commands
                .entity(operation)
                .insert(JobRequest(native::Load { endpoint: captured }));
        } else {
            commands
                .entity(operation)
                .insert(JobRequest(native::Inspect { endpoint: captured }));
        }
        context.pending = Some(operation);
        context.error.clear();
    }
}

fn page_ready(
    trigger: On<UiPageReady>,
    pages: Query<&PageMetadata>,
    contexts: Query<&Context>,
    endpoints: Query<(Entity, &Endpoint)>,
    declarations: Declarations,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok(metadata) = pages.get(page) else {
        return;
    };
    if !metadata
        .url
        .starts_with(crate::registration::FeaturePagePlugin::url())
        || contexts.contains(page)
    {
        return;
    }
    let endpoint = endpoints
        .iter()
        .find(|(_, endpoint)| endpoint.environment == "development")
        .or_else(|| endpoints.iter().next());
    let mut context = Context::default();
    if let Some((entity, endpoint)) = endpoint {
        context.endpoint = Some(entity);
        context.environment = endpoint.environment.clone();
        commands.write_message(ReadRequested {
            page,
            endpoint: entity,
            generation: context.generation,
        });
        for (name, value) in declarations.defaults(&endpoint.environment) {
            commands.spawn((
                Name::new(name),
                ChildOf(page),
                Flag {
                    published: None,
                    desired: value.clone(),
                    saved: value,
                    persisted: false,
                    staged: false,
                },
            ));
        }
    } else {
        context.loaded = true;
    }
    commands.entity(page).insert((
        context,
        Selection {
            tab: "overview".into(),
            ..Default::default()
        },
    ));
}

fn open(
    trigger: On<UiEvent<FeaturesOpenRequest>>,
    mut contexts: Query<&mut Context>,
    endpoints: Query<(Entity, &Endpoint)>,
    flags: Query<(&ChildOf, &Flag)>,
    attempts: Query<&PublicationAttempt>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok(mut context) = contexts.get_mut(page) else {
        return;
    };
    if context.pending.is_some() {
        return;
    }
    let wanted = &trigger.event().payload.environment;
    let next = endpoints.iter().find(|(entity, endpoint)| {
        if wanted.is_empty() {
            Some(*entity) == context.endpoint
        } else {
            endpoint.environment == *wanted
        }
    });
    let Some((entity, endpoint)) = next else {
        return;
    };
    if Some(entity) != context.endpoint || !super::ContextOps(&context).matches(endpoint) {
        if attempts.contains(page) {
            context.error = "features-publication-pending".into();
            return;
        }
        if flags
            .iter()
            .any(|(owner, flag)| owner.parent() == page && super::FlagOps(flag).unsaved())
        {
            context.error = "features-unsaved".into();
            return;
        }
        context.generation = context.generation.wrapping_add(1);
        context.endpoint = Some(entity);
        context.loaded = false;
        context.capabilities = Capabilities::default();
    }
    commands.write_message(ReadRequested {
        page,
        endpoint: entity,
        generation: context.generation,
    });
}

fn filter(trigger: On<UiEvent<FeaturesFilterRequest>>, mut selections: Query<&mut Selection>) {
    if let Ok(mut selection) = selections.get_mut(trigger.event().page) {
        selection.query = trigger.event().payload.query.chars().take(128).collect();
    }
}

fn select(trigger: On<UiEvent<FeatureSelectRequest>>, mut selections: Query<&mut Selection>) {
    if let Ok(mut selection) = selections.get_mut(trigger.event().page) {
        let request = &trigger.event().payload;
        if matches!(
            request.tab.as_str(),
            "overview" | "changes" | "history" | "assignments"
        ) {
            selection.tab = request.tab.clone();
        }
        selection.key = request.key.clone();
    }
}

fn audit(
    trigger: On<UiEvent<FlagAuditRequest>>,
    mut contexts: Query<&mut Context>,
    endpoints: Query<&Endpoint>,
    access: crate::access::Access,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok(mut context) = contexts.get_mut(page) else {
        return;
    };
    let Some(provider) = context.endpoint else {
        return;
    };
    let Ok(endpoint) = endpoints.get(provider) else {
        return;
    };
    let before = trigger.event().payload.before;
    if !context.loaded
        || !context.capabilities.audit
        || context.pending.is_some()
        || context.audit_before != Some(before)
        || !native::EndpointOps(endpoint).typed()
        || !super::ContextOps(&context).matches(endpoint)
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
    let request = crate::administration::ListAudit {
        before: Some(before),
        limit: 128,
    };
    let operation = commands
        .spawn((
            Pending::read(page, provider, &context),
            request.clone(),
            JobRequest(native::Audit {
                endpoint: captured,
                request,
            }),
        ))
        .id();
    context.pending = Some(operation);
    context.error.clear();
}
