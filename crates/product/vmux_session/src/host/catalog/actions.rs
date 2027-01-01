use std::collections::HashSet;
use std::path::Path;
use vmux_api::session::SessionRouteUrl;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::address::{AddressIntent, PageAddress, PageAddressPublish};
use vmux_api::open_target::OpenTarget;
use vmux_contract::page::AddressIntentRequest;
use vmux_ecs::page::{HostsPage, PrewarmedPage};
use vmux_ecs::{
    EntityTarget, PageMetadata, PageOpenRequest, PageOpenTarget, PageTransition, UiStateWrite,
};
use vmux_git::RepoInfoCache;
use vmux_manifest::command::CommandBarWorkDirectory;
use vmux_session::{
    DescriptionUpdateRequest, PlanSnapshotProjection, RenameRequest, Route, Session,
    SessionDuplicate, SessionId,
};

use super::super::session::SessionView;
use super::ManagerSyncSet;
use super::publish::{NavigationProjection, ScopeProjection};
use super::queries::{
    ScopeProjectionRequest, SessionCatalogUiStateComponent, SessionCatalogView, SessionDetailView,
    SessionManagerFallback, SessionManagerView, SessionScopeUiStateComponent, SessionScopeView,
};
use crate::catalog::CatalogSources;
use crate::event::{
    ResumeSession, SessionRepositories, SessionsDescriptionUpdate, SessionsOpen, SessionsRename,
};
use crate::provider::{Entries, NativeContext};
use crate::state::{
    SessionCatalogUiState, SessionCatalogUiStatePatch, SessionDetailAddress, SessionDetailUiState,
    SessionScopeUiState,
};

pub(super) struct ActionsPlugin;

impl Plugin for ActionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(open)
            .add_observer(address_request)
            .add_observer(rename)
            .add_observer(update_description)
            .add_observer(scope_projection)
            .add_observer(ready)
            .add_observer(sync_stack_fallback)
            .add_systems(Update, sync_manager_views.in_set(ManagerSyncSet));
    }
}

#[derive(EntityEvent)]
struct SyncManagerFallback {
    #[event_target]
    stack: Entity,
    manager_route: bool,
    transitioning: bool,
    route: Option<Route>,
}

fn open(
    trigger: On<vmux_ecs::UiEvent<SessionsOpen>>,
    views: Query<&ChildOf, With<SessionView>>,
    sessions: Query<&SessionId, (With<Session>, Without<SessionDuplicate>)>,
    providers: Entries,
    mut opens: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(parent) = views.get(webview) else {
        return;
    };
    let requested = &trigger.event().payload.id;
    if let Some(session_id) = sessions.iter().find(|session| session.0 == *requested) {
        opens.write(PageOpenRequest {
            target: PageOpenTarget::Stack(parent.parent()),
            url: String::from(SessionRouteUrl(&Route::Session(session_id.clone()), "vmux")),
            request_id: None,
        });
        return;
    }
    let Some(source) = providers
        .from_catalog(requested)
        .filter(|record| providers.selected().contains(&record.entity))
    else {
        return;
    };
    commands.trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: ResumeSession {
            kind: source.kind.0.clone(),
            sid: source.id.0.clone(),
            cwd: source.cwd.0.to_string_lossy().into_owned(),
            open: Some(OpenTarget::InPlace),
        },
    });
}

fn address_request(
    event: On<AddressIntentRequest>,
    views: Query<(), With<SessionView>>,
    mut commands: Commands,
) {
    if !views.contains(event.entity) {
        return;
    }
    if let AddressIntent::Session { id } = &event.intent {
        commands.trigger(vmux_ecs::UiEvent {
            page: event.entity,
            payload: SessionsOpen { id: id.clone() },
        });
    }
}

