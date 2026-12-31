use std::thread;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_api::browser::{AgentOpenBrowser, OpenExternalBrowserRequest, Url};
use vmux_api::open_target::PaneDirection;
use vmux_api::protocol::AgentCommandResult;
use vmux_api::session::SessionId;
use vmux_cef::prelude::HostWindow;
use vmux_contract::agent::{
    AgentCommandResponse, AgentReply, AgentRequestApplySet, AgentRequestMessage,
    AgentRequestRoutePlugin, AgentRequestRouteSet, CommandOrigin,
};
use vmux_contract::browser::{BrowserAuthTarget, BrowserOpenRequest, BrowserSource};
use vmux_contract::layout::pane::OpenBesideRequest;
use vmux_contract::layout::stack::{FocusedStack, Stack, StackBundle};
use vmux_contract::layout::surface::{LayoutCef, SurfaceBlocked};
use vmux_contract::layout::window::WindowHierarchy;
use vmux_ecs::page::PrewarmedPage;
use vmux_ecs::{
    ActivateRequest, LastActivatedAt, PageMetadata, PageOpenRequest, PageOpenTarget, ProcessAnchor,
    UiEvent, UiIpcEventPlugin,
};
use vmux_flex::prelude::ComputedNode;

use super::super::authentication::{AuthenticationPlugin, Open as AuthenticationOpen};
use crate::platform::{ExternalOpenCommand, SUPPORTS_AUTH_MODAL};

pub(in crate::host) struct BrowserOpenPlugin;

impl Plugin for BrowserOpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            AuthenticationPlugin,
            AgentRequestRoutePlugin::<AgentOpenBrowser>::default(),
        ))
        .add_message::<PageOpenRequest>()
        .add_message::<BrowserOpenRequest>()
        .add_message::<OpenBesideRequest>()
        .add_message::<AgentCommandResponse>()
        .add_message::<PendingBrowserOpen>()
        .add_plugins(UiIpcEventPlugin::<(OpenExternalBrowserRequest,)>::default())
        .add_observer(on_external)
        .add_systems(
            Update,
            (route_auth, open, from_page)
                .chain()
                .in_set(AgentRequestApplySet)
                .after(AgentRequestRouteSet),
        );
    }
}

#[derive(Message, Clone)]
struct PendingBrowserOpen {
    reply: AgentReply,
    url: String,
    source: Option<String>,
}

fn route_auth(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentOpenBrowser>>,
    sessions: Query<(&SessionId, Option<&ProcessAnchor>)>,
    stacks: Query<(Option<&BrowserSource>, Option<&Children>), With<Stack>>,
    views: Query<
        (&BrowserAuthTarget, &PageMetadata),
        (Without<PrewarmedPage>, Without<SurfaceBlocked>),
    >,
    hierarchy: WindowHierarchy,
    layouts: Query<(Entity, &HostWindow), With<LayoutCef>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if let Err(error) = Url::try_from(request.payload.url.as_str()) {
            commands.write_message(AgentCommandResponse::from((
                request.reply,
                AgentCommandResult::Error(error.to_string()),
            )));
            continue;
        }
        if let CommandOrigin::Agent {
            anchor: Some(anchor),
            ..
        } = &request.origin
            && request.payload.source.as_deref().is_none_or(|source| {
                !sessions.iter().any(|(id, current)| {
                    id.0 == source && current.is_some_and(|current| current.0 == *anchor)
                })
            })
        {
            commands.write_message(AgentCommandResponse::from((
                request.reply,
                AgentCommandResult::Error("browser source launch is no longer active".into()),
            )));
            continue;
        }
        if SUPPORTS_AUTH_MODAL
            && let Some(source) = request.payload.source.as_deref()
            && let Some((children, source_entity)) =
                stacks.iter().find_map(|(binding, children)| {
                    let binding = binding?;
                    (binding.auth_pending && binding.id == source)
                        .then_some((children, binding.entity))
                })
        {
            let modal = children
                .and_then(|children| {
                    children.iter().find_map(|v| {
                        let (auth_target, metadata) = views.get(v).ok()?;
                        if auth_target.source != source_entity {
                            return None;
                        }
                        let window = hierarchy.get(v)?;
                        Some((v, metadata, window))
                    })
                })
                .ok_or("authentication source view is unavailable")
                .and_then(|(view, metadata, window)| {
                    let owner = layouts
                        .iter()
                        .find_map(|(entity, host)| (host.0 == window).then_some(entity))
                        .ok_or("authentication source window is unavailable")?;
                    Ok(AuthenticationOpen {
                        id: request.reply.request_id.to_string(),
                        owner,
                        window,
                        source: source_entity,
                        view,
                        url: request.payload.url.clone(),
                        title: metadata.title.clone(),
                        icon: metadata.icon.clone(),
                    })
                });
            match modal {
                Ok(modal) => {
                    commands.write_message(modal);
                    commands.write_message(AgentCommandResponse::from(request.reply));
                }
                Err(error) => {
                    commands.write_message(AgentCommandResponse::from((
                        request.reply,
                        AgentCommandResult::Error(error.into()),
                    )));
                }
            }
            continue;
        }
        commands.write_message(PendingBrowserOpen {
            reply: request.reply,
            url: request.payload.url.clone(),
            source: request.payload.source.clone(),
        });
    }
}

