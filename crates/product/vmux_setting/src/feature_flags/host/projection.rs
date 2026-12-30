use std::collections::BTreeMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_ecs::{Revision, UiStateWriter};
use vmux_flag::Now;
use vmux_flag::flag::{Configuration, ValueType};
use vmux_flag::http::{Credential, CredentialSource};
use vmux_flag::inspection::{InspectionCache, InspectionEntry};
use vmux_manifest::manifest::FeatureManifest;

use super::client::{Endpoint, EndpointSummary};
use super::overrides::OverrideOutcome;
use super::{
    AuditReceived, Context, DefaultsCache, Draft, FlagEntry, FlagStatus, History, HostPhase,
    PublicationAttempt, Received, Selection,
};
use crate::feature_flags::administration::{self, Snapshot};
use crate::feature_flags::state::{
    AssignmentRow, ChangeRow, FeaturesUiState, FlagRow, HistoryRow, InspectionRow,
};

pub(super) struct ProjectionPlugin;

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (sync_defaults, adopt, adopt_audit, emit)
                .chain()
                .in_set(HostPhase::Adopt),
        );
    }
}

#[derive(QueryData)]
struct PageChild {
    parent: &'static ChildOf,
    name: Option<&'static Name>,
    revision: Option<&'static Revision>,
    flag: Option<&'static FlagEntry>,
    draft: Option<&'static Draft>,
    history: Option<&'static History>,
}

#[derive(QueryFilter)]
struct PageChildFilter {
    _present: Or<(With<FlagEntry>, With<Draft>, With<History>)>,
}

fn sync_defaults(
    definitions: Query<(&Name, &vmux_flag::Definition, &ChildOf)>,
    providers: Query<&Name, With<vmux_flag::Provider>>,
    sources: Query<&FeatureManifest>,
    mut cache: ResMut<DefaultsCache>,
) {
    let mut by_env: BTreeMap<String, BTreeMap<String, Configuration>> = BTreeMap::new();
    for (name, definition, owner) in &definitions {
        let Ok(environment) = providers.get(owner.parent()) else {
            continue;
        };
        let Ok(source) = sources.get(definition.source) else {
            continue;
        };
        let Some(declaration) = source.flags.get(definition.index) else {
            continue;
        };
        by_env
            .entry(environment.as_str().to_string())
            .or_default()
            .insert(
                name.as_str().to_string(),
                Configuration::from(declaration.default.clone()),
            );
    }
    cache.0 = by_env;
}

