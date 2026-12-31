use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use vmux_api::address::{PageAddress, PageAddressPublish};
use vmux_api::session::PlanSnapshot;
use vmux_contract::workspace::ProjectSessionActivity;
use vmux_ecs::page::PageReady;
use vmux_ecs::{KeyboardOwner, PageMetadata, UiStateWrite};
use vmux_git::RepoInfoCache;
use vmux_session::{
    CatalogSnapshot, PlanSnapshotProjection, Route, Session, SessionId, SessionSummaryProjection,
};

use super::PublishSet;
use super::queries::{SessionCatalogUiStateComponent, SessionDetailView, SessionScopeView};
use crate::event::SessionRepositories;
use crate::state::{
    Navigation, NavigationProject, NavigationSession, SessionCatalogUiState,
    SessionCatalogUiStatePatch, SessionDetailUiState, SessionScopeUiState,
};

pub(super) struct PublishPlugin;

impl Plugin for PublishPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (publish, scope, detail, sync_project_activity)
                .chain()
                .in_set(PublishSet),
        );
    }
}

#[derive(Clone, Copy)]
pub(super) struct ScopeProjection<'a> {
    pub(super) path: &'a Path,
    pub(super) catalog: &'a CatalogSnapshot,
}

impl From<ScopeProjection<'_>> for SessionScopeUiState {
    fn from(input: ScopeProjection<'_>) -> Self {
        let sessions: Vec<_> = input
            .catalog
            .sessions
            .iter()
            .filter(|session| Path::new(&session.cwd).starts_with(input.path))
            .cloned()
            .collect();
        let mut visible = Vec::new();
        for session in &sessions {
            if session.archived_at == 0 {
                visible.push(session.clone());
            }
        }
        let catalog_groups = Vec::from(super::super::manager::CatalogGroups {
            stages: &input.catalog.stages,
            sessions: &visible,
            search: "",
        });
        let groups = Vec::from(super::super::manager::InboxGroups(&catalog_groups));
        let visible_count = groups.iter().map(|group| group.sessions.len()).sum();
        Self {
            sessions,
            stages: input.catalog.stages.clone(),
            groups,
            visible_count,
        }
    }
}

pub(super) struct NavigationProjection<'a> {
    pub(super) catalog: &'a CatalogSnapshot,
    pub(super) page: &'a PageMetadata,
    pub(super) repos: &'a SessionRepositories,
    pub(super) plan: Option<PlanSnapshot>,
}

impl From<NavigationProjection<'_>> for SessionDetailUiState {
    fn from(input: NavigationProjection<'_>) -> Self {
        let cat = input.catalog;
        let Some(Route::Session(id)) = Route::try_from(input.page.url.as_str()).ok() else {
            return Self::default();
        };
        let session = cat.sessions.iter().find(|s| s.id == id.0).cloned();
        let repository = session
            .as_ref()
            .and_then(|_| input.repos.sessions.iter().find(|r| r.id == id.0))
            .cloned();
        let mut project_urls = HashSet::new();
        let mut projects = Vec::new();
        for repository in &input.repos.sessions {
            if repository.project.is_empty()
                || repository.project_url.is_empty()
                || !project_urls.insert(repository.project_url.as_str())
            {
                continue;
            }
            projects.push(NavigationProject {
                identity: repository.project_identity.clone(),
                name: repository.project.clone(),
                url: repository.project_url.clone(),
            });
        }
        projects.sort_by(|left, right| left.name.cmp(&right.name));
        let now = vmux_ecs::UnixMillis::now().0;
        let mut sessions = Vec::new();
        for session in &cat.sessions {
            if session.archived_at > 0 {
                continue;
            }
            let presentation =
                SessionSummaryProjection::from((session, cat.stages.as_slice(), now));
            let project_url = input
                .repos
                .sessions
                .iter()
                .find(|repository| repository.id == session.id)
                .map(|repository| repository.project_url.clone())
                .unwrap_or_default();
            sessions.push(NavigationSession {
                id: session.id.clone(),
                title: presentation.title,
                project_url,
            });
        }
        Self {
            session,
            repository,
            stages: cat.stages.clone(),
            navigation: Navigation { projects, sessions },
            plan: input.plan,
            ..Self::default()
        }
    }
}

fn publish(
    mut revision: ResMut<crate::catalog::CatalogRevision>,
    sources: crate::catalog::CatalogSources,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    mut cache: Option<Single<&mut RepoInfoCache>>,
    targets: Query<
        (
            Entity,
            Ref<SessionCatalogUiStateComponent>,
            Ref<KeyboardOwner>,
        ),
        With<PageReady>,
    >,
    mut commands: Commands,
) {
    let catalog_changed = revision.publish_seen != revision.current;
    revision.publish_seen = revision.current;
    let cache_changed = cache.as_ref().is_some_and(|cache| cache.is_changed());
    let claimed = targets
        .iter()
        .any(|(_, state, owner)| state.is_added() || owner.is_added());
    if !catalog_changed && !cache_changed && !claimed {
        return;
    }
    if targets.is_empty() {
        return;
    }
    let snapshot = sources.snapshot();
    let repos = SessionRepositories::from(super::RepositorySnapshot {
        catalog: &snapshot,
        projects_root: projects
            .single()
            .map_err(vmux_profile::ProjectsRootError::from)
            .and_then(|item| item.path())
            .ok(),
        cache: cache.as_mut().map(|cache| cache.bypass_change_detection()),
    });
    let loading = sources.loading();
    for (target, _, _) in &targets {
        commands.trigger(UiStateWrite::<SessionCatalogUiState>::from_event(
            target,
            &SessionCatalogUiStatePatch {
                catalog: Some(Box::new(snapshot.clone())),
                repositories: Some(Box::new(repos.clone())),
                loading: Some(loading),
            },
        ));
    }
}

