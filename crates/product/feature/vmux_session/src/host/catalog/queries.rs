use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
pub use vmux_contract::workspace::ScopeProjectionRequest;
use vmux_ecs::page::HostsPage;
use vmux_ecs::{EntityTarget, PageMetadata, PageTransition, UiState};
use vmux_git::RepoInfoCache;
use vmux_session::{
    AgentId, CatalogSnapshot, ProviderKind, ProviderSessionId, Route, Session, SessionId,
};

use super::super::session::SessionView;
use crate::event::SessionRepositories;
use crate::state::{SessionCatalogUiState, SessionDetailUiState, SessionScopeUiState};

pub use vmux_contract::session::surface::{SessionCatalogView, SessionManagerView};

#[derive(Component, Clone)]
pub(super) struct SessionManagerFallback {
    session: Entity,
    work_dir: Option<String>,
}

impl SessionManagerFallback {
    pub(super) fn capture(
        target: &EntityTarget<Session>,
        work_dir: Option<&vmux_feature::command::CommandBarWorkDirectory>,
    ) -> Self {
        Self {
            session: vmux_ecs::EntityTargetOps(*target).entity(),
            work_dir: work_dir.map(|work_dir| work_dir.0.clone()),
        }
    }
}

pub(super) type SessionCatalogUiStateComponent = UiState<SessionCatalogUiState>;
pub(super) type SessionDetailUiStateComponent = UiState<SessionDetailUiState>;
pub(super) type SessionScopeUiStateComponent = UiState<SessionScopeUiState>;

#[derive(Component, Default)]
#[require(SessionCatalogView, SessionDetailUiStateComponent)]
pub(super) struct SessionDetailView;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[require(SessionCatalogView, SessionScopeUiStateComponent)]
pub(super) struct SessionScopeView(pub(super) PathBuf);

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct ManagerLocations<'w, 's> {
    pub(super) parents: Query<'w, 's, &'static ChildOf>,
    pub(super) targets: Query<'w, 's, &'static EntityTarget<Session>>,
    pub(super) work_dirs: Query<'w, 's, &'static vmux_feature::command::CommandBarWorkDirectory>,
    pub(super) fallbacks: Query<'w, 's, &'static SessionManagerFallback>,
    pub(super) sessions: Query<'w, 's, &'static SessionId, With<Session>>,
    pub(super) page_containers: Query<'w, 's, &'static PageMetadata, Without<HostsPage>>,
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct ManagerChanges<'w, 's> {
    pub(super) changed_views: Query<'w, 's, Entity, (With<HostsPage>, Changed<PageMetadata>)>,
    pub(super) changed_containers:
        Query<'w, 's, Entity, (Without<HostsPage>, Changed<PageMetadata>)>,
    pub(super) added_transitions: Query<'w, 's, Entity, Added<PageTransition>>,
    pub(super) removed_transitions: RemovedComponents<'w, 's, PageTransition>,
}

impl ManagerLocations<'_, '_> {
    pub(super) fn sync_stack_fallback(
        &self,
        stack: Entity,
        manager_route: bool,
        transitioning: bool,
        route: Option<&Route>,
        commands: &mut Commands,
    ) {
        if manager_route {
            let captured = self.targets.get(stack).ok().map(|target| {
                SessionManagerFallback::capture(target, self.work_dirs.get(stack).ok())
            });
            let mut entity = commands.entity(stack);
            if self.fallbacks.get(stack).is_err()
                && let Some(captured) = captured.clone()
            {
                entity.insert(captured);
            }
            entity
                .remove::<EntityTarget<Session>>()
                .remove::<vmux_feature::command::CommandBarWorkDirectory>();
            if !transitioning && captured.is_none() {
                entity.remove::<SessionManagerFallback>();
            }
        } else if let Some(Route::Session(id)) = route {
            let mut restored = false;
            if self.targets.get(stack).is_err()
                && let Ok(fallback) = self.fallbacks.get(stack)
                && self
                    .sessions
                    .get(fallback.session)
                    .is_ok_and(|candidate| candidate == id)
            {
                let mut entity = commands.entity(stack);
                entity.insert(EntityTarget::<Session>::new(fallback.session));
                match fallback.work_dir.clone() {
                    Some(work_dir) => {
                        entity.insert(vmux_feature::command::CommandBarWorkDirectory(work_dir));
                    }
                    None => {
                        entity.remove::<vmux_feature::command::CommandBarWorkDirectory>();
                    }
                }
                entity.remove::<SessionManagerFallback>();
                restored = true;
            }
            if !transitioning && !restored && self.targets.get(stack).is_ok() {
                commands.entity(stack).remove::<SessionManagerFallback>();
            }
        }
    }
}

#[derive(SystemParam)]
pub(crate) struct CatalogViews<'w, 's> {
    profiles: Query<'w, 's, vmux_profile::ActiveProfileQuery>,
    contexts: Query<'w, 's, &'static crate::provider::NativeContext>,
    bindings: Query<
        'w,
        's,
        (
            &'static EntityTarget<vmux_profile::ActiveProfile>,
            &'static vmux_contract::ProfileId,
        ),
    >,
    managers: Query<'w, 's, Option<&'static PageMetadata>, With<SessionManagerView>>,
    pub(super) chats: Query<'w, 's, &'static PageMetadata, With<SessionView>>,
    scopes: Query<'w, 's, &'static SessionScopeView>,
}

impl CatalogViews<'_, '_> {
    pub(crate) fn context(
        &self,
    ) -> Option<(
        Entity,
        vmux_contract::ProfileId,
        crate::provider::NativeContext,
    )> {
        let current = self.profiles.single().ok()?;
        Some((
            current.entity,
            vmux_contract::ProfileId(current.profile.0.id().to_string()),
            crate::provider::NativeContext::capture(
                Some(current.entity),
                Some(&current.profile.0),
                Some(&current.directories.0),
            ),
        ))
    }

    pub(crate) fn manager_contains(&self, entity: Entity) -> bool {
        self.managers.contains(entity)
    }

    pub(crate) fn can_mutate(
        &self,
        entity: Entity,
        session: Option<&SessionId>,
        cwd: &Path,
    ) -> bool {
        let current = self.profiles.single().ok();
        if self.contexts.get(entity).is_ok_and(|context| {
            !(*context
                == crate::provider::NativeContext::capture(
                    current.as_ref().map(|profile| profile.entity),
                    current.as_ref().map(|profile| &profile.profile.0),
                    current.as_ref().map(|profile| &profile.directories.0),
                ))
        }) {
            return false;
        }
        if let Ok((target, id)) = self.bindings.get(entity) {
            if !current.as_ref().is_some_and(|profile| {
                profile.entity == vmux_ecs::EntityTargetOps(*target).entity()
                    && profile.profile.0.id() == id.0
            }) {
                return false;
            }
        } else if self.manager_contains(entity) {
            return false;
        }
        if self.manager_contains(entity) {
            return true;
        }
        if let Ok(page) = self.chats.get(entity) {
            return matches!(Route::parse(&page.url), Some(Route::Session(id)) if session == Some(&id));
        }
        self.scopes
            .get(entity)
            .is_ok_and(|scope| !cwd.as_os_str().is_empty() && cwd.starts_with(&scope.0))
    }

    pub(super) fn agent(&self, entity: Entity) -> Option<AgentId> {
        self.managers
            .get(entity)
            .ok()
            .flatten()
            .and_then(|metadata| Route::requested_agent_id(&metadata.url).map(AgentId))
    }
}

#[derive(SystemParam)]
pub(crate) struct CatalogEntities<'w, 's> {
    definitions: Query<'w, 's, &'static crate::StageId, With<crate::StageDefinition>>,
    sessions: Query<
        'w,
        's,
        (
            Entity,
            &'static SessionId,
            &'static vmux_ecs::Cwd,
            Option<&'static ProviderKind>,
            Option<&'static ProviderSessionId>,
        ),
        (With<Session>, Without<crate::SessionDuplicate>),
    >,
    providers: crate::provider::Entries<'w, 's>,
}

pub(crate) struct LocalRecord<'a> {
    pub entity: Entity,
    pub id: &'a SessionId,
    pub cwd: &'a vmux_ecs::Cwd,
    pub kind: Option<&'a ProviderKind>,
    pub provider_id: Option<&'a ProviderSessionId>,
}

