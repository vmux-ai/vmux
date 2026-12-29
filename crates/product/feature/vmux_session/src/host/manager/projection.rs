use std::collections::{HashMap, HashSet};
use std::mem::take;
use std::time::Instant;

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use vmux_ecs::time::Clock;
use vmux_ecs::{FilterQuery, OperationState, OperationTarget, Order, Selected, UiStateWrite};
use vmux_git::RepoInfoCache;

use super::super::catalog::{RepositorySnapshot, SessionManagerView};
use super::super::manager_operations::{
    ArchiveOperation, CleanupOperation, PresentationExpired, PresentationUntil, StageOperation,
};
use super::input::FilterRecord;
use super::{Filter, ManagerDisplayMode, ManagerFilterOps, Project, Publish, StatusFilter};
use crate::catalog::CatalogSources;
use crate::event::{ProviderSessionTarget, SessionRepositories};
use crate::manager::{ManagerPresentation, SessionFilter};
use crate::model::CanonicalizeSet;
use crate::provider::NativeContext;
use crate::state::ManagerUiState;
use crate::{
    AgentFamily, CatalogSnapshot, ProviderKind, ProviderSessionId, ProviderSessionTombstone,
    SessionId,
};

pub(super) struct ProjectionPlugin;

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(reconcile)
            .add_observer(prepare)
            .add_observer(apply_mutations)
            .add_observer(finalize)
            .add_systems(PostUpdate, sync.after(CanonicalizeSet));
    }
}

#[derive(Component)]
pub(super) struct Membership {
    pub(super) target: Entity,
}

#[derive(EntityEvent)]
struct ApplyManagerMutations {
    #[event_target]
    entity: Entity,
    snapshot: CatalogSnapshot,
    targets: HashMap<String, Entity>,
    positions: HashMap<String, u32>,
    selected: HashSet<String>,
    loading: bool,
    query: String,
    grid: bool,
}

#[derive(EntityEvent)]
struct FinalizeManagerProjection {
    #[event_target]
    entity: Entity,
    snapshot: CatalogSnapshot,
    leaving: HashSet<String>,
    selected: HashSet<String>,
    loading: bool,
    query: String,
    grid: bool,
    member_ids: HashMap<Entity, String>,
}

struct ManagerProjection<'a> {
    filters: ManagerFilterOps<'a>,
    snapshot: CatalogSnapshot,
    repositories: SessionRepositories,
    query: &'a str,
    grid: bool,
    leaving: &'a HashSet<String>,
}

impl From<ManagerProjection<'_>> for ManagerPresentation {
    fn from(input: ManagerProjection<'_>) -> Self {
        let filters = input.filters.0;
        let selected_archived = ManagerFilterOps::archived_selected(filters);
        let filter_requested = input.query.starts_with('#');
        let filter_needle = input
            .query
            .strip_prefix('#')
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let search = if filter_requested {
            String::new()
        } else {
            input.query.trim().to_ascii_lowercase()
        };
        let mut active = Vec::new();
        let mut archived = Vec::new();
        for session in &input.snapshot.sessions {
            if session.archived_at > 0 {
                archived.push(session.clone());
                if !selected_archived && input.leaving.contains(&session.id) {
                    active.push(session.clone());
                }
            } else {
                active.push(session.clone());
                if selected_archived && input.leaving.contains(&session.id) {
                    archived.push(session.clone());
                }
            }
        }
        let category_groups =
            ManagerFilterOps::from_catalog(&input.snapshot.stages, &active, &search);
        let mut groups = if selected_archived {
            ManagerFilterOps::filtered(
                &ManagerFilterOps::archived(&archived, &search),
                filters,
                &input.repositories,
            )
        } else {
            let groups = ManagerFilterOps::filtered(&category_groups, filters, &input.repositories);
            if ManagerFilterOps::stage(filters).is_none() {
                ManagerFilterOps::inbox(&groups)
            } else {
                groups
            }
        };
        if input.grid {
            groups.sort_by_key(|group| match group.stage.id.as_str() {
                "stale" => (0, 0),
                _ => (1, group.stage.order),
            });
        }
        let visible_ids: HashSet<_> = groups
            .iter()
            .flat_map(|g| g.sessions.iter().map(|s| s.id.clone()))
            .collect();
        let mut project_counts = HashMap::<String, usize>::new();
        for s in &input.snapshot.sessions {
            if let Some(repo) = input.repositories.sessions.iter().find(|r| r.id == s.id)
                && !repo.project.is_empty()
            {
                *project_counts.entry(repo.project.clone()).or_default() += 1;
            }
        }
        let mut project_options: Vec<_> = project_counts.into_iter().collect();
        project_options.sort_by_key(|left| left.0.to_lowercase());
        Self {
            query: input.query.to_string(),
            filters: filters.to_vec(),
            grid: input.grid,
            selected_stage: ManagerFilterOps::stage(filters).map(str::to_string),
            selected_archived,
            archived_count: archived.len(),
            filter_requested,
            filter_needle,
            visible_sessions: !visible_ids.is_empty(),
            visible_ids,
            project_options,
            snapshot: input.snapshot,
            repositories: input.repositories,
            category_groups,
            groups,
            ..Default::default()
        }
    }
}