fn scope(
    mut revision: ResMut<crate::catalog::CatalogRevision>,
    sources: crate::catalog::CatalogSources,
    targets: Query<(Entity, Ref<SessionScopeView>, Ref<KeyboardOwner>), With<PageReady>>,
    mut commands: Commands,
) {
    let catalog_changed = revision.scope_seen != revision.current;
    revision.scope_seen = revision.current;
    let view_changed = targets
        .iter()
        .any(|(_, scope, owner)| scope.is_changed() || owner.is_added());
    if !catalog_changed && !view_changed {
        return;
    }
    if targets.is_empty() {
        return;
    }
    let snapshot = sources.snapshot();
    for (target, scope, _) in &targets {
        let state = SessionScopeUiState::from(ScopeProjection {
            path: &scope.0,
            catalog: &snapshot,
        });
        commands.trigger(UiStateWrite::<SessionScopeUiState>::from_event(
            target, &state,
        ));
    }
}

fn detail(
    mut revisions: (
        ResMut<crate::catalog::CatalogRevision>,
        Option<ResMut<crate::plan::PlanChangeRevision>>,
    ),
    sources: crate::catalog::CatalogSources,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    mut cache: Option<Single<&mut RepoInfoCache>>,
    plans: Query<(&SessionId, &PlanSnapshotProjection), With<Session>>,
    views: Query<
        (Entity, Ref<PageMetadata>, Ref<KeyboardOwner>),
        (With<SessionDetailView>, With<PageReady>),
    >,
    mut commands: Commands,
) {
    let catalog_changed = revisions.0.detail_seen != revisions.0.current;
    revisions.0.detail_seen = revisions.0.current;
    let plans_dirty = if let Some(plan_rev) = revisions.1.as_mut() {
        let dirty = plan_rev.detail_seen != plan_rev.current;
        plan_rev.detail_seen = plan_rev.current;
        dirty
    } else {
        false
    };
    let cache_changed = cache.as_ref().is_some_and(|cache| cache.is_changed());
    let view_changed = views
        .iter()
        .any(|(_, page, owner)| page.is_changed() || owner.is_added());
    if !catalog_changed && !cache_changed && !plans_dirty && !view_changed {
        return;
    }
    if views.is_empty() {
        return;
    }
    let snapshot = sources.snapshot();
    let repos = SessionRepositories::from(super::RepositorySnapshot {
        catalog: &snapshot,
        projects_root: projects
            .single()
            .map_err(vmux_profile::ProjectsRootError::from)
            .and_then(|item| item.path())
            .ok(),
        cache: cache.as_mut().map(|cache| cache.bypass_change_detection()),
    });
    for (target, page, _) in &views {
        let plan = match Route::try_from(page.url.as_str()).ok() {
            Some(Route::Session(id)) => plans
                .iter()
                .find_map(|(sid, plan)| (*sid == id).then(|| plan.0.clone())),
            _ => None,
        };
        let state = SessionDetailUiState::from(NavigationProjection {
            catalog: &snapshot,
            page: &page,
            repos: &repos,
            plan,
        });
        commands.trigger(vmux_ecs::UiEvent {
            page: target,
            payload: PageAddressPublish {
                address: PageAddress::from(crate::state::SessionDetailAddress {
                    detail: &state,
                    url: page.url.clone(),
                }),
            },
        });
        commands.trigger(UiStateWrite::<SessionDetailUiState>::from_event(
            target, &state,
        ));
    }
}

fn sync_project_activity(
    mut revision: ResMut<crate::catalog::CatalogRevision>,
    sources: crate::catalog::CatalogSources,
    mut entities: Query<(Entity, &mut ProjectSessionActivity)>,
    mut commands: Commands,
) {
    if revision.activity_seen == revision.current {
        return;
    }
    revision.activity_seen = revision.current;
    let snapshot = sources.snapshot();
    let now = vmux_ecs::UnixMillis::now().0;
    let mut active = HashMap::new();
    for session in &snapshot.sessions {
        let projection = SessionSummaryProjection::from((session, snapshot.stages.as_slice(), now));
        if projection.archived {
            continue;
        }
        active.insert(
            session.id.clone(),
            ProjectSessionActivity {
                session_id: session.id.clone(),
                cwd: PathBuf::from(&session.cwd),
                ongoing: !projection.stale && !projection.terminal,
                stale: projection.stale,
            },
        );
    }
    for (entity, mut current) in &mut entities {
        match active.remove(&current.session_id) {
            Some(next) => {
                if *current != next {
                    *current = next;
                }
            }
            None => commands.entity(entity).despawn(),
        }
    }
    for (_, next) in active {
        commands.spawn(next);
    }
}
