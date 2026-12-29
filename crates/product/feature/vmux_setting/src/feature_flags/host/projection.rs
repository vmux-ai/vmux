use std::collections::BTreeMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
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
use vmux_flag::inspection::InspectionCache;

pub(super) struct ProjectionPlugin;

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (adopt, adopt_audit, emit).chain().in_set(HostPhase::Adopt),
        );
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
    flags: Query<(&Name, &ChildOf, &FlagEntry)>,
    drafts: Query<(&Name, &Revision, &ChildOf, &Draft)>,
    history: Query<(&ChildOf, &History)>,
    declarations: Declarations,
    inspection: Res<InspectionCache>,
    mut writer: UiStateWriter<FeaturesUiState>,
    access: Access,
) {
    for (page, context, selection, outcome) in &contexts {
        let environment = context.environment.clone();
        let endpoint = context
            .endpoint
            .and_then(|e| declarations.endpoints.get(e).ok());
        let valid = endpoint.is_some_and(|e| {
            context == e && context.endpoint.is_some_and(|p| access.current(p, e))
        });
        let caps = &context.capabilities;
        let can_rollback = valid
            && endpoint.is_some_and(|e| {
                if EndpointSummary::from(e).typed {
                    caps.publish
                } else {
                    caps.edit
                }
            });
        let defaults = declarations.defaults(&environment);
        let inspection_rows = inspection
            .rows_by_environment
            .get(&environment)
            .unwrap_or(&inspection.declarations)
            .iter()
            .cloned()
            .map(|entry| {
                let mut row = InspectionRow::from(entry);
                if row.key == selection.key {
                    row.override_input = selection.override_inputs.get(&row.scope).cloned();
                }
                row
            })
            .collect();
        let mut state = FeaturesUiState {
            assignments: inspection
                .assignments_by_environment
                .get(&environment)
                .map(|rows| rows.iter().cloned().map(AssignmentRow::from).collect())
                .unwrap_or_default(),
            inspection: inspection_rows,
            can_override: inspection.can_override,
            override_error: outcome.map_or(String::new(), |o| o.0.clone()),
            environment: environment.clone(),
            environments: declarations
                .endpoints
                .iter()
                .map(|e| e.environment.clone())
                .collect(),
            loaded: context.loaded,
            busy: context.pending.is_some(),
            can_edit: valid && caps.edit,
            can_review: valid && caps.review,
            can_publish: valid && caps.publish,
            can_audit: valid && caps.audit,
            audit_before: valid.then_some(context.audit_before).flatten(),
            can_rollback,
            revision: context.revision,
            query: selection.query.clone(),
            selected: selection.key.clone(),
            tab: selection.tab.clone(),
            error: context.error.clone(),
            ..Default::default()
        };
        for (name, owner, flag) in &flags {
            if owner.parent() != page {
                continue;
            }
            state.unsaved |= FlagStatus::from(flag).unsaved;
            let input = (name.as_str() == selection.key)
                .then(|| selection.configuration_input.clone())
                .flatten();
            state
                .flags
                .push(FlagRowBuilder(name, flag, defaults.get(name.as_str()), input).build());
        }
        state.flags.sort_by(|left, right| left.key.cmp(&right.key));
        if let Some((name, rev, _, draft)) = drafts.iter().find(|(_, _, o, _)| o.parent() == page) {
            state.draft_id = name.as_str().into();
            state.draft_revision = rev.0;
            state.base_revision = draft.base;
            state.reviewed =
                draft.reviewed == Some(rev.0) && !state.unsaved && context.revision == draft.base;
        }
        let mut entries: Vec<_> = history
            .iter()
            .filter_map(|(owner, entry)| (owner.parent() == page).then_some(entry))
            .collect();
        entries.sort_by_key(|entry| entry.0.revision);
        let mut prior: BTreeMap<String, Configuration> = BTreeMap::new();
        for entry in entries {
            state.history.push(HistoryRow::from((&prior, entry)));
            prior = entry.0.flags.clone();
        }
        writer.push_if_changed(page, state);
    }
}

impl From<(&BTreeMap<String, Configuration>, &History)> for HistoryRow {
    fn from((prior, entry): (&BTreeMap<String, Configuration>, &History)) -> Self {
        let changes = entry
            .0
            .flags
            .iter()
            .filter(|(k, v)| prior.get(*k) != Some(*v))
            .map(|(k, v)| ChangeRow {
                key: k.clone(),
                before: prior.get(k).map(ToString::to_string),
                after: v.to_string(),
            })
            .collect();
        Self {
            revision: entry.0.revision,
            actor: entry.0.actor.clone(),
            created_at: entry.0.created_at,
            changes,
        }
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
