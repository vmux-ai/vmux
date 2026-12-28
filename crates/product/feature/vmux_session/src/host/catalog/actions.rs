use std::collections::HashSet;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::page::HostsPage;
use vmux_ecs::{PageMetadata, PageOpenRequest, PageOpenTarget, PageTransition, UiStateWrite};
use vmux_session::{DescriptionUpdateRequest, RenameRequest, Route};

use super::super::session::SessionView;
use super::ManagerSyncSet;
use super::queries::{
    CatalogContent, CatalogEntities, CatalogViews, ManagerChanges, ManagerLocations,
    ScopeProjectionRequest, SessionCatalogUiStateComponent, SessionCatalogView, SessionDetailView,
    SessionManagerView, SessionScopeUiStateComponent, SessionScopeView,
};
use crate::event::{SessionsDescriptionUpdate, SessionsOpen, SessionsRename};
use crate::state::{
    SessionCatalogUiState, SessionCatalogUiStatePatch, SessionDetailUiState, SessionScopeUiState,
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
            .add_systems(Update, sync_manager_views.in_set(ManagerSyncSet));
    }
}

fn open(
    trigger: On<vmux_ecs::UiEvent<SessionsOpen>>,
    views: Query<&ChildOf, With<SessionView>>,
    entities: CatalogEntities,
    mut opens: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(parent) = views.get(webview) else {
        return;
    };
    if let Some(session) = entities.local(&trigger.event().payload.id) {
        opens.write(PageOpenRequest {
            target: PageOpenTarget::Stack(parent.parent()),
            url: Route::Session(session.id.clone()).url("vmux"),
            request_id: None,
        });
        return;
    }
    let Some(source) = entities.provider(&trigger.event().payload.id) else {
        return;
    };
    commands.trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: crate::event::ResumeSession {
            kind: source.kind.0.clone(),
            sid: source.id.0.clone(),
            cwd: source.cwd.0.to_string_lossy().into_owned(),
            open: Some(vmux_api::open_target::OpenTarget::InPlace),
        },
    });
}

fn address_request(
    event: On<vmux_contract::page::AddressIntentRequest>,
    views: Query<(), With<SessionView>>,
    mut commands: Commands,
) {
    if !views.contains(event.entity) {
        return;
    }
    if let vmux_api::address::AddressIntent::Session { id } = &event.intent {
        commands.trigger(vmux_ecs::UiEvent {
            page: event.entity,
            payload: SessionsOpen { id: id.clone() },
        });
    }
}