impl CatalogEntities<'_, '_> {
    pub(crate) fn stage(&self, id: &str) -> Option<&crate::StageId> {
        self.definitions.iter().find(|stage| stage.0 == id)
    }

    pub(crate) fn local(&self, id: &str) -> Option<LocalRecord<'_>> {
        for (entity, session, cwd, kind, provider_id) in &self.sessions {
            if session.0 == id {
                return Some(LocalRecord {
                    entity,
                    id: session,
                    cwd,
                    kind,
                    provider_id,
                });
            }
        }
        None
    }

    pub(crate) fn provider(&self, id: &str) -> Option<crate::provider::Record<'_>> {
        let record = self.providers.from_catalog(id)?;
        if !self.providers.selected().contains(&record.entity) {
            return None;
        }
        Some(record)
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct CatalogContent<'w, 's> {
    pub(super) sources: crate::catalog::CatalogSources<'w, 's>,
    pub(super) projects:
        Query<'w, 's, vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    pub(super) cache: Option<Single<'w, 's, &'static mut RepoInfoCache>>,
    pub(super) providers: crate::provider::Entries<'w, 's>,
    pub(super) plans: crate::PlanProjection<'w, 's>,
}

impl CatalogContent<'_, '_> {
    pub(super) fn project_repositories(
        &mut self,
        catalog: &CatalogSnapshot,
    ) -> SessionRepositories {
        SessionRepositories::from(super::RepositorySnapshot {
            catalog,
            projects_root: self
                .projects
                .single()
                .map_err(vmux_profile::ProjectsRootError::from)
                .and_then(|item| item.path())
                .ok(),
            cache: self
                .cache
                .as_mut()
                .map(|cache| cache.bypass_change_detection()),
        })
    }
}
