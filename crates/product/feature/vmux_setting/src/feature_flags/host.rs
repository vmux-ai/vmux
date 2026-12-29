use std::collections::BTreeMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{OperationBundle, Revision, UiIpcEventPlugin, UiStatePlugin};
use vmux_job::JobSet;

use super::administration::{AuditPage, Capabilities, Publication, Publish, Rollback, Snapshot};
use super::state::*;
use client::{Endpoint, EndpointSummary};
use vmux_feature::manifest::FeatureManifest;
use vmux_flag::Now;
use vmux_flag::flag::Configuration;
use vmux_flag::http::{AdminEndpointSchema, Credential, CredentialSource};
use vmux_flag::inspection::InspectionSet;

pub(crate) mod client;
mod drafts;
mod history;
mod navigation;
mod overrides;
mod projection;
mod receipts;
#[cfg(test)]
mod tests;

pub(crate) struct FeatureHostPlugin;

impl Plugin for FeatureHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            overrides::OverridesPlugin,
            client::ClientPlugin,
            UiStatePlugin::<FeaturesUiState>::default(),
            UiIpcEventPlugin::<(
                FeaturesOpenRequest,
                FeaturesFilterRequest,
                FeatureSelectRequest,
                DraftEditRequest,
                DraftSaveRequest,
            )>::default(),
            UiIpcEventPlugin::<(
                DraftReviewRequest,
                DraftPublishRequest,
                DraftDiscardRequest,
                FlagRollbackRequest,
                FlagAuditRequest,
            )>::default(),
        ))
        .add_plugins(UiIpcEventPlugin::<(
            DraftConfigurationEditRequest,
            DraftConfigurationInputRequest,
        )>::default())
        .add_message::<Received>()
        .add_message::<ReadRequested>()
        .add_message::<AuditReceived>()
        .configure_sets(
            Update,
            (HostPhase::Receive, HostPhase::Adopt)
                .chain()
                .after(JobSet::Apply)
                .after(InspectionSet),
        )
        .add_plugins((
            navigation::NavigationPlugin,
            drafts::DraftsPlugin,
            history::HistoryPlugin,
            receipts::ReceiptsPlugin,
            projection::ProjectionPlugin,
        ))
        .add_systems(
            Update,
            bind_access
                .after(vmux_flag::Set::Clock)
                .before(JobSet::Apply),
        );
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<vmux_flag::RuntimePlugin>(),
            "FeatureHostPlugin requires vmux_flag::RuntimePlugin"
        );
    }
}

#[vmux_ecs::system_set]
enum HostPhase {
    Receive,
    Adopt,
}

#[derive(Component, Default)]
struct Context {
    endpoint: Option<Entity>,
    generation: u64,
    configuration: [u8; 32],
    environment: String,
    revision: u64,
    loaded: bool,
    capabilities: Capabilities,
    pending: Option<Entity>,
    error: String,
    audit_before: Option<u64>,
}

impl PartialEq<Endpoint> for Context {
    fn eq(&self, endpoint: &Endpoint) -> bool {
        self.configuration == EndpointSummary::from(endpoint).fingerprint
    }
}

#[derive(Component, Default)]
struct Selection {
    query: String,
    key: String,
    tab: String,
    configuration_input: Option<String>,
    override_inputs: BTreeMap<String, String>,
}

#[derive(Component)]
struct FlagEntry {
    published: Option<Configuration>,
    desired: Configuration,
    saved: Configuration,
    persisted: bool,
    staged: bool,
}

#[derive(Clone, Copy)]
struct FlagStatus {
    unsaved: bool,
}

impl From<&FlagEntry> for FlagStatus {
    fn from(flag: &FlagEntry) -> Self {
        Self {
            unsaved: flag.desired != flag.saved || (!flag.persisted && flag.staged),
        }
    }
}

#[derive(Component)]
struct Draft {
    base: u64,
    reviewed: Option<u64>,
}

impl Draft {
    fn local(page: Entity, base: u64) -> impl Bundle {
        (
            Name::new(uuid::Uuid::new_v4().to_string()),
            Revision(0),
            ChildOf(page),
            Self {
                base,
                reviewed: None,
            },
        )
    }
}

#[derive(Component)]
struct RollbackAttempt {
    endpoint: Entity,
    configuration: [u8; 32],
    request: Rollback,
}

#[derive(Component)]
struct History(Publication);