fn sync_stack_fallback(
    event: On<SyncManagerFallback>,
    stacks: Query<(
        Option<&EntityTarget<Session>>,
        Option<&CommandBarWorkDirectory>,
        Option<&SessionManagerFallback>,
    )>,
    sessions: Query<&SessionId, With<Session>>,
    mut commands: Commands,
) {
    let stack = event.stack;
    let (target, work_dir, fallback) = stacks.get(stack).unwrap_or((None, None, None));
    if event.manager_route {
        let captured = target.map(|t| SessionManagerFallback {
            session: Entity::from(*t),
            work_dir: work_dir.map(|work_dir| work_dir.0.clone()),
        });
        let mut entity = commands.entity(stack);
        if fallback.is_none()
            && let Some(captured) = captured.clone()
        {
            entity.insert(captured);
        }
        entity
            .remove::<EntityTarget<Session>>()
            .remove::<CommandBarWorkDirectory>();
        if !event.transitioning && captured.is_none() {
            entity.remove::<SessionManagerFallback>();
        }
    } else if let Some(Route::Session(id)) = &event.route {
        let mut restored = false;
        if target.is_none()
            && let Some(fallback) = fallback
            && sessions
                .get(fallback.session)
                .is_ok_and(|candidate| candidate == id)
        {
            let mut entity = commands.entity(stack);
            entity.insert(EntityTarget::<Session>::new(fallback.session));
            match fallback.work_dir.clone() {
                Some(work_dir) => {
                    entity.insert(CommandBarWorkDirectory(work_dir));
                }
                None => {
                    entity.remove::<CommandBarWorkDirectory>();
                }
            }
            entity.remove::<SessionManagerFallback>();
            restored = true;
        }
        if !event.transitioning && !restored && target.is_some() {
            commands.entity(stack).remove::<SessionManagerFallback>();
        }
    }
}

fn sync_manager_views(
    views: Query<(Entity, Ref<PageMetadata>, Has<SessionManagerView>), With<HostsPage>>,
    containers: Query<(Entity, Ref<PageMetadata>, Option<&Children>), Without<HostsPage>>,
    parents: Query<&ChildOf>,
    transitions: Query<(Entity, Ref<PageTransition>)>,
    mut removed_transitions: RemovedComponents<PageTransition>,
    mut commands: Commands,
) {
    let mut dirty = HashSet::new();
    for (entity, page, _) in &views {
        if page.is_changed() {
            dirty.insert(entity);
        }
    }
    for (_, page, children) in &containers {
        if page.is_changed()
            && let Some(children) = children
        {
            dirty.extend(children.iter().filter(|child| views.contains(*child)));
        }
    }
    for transition in transitions
        .iter()
        .filter_map(|(entity, tr)| tr.is_added().then_some(entity))
        .chain(removed_transitions.read())
    {
        let Ok(parent) = parents.get(transition) else {
            continue;
        };
        let Ok((_, _, Some(children))) = containers.get(parent.parent()) else {
            continue;
        };
        dirty.extend(children.iter().filter(|child| views.contains(*child)));
    }
    for entity in dirty {
        let Ok((entity, page, manager)) = views.get(entity) else {
            continue;
        };
        let stack = parents
            .get(entity)
            .ok()
            .map(ChildOf::parent)
            .filter(|parent| containers.contains(*parent));
        let container = stack.and_then(|stack| containers.get(stack).ok());
        let route = container.and_then(|(_, meta, _)| Route::try_from(meta.url.as_str()).ok());
        let target_manager = matches!(route.as_ref(), Some(Route::Manager));
        let transitioning = container
            .and_then(|(_, _, children)| children)
            .is_some_and(|children| children.iter().any(|child| transitions.contains(child)));
        if transitioning && !target_manager {
            if manager {
                commands.entity(entity).remove::<(
                    SessionManagerView,
                    SessionCatalogView,
                    SessionCatalogUiStateComponent,
                )>();
            }
            continue;
        }
        let manager_route = target_manager
            && matches!(
                Route::try_from(page.url.as_str()).ok(),
                Some(Route::Manager)
            );
        if let Some(stack) = stack {
            commands.trigger(SyncManagerFallback {
                stack,
                manager_route,
                transitioning,
                route,
            });
        }
        match (manager_route, manager) {
            (true, false) => {
                commands.entity(entity).try_insert(SessionManagerView);
            }
            (false, true) => {
                commands.entity(entity).remove::<SessionManagerView>();
            }
            _ => {}
        }
    }
}

