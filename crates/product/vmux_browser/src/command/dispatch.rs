use std::time::{Duration, Instant};

use super::{
    NavigationOperation, NavigationRequest, NavigationTargetKind, OpenRequest, ShowDevToolsRequest,
    StopLoadingRequested, ZoomChange, ZoomRequest,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_api::deep_link::DeepLinkIntent;
use vmux_api::{CanonicalRoute, VmuxRoute};
use vmux_cef::prelude::*;
use vmux_contract::EffectiveStartupUrl;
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
use vmux_contract::team::User;
use vmux_contract::terminal::Terminal;
use vmux_ecs::page::{HostHistory, HostHistoryDelta, HostHistoryStep};
use vmux_ecs::{Active, DomainSet, PageOpenRequest, PageOpenTarget, PipelinePlugin};

pub(super) struct CommandDispatchPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Nav,
    Open,
    Surface,
}

impl Plugin for CommandDispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_message::<HostHistoryStep>()
            .add_message::<NavigationRequest>()
            .add_message::<ResolvedNavigationRequest>()
            .add_message::<OpenRequest>()
            .add_message::<ResolvedOpenRequest>()
            .add_message::<PageOpenRequest>()
            .add_message::<ZoomRequest>()
            .add_message::<ResolvedZoomRequest>()
            .add_message::<ShowDevToolsRequest>()
            .add_message::<ResolvedDevToolsRequest>()
            .add_message::<PaneFontZoomRequest>()
            .add_message::<PaneRestartRequest>()
            .add_observer(stop_loading)
            .add_observer(on_deep_link)
            .configure_sets(
                Update,
                (Step::Nav, Step::Open, Step::Surface)
                    .chain()
                    .in_set(DomainSet::Domain),
            )
            .add_systems(
                Update,
                (
                    (
                        initialize_gestures,
                        resolve_origin_navigation,
                        resolve_surface_navigation,
                        apply_navigation_requests,
                    )
                        .chain()
                        .in_set(Step::Nav),
                    (resolve_open_requests, open_pages)
                        .chain()
                        .in_set(Step::Open),
                    (
                        resolve_zoom_requests,
                        apply_zoom_requests,
                        resolve_dev_tools,
                        show_dev_tools,
                    )
                        .chain()
                        .in_set(Step::Surface),
                ),
            );
    }
}

#[derive(Message, Clone, Copy)]
struct ResolvedNavigationRequest {
    stack: Entity,
    target_kind: NavigationTargetKind,
    operation: NavigationOperation,
}

#[derive(Message, Clone)]
struct ResolvedOpenRequest {
    origin: Entity,
    stack: Entity,
    url: Option<String>,
}

#[derive(Message, Clone, Copy)]
struct ResolvedZoomRequest {
    stack: Entity,
    change: ZoomChange,
}

#[derive(Message, Clone, Copy)]
struct ResolvedDevToolsRequest(Entity);

#[derive(QueryData)]
struct DispatchNode {
    entity: Entity,
    parent: Option<&'static ChildOf>,
    startup_url: Option<&'static EffectiveStartupUrl>,
    is_user: Has<User>,
    is_space: Has<Space>,
    is_tab: Has<Tab>,
    is_active: Has<Active>,
    is_retiring: Has<Retiring>,
    is_stack: Has<Stack>,
}

#[derive(Component, Default)]
pub(super) struct HistoryGestureCooldown(pub(super) Option<Instant>);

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