fn open(
    mut requests: PopulatedMessageReader<PendingBrowserOpen>,
    focused: FocusedStack,
    stacks: Query<(Entity, &PageMetadata, Option<&BrowserSource>), With<Stack>>,
    parents: Query<&ChildOf>,
    nodes: Query<&ComputedNode>,
    mut beside: MessageWriter<OpenBesideRequest>,
    mut pages: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let stack = if let Some(source) = request.source.as_deref() {
            let url = url::Url::parse("vmux://sessions/")
                .ok()
                .and_then(|mut route| {
                    route.path_segments_mut().ok()?.push(source);
                    Some(String::from(route))
                });
            stacks.iter().find_map(|(stack, metadata, binding)| {
                let matches = match binding {
                    Some(binding) => binding.id == source,
                    None => url.as_deref() == Some(metadata.url.as_str()),
                };
                matches.then_some(stack)
            })
        } else {
            focused.stack
        };
        let resolved = stack
            .ok_or("browser source conversation is unavailable")
            .and_then(|stack| {
                let pane = parents
                    .get(stack)
                    .map_err(|_| "browser source pane is unavailable")?
                    .parent();
                let width = nodes
                    .get(pane)
                    .map(|n| n.size.x * n.inverse_scale_factor)
                    .unwrap_or_default();
                Ok((pane, width.is_finite() && width >= 1120.0))
            });
        match resolved {
            Ok((pane, wide)) => {
                if wide {
                    beside.write(OpenBesideRequest {
                        pane,
                        direction: Some(PaneDirection::Right),
                        url: request.url.clone(),
                        request_id: None,
                        focus: true,
                    });
                } else {
                    let stack = commands
                        .spawn((
                            StackBundle::default(),
                            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                            ChildOf(pane),
                        ))
                        .id();
                    pages.write(PageOpenRequest {
                        target: PageOpenTarget::Stack(stack),
                        url: request.url.clone(),
                        request_id: None,
                    });
                    commands.trigger(ActivateRequest { entity: stack });
                }
                commands.write_message(AgentCommandResponse::from(request.reply));
            }
            Err(error) => {
                commands.write_message(AgentCommandResponse::from((
                    request.reply,
                    AgentCommandResult::Error(error.into()),
                )));
            }
        }
    }
}

fn from_page(
    mut requests: PopulatedMessageReader<BrowserOpenRequest>,
    stacks: Query<(), With<Stack>>,
    parents: Query<&ChildOf>,
    nodes: Query<&ComputedNode>,
    mut beside: MessageWriter<OpenBesideRequest>,
    mut pages: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if let Err(error) = Url::try_from(request.url.as_str()) {
            bevy_log::warn!("browser page request refused: {error}");
            continue;
        }
        let mut ancestor = request.source;
        let mut resolved = Ok(());
        while !stacks.contains(ancestor) {
            match parents.get(ancestor) {
                Ok(parent) => ancestor = parent.parent(),
                Err(_) => {
                    resolved = Err("browser source page is unavailable");
                    break;
                }
            }
        }
        let resolved = resolved.and_then(|()| {
            let pane = parents
                .get(ancestor)
                .map_err(|_| "browser source pane is unavailable")?
                .parent();
            let width = nodes
                .get(pane)
                .map(|n| n.size.x * n.inverse_scale_factor)
                .unwrap_or_default();
            Ok((pane, width.is_finite() && width >= 1120.0))
        });
        match resolved {
            Ok((pane, wide)) => {
                if wide {
                    beside.write(OpenBesideRequest {
                        pane,
                        direction: Some(PaneDirection::Right),
                        url: request.url.clone(),
                        request_id: None,
                        focus: true,
                    });
                } else {
                    let stack = commands
                        .spawn((
                            StackBundle::default(),
                            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                            ChildOf(pane),
                        ))
                        .id();
                    pages.write(PageOpenRequest {
                        target: PageOpenTarget::Stack(stack),
                        url: request.url.clone(),
                        request_id: None,
                    });
                    commands.trigger(ActivateRequest { entity: stack });
                }
            }
            Err(error) => {
                bevy_log::warn!("browser page request refused: {error}");
            }
        }
    }
}

struct External(Url);

impl TryFrom<&str> for External {
    type Error = ();

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let parsed = url::Url::parse(raw).map_err(|_| ())?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(());
        }
        Url::try_from(raw).map(Self).map_err(|_| ())
    }
}

fn on_external(trigger: On<UiEvent<OpenExternalBrowserRequest>>) {
    let Ok(external) = External::try_from(trigger.event().payload.url.as_str()) else {
        bevy_log::warn!("external browser refused unsupported URL scheme");
        return;
    };
    let mut command = ExternalOpenCommand::from(external.0.as_ref()).0;
    let opened = command.spawn().and_then(|mut child| {
        thread::Builder::new()
            .name("external-browser".into())
            .spawn(move || {
                let _ = child.wait();
            })
            .map(|_| ())
    });
    if let Err(error) = opened {
        bevy_log::warn!("external browser could not be opened: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_browser_only_accepts_http_and_https_schemes() {
        assert!(External::try_from("https://example.com/path").is_ok());
        assert!(External::try_from("http://127.0.0.1:3000/app").is_ok());
        assert!(External::try_from("file:///tmp/evil.command").is_err());
        assert!(External::try_from("javascript:alert(1)").is_err());
        assert!(External::try_from("smb://attacker/share").is_err());
        assert!(External::try_from("ssh://host.example").is_err());
    }
}
