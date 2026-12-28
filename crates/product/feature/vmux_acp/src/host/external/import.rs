use crate::AgentSettings;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::chat::ResumeSession;
use vmux_api::open_target::{OpenTarget, PaneOpenMode};
use vmux_contract::layout::{TabLayoutSpawnContent, TabLayoutSpawnRequest};
use vmux_contract::session::provider::{
    Destination as ResumeDestination, Entries as ProviderEntries, Import, ImportRequested,
    Imported, Opened, Opening,
};
use vmux_contract::session::surface::SessionView;
use vmux_contract::session::{
    AgentFamily, AgentId, ProviderKind, ProviderSessionId, ProviderSessionTombstones, Route,
    Session, SessionDuplicate, SessionId,
};
use vmux_ecs::page::PageReady;
use vmux_ecs::{PageOpenRequest, PageOpenTarget, PipelinePlugin, PresentSet};

use crate::AcpSessionId;
use crate::host::acp::installed::InstalledAgent;
use crate::host::acp::registry::RegistryAgent;

pub(super) struct ImportPlugin;

impl Plugin for ImportPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_message::<PageOpenRequest>()
            .add_message::<TabLayoutSpawnRequest>()
            .add_observer(open)
            .add_observer(opening)
            .add_observer(imported)
            .add_systems(
                PostUpdate,
                (resume_sources, publish_provider_status)
                    .chain()
                    .in_set(PresentSet::ProjectUi),
            );
        <AgentSettings as vmux_feature::settings::SettingsSection>::ensure_in(app.world_mut());
    }
}

#[derive(SystemParam)]
struct ResumeDispatch<'w> {
    opens: MessageWriter<'w, PageOpenRequest>,
    tabs: MessageWriter<'w, TabLayoutSpawnRequest>,
    imports: MessageWriter<'w, ImportRequested>,
}

