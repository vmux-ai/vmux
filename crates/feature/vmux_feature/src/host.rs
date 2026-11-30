use std::collections::BTreeMap;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_app::{App, Plugin, Update};
use bevy_cef::prelude::UiEventPlugin;
use vmux_ecs::{Operation, Revision, UiStatePlugin};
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
            UiEventPlugin::<(
                FeaturesOpenRequest,
                FeaturesFilterRequest,
                FeatureSelectRequest,
                DraftEditRequest,
                DraftSaveRequest,
            )>::default(),
            UiEventPlugin::<(
                DraftReviewRequest,
                DraftPublishRequest,
                DraftDiscardRequest,
                FlagRollbackRequest,
                FlagAuditRequest,
            )>::default(),
        ))
        .add_plugins(UiEventPlugin::<(DraftConfigurationEditRequest,)>::default())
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

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

impl Context {
    fn matches(&self, endpoint: &Endpoint) -> bool {
        self.configuration == endpoint.fingerprint()
    }

    fn can_rollback(&self, endpoint: &Endpoint) -> bool {
        if endpoint.typed() {
            self.capabilities.publish
        } else {
            self.capabilities.edit
        }
    }

    fn read_snapshot_metadata(&mut self, snapshot: &Snapshot, endpoint: Option<&Endpoint>) {
        self.revision = snapshot.revision;
        self.loaded = true;
        self.capabilities = snapshot.capabilities.clone();
        self.error.clear();
        self.audit_before = None;
        if snapshot.capabilities.audit
            && snapshot.history.len() == 128
            && endpoint.is_some_and(Endpoint::typed)
            && let Some(first) = snapshot.history.first()
            && first.revision > 1
        {
            self.audit_before = Some(first.revision);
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

impl Flag {
    fn unsaved(&self) -> bool {
        self.desired != self.saved || (!self.persisted && self.staged)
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

impl crate::administration::Save {
    fn matches(&self, snapshot: &Snapshot) -> bool {
        snapshot.revision == self.base_revision
            && snapshot.draft.as_ref().is_some_and(|draft| {
                draft.id == self.draft_id
                    && draft.base_revision == self.base_revision
                    && draft.revision == self.expected_revision.saturating_add(1)
                    && self
                        .changes
                        .iter()
                        .all(|(key, value)| draft.flags.get(key) == Some(value))
            })
    }
}

impl crate::administration::Review {
    fn matches(&self, snapshot: &Snapshot) -> bool {
        snapshot.revision == self.base_revision
            && snapshot.draft.as_ref().is_some_and(|draft| {
                draft.id == self.draft_id
                    && draft.base_revision == self.base_revision
                    && draft.revision == self.expected_revision
                    && draft.reviewed_revision == Some(self.expected_revision)
            })
    }
}

impl crate::administration::Publish {
    fn matches(&self, snapshot: &Snapshot) -> bool {
        snapshot.history.iter().any(|publication| {
            publication.operation_id == self.operation_id
                && publication.draft_id == self.draft_id
                && publication.draft_revision == self.expected_revision
                && publication.revision == self.base_revision.saturating_add(1)
        })
    }
}

impl crate::administration::Discard {
    fn matches(&self, snapshot: &Snapshot) -> bool {
        snapshot.draft.is_none()
    }
}

impl crate::administration::Rollback {
    fn matches(&self, snapshot: &Snapshot) -> bool {
        snapshot.revision == self.base_revision.saturating_add(1)
            && snapshot.history.iter().any(|entry| {
                entry.operation_id == self.operation_id && entry.revision == snapshot.revision
            })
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
            Operation::bundle("feature.inspect").unwrap(),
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
            Operation::bundle("feature.admin").unwrap(),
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

impl PublicationAttempt {
    fn settled_by(&self, snapshot: &Snapshot) -> bool {
        snapshot
            .history
            .iter()
            .any(|publication| publication.operation_id == self.0.operation_id)
            || snapshot.revision != self.0.base_revision
            || snapshot.draft.as_ref().is_none_or(|draft| {
                draft.id != self.0.draft_id
                    || draft.revision != self.0.expected_revision
                    || draft.base_revision != self.0.base_revision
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
            return request.matches(snapshot);
        }
        if let Some(request) = review {
            return request.matches(snapshot);
        }
        if let Some(request) = publish {
            return request.matches(snapshot);
        }
        if let Some(request) = discard {
            return request.matches(snapshot);
        }
        if let Some(request) = rollback {
            return request.matches(snapshot);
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