fn reconcile(
    event: On<Project>,
    views: Query<(), With<SessionManagerView>>,
    sources: CatalogSources,
    members: Query<
        (
            Entity,
            &ChildOf,
            &Order,
            &Membership,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
            Option<&SessionId>,
        ),
        With<Membership>,
    >,
    mut commands: Commands,
) {
    if !views.contains(event.entity) {
        return;
    }
    let mut retained = HashSet::new();
    let mut existing = HashMap::new();
    let mut order = 0;
    for (entity, parent, position, target, kind, provider, local) in &members {
        if parent.parent() != event.entity {
            continue;
        }
        retained.insert(target.target);
        order = order.max(position.0.saturating_add(1));
        let identity = if let (Some(kind), Some(provider)) = (kind, provider) {
            format!(
                "{:?}:{}",
                AgentFamily::of(kind.0.trim_start_matches("acp:")),
                provider.0
            )
        } else {
            format!("local:{}", local.map_or("", |id| id.0.as_str()))
        };
        existing.insert(identity, (entity, target.target));
    }
    let snapshot = sources.view_snapshot(&retained);
    for session in &snapshot.sessions {
        let kind = (!session.provider_kind.is_empty())
            .then(|| ProviderKind(session.provider_kind.clone()));
        let provider = (!session.provider_sid.is_empty())
            .then(|| ProviderSessionId(session.provider_sid.clone()));
        let local = SessionId(session.id.clone());
        let identity = if let (Some(kind), Some(provider)) = (&kind, &provider) {
            format!(
                "{:?}:{}",
                AgentFamily::of(kind.0.trim_start_matches("acp:")),
                provider.0
            )
        } else {
            format!("local:{}", local.0)
        };
        let Some(target) = sources.display_target(
            &session.id,
            existing.get(&identity).map(|(_, target)| *target),
        ) else {
            continue;
        };
        let (entity, previous) = match existing.remove(&identity) {
            Some(member) => member,
            None => {
                let entity = commands
                    .spawn((ChildOf(event.entity), Order(order), Membership { target }))
                    .id();
                if let (Some(kind), Some(provider)) = (kind, provider) {
                    commands.entity(entity).insert((kind, provider));
                } else {
                    commands.entity(entity).insert(local);
                }
                order = order.saturating_add(1);
                (entity, target)
            }
        };
        if previous != target {
            commands.entity(entity).insert(Membership { target });
        }
    }
    for (entity, _) in existing.into_values() {
        commands.entity(entity).despawn();
    }
    commands.trigger(Publish {
        entity: event.entity,
    });
}