#[derive(Component)]
struct Pending {
    endpoint: Entity,
    generation: u64,
    configuration: [u8; 32],
    preserve: bool,
    read_only: bool,
}

impl Pending {
    fn read(page: Entity, endpoint: Entity, context: &Context) -> impl Bundle {
        (
            OperationBundle::named("feature.inspect"),
            ChildOf(page),
            Self {
                endpoint,
                generation: context.generation,
                configuration: context.configuration,
                preserve: true,
                read_only: true,
            },
        )
    }

    fn write(page: Entity, endpoint: Entity, context: &Context) -> impl Bundle {
        (
            OperationBundle::named("feature.admin"),
            ChildOf(page),
            Self {
                endpoint,
                generation: context.generation,
                configuration: context.configuration,
                preserve: false,
                read_only: false,
            },
        )
    }
}

#[derive(Message)]
struct ReadRequested {
    page: Entity,
    endpoint: Entity,
    generation: u64,
}

#[derive(Component)]
struct PublicationAttempt(Publish);

#[derive(Message)]
struct Received {
    page: Entity,
    endpoint: Entity,
    generation: u64,
    configuration: [u8; 32],
    preserve: bool,
    snapshot: Snapshot,
}

#[derive(Message)]
struct AuditReceived {
    page: Entity,
    endpoint: Entity,
    generation: u64,
    configuration: [u8; 32],
    before: u64,
    snapshot: AuditPage,
}

#[derive(SystemParam)]
struct Declarations<'w, 's> {
    endpoints: Query<'w, 's, &'static Endpoint>,
    definitions: Query<
        'w,
        's,
        (
            &'static Name,
            &'static vmux_flag::Definition,
            &'static ChildOf,
        ),
    >,
    providers: Query<'w, 's, &'static Name, With<vmux_flag::Provider>>,
    sources: Query<'w, 's, &'static FeatureManifest>,
}

impl Declarations<'_, '_> {
    fn apply_snapshot_metadata(
        &self,
        context: &mut Context,
        snapshot: &Snapshot,
        endpoint: Entity,
    ) {
        context.revision = snapshot.revision;
        context.loaded = true;
        context.capabilities = snapshot.capabilities.clone();
        context.error.clear();
        context.audit_before = None;
        if snapshot.capabilities.audit
            && snapshot.history.len() == 128
            && self
                .endpoints
                .get(endpoint)
                .is_ok_and(|endpoint| EndpointSummary::from(endpoint).typed)
            && let Some(first) = snapshot.history.first()
            && first.revision > 1
        {
            context.audit_before = Some(first.revision);
        }
    }

    fn publication_settled(&self, attempt: &PublicationAttempt, snapshot: &Snapshot) -> bool {
        snapshot
            .history
            .iter()
            .any(|publication| publication.operation_id == attempt.0.operation_id)
            || snapshot.revision != attempt.0.base_revision
            || snapshot.draft.as_ref().is_none_or(|draft| {
                draft.id != attempt.0.draft_id
                    || draft.revision != attempt.0.expected_revision
                    || draft.base_revision != attempt.0.base_revision
            })
    }

    fn defaults(&self, environment: &str) -> BTreeMap<String, Configuration> {
        let mut values = BTreeMap::new();
        for (name, definition, owner) in &self.definitions {
            if self
                .providers
                .get(owner.parent())
                .is_ok_and(|name| name.as_str() == environment)
            {
                let Ok(source) = self.sources.get(definition.source) else {
                    continue;
                };
                let Some(declaration) = source.flags.get(definition.index) else {
                    continue;
                };
                values.insert(
                    name.as_str().to_string(),
                    Configuration::constant(declaration.default.clone()),
                );
            }
        }
        values
    }
}

fn bind_access(
    endpoints: Query<(Entity, &Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (provider, endpoint, source) in &endpoints {
        let mut current = None;
        if let Some(source) = source
            && let Ok((credential, revision)) = credentials.get(source.0)
            && credential.as_ref().environment == endpoint.environment
            && credential.as_ref().expires_at > now
        {
            current = Some((source.0, revision.0));
        }
        if endpoint.source == current {
            continue;
        }
        let mut next = if current.is_some() {
            let Ok(upgraded) = Endpoint::try_from(AdminEndpointSchema(endpoint.clone(), 2)) else {
                continue;
            };
            upgraded
        } else {
            endpoint.clone()
        };
        next.source = current;
        commands.entity(provider).insert(next);
    }
}
