use std::collections::HashSet;
use std::path::Path;

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use vmux_ecs::page::PageReady;
use vmux_ecs::{KeyboardOwner, PageMetadata, UiStateWrite};
use vmux_session::{CatalogSnapshot, Route, SessionSummaryProjection};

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
            (publish, scope, detail).chain().in_set(PublishSet),
        );
    }
}

#[derive(Clone, Copy)]
pub(super) struct ScopeProjection<'a>(pub(super) &'a Path);

impl ScopeProjection<'_> {
    pub(super) fn project(self, catalog: &CatalogSnapshot) -> SessionScopeUiState {
        let sessions: Vec<_> = catalog
            .sessions
            .iter()
            .filter(|session| Path::new(&session.cwd).starts_with(self.0))
            .cloned()
            .collect();
        let mut visible = Vec::new();
        for session in &sessions {
            if session.archived_at == 0 {
                visible.push(session.clone());
            }
        }
        let groups = super::super::manager::ManagerFilterOps::inbox(
            &super::super::manager::ManagerFilterOps::from_catalog(&catalog.stages, &visible, ""),
        );
        let visible_count = groups.iter().map(|group| group.sessions.len()).sum();
        SessionScopeUiState {
            sessions,
            stages: catalog.stages.clone(),
            groups,
            visible_count,
        }
    }
}

impl SessionDetailUiState {
    pub(super) fn project(
        page: &PageMetadata,
        catalog: &CatalogSnapshot,
        repositories: &SessionRepositories,
        plan: Option<vmux_api::session::PlanSnapshot>,
    ) -> Self {
        let id = match Route::parse(&page.url) {
            Some(Route::Session(id)) => id.0,
            Some(Route::Manager | Route::Provider { .. } | Route::Setup) | None => {
                return Self::default();
            }
        };
        let session = catalog
            .sessions
            .iter()
            .find(|session| session.id == id)
            .cloned();
        let repository = session.as_ref().and_then(|session| {
            crate::event::SessionRepositoriesOps(repositories).get(&session.id)
        });
        Self {
            session,
            repository,
            stages: catalog.stages.clone(),
            navigation: Navigation::project(catalog, repositories),
            pending_provider: None,
            plan,
        }
    }
}

impl Navigation {
    pub(super) fn project(catalog: &CatalogSnapshot, repositories: &SessionRepositories) -> Self {
        let mut project_urls = HashSet::new();
        let mut projects = Vec::new();
        for repository in &repositories.sessions {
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
        for session in &catalog.sessions {
            if session.archived_at > 0 {
                continue;
            }
            let presentation = SessionSummaryProjection::new(session, &catalog.stages, now);
            let project_url = crate::event::SessionRepositoriesOps(repositories)
                .get(&session.id)
                .map(|repository| repository.project_url)
                .unwrap_or_default();
            sessions.push(NavigationSession {
                id: session.id.clone(),
                title: presentation.title,
                project_url,
            });
        }
        Self { projects, sessions }
    }
}

fn publish(
    catalog: Res<CatalogSnapshot>,
    mut providers: crate::provider::Entries,
    repositories: Res<SessionRepositories>,
    targets: Query<
        Entity,
        (
            With<SessionCatalogUiStateComponent>,
            With<PageReady>,
            With<KeyboardOwner>,
        ),
    >,
    claimed: Query<
        (),
        (
            With<SessionCatalogUiStateComponent>,
            With<PageReady>,
            With<KeyboardOwner>,
            Or<(Added<SessionCatalogUiStateComponent>, Added<KeyboardOwner>)>,
        ),
    >,
    mut commands: Commands,
) {
    if !catalog.is_changed()
        && !providers.is_changed()
        && !repositories.is_changed()
        && claimed.is_empty()
    {
        return;
    }
    for target in &targets {
        commands.trigger(UiStateWrite::<SessionCatalogUiState>::from_event(
            target,
            &SessionCatalogUiStatePatch {
                catalog: Some(Box::new(catalog.clone())),
                repositories: Some(Box::new(repositories.clone())),
                loading: Some(providers.loading()),
            },
        ));
    }
}

fn scope(
    catalog: Res<CatalogSnapshot>,
    sources: crate::catalog::CatalogSources,
    targets: Query<(Entity, &SessionScopeView), (With<PageReady>, With<KeyboardOwner>)>,
    claimed: Query<
        (),
        (
            With<SessionScopeView>,
            With<PageReady>,
            Added<KeyboardOwner>,
        ),
    >,
    changed: Query<(), Changed<SessionScopeView>>,
    mut commands: Commands,
) {
    if !catalog.is_changed() && claimed.is_empty() && changed.is_empty() {
        return;
    }
    for (target, scope) in &targets {
        let state = ScopeProjection(&scope.0).project(&sources.snapshot());
        commands.trigger(UiStateWrite::<SessionScopeUiState>::from_event(
            target, &state,
        ));
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct DetailTargets<'w, 's> {
    targets: Query<
        'w,
        's,
        (Entity, &'static PageMetadata),
        (
            With<SessionDetailView>,
            With<PageReady>,
            With<KeyboardOwner>,
        ),
    >,
    claimed: Query<
        'w,
        's,
        (),
        (
            With<SessionDetailView>,
            With<PageReady>,
            Added<KeyboardOwner>,
        ),
    >,
    changed: Query<'w, 's, (), (With<SessionDetailView>, Changed<PageMetadata>)>,
}

fn detail(
    catalog: Res<CatalogSnapshot>,
    repositories: Res<SessionRepositories>,
    plans: crate::PlanProjection,
    mut plan_changes: crate::PlanChanges,
    views: DetailTargets,
    mut commands: Commands,
) {
    let plans_dirty = plan_changes.is_dirty();
    if !catalog.is_changed()
        && !repositories.is_changed()
        && !plans_dirty
        && views.claimed.is_empty()
        && views.changed.is_empty()
    {
        return;
    }
    for (target, page) in &views.targets {
        let plan = match Route::parse(&page.url) {
            Some(Route::Session(id)) => plans.snapshot(&id.0),
            _ => None,
        };
        let state = SessionDetailUiState::project(page, &catalog, &repositories, plan);
        commands.trigger(vmux_ecs::UiEvent {
            page: target,
            payload: vmux_api::address::PageAddressPublish {
                address: state.address(page.url.clone()),
            },
        });
        commands.trigger(UiStateWrite::<SessionDetailUiState>::from_event(
            target, &state,
        ));
    }
}
