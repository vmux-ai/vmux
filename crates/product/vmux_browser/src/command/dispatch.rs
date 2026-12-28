use super::{
    NavigationOperation, NavigationRequest, NavigationTargetKind, OpenRequest, ShowDevToolsRequest,
    StopLoadingRequested, ZoomChange, ZoomRequest,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::VmuxRoute;
use vmux_api::deep_link::DeepLinkIntent;
use vmux_cef::prelude::*;
use vmux_contract::event::DeepLinkReceived;
use vmux_contract::layout::space::{FocusedSpace, Space, SpaceHierarchy};
use vmux_contract::layout::stack::{FocusedStack, LayoutFocus, Stack};
use vmux_contract::layout::surface::{Browser, StackSurface, SurfaceBlocked, SurfaceCancelRequest};
use vmux_contract::layout::tab::{Retiring, Tab};
use vmux_contract::layout::window::{WindowHierarchy, WindowScope};
use vmux_contract::page::{
    HandlesPaneFontZoom, HandlesPaneRestart, PaneFontZoomChange, PaneFontZoomRequest,
    PaneRestartRequest,
};
use vmux_contract::terminal::Terminal;
use vmux_ecs::{
    Active, DomainSet, PageOpenRequest, PageOpenTarget, PipelinePlugin,
    page::{HostHistoryDelta, HostHistoryStep},
};

pub(super) struct CommandDispatchPlugin;

impl Plugin for CommandDispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_message::<HostHistoryStep>()
            .add_message::<NavigationRequest>()
            .add_message::<OpenRequest>()
            .add_message::<PageOpenRequest>()
            .add_message::<ZoomRequest>()
            .add_message::<ShowDevToolsRequest>()
            .add_message::<PaneFontZoomRequest>()
            .add_message::<PaneRestartRequest>()
            .add_observer(stop_loading)
            .add_observer(on_deep_link)
            .add_systems(
                Update,
                (
                    initialize_gestures,
                    handle_navigation_requests,
                    handle_open_requests,
                    handle_zoom_requests,
                    show_dev_tools,
                )
                    .chain()
                    .in_set(DomainSet::Domain),
            );
    }
}

#[derive(SystemParam)]
struct BrowserRequestTarget<'w, 's> {
    focus: FocusedStack<'w, 's>,
    users: Query<'w, 's, (), With<vmux_contract::team::User>>,
    focused_space: FocusedSpace<'w, 's>,
    hierarchy: WindowHierarchy<'w, 's>,
    scope: WindowScope<'w, 's>,
    space_hierarchy: SpaceHierarchy<'w, 's>,
    spaces: Query<'w, 's, &'static vmux_contract::EffectiveStartupUrl, With<Space>>,
    active_tabs:
        Query<'w, 's, (Entity, &'static ChildOf), (With<Tab>, With<Active>, Without<Retiring>)>,
    layout: LayoutFocus<'w, 's>,
    stacks: Query<'w, 's, (), (With<Stack>, Without<Retiring>)>,
    parents: Query<'w, 's, &'static ChildOf>,
    surfaces: StackSurface<'w, 's>,
}

impl BrowserRequestTarget<'_, '_> {
    fn stack(&self, origin: Entity) -> Option<Entity> {
        if origin != Entity::PLACEHOLDER && !self.users.contains(origin) {
            self.hierarchy.get(origin)?;
            let space = self.scope.current_space(origin)?;
            if self
                .space_hierarchy
                .get(origin)
                .is_some_and(|origin_space| origin_space != space)
            {
                return None;
            }
            let tab = self
                .active_tabs
                .iter()
                .find(|(_, parent)| parent.parent() == space)
                .map(|(tab, _)| tab);
            return self
                .layout
                .resolve(tab)
                .2
                .filter(|stack| self.stacks.contains(*stack));
        }
        self.focus
            .stack
            .filter(|stack| self.stacks.contains(*stack))
    }

