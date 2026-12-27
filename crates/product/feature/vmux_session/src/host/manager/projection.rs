use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use vmux_ecs::{FilterQuery, Order, Selected, UiStateWrite};
use vmux_git::RepoInfoCache;

use super::super::catalog::SessionManagerView;
use super::input::FilterRecord;
use super::{
    Filter, ManagerDisplayMode, ManagerFilterOps, ManagerFilters, Project, Publish, StatusFilter,
};
use crate::event::{ProviderSessionTarget, SessionRepositories};
use crate::manager::{ManagerPresentation, SessionFilter};
use crate::state::ManagerUiState;
use crate::{AgentFamily, ProviderKind, ProviderSessionId, SessionId};

pub(super) struct ProjectionPlugin;

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(reconcile)
            .add_observer(project)
            .add_systems(PostUpdate, sync.after(crate::model::CanonicalizeSet));
    }
}

#[derive(Component)]
pub(super) struct Membership {
    pub(super) target: Entity,
}

struct ManagerProjection<'a> {
    filters: ManagerFilterOps<'a>,
    snapshot: crate::CatalogSnapshot,
    repositories: SessionRepositories,
    query: &'a str,
    grid: bool,
    leaving: &'a HashSet<String>,
}

impl ManagerProjection<'_> {
    fn build(self) -> ManagerPresentation {
        let filters = self.filters.0;
        let selected_archived = ManagerFilterOps::archived_selected(filters);
        let filter_requested = self.query.starts_with('#');
        let filter_needle = self
            .query
            .strip_prefix('#')
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let search = if filter_requested {
            String::new()
        } else {
            self.query.trim().to_ascii_lowercase()
        };
        let mut active = Vec::new();
        let mut archived = Vec::new();
        for session in &self.snapshot.sessions {
            if session.archived_at > 0 {
                archived.push(session.clone());
                if !selected_archived && self.leaving.contains(&session.id) {
                    active.push(session.clone());
                }
            } else {
                active.push(session.clone());
                if selected_archived && self.leaving.contains(&session.id) {
                    archived.push(session.clone());
                }
            }
        }
        let category_groups =
            ManagerFilterOps::from_catalog(&self.snapshot.stages, &active, &search);
        let mut groups = if selected_archived {
            ManagerFilterOps::filtered(
                &ManagerFilterOps::archived(&archived, &search),
                filters,
                &self.repositories,
            )
        } else {
            let groups = ManagerFilterOps::filtered(&category_groups, filters, &self.repositories);
            if ManagerFilterOps::stage(filters).is_none() {
                ManagerFilterOps::inbox(&groups)
            } else {
                groups
            }
        };
        if self.grid {
            groups.sort_by_key(|group| match group.stage.id.as_str() {
                "stale" => (0, 0),
                _ => (1, group.stage.order),
            });
        }
        let mut visible_ids = HashSet::new();
        for group in &groups {
            for session in &group.sessions {
                visible_ids.insert(session.id.clone());
            }
        }
        ManagerPresentation {
            query: self.query.to_string(),
            filters: filters.to_vec(),
            grid: self.grid,
            selected_stage: ManagerFilterOps::stage(filters).map(str::to_string),
            selected_archived,
            archived_count: archived.len(),
            filter_requested,
            filter_needle,
            visible_sessions: !visible_ids.is_empty(),
            visible_ids,
            agent_options: ManagerFilterOps::agents(&self.snapshot.sessions),
            project_options: ManagerFilterOps::projects(
                &self.snapshot.sessions,
                &self.repositories,
            ),
            snapshot: self.snapshot,
            repositories: self.repositories,
            category_groups,
            groups,
            ..Default::default()
        }
    }
}

fn reconcile(
    event: On<Project>,
    views: Query<(), With<SessionManagerView>>,
    sources: crate::catalog::CatalogSources,
    members: Query<
        (
            Entity,
            &ChildOf,
            &Order,
            &Membership,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
            Option<&SessionId>,
            Has<Selected<Membership>>,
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
    for (entity, parent, position, target, kind, provider, local, selected) in &members {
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
        existing.insert(identity, (entity, position.0, target.target, selected));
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
            existing.get(&identity).map(|(_, _, target, _)| *target),
        ) else {
            continue;
        };
        let (entity, _position, previous, _was_selected) = match existing.remove(&identity) {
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
                (entity, order - 1, target, false)
            }
        };
        if previous != target {
            commands.entity(entity).insert(Membership { target });
        }
    }
    for (entity, ..) in existing.into_values() {
        commands.entity(entity).despawn();
    }

    commands.trigger(Publish {
        entity: event.entity,
    });
}

#[derive(bevy_ecs::system::SystemParam)]
struct ProjectionReads<'w, 's> {
    projects: Query<'w, 's, vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    cache: Option<Single<'w, 's, &'static mut RepoInfoCache>>,
    filters: Query<'w, 's, FilterRecord, With<Filter>>,
    members: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static Order,
            &'static Membership,
            Option<&'static ProviderKind>,
            Option<&'static ProviderSessionId>,
            Option<&'static SessionId>,
            Has<Selected<Membership>>,
        ),
        With<Membership>,
    >,
    tombstones: Query<
        'w,
        's,
        (&'static ProviderKind, &'static ProviderSessionId),
        With<crate::ProviderSessionTombstone>,
    >,
}