fn resolve_origin_navigation(
    mut navigation_requests: PopulatedMessageReader<NavigationRequest>,
    focus: FocusedStack,
    hierarchy: WindowHierarchy,
    scope: WindowScope,
    space_hierarchy: SpaceHierarchy,
    layout: LayoutFocus,
    nodes: Query<DispatchNode>,
    mut resolved: MessageWriter<ResolvedNavigationRequest>,
) {
    for request in navigation_requests.read() {
        if request.target_kind != NavigationTargetKind::Origin {
            continue;
        }
        let origin = request.target;
        let stack = if origin != Entity::PLACEHOLDER && !nodes.get(origin).is_ok_and(|n| n.is_user)
        {
            let Some(space) = hierarchy
                .get(origin)
                .and_then(|_| scope.current_space(origin))
                .filter(|&s| space_hierarchy.get(origin).is_none_or(|o| o == s))
            else {
                continue;
            };
            let tab = nodes.iter().find_map(|n| {
                (n.is_tab
                    && n.is_active
                    && !n.is_retiring
                    && n.parent.is_some_and(|p| p.parent() == space))
                .then_some(n.entity)
            });
            layout.resolve(tab).2
        } else {
            focus.stack
        }
        .filter(|s| nodes.get(*s).is_ok_and(|n| n.is_stack && !n.is_retiring));
        if let Some(stack) = stack {
            resolved.write(ResolvedNavigationRequest {
                stack,
                target_kind: request.target_kind,
                operation: request.operation,
            });
        }
    }
}

fn resolve_surface_navigation(
    mut navigation_requests: PopulatedMessageReader<NavigationRequest>,
    surface_flags: Query<(Has<BinIpcBlocked>, Has<SurfaceBlocked>, Has<Retiring>)>,
    nodes: Query<DispatchNode>,
    surfaces: StackSurface,
    space_hierarchy: SpaceHierarchy,
    scope: WindowScope,
    mut resolved: MessageWriter<ResolvedNavigationRequest>,
) {
    for request in navigation_requests.read() {
        if request.target_kind != NavigationTargetKind::Surface {
            continue;
        }
        if surface_flags
            .get(request.target)
            .is_ok_and(|(ipc, surf, ret)| ipc || surf || ret)
        {
            continue;
        }
        let Some(stack) = nodes
            .get(request.target)
            .ok()
            .and_then(|n| n.parent.map(ChildOf::parent))
        else {
            continue;
        };
        if !nodes.get(stack).is_ok_and(|n| n.is_stack && !n.is_retiring)
            || !surfaces.is_current(stack, request.target)
            || space_hierarchy
                .get(request.target)
                .is_some_and(|space| scope.current_space(request.target) != Some(space))
        {
            continue;
        }
        resolved.write(ResolvedNavigationRequest {
            stack,
            target_kind: request.target_kind,
            operation: request.operation,
        });
    }
}