fn adopt_audit(
    mut received: MessageReader<AuditReceived>,
    mut contexts: Query<&mut Context>,
    endpoints: Query<(&Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    history: Query<(&ChildOf, &History)>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for receipt in received.read() {
        let Ok(mut context) = contexts.get_mut(receipt.page) else {
            continue;
        };
        if context.endpoint != Some(receipt.endpoint)
            || context.generation != receipt.generation
            || !context.capabilities.audit
            || context.audit_before != Some(receipt.before)
            || receipt.snapshot.environment != context.environment
            || !endpoints
                .get(receipt.endpoint)
                .is_ok_and(|(endpoint, source)| {
                    let credential = source.and_then(|source| credentials.get(source.0).ok());
                    EndpointSummary::try_from((endpoint, source, credential, now))
                        .is_ok_and(|summary| summary.fingerprint == receipt.configuration)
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
    owned: Query<(Entity, &ChildOf, Option<&Name>, Option<&FlagEntry>), PageChildFilter>,
    endpoints: Query<(&Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    defaults: Res<DefaultsCache>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for received in received.read() {
        let Ok((mut context, attempt)) = contexts.get_mut(received.page) else {
            continue;
        };
        let Some(summary) = (context.endpoint == Some(received.endpoint)
            && context.generation == received.generation)
            .then(|| endpoints.get(received.endpoint).ok())
            .flatten()
            .and_then(|(ep, src)| {
                let cred = src.and_then(|s| credentials.get(s.0).ok());
                EndpointSummary::try_from((ep, src, cred, now)).ok()
            })
            .filter(|summary| summary.fingerprint == received.configuration)
        else {
            continue;
        };
        let snapshot = &received.snapshot;
        let mut local = BTreeMap::new();
        for (entity, owner, name, flag) in &owned {
            if owner.parent() != received.page {
                continue;
            }
            if received.preserve
                && context.loaded
                && let (Some(name), Some(flag)) = (name, flag)
                && FlagStatus::from(flag).unsaved
            {
                local.insert(name.as_str().to_string(), flag.desired.clone());
            }
            commands.entity(entity).despawn();
        }
        context.revision = snapshot.revision;
        context.loaded = true;
        context.capabilities = snapshot.capabilities.clone();
        context.error.clear();
        context.audit_before =
            if snapshot.capabilities.audit && snapshot.history.len() == 128 && summary.typed {
                snapshot
                    .history
                    .first()
                    .map(|p| p.revision)
                    .filter(|&r| r > 1)
            } else {
                None
            };
        let mut values = snapshot.flags.clone();
        if let Some(draft) = &snapshot.draft {
            values.extend(draft.flags.clone());
        }
        if let Some(env_defaults) = defaults.0.get(&snapshot.environment) {
            for (name, value) in env_defaults {
                values.entry(name.clone()).or_insert_with(|| value.clone());
            }
        }
        for (key, saved) in values {
            let entry = FlagEntry::from((key.as_str(), saved, local.get(&key).cloned(), snapshot));
            commands.spawn((Name::new(key), ChildOf(received.page), entry));
        }
        if let Some(draft) = &snapshot.draft {
            commands.spawn((
                Name::new(draft.id.clone()),
                Revision(draft.revision),
                ChildOf(received.page),
                Draft::from(draft),
            ));
        } else if !local.is_empty() {
            let draft = Draft {
                base: snapshot.revision,
                reviewed: None,
            };
            commands.spawn((
                Name::new(uuid::Uuid::new_v4().to_string()),
                Revision(0),
                ChildOf(received.page),
                draft,
            ));
        }
        for publication in &snapshot.history {
            commands.spawn((
                Name::new(publication.operation_id.clone()),
                ChildOf(received.page),
                History(publication.clone()),
            ));
        }
        if attempt.is_some_and(|attempt| *attempt != *snapshot) {
            commands
                .entity(received.page)
                .remove::<PublicationAttempt>();
        }
    }
}

impl PartialEq<Snapshot> for PublicationAttempt {
    fn eq(&self, snapshot: &Snapshot) -> bool {
        let a = &self.0;
        snapshot.revision == a.base_revision
            && !snapshot
                .history
                .iter()
                .any(|p| p.operation_id == a.operation_id)
            && snapshot.draft.as_ref().is_some_and(|d| {
                d.id == a.draft_id
                    && d.revision == a.expected_revision
                    && d.base_revision == a.base_revision
            })
    }
}

fn emit(
    contexts: Query<(Entity, &Context, &Selection, Option<&OverrideOutcome>)>,
    children: Query<PageChild, PageChildFilter>,
    endpoints: Query<(&Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    defaults: Res<DefaultsCache>,
    inspection: Res<InspectionCache>,
    mut writer: UiStateWriter<FeaturesUiState>,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (page, context, selection, outcome) in &contexts {
        let environment = context.environment.clone();
        let summary = context.endpoint.and_then(|e| {
            let (ep, src) = endpoints.get(e).ok()?;
            let cred = src.and_then(|s| credentials.get(s.0).ok());
            EndpointSummary::try_from((ep, src, cred, now))
                .ok()
                .filter(|s| context.configuration == s.fingerprint)
        });
        let valid = summary.is_some();
        let caps = &context.capabilities;
        let env_defaults = defaults.0.get(&environment);
        let mut state = FeaturesUiState {
            assignments: inspection
                .assignments_by_environment
                .get(&environment)
                .map(|rows| rows.iter().cloned().map(AssignmentRow::from).collect())
                .unwrap_or_default(),
            inspection: inspection
                .rows_by_environment
                .get(&environment)
                .unwrap_or(&inspection.declarations)
                .iter()
                .cloned()
                .map(|entry| InspectionRow::from((entry, selection)))
                .collect(),
            can_override: inspection.can_override,
            override_error: outcome.map_or(String::new(), |o| o.0.clone()),
            environment: environment.clone(),
            environments: endpoints
                .iter()
                .map(|(e, _)| e.environment.clone())
                .collect(),
            loaded: context.loaded,
            busy: context.pending.is_some(),
            can_edit: valid && caps.edit,
            can_review: valid && caps.review,
            can_publish: valid && caps.publish,
            can_audit: valid && caps.audit,
            audit_before: valid.then_some(context.audit_before).flatten(),
            can_rollback: summary.is_some_and(|s| if s.typed { caps.publish } else { caps.edit }),
            revision: context.revision,
            query: selection.query.clone(),
            selected: selection.key.clone(),
            tab: selection.tab.clone(),
            error: context.error.clone(),
            ..Default::default()
        };
        let mut draft_info = None;
        let mut entries = Vec::new();
        for child in &children {
            if child.parent.parent() != page {
                continue;
            }
            if let (Some(name), Some(flag)) = (child.name, child.flag) {
                state.unsaved |= FlagStatus::from(flag).unsaved;
                let input = (name.as_str() == selection.key)
                    .then(|| selection.configuration_input.clone())
                    .flatten();
                let default = env_defaults.and_then(|map| map.get(name.as_str()));
                state
                    .flags
                    .push(FlagRow::from(FlagRowBuilder(name, flag, default, input)));
            }
            if draft_info.is_none()
                && let (Some(name), Some(rev), Some(draft)) =
                    (child.name, child.revision, child.draft)
            {
                draft_info = Some((name, rev, draft));
            }
            if let Some(entry) = child.history {
                entries.push(entry);
            }
        }
        state.flags.sort_by(|left, right| left.key.cmp(&right.key));
        if let Some((name, rev, draft)) = draft_info {
            state.draft_id = name.as_str().into();
            state.draft_revision = rev.0;
            state.base_revision = draft.base;
            state.reviewed =
                draft.reviewed == Some(rev.0) && !state.unsaved && context.revision == draft.base;
        }
        entries.sort_by_key(|entry| entry.0.revision);
        let mut prior: BTreeMap<String, Configuration> = BTreeMap::new();
        for entry in entries {
            state.history.push(HistoryRow::from((&prior, entry)));
            prior = entry.0.flags.clone();
        }
        writer.push_if_changed(page, state);
    }
}

impl From<(&str, Configuration, Option<Configuration>, &Snapshot)> for FlagEntry {
    fn from(
        (key, saved, local, snapshot): (&str, Configuration, Option<Configuration>, &Snapshot),
    ) -> Self {
        let published = snapshot.flags.get(key).cloned();
        let draft_flags = snapshot.draft.as_ref().map(|draft| &draft.flags);
        let persisted =
            published.is_some() || draft_flags.is_some_and(|flags| flags.contains_key(key));
        let staged = local.is_some()
            || draft_flags.is_some_and(|flags| flags.get(key) != published.as_ref());
        let desired = local.unwrap_or_else(|| saved.clone());
        Self {
            published,
            saved,
            desired,
            persisted,
            staged,
        }
    }
}

impl From<&administration::Draft> for Draft {
    fn from(draft: &administration::Draft) -> Self {
        Self {
            base: draft.base_revision,
            reviewed: draft.reviewed_revision,
        }
    }
}

impl From<(InspectionEntry, &Selection)> for InspectionRow {
    fn from((entry, selection): (InspectionEntry, &Selection)) -> Self {
        let mut row = Self::from(entry);
        if row.key == selection.key {
            row.override_input = selection.override_inputs.get(&row.scope).cloned();
        }
        row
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

impl From<FlagRowBuilder<'_>> for FlagRow {
    fn from(builder: FlagRowBuilder<'_>) -> Self {
        let FlagRowBuilder(name, flag, default, configuration_input) = builder;
        Self {
            key: name.as_str().into(),
            published: flag
                .published
                .as_ref()
                .and_then(|configuration| Option::<bool>::from(&configuration.value)),
            proposed: Option::<bool>::from(&flag.desired.value).unwrap_or(false),
            default: default.and_then(|configuration| Option::<bool>::from(&configuration.value)),
            configuration: flag.desired.to_string(),
            configuration_input,
            published_configuration: flag.published.as_ref().map(ToString::to_string),
            value_type: format!("{:?}", ValueType::from(&flag.desired.value)),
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
