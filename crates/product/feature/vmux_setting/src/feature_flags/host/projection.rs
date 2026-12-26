use std::collections::BTreeMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Revision, UiStateWriter};

use super::client::{Endpoint, EndpointSummary};
use super::{
    AuditReceived, Context, Declarations, Draft, FlagEntry, FlagStatus, History, HostPhase,
    PublicationAttempt, Received, Selection,
};
use crate::feature_flags::access::Access;
use crate::feature_flags::state::{
    AssignmentRow, ChangeRow, FeaturesUiState, FlagRow, HistoryRow, InspectionRow,
};
use vmux_flag::flag::Configuration;
use vmux_flag::inspection::FlagInspection;

pub(super) struct ProjectionPlugin;

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (adopt, adopt_audit, emit).chain().in_set(HostPhase::Adopt),
        );
    }
}

#[derive(SystemParam)]
struct PageValues<'w, 's> {
    flags: Query<'w, 's, (&'static Name, &'static ChildOf, &'static FlagEntry)>,
    drafts: Query<
        'w,
        's,
        (
            &'static Name,
            &'static Revision,
            &'static ChildOf,
            &'static Draft,
        ),
    >,
    history: Query<'w, 's, (&'static ChildOf, &'static History)>,
}

impl PageValues<'_, '_> {
    fn history_rows(&self, page: Entity) -> Vec<HistoryRow> {
        let mut entries: Vec<_> = self
            .history
            .iter()
            .filter(|(owner, _)| owner.parent() == page)
            .map(|(_, history)| &history.0)
            .collect();
        entries.sort_by_key(|entry| entry.revision);
        let mut prior: BTreeMap<String, Configuration> = BTreeMap::new();
        let mut rows = Vec::with_capacity(entries.len());
        for entry in entries {
            let mut changes = Vec::new();
            for (key, value) in &entry.flags {
                let before = prior.get(key);
                if before != Some(value) {
                    changes.push(ChangeRow {
                        key: key.clone(),
                        before: before.map(ToString::to_string),
                        after: value.to_string(),
                    });
                }
            }
            rows.push(HistoryRow {
                revision: entry.revision,
                actor: entry.actor.clone(),
                created_at: entry.created_at,
                changes,
            });
            prior = entry.flags.clone();
        }
        rows
    }
}

fn adopt_audit(
    mut received: MessageReader<AuditReceived>,
    mut contexts: Query<&mut Context>,
    endpoints: Query<&Endpoint>,
    history: Query<(&ChildOf, &History)>,
    access: Access,
    mut commands: Commands,
) {
    for receipt in received.read() {
        let Ok(mut context) = contexts.get_mut(receipt.page) else {
            continue;
        };
        if context.endpoint != Some(receipt.endpoint)
            || context.generation != receipt.generation
            || !context.capabilities.audit
            || context.audit_before != Some(receipt.before)
            || receipt.snapshot.environment != context.environment
            || !endpoints.get(receipt.endpoint).is_ok_and(|endpoint| {
                EndpointSummary::from(endpoint).fingerprint == receipt.configuration
                    && access.current(receipt.endpoint, endpoint)
            })
        {
            continue;
        }
        let conflict = receipt.snapshot.publications.iter().any(|entry| {
            history.iter().any(|(parent, existing)| {
                parent.parent() == receipt.page
                    && existing.0.revision == entry.revision
                    && existing.0 != *entry
            })
        });
        if conflict {
            context.error = "features-invalid-snapshot".into();
            continue;
        }
        for publication in &receipt.snapshot.publications {
            if history.iter().any(|(parent, existing)| {
                parent.parent() == receipt.page && existing.0.revision == publication.revision
            }) {
                continue;
            }
            commands.spawn((
                Name::new(publication.operation_id.clone()),
                ChildOf(receipt.page),
                History(publication.clone()),
            ));
        }
        context.audit_before = receipt.snapshot.next;
        context.error.clear();
    }
}

fn adopt(
    mut received: MessageReader<Received>,
    mut contexts: Query<(&mut Context, Option<&PublicationAttempt>)>,
    owned: Query<(Entity, &ChildOf), Or<(With<FlagEntry>, With<Draft>, With<History>)>>,
    flags: Query<(&Name, &ChildOf, &FlagEntry)>,
    declarations: Declarations,
    mut commands: Commands,
    access: Access,
) {
    for received in received.read() {
        let Ok((mut context, attempt)) = contexts.get_mut(received.page) else {
            continue;
        };
        if context.endpoint != Some(received.endpoint) || context.generation != received.generation
        {
            continue;
        }
        if !declarations
            .endpoints
            .get(received.endpoint)
            .is_ok_and(|endpoint| {
                EndpointSummary::from(endpoint).fingerprint == received.configuration
                    && access.current(received.endpoint, endpoint)
            })
        {
            continue;
        }
        let snapshot = &received.snapshot;
        let mut local = BTreeMap::new();
        if received.preserve && context.loaded {
            for (name, owner, flag) in &flags {
                if owner.parent() == received.page && FlagStatus::from(flag).unsaved {
                    local.insert(name.as_str().to_string(), flag.desired.clone());
                }
            }
        }
        for (entity, owner) in &owned {
            if owner.parent() == received.page {
                commands.entity(entity).despawn();
            }
        }
        declarations.apply_snapshot_metadata(&mut context, snapshot, received.endpoint);
        let mut values = snapshot.flags.clone();
        if let Some(draft) = &snapshot.draft {
            values.extend(draft.flags.clone());
        }
        for (name, value) in declarations.defaults(&snapshot.environment) {
            values.entry(name).or_insert(value);
        }
        for (key, saved) in values {
            let desired = local.get(&key).cloned().unwrap_or_else(|| saved.clone());
            let published = snapshot.flags.get(&key).cloned();
            let persisted = published.is_some()
                || snapshot
                    .draft
                    .as_ref()
                    .is_some_and(|draft| draft.flags.contains_key(&key));
            let staged = local.contains_key(&key)
                || snapshot
                    .draft
                    .as_ref()
                    .is_some_and(|draft| draft.flags.get(&key) != published.as_ref());
            commands.spawn((
                Name::new(key),
                ChildOf(received.page),
                FlagEntry {
                    published,
                    saved,
                    desired,
                    persisted,
                    staged,
                },
            ));
        }
        if let Some(draft) = &snapshot.draft {
            commands.spawn((
                Name::new(draft.id.clone()),
                Revision(draft.revision),
                ChildOf(received.page),
                Draft {
                    base: draft.base_revision,
                    reviewed: draft.reviewed_revision,
                },
            ));
        } else if !local.is_empty() {
            commands.spawn(Draft::local(received.page, snapshot.revision));
        }
        for publication in &snapshot.history {
            commands.spawn((
                Name::new(publication.operation_id.clone()),
                ChildOf(received.page),
                History(publication.clone()),
            ));
        }
        if let Some(attempt) = attempt
            && declarations.publication_settled(attempt, snapshot)
        {
            commands
                .entity(received.page)
                .remove::<PublicationAttempt>();
        }
    }
}

fn emit(
    contexts: Query<(
        Entity,
        &Context,
        &Selection,
        Option<&super::overrides::OverrideOutcome>,
    )>,
    values: PageValues,
    declarations: Declarations,
    inspection: FlagInspection,
    mut writer: UiStateWriter<FeaturesUiState>,
    access: Access,
) {
    for (page, context, selection, outcome) in &contexts {
        let environment = context.environment.clone();
        let valid = context
            .endpoint
            .and_then(|entity| declarations.endpoints.get(entity).ok())
            .is_some_and(|endpoint| {
                context == endpoint
                    && context
                        .endpoint
                        .is_some_and(|provider| access.current(provider, endpoint))
            });
        let defaults = declarations.defaults(&environment);
        let mut state = FeaturesUiState {
            assignments: inspection
                .generations(&environment)
                .into_iter()
                .map(AssignmentRow::from)
                .collect(),
            inspection: inspection
                .rows(&environment)
                .into_iter()
                .map(|entry| {
                    let mut row = InspectionRow::from(entry);
                    if row.key == selection.key {
                        row.override_input = selection.override_inputs.get(&row.scope).cloned();
                    }
                    row
                })
                .collect(),
            can_override: inspection.allows_overrides(),
            override_error: outcome.map_or(String::new(), |outcome| outcome.0.clone()),
            environment: environment.clone(),
            environments: declarations
                .endpoints
                .iter()
                .map(|endpoint| endpoint.environment.clone())
                .collect(),
            loaded: context.loaded,
            busy: context.pending.is_some(),
            can_edit: valid && context.capabilities.edit,
            can_review: valid && context.capabilities.review,
            can_publish: valid && context.capabilities.publish,
            can_audit: valid && context.capabilities.audit,
            audit_before: if valid { context.audit_before } else { None },
            can_rollback: valid
                && context
                    .endpoint
                    .and_then(|provider| declarations.endpoints.get(provider).ok())
                    .is_some_and(|endpoint| {
                        if EndpointSummary::from(endpoint).typed {
                            context.capabilities.publish
                        } else {
                            context.capabilities.edit
                        }
                    }),
            revision: context.revision,
            query: selection.query.clone(),
            selected: selection.key.clone(),
            tab: selection.tab.clone(),
            error: context.error.clone(),
            ..Default::default()
        };
        for (name, owner, flag) in &values.flags {
            if owner.parent() != page {
                continue;
            }
            let default = defaults.get(name.as_str());
            state.unsaved |= FlagStatus::from(flag).unsaved;
            let configuration_input = if name.as_str() == selection.key {
                selection.configuration_input.clone()
            } else {
                None
            };
            state
                .flags
                .push(FlagRowBuilder(name, flag, default, configuration_input).build());
        }
        state.flags.sort_by(|left, right| left.key.cmp(&right.key));
        if let Some((name, revision, _, draft)) = values
            .drafts
            .iter()
            .find(|(_, _, owner, _)| owner.parent() == page)
        {
            state.draft_id = name.as_str().into();
            state.draft_revision = revision.0;
            state.base_revision = draft.base;
            state.reviewed = draft.reviewed == Some(revision.0)
                && !state.unsaved
                && context.revision == draft.base;
        }
        state.history = values.history_rows(page);
        writer.push_if_changed(page, state);
    }
}

struct FlagRowBuilder<'a>(
    &'a Name,
    &'a FlagEntry,
    Option<&'a Configuration>,
    Option<String>,
);

impl FlagRowBuilder<'_> {
    fn build(self) -> FlagRow {
        let Self(name, flag, default, configuration_input) = self;
        FlagRow {
            key: name.as_str().into(),
            published: flag
                .published
                .as_ref()
                .and_then(|configuration| configuration.value.as_boolean()),
            proposed: flag.desired.value.as_boolean().unwrap_or(false),
            default: default.and_then(|configuration| configuration.value.as_boolean()),
            configuration: flag.desired.to_string(),
            configuration_input,
            published_configuration: flag.published.as_ref().map(ToString::to_string),
            value_type: format!("{:?}", flag.desired.value.value_type()),
            default_value: default.map_or(String::new(), |configuration| {
                configuration.value.to_string()
            }),
            source: if flag.published.is_some() {
                "published"
            } else {
                "default"
            }
            .into(),
            changed: flag.staged && Some(&flag.desired) != flag.published.as_ref(),
        }
    }
}