fn rename(
    trigger: On<vmux_ecs::UiEvent<SessionsRename>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    views: Query<(
        Option<&NativeContext>,
        Option<(
            &EntityTarget<vmux_profile::ActiveProfile>,
            &vmux_contract::ProfileId,
        )>,
        Has<SessionManagerView>,
        Has<SessionView>,
        Option<&PageMetadata>,
        Option<&SessionScopeView>,
    )>,
    sessions: Query<(&SessionId, &vmux_ecs::Cwd), (With<Session>, Without<SessionDuplicate>)>,
    mut requests: MessageWriter<RenameRequest>,
) {
    let request = &trigger.event().payload;
    let Some((id, cwd)) = sessions.iter().find(|(s, _)| s.0 == request.id) else {
        return;
    };
    let current = profiles.single().ok();
    let Ok((context, binding, is_manager, is_chat, page, scope)) = views.get(trigger.event().page)
    else {
        return;
    };
    if context.is_some_and(|ctx| {
        *ctx != NativeContext::from((
            current.as_ref().map(|p| p.entity),
            current.as_ref().map(|p| &p.profile.0),
            current.as_ref().map(|p| &p.directories.0),
        ))
    }) {
        return;
    }
    if let Some((target, pid)) = binding {
        if !current
            .as_ref()
            .is_some_and(|p| p.entity == Entity::from(*target) && p.profile.0.id == pid.0)
        {
            return;
        }
    } else if is_manager {
        return;
    }
    let allowed = is_manager
        || (is_chat
            && page.is_some_and(
                |p| matches!(Route::try_from(p.url.as_str()).ok(), Some(Route::Session(s)) if s == *id),
            ))
        || scope.is_some_and(|s| !cwd.0.as_os_str().is_empty() && cwd.0.starts_with(&s.0));
    if !allowed {
        return;
    }
    requests.write(RenameRequest {
        id: id.clone(),
        name: request.name.clone(),
    });
}

fn update_description(
    trigger: On<vmux_ecs::UiEvent<SessionsDescriptionUpdate>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    views: Query<(
        Option<&NativeContext>,
        Option<(
            &EntityTarget<vmux_profile::ActiveProfile>,
            &vmux_contract::ProfileId,
        )>,
        Has<SessionManagerView>,
        Has<SessionView>,
        Option<&PageMetadata>,
        Option<&SessionScopeView>,
    )>,
    sessions: Query<(&SessionId, &vmux_ecs::Cwd), (With<Session>, Without<SessionDuplicate>)>,
    mut requests: MessageWriter<DescriptionUpdateRequest>,
) {
    let request = &trigger.event().payload;
    let Some((id, cwd)) = sessions.iter().find(|(s, _)| s.0 == request.id) else {
        return;
    };
    let current = profiles.single().ok();
    let Ok((context, binding, is_manager, is_chat, page, scope)) = views.get(trigger.event().page)
    else {
        return;
    };
    if context.is_some_and(|ctx| {
        *ctx != NativeContext::from((
            current.as_ref().map(|p| p.entity),
            current.as_ref().map(|p| &p.profile.0),
            current.as_ref().map(|p| &p.directories.0),
        ))
    }) {
        return;
    }
    if let Some((target, pid)) = binding {
        if !current
            .as_ref()
            .is_some_and(|p| p.entity == Entity::from(*target) && p.profile.0.id == pid.0)
        {
            return;
        }
    } else if is_manager {
        return;
    }
    let allowed = is_manager
        || (is_chat
            && page.is_some_and(
                |p| matches!(Route::try_from(p.url.as_str()).ok(), Some(Route::Session(s)) if s == *id),
            ))
        || scope.is_some_and(|s| !cwd.0.as_os_str().is_empty() && cwd.0.starts_with(&s.0));
    if !allowed {
        return;
    }
    requests.write(DescriptionUpdateRequest {
        id: id.clone(),
        description: request.description.clone(),
    });
}

