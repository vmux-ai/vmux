use crate::AgentSettings;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::chat::ResumeSession;
use vmux_api::open_target::{OpenTarget, PaneOpenMode};
use vmux_api::session::SessionRouteUrl;
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::space::SpaceHierarchy;
use vmux_contract::layout::surface::SurfaceBlocked;
use vmux_contract::layout::window::WindowHierarchy;
use vmux_contract::layout::{TabLayoutSpawnContent, TabLayoutSpawnRequest};
use vmux_contract::session::provider::{
    Destination as ResumeDestination, Entries as ProviderEntries, Import, ImportRequested,
    Imported, Opened, Opening,
};
use vmux_contract::session::state::{PendingProvider, SessionDetailUiState};
use vmux_contract::session::surface::SessionView;
use vmux_contract::session::{
    AgentFamily, AgentId, ProviderKind, ProviderSessionId, ProviderSessionTombstones, Route,
    Session, SessionDuplicate, SessionId,
};
use vmux_ecs::page::PageReady;
use vmux_ecs::{PageOpenRequest, PageOpenTarget, PipelinePlugin, PresentSet};
use vmux_manifest::settings::SettingsSection;

use crate::AcpSessionId;
use crate::host::acp::installed::InstalledAgent;
use crate::host::acp::registry::RegistryAgent;

pub(super) struct ImportPlugin;

impl Plugin for ImportPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_message::<PageOpenRequest>()
            .add_message::<TabLayoutSpawnRequest>()
            .add_observer(open_existing)
            .add_observer(request_resume)
            .add_observer(queue_resume)
            .add_observer(opening)
            .add_observer(imported)
            .add_systems(
                PostUpdate,
                (resume_sources, publish_provider_status)
                    .chain()
                    .in_set(PresentSet::ProjectUi),
            );
        <AgentSettings as SettingsSection>::ensure_in(app.world_mut());
    }
}

#[derive(Event)]
struct ResolveResumeAgent {
    entry: Entity,
    source_agent: String,
    destination: ResumeDestination,
}

fn open_existing(
    trigger: On<vmux_ecs::UiEvent<ResumeSession>>,
    nodes: Query<(Option<&ChildOf>, Has<Pane>)>,
    spaces: SpaceHierarchy,
    windows: WindowHierarchy,
    tombstones: ProviderSessionTombstones,
    existing: Query<
        (
            &SessionId,
            &AgentId,
            Option<&AcpSessionId>,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
        ),
        (With<Session>, Without<SessionDuplicate>),
    >,
    mut opens: MessageWriter<PageOpenRequest>,
    mut tabs: MessageWriter<TabLayoutSpawnRequest>,
) {
    let request = &trigger.event().payload;
    if !request.kind.starts_with("acp:") || tombstones.contains(&request.kind, &request.sid) {
        return;
    }
    let origin = trigger.event().page;
    let Ok((Some(stack_parent), _)) = nodes.get(origin) else {
        return;
    };
    let stack = stack_parent.parent();
    let pane = nodes
        .get(stack)
        .ok()
        .and_then(|(parent, _)| parent.map(ChildOf::parent))
        .filter(|pane| nodes.get(*pane).is_ok_and(|(_, is_pane)| is_pane));
    let destination = ResumeDestination {
        origin,
        stack,
        pane,
        space: spaces.get(origin),
        window: windows.get(origin),
        open: request.open.unwrap_or_default(),
    };
    let family = AgentFamily::from(request.kind.trim_start_matches("acp:"));
    let Some((id, _, _, _, _)) = existing
        .iter()
        .find(|(_, agent, resume, kind, provider_sid)| {
            (AgentFamily::from(agent.0.as_str()) == family
                || kind.is_some_and(|kind| {
                    AgentFamily::from(kind.0.trim_start_matches("acp:")) == family
                }))
                && (provider_sid.is_some_and(|sid| sid.0 == request.sid)
                    || resume.is_some_and(|resume| resume.0 == request.sid))
        })
    else {
        return;
    };
    let url = String::from(SessionRouteUrl(&Route::Session(id.clone()), "vmux"));
    if destination.open == OpenTarget::InNewTab
        && let (Some(space), Some(window)) = (destination.space, destination.window)
    {
        tabs.write(TabLayoutSpawnRequest {
            space,
            primary_window: window,
            name: None,
            startup_dir: None,
            content: TabLayoutSpawnContent::from((url, None)),
            clear_pending_stack: true,
            focus: true,
            retire_tab: None,
        });
        return;
    }
    let target = if matches!(
        destination.open,
        OpenTarget::InNewStack
            | OpenTarget::InPane {
                mode: PaneOpenMode::NewStack,
                ..
            }
    ) {
        destination
            .pane
            .map_or(PageOpenTarget::NewStack, PageOpenTarget::NewStackInPane)
    } else {
        PageOpenTarget::Stack(destination.stack)
    };
    opens.write(PageOpenRequest {
        target,
        url,
        request_id: None,
    });
}

