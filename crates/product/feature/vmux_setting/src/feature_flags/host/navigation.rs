use std::collections::BTreeMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, PageMetadata, Revision, UiEvent, UiPageReady};
use vmux_feature::manifest::FeatureManifest;
use vmux_flag::Now;
use vmux_flag::flag::Configuration;
use vmux_flag::http::{Credential, CredentialSource};
use vmux_job::JobSet;

use super::client::{self, AdminHttpClient, Endpoint, EndpointSummary};
use super::{
    Context, Draft, FlagEntry, FlagStatus, History, Pending, PublicationAttempt, ReadRequested,
    Selection,
};
use crate::feature_flags::FeaturePagePlugin;
use crate::feature_flags::administration::{Capabilities, ListAudit};
use crate::feature_flags::state::{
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
    endpoints: Query<(&Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    owned: Query<(Entity, &ChildOf), Or<(With<FlagEntry>, With<Draft>, With<History>)>>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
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
        let Ok((endpoint, source)) = endpoints.get(request.endpoint) else {
            continue;
        };
        let credential = source.and_then(|source| credentials.get(source.0).ok());
        let client = match AdminHttpClient::try_from((endpoint, source, credential, now)) {
            Ok(client) => client,
            Err(error) => {
                context.loaded = true;
                context.error = error;
                context.capabilities = Capabilities::default();
                continue;
            }
        };
        let summary = EndpointSummary::from(endpoint);
        if !context.loaded || context.configuration != summary.fingerprint {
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
        context.configuration = summary.fingerprint;
        context.environment = endpoint.environment.clone();
        let operation = commands
            .spawn((
                OperationBundle::named("feature.inspect"),
                ChildOf(request.page),
                Pending {
                    endpoint: request.endpoint,
                    generation: context.generation,
                    configuration: context.configuration,
                    preserve: true,
                    read_only: true,
                },
            ))
            .id();
        if summary.writable {
            commands.entity(operation).insert(client::Load(client));
        } else {
            commands.entity(operation).insert(client::Inspect(client));
        }
        context.pending = Some(operation);
        context.error.clear();
    }
}

fn page_ready(
    trigger: On<UiPageReady>,
    pages: Query<(&PageMetadata, Has<Context>)>,
    endpoints: Query<(Entity, &Endpoint)>,
    definitions: Query<(&Name, &vmux_flag::Definition, &ChildOf)>,
    providers: Query<&Name, With<vmux_flag::Provider>>,
    sources: Query<&FeatureManifest>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok((metadata, has_context)) = pages.get(page) else {
        return;
    };
    if !metadata.url.starts_with(FeaturePagePlugin::url()) || has_context {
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
        let mut defaults = BTreeMap::new();
        for (name, definition, owner) in &definitions {
            if providers
                .get(owner.parent())
                .is_ok_and(|name| name.as_str() == endpoint.environment)
                && let Ok(source) = sources.get(definition.source)
                && let Some(declaration) = source.flags.get(definition.index)
            {
                defaults.insert(
                    name.as_str().to_string(),
                    Configuration::constant(declaration.default.clone()),
                );
            }
        }
        for (name, value) in defaults {
            commands.spawn((
                Name::new(name),
                ChildOf(page),
                FlagEntry {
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
    mut selections: Query<&mut Selection>,
    endpoints: Query<(Entity, &Endpoint)>,
    flags: Query<(&ChildOf, &FlagEntry)>,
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
    if Some(entity) != context.endpoint || *context != *endpoint {
        if attempts.contains(page) {
            context.error = "features-publication-pending".into();
            return;
        }
        if flags
            .iter()
            .any(|(owner, flag)| owner.parent() == page && FlagStatus::from(flag).unsaved)
        {
            context.error = "features-unsaved".into();
            return;
        }
        context.generation = context.generation.wrapping_add(1);
        context.endpoint = Some(entity);
        context.loaded = false;
        context.capabilities = Capabilities::default();
        if let Ok(mut selection) = selections.get_mut(page) {
            selection.configuration_input = None;
            selection.override_inputs.clear();
        }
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
        if selection.key != request.key {
            selection.configuration_input = None;
            selection.override_inputs.clear();
        }
        selection.key = request.key.clone();
    }
}

fn audit(
    trigger: On<UiEvent<FlagAuditRequest>>,
    mut contexts: Query<&mut Context>,
    endpoints: Query<(&Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok(mut context) = contexts.get_mut(page) else {
        return;
    };
    let Some(provider) = context.endpoint else {
        return;
    };
    let Ok((endpoint, source)) = endpoints.get(provider) else {
        return;
    };
    let before = trigger.event().payload.before;
    if !context.loaded
        || !context.capabilities.audit
        || context.pending.is_some()
        || context.audit_before != Some(before)
        || !EndpointSummary::from(endpoint).typed
        || *context != *endpoint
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
    let request = ListAudit {
        before: Some(before),
        limit: 128,
    };
    let operation = commands
        .spawn((
            OperationBundle::named("feature.inspect"),
            ChildOf(page),
            Pending {
                endpoint: provider,
                generation: context.generation,
                configuration: context.configuration,
                preserve: true,
                read_only: true,
            },
            request,
            client::Audit(http),
        ))
        .id();
    context.pending = Some(operation);
    context.error.clear();
}