fn sync_manager_views(
    views: Query<(Entity, &PageMetadata, Has<SessionManagerView>), With<HostsPage>>,
    mut changes: ManagerChanges,
    locations: ManagerLocations,
    children: Query<&Children>,
    transitions: Query<(), With<PageTransition>>,
    mut commands: Commands,
) {
    let mut dirty = HashSet::new();
    dirty.extend(changes.changed_views.iter());
    for container in &changes.changed_containers {
        if let Ok(children) = children.get(container) {
            dirty.extend(children.iter().filter(|child| views.contains(*child)));
        }
    }
    for transition in changes
        .added_transitions
        .iter()
        .chain(changes.removed_transitions.read())
    {
        let Ok(parent) = locations.parents.get(transition) else {
            continue;
        };
        let Ok(children) = children.get(parent.parent()) else {
            continue;
        };
        dirty.extend(children.iter().filter(|child| views.contains(*child)));
    }
    for entity in dirty {
        let Ok((entity, page, manager)) = views.get(entity) else {
            continue;
        };
        let stack = locations
            .parents
            .get(entity)
            .ok()
            .map(ChildOf::parent)
            .filter(|parent| locations.page_containers.contains(*parent));
        let route = stack
            .and_then(|stack| locations.page_containers.get(stack).ok())
            .and_then(|page| Route::parse(&page.url));
        let target_manager = matches!(route.as_ref(), Some(Route::Manager));
        let transitioning = stack
            .and_then(|stack| children.get(stack).ok())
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
        let manager_route =
            target_manager && matches!(Route::parse(&page.url), Some(Route::Manager));
        if let Some(stack) = stack {
            locations.sync_stack_fallback(
                stack,
                manager_route,
                transitioning,
                route.as_ref(),
                &mut commands,
            );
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
    views: CatalogViews,
    entities: CatalogEntities,
    mut requests: MessageWriter<RenameRequest>,
) {
    let request = &trigger.event().payload;
    let Some(target) = entities.local(&request.id) else {
        return;
    };
    let id = target.id;
    if !views.can_mutate(trigger.event().page, Some(id), &target.cwd.0) {
        return;
    }
    requests.write(RenameRequest {
        id: id.clone(),
        name: request.name.clone(),
    });
}

fn update_description(
    trigger: On<vmux_ecs::UiEvent<SessionsDescriptionUpdate>>,
    views: CatalogViews,
    entities: CatalogEntities,
    mut requests: MessageWriter<DescriptionUpdateRequest>,
) {
    let request = &trigger.event().payload;
    let Some(target) = entities.local(&request.id) else {
        return;
    };
    let id = target.id;
    if !views.can_mutate(trigger.event().page, Some(id), &target.cwd.0) {
        return;
    }
    requests.write(DescriptionUpdateRequest {
        id: id.clone(),
        description: request.description.clone(),
    });
}

fn ready(
    trigger: On<vmux_ecs::UiPageReady>,
    mut content: CatalogContent,
    spares: Query<(), With<vmux_ecs::page::PrewarmedPage>>,
    views: CatalogViews,
    pages: Query<&PageMetadata>,
    scopes: Query<&SessionScopeView>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    if spares.contains(target) {
        return;
    }
    let is_manager = views.manager_contains(target);
    let is_chat = views.chats.contains(target);
    let scope = scopes.get(target).ok();
    if !is_manager && !is_chat && scope.is_none() {
        return;
    }
    let snapshot = content.sources.snapshot();
    if is_manager {
        let repositories = content.project_repositories(&snapshot);
        commands.entity(target).insert(SessionCatalogView);
        commands.trigger(UiStateWrite::<SessionCatalogUiState>::from_event(
            target,
            &SessionCatalogUiStatePatch {
                catalog: Some(Box::new(snapshot.clone())),
                repositories: Some(Box::new(repositories)),
                loading: Some(content.providers.loading()),
            },
        ));
    }
    if is_chat && let Ok(page) = pages.get(target) {
        let repositories = content.project_repositories(&snapshot);
        commands.entity(target).insert(SessionDetailView);
        let plan = match Route::parse(&page.url) {
            Some(Route::Session(id)) => content.plans.snapshot(&id.0),
            _ => None,
        };
        let state =
            super::publish::NavigationProjection(&snapshot).detail(page, &repositories, plan);
        commands.trigger(vmux_ecs::UiEvent {
            page: target,
            payload: vmux_api::address::PageAddressPublish {
                address: crate::state::SessionDetailAddress(&state).build(page.url.clone()),
            },
        });
        commands.trigger(UiStateWrite::<SessionDetailUiState>::from_event(
            target, &state,
        ));
    }
    if let Some(scope) = scope {
        let state = super::publish::ScopeProjection(&scope.0).project(&snapshot);
        commands.trigger(UiStateWrite::<SessionScopeUiState>::from_event(
            target, &state,
        ));
    }
}

fn scope_projection(
    trigger: On<ScopeProjectionRequest>,
    owners: Query<(Has<SessionManagerView>, Has<SessionView>)>,
    sources: crate::catalog::CatalogSources,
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
        crate::provider::NativeContext::capture(
            current.as_ref().map(|profile| profile.entity),
            current.as_ref().map(|profile| &profile.profile.0),
            current.as_ref().map(|profile| &profile.directories.0),
        ),
    ));
    let state = super::publish::ScopeProjection(cwd).project(&sources.snapshot());
    commands.trigger(UiStateWrite::<SessionScopeUiState>::from_event(
        target, &state,
    ));
}