impl ResumeDispatch<'_> {
    fn open(&mut self, destination: ResumeDestination, url: String) {
        if destination.open == OpenTarget::InNewTab
            && let (Some(space), Some(window)) = (destination.space, destination.window)
        {
            self.tabs.write(TabLayoutSpawnRequest {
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
        let target = match destination.open {
            OpenTarget::InNewStack => destination
                .pane
                .map(PageOpenTarget::NewStackInPane)
                .unwrap_or(PageOpenTarget::NewStack),
            OpenTarget::InPane {
                mode: PaneOpenMode::NewStack,
                ..
            } => destination
                .pane
                .map(PageOpenTarget::NewStackInPane)
                .unwrap_or(PageOpenTarget::NewStack),
            OpenTarget::InPlace
            | OpenTarget::InPane {
                mode: PaneOpenMode::InPlace,
                ..
            }
            | OpenTarget::InNewTab
            | OpenTarget::InNewSpace => PageOpenTarget::Stack(destination.stack),
        };
        self.opens.write(PageOpenRequest {
            target,
            url,
            request_id: None,
        });
    }
}

#[derive(SystemParam)]
struct DestinationLookup<'w, 's> {
    parents: Query<'w, 's, &'static ChildOf>,
    panes: Query<'w, 's, (), With<vmux_contract::layout::pane::Pane>>,
    spaces: vmux_contract::layout::space::SpaceHierarchy<'w, 's>,
    windows: vmux_contract::layout::window::WindowHierarchy<'w, 's>,
}

impl DestinationLookup<'_, '_> {
    fn resolve(&self, origin: Entity, open: Option<OpenTarget>) -> Option<ResumeDestination> {
        let stack = self.parents.get(origin).ok()?.parent();
        Some(ResumeDestination {
            origin,
            stack,
            pane: self
                .parents
                .get(stack)
                .ok()
                .map(ChildOf::parent)
                .filter(|pane| self.panes.contains(*pane)),
            space: self.spaces.get(origin),
            window: self.windows.get(origin),
            open: open.unwrap_or_default(),
        })
    }
}

fn open(
    trigger: On<vmux_ecs::UiEvent<ResumeSession>>,
    destinations: DestinationLookup,
    catalog: ProviderEntries,
    agents: AgentCatalog,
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
    tombstones: ProviderSessionTombstones,
    mut dispatch: ResumeDispatch,
) {
    let request = &trigger.event().payload;
    if !request.kind.starts_with("acp:") {
        return;
    }
    if tombstones.contains(&request.kind, &request.sid) {
        return;
    }
    let Some(destination) = destinations.resolve(trigger.event().page, request.open) else {
        return;
    };
    let family = AgentFamily::of(request.kind.trim_start_matches("acp:"));
    if let Some((id, _, _, _, _)) =
        existing
            .iter()
            .find(|(_, agent, resume, kind, provider_sid)| {
                (AgentFamily::of(&agent.0) == family
                    || kind.is_some_and(|kind| {
                        AgentFamily::of(kind.0.trim_start_matches("acp:")) == family
                    }))
                    && (provider_sid.is_some_and(|sid| sid.0 == request.sid)
                        || resume.is_some_and(|resume| resume.0 == request.sid))
            })
    {
        dispatch.open(destination, Route::Session(id.clone()).url("vmux"));
        return;
    }
    let Some(source) = catalog.resolve(&request.kind, &request.sid) else {
        return;
    };
    dispatch.imports.write(ImportRequested {
        entry: source.entity,
        agent: agents.resolve(&source.agent.0),
        destination,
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
            Without<vmux_contract::layout::surface::SurfaceBlocked>,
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
        let Some(Route::Provider { kind, sid }) = Route::parse(&page.url) else {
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
        let family = AgentFamily::of(kind.trim_start_matches("acp:"));
        let existing = sessions
            .iter()
            .any(|(agent, resume, source_kind, source_sid)| {
                (AgentFamily::of(&agent.0) == family
                    || source_kind.is_some_and(|source| {
                        AgentFamily::of(source.0.trim_start_matches("acp:")) == family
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
    published: Query<&vmux_ecs::UiState<vmux_contract::session::state::SessionDetailUiState>>,
    mut commands: Commands,
) {
    for (view, status, kind, sid) in &pages {
        let pending = vmux_contract::session::state::PendingProvider {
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
        commands.trigger(vmux_ecs::UiStateWrite::<
            vmux_contract::session::state::SessionDetailUiState,
        >::from_event(
            view,
            &vmux_contract::session::state::SessionDetailUiState {
                pending_provider: Some(pending),
                ..Default::default()
            },
        ));
    }
}

fn opening(
    event: On<Opening>,
    imports: Query<(&SessionId, &ResumeDestination, &vmux_ecs::OperationState), With<Import>>,
    mut dispatch: ResumeDispatch,
) {
    let Ok((id, destination, state)) = imports.get(event.entity) else {
        return;
    };
    if matches!(
        state,
        vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
    ) {
        dispatch.open(*destination, Route::Session(id.clone()).url("vmux"));
    }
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
    mut dispatch: ResumeDispatch,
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
    if opened.is_none() {
        dispatch.open(*destination, Route::Session(id.clone()).url("vmux"));
    }
}

#[derive(SystemParam)]
struct AgentCatalog<'w, 's> {
    settings: Query<'w, 's, &'static AgentSettings>,
    registry: Query<'w, 's, &'static RegistryAgent>,
    installed: Query<'w, 's, &'static RegistryAgent, With<InstalledAgent>>,
}

impl AgentCatalog<'_, '_> {
    fn resolve(&self, source: &str) -> AgentId {
        let family = AgentFamily::of(source);
        if let Some(agent) = self.installed.iter().find(|agent| agent.id == source) {
            return AgentId(agent.id.clone());
        }
        let settings = self.settings.iter().next();
        if let Some(config) = settings.and_then(|s| s.acp.iter().find(|config| config.id == source))
        {
            return AgentId(config.id.clone());
        }
        if let Some(agent) = self
            .installed
            .iter()
            .find(|agent| AgentFamily::of(&agent.id) == family)
        {
            return AgentId(agent.id.clone());
        }
        if let Some(config) = settings.and_then(|s| {
            s.acp
                .iter()
                .find(|config| AgentFamily::of(&config.id) == family)
        }) {
            return AgentId(config.id.clone());
        }
        if let Some(agent) = self
            .registry
            .iter()
            .find(|agent| AgentFamily::of(&agent.id) == family)
        {
            return AgentId(agent.id.clone());
        }
        AgentId(source.to_string())
    }
}