impl ProjectionReads<'_, '_> {
    fn restorable(&self) -> Vec<ProviderSessionTarget> {
        let mut targets = Vec::new();
        for (kind, id) in &self.tombstones {
            targets.push(ProviderSessionTarget {
                kind: kind.0.clone(),
                sid: id.0.clone(),
            });
        }
        targets.sort_by(|a, b| (&a.kind, &a.sid).cmp(&(&b.kind, &b.sid)));
        targets
    }

    fn retained_members(&self, owner: Entity) -> HashSet<Entity> {
        let mut retained = HashSet::new();
        for (_, parent, _, member, ..) in &self.members {
            if parent.parent() == owner {
                retained.insert(member.target);
            }
        }
        retained
    }

    fn member_positions(
        &self,
        owner: Entity,
        sources: &crate::catalog::CatalogSources,
    ) -> (HashMap<String, u32>, HashSet<String>) {
        let mut positions = HashMap::new();
        let mut selected = HashSet::new();
        for (_, parent, order, member, _, _, _, is_selected) in &self.members {
            if parent.parent() != owner {
                continue;
            }
            if let Some(id) = sources.id(member.target) {
                positions.insert(id.clone(), order.0);
                if is_selected {
                    selected.insert(id);
                }
            }
        }
        (positions, selected)
    }

    fn filter_values(&self, owner: Entity) -> Vec<(Entity, SessionFilter)> {
        let mut values = Vec::new();
        for record in &self.filters {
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
        values
            .into_iter()
            .map(|(_, entity, value)| (entity, value))
            .collect()
    }
}

fn project(
    event: On<Publish>,
    views: Query<
        (
            &FilterQuery,
            &ManagerFilters,
            &ManagerDisplayMode,
            &crate::provider::NativeContext,
        ),
        With<SessionManagerView>,
    >,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    sources: crate::catalog::CatalogSources,
    effects: super::super::manager_operations::MutationViews,
    mut projection: ProjectionReads,
    mut commands: Commands,
) {
    let Ok((query, _filters, mode, context)) = views.get(event.entity) else {
        return;
    };
    let current = profiles.single().ok();
    if !(*context
        == crate::provider::NativeContext::capture(
            current.as_ref().map(|profile| profile.entity),
            current.as_ref().map(|profile| &profile.profile.0),
            current.as_ref().map(|profile| &profile.directories.0),
        ))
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
    let retained = projection.retained_members(event.entity);
    let mut snapshot = sources.view_snapshot(&retained);
    let mut leaving = HashSet::new();
    for row in &mut snapshot.sessions {
        let fallback = retained
            .iter()
            .find(|target| sources.id(**target).as_deref() == Some(row.id.as_str()))
            .copied();
        let Some(target) = sources.display_target(&row.id, fallback) else {
            continue;
        };
        if let Some(stage) = effects.stage(target) {
            row.stage.clone_from(&stage.0);
        }
        if let Some(archive) = effects.archive(target) {
            row.archived_at = if archive.archived {
                archive.accepted_at.max(1)
            } else {
                0
            };
        }
        if effects.leaving(target, event.entity) {
            leaving.insert(row.id.clone());
        }
    }
    let (positions, mut selected) = projection.member_positions(event.entity, &sources);
    snapshot
        .sessions
        .sort_by_key(|row| positions.get(&row.id).copied().unwrap_or(u32::MAX));
    let values = projection.filter_values(event.entity);
    let filter_values = values
        .iter()
        .map(|(_, value)| value.clone())
        .collect::<Vec<_>>();
    let repositories = SessionRepositories::from(super::super::catalog::RepositorySnapshot {
        catalog: &snapshot,
        projects_root: projection
            .projects
            .single()
            .ok()
            .and_then(|p| p.path().ok()),
        cache: projection
            .cache
            .as_mut()
            .map(|cache| cache.bypass_change_detection()),
    });
    let mut presentation = ManagerProjection {
        filters: ManagerFilterOps(&filter_values),
        snapshot,
        repositories,
        query: &query.0,
        grid: mode.0,
        leaving: &leaving,
    }
    .build();
    presentation.loading = sources.loading() && presentation.snapshot.sessions.is_empty();
    for (entity, parent, _, target, ..) in &projection.members {
        if parent.parent() != event.entity {
            continue;
        }
        let visible = presentation.snapshot.sessions.iter().any(|row| {
            sources.id(target.target).as_deref() == Some(row.id.as_str())
                && presentation.visible_ids.contains(&row.id)
        });
        if !visible {
            commands.entity(entity).try_remove::<Selected<Membership>>();
        }
    }
    selected.retain(|id| presentation.visible_ids.contains(id));
    presentation.selected_ids = selected;
    presentation.filter_ids = values.iter().map(|(entity, _)| entity.to_bits()).collect();
    presentation.leaving_ids = leaving;
    presentation.restorable = projection.restorable();
    commands.trigger(UiStateWrite::<ManagerUiState>::from_event(
        event.entity,
        &presentation,
    ));
}

fn sync(views: Populated<Entity, With<SessionManagerView>>, mut commands: Commands) {
    for entity in &views {
        commands.trigger(Project { entity });
    }
}