    fn startup_url(&self, origin: Entity) -> Option<&str> {
        if origin != Entity::PLACEHOLDER && !self.users.contains(origin) {
            self.hierarchy.get(origin)?;
            let space = self.scope.current_space(origin)?;
            return self.spaces.get(space).ok().map(|url| url.0.as_str());
        }
        self.focused_space.startup_url()
    }
}

impl BrowserRequestTarget<'_, '_> {
    fn navigation_stack(&self, kind: NavigationTargetKind, target: Entity) -> Option<Entity> {
        match kind {
            NavigationTargetKind::Origin => self.stack(target),
            NavigationTargetKind::Surface => {
                let stack = self.parents.get(target).ok()?.parent();
                if !self.stacks.contains(stack) || !self.surfaces.is_current(stack, target) {
                    return None;
                }
                if let Some(space) = self.space_hierarchy.get(target)
                    && self.scope.current_space(target) != Some(space)
                {
                    return None;
                }
                Some(stack)
            }
        }
    }
}

#[derive(Component, Default)]
pub(super) struct HistoryGestureCooldown(pub(super) Option<std::time::Instant>);

fn initialize_gestures(
    stacks: Populated<Entity, (With<Stack>, Without<HistoryGestureCooldown>)>,
    mut commands: Commands,
) {
    for stack in &stacks {
        commands
            .entity(stack)
            .insert(HistoryGestureCooldown::default());
    }
}

fn handle_navigation_requests(
    mut navigation_requests: PopulatedMessageReader<NavigationRequest>,
    target: BrowserRequestTarget,
    surface_flags: Query<(
        Has<BinIpcBlocked>,
        Has<SurfaceBlocked>,
        Has<Retiring>,
        Has<Terminal>,
        Has<HandlesPaneRestart>,
    )>,
    histories: Query<&vmux_ecs::page::HostHistory>,
    mut host_history_steps: MessageWriter<HostHistoryStep>,
    mut pane_restarts: MessageWriter<PaneRestartRequest>,
    mut commands: Commands,
    mut cooldowns: Query<&mut HistoryGestureCooldown, With<Stack>>,
) {
    for request in navigation_requests.read() {
        let is_blocked = surface_flags.get(request.target).is_ok_and(
            |(ipc_blocked, surface_blocked, retiring, _, _)| {
                ipc_blocked || surface_blocked || retiring
            },
        );
        if request.target_kind == NavigationTargetKind::Surface && is_blocked {
            continue;
        }
        let Some(active) = target.navigation_stack(request.target_kind, request.target) else {
            continue;
        };
        let Some(webview) = target
            .surfaces
            .current(active)
            .or_else(|| target.surfaces.incoming(active))
        else {
            continue;
        };
        let (_, _, _, is_terminal, handles_restart) = surface_flags
            .get(webview)
            .unwrap_or((false, false, false, false, false));
        if request.target_kind == NavigationTargetKind::Surface
            && matches!(
                request.operation,
                NavigationOperation::Back | NavigationOperation::Forward
            )
        {
            if is_terminal {
                continue;
            }
            let now = std::time::Instant::now();
            let Ok(mut gesture) = cooldowns.get_mut(active) else {
                continue;
            };
            if gesture.0.is_some_and(|last| {
                now.saturating_duration_since(last) < std::time::Duration::from_millis(650)
            }) {
                continue;
            }
            gesture.0 = Some(now);
        }
        match request.operation {
            NavigationOperation::Back | NavigationOperation::Forward => {
                if is_terminal {
                    continue;
                }
                let delta = if request.operation == NavigationOperation::Back {
                    HostHistoryDelta::Back
                } else {
                    HostHistoryDelta::Forward
                };
                let accepts = |history: &vmux_ecs::page::HostHistory| match delta {
                    HostHistoryDelta::Back => history.cursor > 0,
                    HostHistoryDelta::Forward => history.cursor + 1 < history.entries.len(),
                };
                let owner = if histories.get(active).is_ok_and(accepts) {
                    Some(active)
                } else {
                    histories.get(webview).is_ok_and(accepts).then_some(webview)
                };
                if let Some(owner) = owner {
                    host_history_steps.write(HostHistoryStep {
                        webview: owner,
                        delta,
                    });
                } else if delta == HostHistoryDelta::Back {
                    commands.trigger(RequestGoBack { webview });
                } else {
                    commands.trigger(RequestGoForward { webview });
                }
            }
            NavigationOperation::Reload => {
                if handles_restart {
                    pane_restarts.write(PaneRestartRequest { entity: webview });
                } else {
                    commands.trigger(RequestReload { webview });
                }
            }
            NavigationOperation::HardReload => {
                if handles_restart {
                    pane_restarts.write(PaneRestartRequest { entity: webview });
                } else {
                    commands.trigger(RequestReloadIgnoreCache { webview });
                }
            }
            NavigationOperation::Stop => {
                let loading = target.surfaces.incoming(active).unwrap_or(webview);
                commands.trigger(StopLoadingRequested { webview: loading });
                commands.trigger(SurfaceCancelRequest { webview: loading });
            }
        }
    }
}

fn stop_loading(request: On<StopLoadingRequested>, If(browsers): If<NonSend<Browsers>>) {
    stop_loading_webview(&browsers, &request.webview);
}

fn on_deep_link(trigger: On<DeepLinkReceived>, mut open_requests: MessageWriter<OpenRequest>) {
    match &trigger.0 {
        DeepLinkIntent::RunPrompt { url: Some(url), .. }
        | DeepLinkIntent::OpenUrl { url }
        | DeepLinkIntent::OpenPage { url } => {
            open_requests.write(OpenRequest::focused(Some(url.clone())));
        }
        DeepLinkIntent::RunPrompt { url: None, .. } => {}
    }
}

fn handle_open_requests(
    mut open_requests: PopulatedMessageReader<OpenRequest>,
    target: BrowserRequestTarget,
    mut page_open_requests: MessageWriter<PageOpenRequest>,
) {
    for request in open_requests.read() {
        let Some(active) = target.stack(request.origin) else {
            continue;
        };
        let startup_url = target.startup_url(request.origin);
        let resolved = [request.url.as_deref(), startup_url]
            .into_iter()
            .flatten()
            .find(|url| !url.is_empty())
            .unwrap_or_default();
        if resolved.is_empty() {
            continue;
        }
        let resolved =
            VmuxRoute::canonical(resolved).unwrap_or_else(|| resolved.trim().to_string());
        page_open_requests.write(PageOpenRequest {
            target: PageOpenTarget::Stack(active),
            url: resolved,
            request_id: None,
        });
    }
}

fn handle_zoom_requests(
    mut requests: PopulatedMessageReader<ZoomRequest>,
    target: BrowserRequestTarget,
    font_zoom_panes: Query<(), With<HandlesPaneFontZoom>>,
    mut zoom_q: Query<&mut ZoomLevel, With<Browser>>,
    mut font_zoom_writer: MessageWriter<PaneFontZoomRequest>,
) {
    for request in requests.read() {
        let Some(active) = target.stack(request.origin) else {
            continue;
        };
        let Some(webview) = target.surfaces.current(active) else {
            continue;
        };
        let handles_font_zoom = font_zoom_panes.contains(webview);
        match request.change {
            ZoomChange::In => {
                if handles_font_zoom {
                    font_zoom_writer.write(PaneFontZoomRequest {
                        entity: webview,
                        change: PaneFontZoomChange::Increase,
                    });
                } else if let Ok(mut zoom) = zoom_q.get_mut(webview) {
                    zoom.0 = (zoom.0 + 0.5).clamp(-5.0, 5.0);
                }
            }
            ZoomChange::Out => {
                if handles_font_zoom {
                    font_zoom_writer.write(PaneFontZoomRequest {
                        entity: webview,
                        change: PaneFontZoomChange::Decrease,
                    });
                } else if let Ok(mut zoom) = zoom_q.get_mut(webview) {
                    zoom.0 = (zoom.0 - 0.5).clamp(-5.0, 5.0);
                }
            }
            ZoomChange::Reset => {
                if handles_font_zoom {
                    font_zoom_writer.write(PaneFontZoomRequest {
                        entity: webview,
                        change: PaneFontZoomChange::Reset,
                    });
                } else if let Ok(mut zoom) = zoom_q.get_mut(webview) {
                    zoom.0 = 0.0;
                }
            }
        }
    }
}

fn show_dev_tools(
    mut requests: PopulatedMessageReader<ShowDevToolsRequest>,
    target: BrowserRequestTarget,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Some(active) = target.stack(request.origin) else {
            continue;
        };
        let Some(webview) = target.surfaces.current(active) else {
            continue;
        };
        commands.trigger(RequestShowDevTool { webview });
    }
}