fn apply_navigation_requests(
    mut navigation_requests: PopulatedMessageReader<ResolvedNavigationRequest>,
    surfaces: StackSurface,
    surface_flags: Query<(Has<Terminal>, Has<HandlesPaneRestart>)>,
    histories: Query<&HostHistory>,
    mut cooldowns: Query<&mut HistoryGestureCooldown, With<Stack>>,
    mut commands: Commands,
) {
    for request in navigation_requests.read() {
        let active = request.stack;
        let Some(webview) = surfaces
            .current(active)
            .or_else(|| surfaces.incoming(active))
        else {
            continue;
        };
        let (is_terminal, handles_restart) = surface_flags.get(webview).unwrap_or((false, false));
        match request.operation {
            NavigationOperation::Back | NavigationOperation::Forward => {
                if is_terminal {
                    continue;
                }
                if request.target_kind == NavigationTargetKind::Surface {
                    let now = Instant::now();
                    let Ok(mut gesture) = cooldowns.get_mut(active) else {
                        continue;
                    };
                    if gesture.0.is_some_and(|last| {
                        now.saturating_duration_since(last) < Duration::from_millis(650)
                    }) {
                        continue;
                    }
                    gesture.0 = Some(now);
                }
                let delta = if request.operation == NavigationOperation::Back {
                    HostHistoryDelta::Back
                } else {
                    HostHistoryDelta::Forward
                };
                let accepts = |history: &HostHistory| match delta {
                    HostHistoryDelta::Back => history.cursor > 0,
                    HostHistoryDelta::Forward => history.cursor + 1 < history.entries.len(),
                };
                let owner = if histories.get(active).is_ok_and(accepts) {
                    Some(active)
                } else {
                    histories.get(webview).is_ok_and(accepts).then_some(webview)
                };
                if let Some(owner) = owner {
                    commands.write_message(HostHistoryStep {
                        webview: owner,
                        delta,
                    });
                } else if delta == HostHistoryDelta::Back {
                    commands.trigger(RequestGoBack { webview });
                } else {
                    commands.trigger(RequestGoForward { webview });
                }
            }
            NavigationOperation::Reload | NavigationOperation::HardReload => {
                if handles_restart {
                    commands.write_message(PaneRestartRequest { entity: webview });
                } else if request.operation == NavigationOperation::Reload {
                    commands.trigger(RequestReload { webview });
                } else {
                    commands.trigger(RequestReloadIgnoreCache { webview });
                }
            }
            NavigationOperation::Stop => {
                let loading = surfaces.incoming(active).unwrap_or(webview);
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
            open_requests.write(OpenRequest::from(Some(url.clone())));
        }
        DeepLinkIntent::RunPrompt { url: None, .. } => {}
    }
}

fn resolve_open_requests(
    mut open_requests: PopulatedMessageReader<OpenRequest>,
    focus: FocusedStack,
    hierarchy: WindowHierarchy,
    scope: WindowScope,
    space_hierarchy: SpaceHierarchy,
    layout: LayoutFocus,
    nodes: Query<DispatchNode>,
    mut resolved: MessageWriter<ResolvedOpenRequest>,
) {
    for request in open_requests.read() {
        let origin = request.origin;
        let stack = if origin != Entity::PLACEHOLDER && !nodes.get(origin).is_ok_and(|n| n.is_user)
        {
            let Some(space) = hierarchy
                .get(origin)
                .and_then(|_| scope.current_space(origin))
                .filter(|&s| space_hierarchy.get(origin).is_none_or(|o| o == s))
            else {
                continue;
            };
            let tab = nodes.iter().find_map(|n| {
                (n.is_tab
                    && n.is_active
                    && !n.is_retiring
                    && n.parent.is_some_and(|p| p.parent() == space))
                .then_some(n.entity)
            });
            layout.resolve(tab).2
        } else {
            focus.stack
        }
        .filter(|s| nodes.get(*s).is_ok_and(|n| n.is_stack && !n.is_retiring));
        if let Some(stack) = stack {
            resolved.write(ResolvedOpenRequest {
                origin,
                stack,
                url: request.url.clone(),
            });
        }
    }
}

fn open_pages(
    mut open_requests: PopulatedMessageReader<ResolvedOpenRequest>,
    focused_space: FocusedSpace,
    hierarchy: WindowHierarchy,
    scope: WindowScope,
    nodes: Query<DispatchNode>,
    mut page_open_requests: MessageWriter<PageOpenRequest>,
) {
    for request in open_requests.read() {
        let startup_url = if request.origin != Entity::PLACEHOLDER
            && !nodes.get(request.origin).is_ok_and(|n| n.is_user)
        {
            hierarchy.get(request.origin).and_then(|_| {
                let node = nodes.get(scope.current_space(request.origin)?).ok()?;
                node.startup_url
                    .filter(|_| node.is_space)
                    .map(|u| u.0.as_str())
            })
        } else {
            focused_space.startup_url()
        };
        let url = request
            .url
            .as_deref()
            .filter(|u| !u.is_empty())
            .or(startup_url);
        let Some(resolved) = url.filter(|u| !u.is_empty()) else {
            continue;
        };
        page_open_requests.write(PageOpenRequest {
            target: PageOpenTarget::Stack(request.stack),
            url: match VmuxRoute::try_from(resolved) {
                Ok(r) => VmuxRoute::from(CanonicalRoute(&r)).to_string(),
                Err(_) => resolved.trim().into(),
            },
            request_id: None,
        });
    }
}

fn resolve_zoom_requests(
    mut requests: PopulatedMessageReader<ZoomRequest>,
    focus: FocusedStack,
    hierarchy: WindowHierarchy,
    scope: WindowScope,
    space_hierarchy: SpaceHierarchy,
    layout: LayoutFocus,
    nodes: Query<DispatchNode>,
    mut resolved: MessageWriter<ResolvedZoomRequest>,
) {
    for request in requests.read() {
        let origin = request.origin;
        let stack = if origin != Entity::PLACEHOLDER && !nodes.get(origin).is_ok_and(|n| n.is_user)
        {
            let Some(space) = hierarchy
                .get(origin)
                .and_then(|_| scope.current_space(origin))
                .filter(|&s| space_hierarchy.get(origin).is_none_or(|o| o == s))
            else {
                continue;
            };
            let tab = nodes.iter().find_map(|n| {
                (n.is_tab
                    && n.is_active
                    && !n.is_retiring
                    && n.parent.is_some_and(|p| p.parent() == space))
                .then_some(n.entity)
            });
            layout.resolve(tab).2
        } else {
            focus.stack
        }
        .filter(|s| nodes.get(*s).is_ok_and(|n| n.is_stack && !n.is_retiring));
        if let Some(stack) = stack {
            resolved.write(ResolvedZoomRequest {
                stack,
                change: request.change,
            });
        }
    }
}

fn apply_zoom_requests(
    mut requests: PopulatedMessageReader<ResolvedZoomRequest>,
    surfaces: StackSurface,
    font_zoom_panes: Query<(), With<HandlesPaneFontZoom>>,
    mut zoom_q: Query<&mut ZoomLevel, With<Browser>>,
    mut font_zoom_writer: MessageWriter<PaneFontZoomRequest>,
) {
    for request in requests.read() {
        let Some(webview) = surfaces.current(request.stack) else {
            continue;
        };
        if font_zoom_panes.contains(webview) {
            font_zoom_writer.write(PaneFontZoomRequest {
                entity: webview,
                change: match request.change {
                    ZoomChange::In => PaneFontZoomChange::Increase,
                    ZoomChange::Out => PaneFontZoomChange::Decrease,
                    ZoomChange::Reset => PaneFontZoomChange::Reset,
                },
            });
        } else if let Ok(mut zoom) = zoom_q.get_mut(webview) {
            zoom.0 = match request.change {
                ZoomChange::In => (zoom.0 + 0.5).clamp(-5.0, 5.0),
                ZoomChange::Out => (zoom.0 - 0.5).clamp(-5.0, 5.0),
                ZoomChange::Reset => 0.0,
            };
        }
    }
}

fn resolve_dev_tools(
    mut requests: PopulatedMessageReader<ShowDevToolsRequest>,
    focus: FocusedStack,
    hierarchy: WindowHierarchy,
    scope: WindowScope,
    space_hierarchy: SpaceHierarchy,
    layout: LayoutFocus,
    nodes: Query<DispatchNode>,
    mut resolved: MessageWriter<ResolvedDevToolsRequest>,
) {
    for request in requests.read() {
        let origin = request.origin;
        let stack = if origin != Entity::PLACEHOLDER && !nodes.get(origin).is_ok_and(|n| n.is_user)
        {
            let Some(space) = hierarchy
                .get(origin)
                .and_then(|_| scope.current_space(origin))
                .filter(|&s| space_hierarchy.get(origin).is_none_or(|o| o == s))
            else {
                continue;
            };
            let tab = nodes.iter().find_map(|n| {
                (n.is_tab
                    && n.is_active
                    && !n.is_retiring
                    && n.parent.is_some_and(|p| p.parent() == space))
                .then_some(n.entity)
            });
            layout.resolve(tab).2
        } else {
            focus.stack
        }
        .filter(|s| nodes.get(*s).is_ok_and(|n| n.is_stack && !n.is_retiring));
        if let Some(stack) = stack {
            resolved.write(ResolvedDevToolsRequest(stack));
        }
    }
}

fn show_dev_tools(
    mut requests: PopulatedMessageReader<ResolvedDevToolsRequest>,
    surfaces: StackSurface,
    mut commands: Commands,
) {
    for request in requests.read() {
        if let Some(webview) = surfaces.current(request.0) {
            commands.trigger(RequestShowDevTool { webview });
        }
    }
}
