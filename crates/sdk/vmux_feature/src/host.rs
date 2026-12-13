use std::collections::BTreeMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{OperationBundle, Revision, UiIpcEventPlugin, UiStatePlugin};
use vmux_job::{JobOwner, JobPlugin, JobResult, JobSet};

use crate::administration::{Capabilities, Publication, Snapshot};
use crate::driver::native::{self, Endpoint};
use crate::flag::Configuration;
use crate::state::*;

mod drafts;
mod history;
mod navigation;
mod projection;
mod receipts;
#[cfg(test)]
mod tests;

pub(crate) struct FeatureHostPlugin;

impl Plugin for FeatureHostPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<crate::FeaturePlugin>() {
            app.add_plugins(crate::FeaturePlugin);
        }
        app.add_plugins((
            crate::inspection::InspectionPlugin,
            crate::access::AdministrationAccessPlugin,
            JobPlugin::<native::Inspect>::default(),
            JobPlugin::<native::Load>::default(),
            JobPlugin::<native::Save>::default(),
            JobPlugin::<native::Review>::default(),
            JobPlugin::<native::Publish>::default(),
            JobPlugin::<native::Discard>::default(),
            JobPlugin::<native::Audit>::default(),
            JobPlugin::<native::Rollback>::default(),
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
        .add_plugins(UiIpcEventPlugin::<(DraftConfigurationEditRequest,)>::default())
        .add_message::<Received>()
        .add_message::<ReadRequested>()
        .add_message::<AuditReceived>()
        .configure_sets(
            Update,
            (HostPhase::Receive, HostPhase::Adopt)
                .chain()
                .after(JobSet::Apply),
        )
        .add_plugins((
            navigation::NavigationPlugin,
            drafts::DraftsPlugin,
            history::HistoryPlugin,
            receipts::ReceiptsPlugin,
            projection::ProjectionPlugin,
        ));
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

struct ContextOps<'a>(&'a Context);

impl ContextOps<'_> {
    fn matches(&self, endpoint: &Endpoint) -> bool {
        self.0.configuration == native::EndpointOps(endpoint).fingerprint()
    }

    fn can_rollback(&self, endpoint: &Endpoint) -> bool {
        if native::EndpointOps(endpoint).typed() {
            self.0.capabilities.publish
        } else {
            self.0.capabilities.edit
        }
    }
}

struct ContextMut<'a>(&'a mut Context);

impl ContextMut<'_> {
    fn read_snapshot_metadata(&mut self, snapshot: &Snapshot, endpoint: Option<&Endpoint>) {
        self.0.revision = snapshot.revision;
        self.0.loaded = true;
        self.0.capabilities = snapshot.capabilities.clone();
        self.0.error.clear();
        self.0.audit_before = None;
        if snapshot.capabilities.audit
            && snapshot.history.len() == 128
            && endpoint.is_some_and(|endpoint| native::EndpointOps(endpoint).typed())
            && let Some(first) = snapshot.history.first()
            && first.revision > 1
        {
            self.0.audit_before = Some(first.revision);
        }
    }
}

#[derive(Component, Default)]
struct Selection {
    query: String,
    key: String,
    tab: String,
}

#[derive(Component)]
struct Flag {
    published: Option<Configuration>,
    desired: Configuration,
    saved: Configuration,
    persisted: bool,
    staged: bool,
}

struct FlagOps<'a>(&'a Flag);

impl FlagOps<'_> {
    fn unsaved(&self) -> bool {
        self.0.desired != self.0.saved || (!self.0.persisted && self.0.staged)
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
    request: crate::administration::Rollback,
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

    fn write(page: Entity, context: &Context) -> impl Bundle {
        (
            OperationBundle::named("feature.admin"),
            ChildOf(page),
            Self {
                endpoint: context.endpoint.unwrap(),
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
struct PublicationAttempt(crate::administration::Publish);

struct PublicationAttemptOps<'a>(&'a PublicationAttempt);

impl PublicationAttemptOps<'_> {
    fn settled_by(&self, snapshot: &Snapshot) -> bool {
        snapshot
            .history
            .iter()
            .any(|publication| publication.operation_id == self.0.0.operation_id)
            || snapshot.revision != self.0.0.base_revision
            || snapshot.draft.as_ref().is_none_or(|draft| {
                draft.id != self.0.0.draft_id
                    || draft.revision != self.0.0.expected_revision
                    || draft.base_revision != self.0.0.base_revision
            })
    }
}

#[derive(SystemParam)]
struct Requested<'w, 's> {
    requests: RequestData<'w, 's>,
}

type RequestData<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static crate::administration::Save>,
        Option<&'static crate::administration::Review>,
        Option<&'static crate::administration::Publish>,
        Option<&'static crate::administration::Discard>,
        Option<&'static crate::administration::Rollback>,
    ),
>;

type Completions<'w, 's, J> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Pending,
        &'static JobOwner<J>,
        &'static mut JobResult<J>,
    ),
>;

type OwnedPageValues<'w, 's> =
    Query<'w, 's, (Entity, &'static ChildOf), Or<(With<Flag>, With<Draft>, With<History>)>>;

impl Requested<'_, '_> {
    fn matches(&self, operation: Entity, snapshot: &Snapshot) -> bool {
        let Ok((save, review, publish, discard, rollback)) = self.requests.get(operation) else {
            return false;
        };
        if let Some(request) = save {
            return snapshot.revision == request.base_revision
                && snapshot.draft.as_ref().is_some_and(|draft| {
                    draft.id == request.draft_id
                        && draft.base_revision == request.base_revision
                        && draft.revision == request.expected_revision.saturating_add(1)
                        && request
                            .changes
                            .iter()
                            .all(|(key, value)| draft.flags.get(key) == Some(value))
                });
        }
        if let Some(request) = review {
            return snapshot.revision == request.base_revision
                && snapshot.draft.as_ref().is_some_and(|draft| {
                    draft.id == request.draft_id
                        && draft.base_revision == request.base_revision
                        && draft.revision == request.expected_revision
                        && draft.reviewed_revision == Some(request.expected_revision)
                });
        }
        if let Some(request) = publish {
            return snapshot.history.iter().any(|publication| {
                publication.operation_id == request.operation_id
                    && publication.draft_id == request.draft_id
                    && publication.draft_revision == request.expected_revision
                    && publication.revision == request.base_revision.saturating_add(1)
            });
        }
        if discard.is_some() {
            return snapshot.draft.is_none();
        }
        if let Some(request) = rollback {
            return snapshot.revision == request.base_revision.saturating_add(1)
                && snapshot.history.iter().any(|entry| {
                    entry.operation_id == request.operation_id
                        && entry.revision == snapshot.revision
                });
        }
        false
    }
}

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
    snapshot: crate::administration::AuditPage,
}

#[derive(SystemParam)]
struct Declarations<'w, 's> {
    endpoints: Query<'w, 's, &'static Endpoint>,
    definitions: Query<'w, 's, (&'static Name, &'static crate::Definition, &'static ChildOf)>,
    providers: Query<'w, 's, &'static Name, With<crate::Provider>>,
    sources: Query<'w, 's, &'static crate::manifest::FeatureManifest>,
}

impl Declarations<'_, '_> {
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