fn prepare(
    event: On<Publish>,
    views: Query<(&FilterQuery, &ManagerDisplayMode, &NativeContext), With<SessionManagerView>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    sources: CatalogSources,
    members: Query<(&ChildOf, &Order, &Membership, Has<Selected<Membership>>), With<Membership>>,
    mut commands: Commands,
) {
    let Ok((query, mode, context)) = views.get(event.entity) else {
        return;
    };
    let current = profiles.single().ok();
    if *context
        != NativeContext::capture(
            current.as_ref().map(|p| p.entity),
            current.as_ref().map(|p| &p.profile.0),
            current.as_ref().map(|p| &p.directories.0),
        )
    {
        commands.trigger(UiStateWrite::<ManagerUiState>::from_event(
            event.entity,
            &ManagerUiState {
                query: query.0.clone(),
                grid: mode.0,
                ..Default::default()
            },
        ));
        return;
    }
    let mut retained = HashSet::new();
    let mut positions = HashMap::new();
    let mut selected = HashSet::new();
    for (parent, order, member, is_selected) in &members {
        if parent.parent() != event.entity {
            continue;
        }
        retained.insert(member.target);
        if let Some(id) = sources.id(member.target) {
            positions.insert(id.clone(), order.0);
            if is_selected {
                selected.insert(id);
            }
        }
    }
    let snapshot = sources.view_snapshot(&retained);
    let mut targets = HashMap::new();
    for row in &snapshot.sessions {
        let fallback = retained
            .iter()
            .find(|target| sources.id(**target).as_deref() == Some(row.id.as_str()))
            .copied();
        if let Some(target) = sources.display_target(&row.id, fallback) {
            targets.insert(row.id.clone(), target);
        }
    }
    commands.trigger(ApplyManagerMutations {
        entity: event.entity,
        snapshot,
        targets,
        positions,
        selected,
        loading: sources.loading(),
        query: query.0.clone(),
        grid: mode.0,
    });
}

fn apply_mutations(
    mut event: On<ApplyManagerMutations>,
    stages: Query<(&OperationTarget, &StageOperation, &Order, &OperationState)>,
    archives: Query<(
        &OperationTarget,
        &ArchiveOperation,
        &Order,
        &OperationState,
        &PresentationUntil,
        Has<PresentationExpired>,
    )>,
    cleanups: Query<(&OperationTarget, &CleanupOperation, &OperationState)>,
    members: Query<(Entity, &ChildOf, &Membership), With<Membership>>,
    sources: CatalogSources,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let payload = event.event_mut();
    let view = payload.entity;
    let now = clock.as_deref().map_or_else(Instant::now, |c| c.now());
    let mut leaving = HashSet::new();
    for row in &mut payload.snapshot.sessions {
        let Some(&target) = payload.targets.get(&row.id) else {
            continue;
        };
        if let Some(stage) = stages
            .iter()
            .filter(|(owner, _, _, state)| {
                owner.entity() == target
                    && matches!(state, OperationState::Pending | OperationState::Running)
            })
            .max_by_key(|(_, _, order, _)| order.0)
            .map(|(_, op, _, _)| &op.stage)
        {
            row.stage.clone_from(&stage.0);
        }
        if let Some(archive) = archives
            .iter()
            .filter(|(owner, _, _, state, _, _)| {
                owner.entity() == target
                    && matches!(state, OperationState::Pending | OperationState::Running)
            })
            .max_by_key(|(_, _, order, ..)| order.0)
            .map(|(_, op, ..)| op)
        {
            row.archived_at = if archive.archived {
                archive.accepted_at.max(1)
            } else {
                0
            };
        }
        let is_leaving = archives.iter().any(|(owner, op, _, state, deadline, exp)| {
            !exp && owner.entity() == target
                && op.requester == view
                && deadline.0 > now
                && matches!(state, OperationState::Pending | OperationState::Running)
        }) || cleanups.iter().any(|(owner, op, state)| {
            owner.entity() == target
                && op.requester == view
                && matches!(state, OperationState::Pending | OperationState::Running)
        });
        if is_leaving {
            leaving.insert(row.id.clone());
        }
    }
    let positions = &payload.positions;
    payload
        .snapshot
        .sessions
        .sort_by_key(|row| positions.get(&row.id).copied().unwrap_or(u32::MAX));
    let mut member_ids = HashMap::new();
    for (entity, parent, member) in &members {
        if parent.parent() == view
            && let Some(id) = sources.id(member.target)
        {
            member_ids.insert(entity, id);
        }
    }
    commands.trigger(FinalizeManagerProjection {
        entity: view,
        snapshot: take(&mut payload.snapshot),
        leaving,
        selected: take(&mut payload.selected),
        loading: payload.loading,
        query: take(&mut payload.query),
        grid: payload.grid,
        member_ids,
    });
}