fn ready(
    trigger: On<vmux_ecs::UiPageReady>,
    sources: CatalogSources,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    mut cache: Option<Single<&mut RepoInfoCache>>,
    plans: Query<(&SessionId, &PlanSnapshotProjection), With<Session>>,
    views: Query<(
        Has<PrewarmedPage>,
        Has<SessionManagerView>,
        Has<SessionView>,
        Option<&PageMetadata>,
        Option<&SessionScopeView>,
    )>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let Ok((spare, is_manager, is_chat, page, scope)) = views.get(target) else {
        return;
    };
    if spare || (!is_manager && !is_chat && scope.is_none()) {
        return;
    }
    let snapshot = sources.snapshot();
    let projects_root = projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(<&Path>::try_from)
        .ok();
    if is_manager {
        let repositories = SessionRepositories::from(super::RepositorySnapshot {
            catalog: &snapshot,
            projects_root,
            cache: cache.as_mut().map(|c| c.bypass_change_detection()),
        });
        commands.entity(target).insert(SessionCatalogView);
        commands.trigger(UiStateWrite::<SessionCatalogUiState>::from_event(
            target,
            &SessionCatalogUiStatePatch {
                catalog: Some(Box::new(snapshot.clone())),
                repositories: Some(Box::new(repositories)),
                loading: Some(sources.loading()),
            },
        ));
    }
    if is_chat && let Some(page) = page {
        let repositories = SessionRepositories::from(super::RepositorySnapshot {
            catalog: &snapshot,
            projects_root,
            cache: cache.as_mut().map(|c| c.bypass_change_detection()),
        });
        commands.entity(target).insert(SessionDetailView);
        let plan = match Route::try_from(page.url.as_str()).ok() {
            Some(Route::Session(id)) => plans
                .iter()
                .find_map(|(sid, plan)| (*sid == id).then(|| plan.0.clone())),
            _ => None,
        };
        let state = SessionDetailUiState::from(NavigationProjection {
            catalog: &snapshot,
            page,
            repos: &repositories,
            plan,
        });
        commands.trigger(vmux_ecs::UiEvent {
            page: target,
            payload: PageAddressPublish {
                address: PageAddress::from(SessionDetailAddress {
                    detail: &state,
                    url: page.url.clone(),
                }),
            },
        });
        commands.trigger(UiStateWrite::<SessionDetailUiState>::from_event(
            target, &state,
        ));
    }
    if let Some(scope) = scope {
        let state = SessionScopeUiState::from(ScopeProjection {
            path: &scope.0,
            catalog: &snapshot,
        });
        commands.trigger(UiStateWrite::<SessionScopeUiState>::from_event(
            target, &state,
        ));
    }
}

fn scope_projection(
    trigger: On<ScopeProjectionRequest>,
    owners: Query<(Has<SessionManagerView>, Has<SessionView>)>,
    sources: CatalogSources,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    mut commands: Commands,
) {
    let target = trigger.event().webview;
    let Some(cwd) = &trigger.event().cwd else {
        commands
            .entity(target)
            .remove::<(SessionScopeView, SessionScopeUiStateComponent)>();
        if owners
            .get(target)
            .is_ok_and(|(manager, chat)| !manager && !chat)
        {
            commands.entity(target).remove::<SessionCatalogView>();
        }
        return;
    };
    let current = profiles.single().ok();
    commands.entity(target).insert((
        SessionScopeView(cwd.clone()),
        NativeContext::from((
            current.as_ref().map(|profile| profile.entity),
            current.as_ref().map(|profile| &profile.profile.0),
            current.as_ref().map(|profile| &profile.directories.0),
        )),
    ));
    let snapshot = sources.snapshot();
    let state = SessionScopeUiState::from(ScopeProjection {
        path: cwd,
        catalog: &snapshot,
    });
    commands.trigger(UiStateWrite::<SessionScopeUiState>::from_event(
        target, &state,
    ));
}