fn request_resume(
    trigger: On<vmux_ecs::UiEvent<ResumeSession>>,
    nodes: Query<(Option<&ChildOf>, Has<Pane>)>,
    spaces: SpaceHierarchy,
    windows: WindowHierarchy,
    tombstones: ProviderSessionTombstones,
    existing: Query<
        (
            &AgentId,
            Option<&AcpSessionId>,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
        ),
        (With<Session>, Without<SessionDuplicate>),
    >,
    catalog: ProviderEntries,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    if !request.kind.starts_with("acp:") || tombstones.contains(&request.kind, &request.sid) {
        return;
    }
    let origin = trigger.event().page;
    let Ok((Some(stack_parent), _)) = nodes.get(origin) else {
        return;
    };
    let stack = stack_parent.parent();
    let pane = nodes
        .get(stack)
        .ok()
        .and_then(|(parent, _)| parent.map(ChildOf::parent))
        .filter(|pane| nodes.get(*pane).is_ok_and(|(_, is_pane)| is_pane));
    let destination = ResumeDestination {
        origin,
        stack,
        pane,
        space: spaces.get(origin),
        window: windows.get(origin),
        open: request.open.unwrap_or_default(),
    };
    let family = AgentFamily::from(request.kind.trim_start_matches("acp:"));
    let already_open = existing.iter().any(|(agent, resume, kind, provider_sid)| {
        (AgentFamily::from(agent.0.as_str()) == family
            || kind
                .is_some_and(|kind| AgentFamily::from(kind.0.trim_start_matches("acp:")) == family))
            && (provider_sid.is_some_and(|sid| sid.0 == request.sid)
                || resume.is_some_and(|resume| resume.0 == request.sid))
    });
    if already_open {
        return;
    }
    let Some(source) = catalog.resolve(&request.kind, &request.sid) else {
        return;
    };
    commands.trigger(ResolveResumeAgent {
        entry: source.entity,
        source_agent: source.agent.0.clone(),
        destination,
    });
}