fn finalize(
    mut event: On<FinalizeManagerProjection>,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    mut cache: Option<Single<&mut RepoInfoCache>>,
    filters: Query<FilterRecord, With<Filter>>,
    tombstones: Query<(&ProviderKind, &ProviderSessionId), With<ProviderSessionTombstone>>,
    mut commands: Commands,
) {
    let payload = event.event_mut();
    let owner = payload.entity;
    let mut values = Vec::new();
    for record in &filters {
        if record.parent.parent() != owner {
            continue;
        }
        let value = match record.status {
            Some(StatusFilter::Current) => SessionFilter::Current,
            Some(StatusFilter::Archived) => SessionFilter::Archived,
            None => {
                if let Some(stage) = record.stage {
                    SessionFilter::Stage(stage.0.0.clone())
                } else if let Some(agent) = record.agent {
                    SessionFilter::Agent(agent.0.clone())
                } else if let Some(project) = record.project {
                    SessionFilter::Project(project.0.clone())
                } else if let Some(updated) = record.updated {
                    SessionFilter::Updated(updated.clone())
                } else {
                    continue;
                }
            }
        };
        values.push((record.order.0, record.entity, value));
    }
    values.sort_by_key(|(order, entity, _)| (*order, *entity));
    let filter_values = values.iter().map(|(_, _, v)| v.clone()).collect::<Vec<_>>();
    let snapshot = take(&mut payload.snapshot);
    let repositories = SessionRepositories::from(RepositorySnapshot {
        catalog: &snapshot,
        projects_root: projects.single().ok().and_then(|p| p.path().ok()),
        cache: cache.as_mut().map(|cache| cache.bypass_change_detection()),
    });
    let mut presentation = ManagerPresentation::from(ManagerProjection {
        filters: ManagerFilterOps(&filter_values),
        snapshot,
        repositories,
        query: &payload.query,
        grid: payload.grid,
        leaving: &payload.leaving,
    });
    let mut agent_counts = HashMap::<String, usize>::new();
    for s in &presentation.snapshot.sessions {
        let agent = if s.agent_name.is_empty() {
            &s.agent
        } else {
            &s.agent_name
        };
        if !agent.is_empty() {
            *agent_counts.entry(agent.clone()).or_default() += 1;
        }
    }
    let mut agent_options: Vec<_> = agent_counts.into_iter().collect();
    agent_options.sort_by_key(|left| left.0.to_lowercase());
    presentation.agent_options = agent_options;
    presentation.loading = payload.loading && presentation.snapshot.sessions.is_empty();
    for (entity, id) in &payload.member_ids {
        if !presentation.visible_ids.contains(id) {
            commands
                .entity(*entity)
                .try_remove::<Selected<Membership>>();
        }
    }
    payload
        .selected
        .retain(|id| presentation.visible_ids.contains(id));
    presentation.selected_ids = take(&mut payload.selected);
    presentation.filter_ids = values.iter().map(|(_, e, _)| e.to_bits()).collect();
    presentation.leaving_ids = take(&mut payload.leaving);
    let mut restorable: Vec<_> = tombstones
        .iter()
        .map(|(k, id)| ProviderSessionTarget {
            kind: k.0.clone(),
            sid: id.0.clone(),
        })
        .collect();
    restorable.sort_by(|a, b| (&a.kind, &a.sid).cmp(&(&b.kind, &b.sid)));
    presentation.restorable = restorable;
    commands.trigger(UiStateWrite::<ManagerUiState>::from_event(
        owner,
        &presentation,
    ));
}

fn sync(views: Populated<Entity, With<SessionManagerView>>, mut commands: Commands) {
    for entity in &views {
        commands.trigger(Project { entity });
    }
}