fn queue_resume(
    trigger: On<ResolveResumeAgent>,
    settings: Query<&AgentSettings>,
    registry: Query<&RegistryAgent>,
    installed: Query<&RegistryAgent, With<InstalledAgent>>,
    mut imports: MessageWriter<ImportRequested>,
) {
    let event = trigger.event();
    let source = event.source_agent.as_str();
    let family = AgentFamily::from(source);
    let settings = settings.iter().next();
    let agent = if let Some(agent) = installed.iter().find(|agent| agent.id == source) {
        AgentId(agent.id.clone())
    } else if let Some(config) =
        settings.and_then(|s| s.acp.iter().find(|config| config.id == source))
    {
        AgentId(config.id.clone())
    } else if let Some(agent) = installed
        .iter()
        .find(|agent| AgentFamily::from(agent.id.as_str()) == family)
    {
        AgentId(agent.id.clone())
    } else if let Some(config) = settings.and_then(|s| {
        s.acp
            .iter()
            .find(|config| AgentFamily::from(config.id.as_str()) == family)
    }) {
        AgentId(config.id.clone())
    } else if let Some(agent) = registry
        .iter()
        .find(|agent| AgentFamily::from(agent.id.as_str()) == family)
    {
        AgentId(agent.id.clone())
    } else {
        AgentId(source.to_string())
    };
    imports.write(ImportRequested {
        entry: event.entry,
        agent,
        destination: event.destination,
    });
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct ProviderResumePending;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub(super) struct ProviderResumeStatus {
    pub(super) failed: bool,
}

fn resume_sources(
    views: Populated<
        (
            Entity,
            &vmux_ecs::PageMetadata,
            Has<ProviderResumePending>,
            Option<&ProviderResumeStatus>,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
        ),
        (
            With<SessionView>,
            With<PageReady>,
            With<vmux_ecs::KeyboardOwner>,
            Without<SurfaceBlocked>,
        ),
    >,
    catalog: ProviderEntries,
    sessions: Query<
        (
            &AgentId,
            Option<&AcpSessionId>,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
        ),
        (With<Session>, Without<SessionDuplicate>),
    >,
    tombstones: ProviderSessionTombstones,
    mut commands: Commands,
) {
    for (view, page, pending, status, page_kind, page_sid) in &views {
        let Some(Route::Provider { kind, sid }) = Route::try_from(page.url.as_str()).ok() else {
            if pending || status.is_some() {
                commands.entity(view).remove::<(
                    ProviderResumePending,
                    ProviderResumeStatus,
                    ProviderKind,
                    ProviderSessionId,
                )>();
            }
            continue;
        };
        let current = page_kind.is_some_and(|current| current.0 == kind)
            && page_sid.is_some_and(|current| current.0 == sid);
        if pending && current {
            continue;
        }
        let family = AgentFamily::from(kind.trim_start_matches("acp:"));
        let existing = sessions
            .iter()
            .any(|(agent, resume, source_kind, source_sid)| {
                (AgentFamily::from(agent.0.as_str()) == family
                    || source_kind.is_some_and(|source| {
                        AgentFamily::from(source.0.trim_start_matches("acp:")) == family
                    }))
                    && (resume.is_some_and(|resume| resume.0 == sid)
                        || source_sid.is_some_and(|source| source.0 == sid))
            });
        let source = catalog.resolve(&kind, &sid);
        let cwd = source
            .as_ref()
            .and_then(|source| source.cwd.0.canonicalize().ok())
            .filter(|cwd| cwd.is_dir());
        let removed = tombstones.contains(&kind, &sid);
        let ready = !removed && (existing || cwd.is_some());
        let failed = removed || !ready && !catalog.loading();
        let next = ProviderResumeStatus { failed };
        if !current || status != Some(&next) {
            commands.entity(view).insert((
                ProviderKind(kind.clone()),
                ProviderSessionId(sid.clone()),
                next,
            ));
        }
        if !ready {
            continue;
        }
        commands.entity(view).insert(ProviderResumePending);
        commands.trigger(vmux_ecs::UiEvent {
            page: view,
            payload: ResumeSession {
                kind: source.map_or(kind, |source| source.kind.0.clone()),
                sid,
                cwd: cwd
                    .map(|cwd| cwd.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                open: Some(OpenTarget::InPlace),
            },
        });
    }
}

fn publish_provider_status(
    pages: Populated<
        (
            Entity,
            &ProviderResumeStatus,
            &ProviderKind,
            &ProviderSessionId,
        ),
        With<SessionView>,
    >,
    published: Query<&vmux_ecs::UiState<SessionDetailUiState>>,
    mut commands: Commands,
) {
    for (view, status, kind, sid) in &pages {
        let pending = PendingProvider {
            kind: kind.0.clone(),
            sid: sid.0.clone(),
            failed: status.failed,
        };
        if published
            .get(view)
            .ok()
            .and_then(|state| state.retained.as_ref())
            .is_some_and(|state| state.pending_provider.as_ref() == Some(&pending))
        {
            continue;
        }
        commands.trigger(vmux_ecs::UiStateWrite::<SessionDetailUiState>::from_event(
            view,
            &SessionDetailUiState {
                pending_provider: Some(pending),
                ..Default::default()
            },
        ));
    }
}

fn opening(
    event: On<Opening>,
    imports: Query<(&SessionId, &ResumeDestination, &vmux_ecs::OperationState), With<Import>>,
    mut opens: MessageWriter<PageOpenRequest>,
    mut tabs: MessageWriter<TabLayoutSpawnRequest>,
) {
    let Ok((id, destination, state)) = imports.get(event.entity) else {
        return;
    };
    if !matches!(
        state,
        vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
    ) {
        return;
    }
    let url = String::from(SessionRouteUrl(&Route::Session(id.clone()), "vmux"));
    if destination.open == OpenTarget::InNewTab
        && let (Some(space), Some(window)) = (destination.space, destination.window)
    {
        tabs.write(TabLayoutSpawnRequest {
            space,
            primary_window: window,
            name: None,
            startup_dir: None,
            content: TabLayoutSpawnContent::from((url, None)),
            clear_pending_stack: true,
            focus: true,
            retire_tab: None,
        });
        return;
    }
    let target = if matches!(
        destination.open,
        OpenTarget::InNewStack
            | OpenTarget::InPane {
                mode: PaneOpenMode::NewStack,
                ..
            }
    ) {
        destination
            .pane
            .map_or(PageOpenTarget::NewStack, PageOpenTarget::NewStackInPane)
    } else {
        PageOpenTarget::Stack(destination.stack)
    };
    opens.write(PageOpenRequest {
        target,
        url,
        request_id: None,
    });
}

fn imported(
    event: On<Imported>,
    imports: Query<
        (
            &SessionId,
            &ResumeDestination,
            Option<&Opened>,
            &vmux_ecs::OperationState,
        ),
        With<Import>,
    >,
    sessions: Query<&ProviderSessionId, With<Session>>,
    mut opens: MessageWriter<PageOpenRequest>,
    mut tabs: MessageWriter<TabLayoutSpawnRequest>,
    mut commands: Commands,
) {
    let Ok((id, destination, opened, state)) = imports.get(event.operation) else {
        return;
    };
    if *state != vmux_ecs::OperationState::Succeeded {
        return;
    }
    let Ok(sid) = sessions.get(event.entity) else {
        return;
    };
    commands
        .entity(event.entity)
        .insert(AcpSessionId(sid.0.clone()));
    if opened.is_some() {
        return;
    }
    let url = String::from(SessionRouteUrl(&Route::Session(id.clone()), "vmux"));
    if destination.open == OpenTarget::InNewTab
        && let (Some(space), Some(window)) = (destination.space, destination.window)
    {
        tabs.write(TabLayoutSpawnRequest {
            space,
            primary_window: window,
            name: None,
            startup_dir: None,
            content: TabLayoutSpawnContent::from((url, None)),
            clear_pending_stack: true,
            focus: true,
            retire_tab: None,
        });
        return;
    }
    let target = if matches!(
        destination.open,
        OpenTarget::InNewStack
            | OpenTarget::InPane {
                mode: PaneOpenMode::NewStack,
                ..
            }
    ) {
        destination
            .pane
            .map_or(PageOpenTarget::NewStack, PageOpenTarget::NewStackInPane)
    } else {
        PageOpenTarget::Stack(destination.stack)
    };
    opens.write(PageOpenRequest {
        target,
        url,
        request_id: None,
    });
}
