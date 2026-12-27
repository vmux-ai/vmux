use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_api::browser::{AgentOpenBrowser, OpenExternalBrowserRequest, Url};
use vmux_api::open_target::PaneDirection;
use vmux_api::protocol::AgentCommandResult;
use vmux_cef::prelude::HostWindow;
use vmux_contract::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
    CommandOrigin,
};
use vmux_contract::browser::{BrowserAuthTarget, BrowserOpenRequest, BrowserSource};
use vmux_contract::layout::pane::OpenBesideRequest;
use vmux_contract::layout::stack::{FocusedStack, Stack, StackBundle};
use vmux_contract::layout::surface::{LayoutCef, SurfaceBlocked};
use vmux_contract::layout::window::WindowHierarchy;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::{PageOpenRequest, PageOpenTarget, UiEvent, UiIpcEventPlugin};
use vmux_flex::prelude::ComputedNode;

use crate::platform::{ExternalOpenCommand, SUPPORTS_AUTH_MODAL};

pub(in crate::host) struct BrowserOpenPlugin;

impl Plugin for BrowserOpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            super::super::authentication::AuthenticationPlugin,
            AgentRequestRoutePlugin::<AgentOpenBrowser>::default(),
        ))
        .add_message::<PageOpenRequest>()
        .add_message::<BrowserOpenRequest>()
        .add_message::<OpenBesideRequest>()
        .add_message::<AgentCommandResponse>()
        .add_plugins(UiIpcEventPlugin::<(OpenExternalBrowserRequest,)>::default())
        .add_observer(on_external)
        .add_systems(
            Update,
            (open, from_page)
                .in_set(vmux_contract::agent::AgentRequestApplySet)
                .after(AgentRequestRouteSet),
        );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct OpenResolver<'w, 's> {
    focused: FocusedStack<'w, 's>,
    stacks: Query<
        'w,
        's,
        (
            Entity,
            &'static vmux_ecs::PageMetadata,
            Option<&'static BrowserSource>,
        ),
        With<Stack>,
    >,
    sessions: Query<
        'w,
        's,
        (
            &'static vmux_api::session::SessionId,
            Option<&'static vmux_ecs::ProcessAnchor>,
        ),
    >,
    parents: Query<'w, 's, &'static ChildOf>,
    children: Query<'w, 's, &'static Children>,
    hierarchy: WindowHierarchy<'w, 's>,
    views: Query<
        'w,
        's,
        (&'static BrowserAuthTarget, &'static vmux_ecs::PageMetadata),
        (
            Without<vmux_ecs::page::PrewarmedPage>,
            Without<SurfaceBlocked>,
        ),
    >,
    layouts: Query<'w, 's, (Entity, &'static HostWindow), With<LayoutCef>>,
    nodes: Query<'w, 's, &'static ComputedNode>,
}

impl OpenResolver<'_, '_> {
    fn accepts_launch(&self, source: &str, anchor: vmux_api::ProcessId) -> bool {
        self.sessions.iter().any(|(id, current)| {
            id.0 == source && current.is_some_and(|current| current.0 == anchor)
        })
    }

    fn resolve(&self, source: Option<&str>) -> Result<(Entity, bool), String> {
        let stack = if let Some(source) = source {
            let mut route = url::Url::parse("vmux://sessions/").expect("valid route");
            route
                .path_segments_mut()
                .expect("path segments")
                .push(source);
            let url = route.as_str();
            self.stacks.iter().find_map(|(stack, metadata, binding)| {
                let matches = match binding {
                    Some(binding) => binding.id == source,
                    None => metadata.url == url,
                };
                matches.then_some(stack)
            })
        } else {
            self.focused.stack
        }
        .ok_or("browser source conversation is unavailable")?;
        self.pane(stack)
    }

    fn page(&self, source: Entity) -> Result<(Entity, bool), String> {
        let mut ancestor = source;
        while !self.stacks.contains(ancestor) {
            ancestor = self
                .parents
                .get(ancestor)
                .map_err(|_| "browser source page is unavailable")?
                .parent();
        }
        self.pane(ancestor)
    }

    fn pane(&self, stack: Entity) -> Result<(Entity, bool), String> {
        let pane = self
            .parents
            .get(stack)
            .map_err(|_| "browser source pane is unavailable")?
            .parent();
        let width = self
            .nodes
            .get(pane)
            .map(|n| n.size.x * n.inverse_scale_factor)
            .unwrap_or_default();
        Ok((pane, width.is_finite() && width >= 1120.0))
    }

    fn authentication(
        &self,
        id: String,
        url: &str,
        source: Option<&str>,
    ) -> Result<Option<super::super::authentication::Open>, String> {
        if !SUPPORTS_AUTH_MODAL {
            return Ok(None);
        }
        let Some(source) = source else {
            return Ok(None);
        };
        let Some((stack, source_entity)) = self.stacks.iter().find_map(|(stack, _, binding)| {
            let binding = binding?;
            (binding.auth_pending && binding.id == source).then_some((stack, binding.entity))
        }) else {
            return Ok(None);
        };
        let (view, metadata, window) = self
            .children
            .get(stack)
            .ok()
            .and_then(|children| {
                children.iter().find_map(|v| {
                    let (auth_target, metadata) = self.views.get(v).ok()?;
                    if auth_target.source != source_entity {
                        return None;
                    }
                    let window = self.hierarchy.get(v)?;
                    Some((v, metadata, window))
                })
            })
            .ok_or("authentication source view is unavailable")?;
        let owner = self
            .layouts
            .iter()
            .find_map(|(entity, host)| (host.0 == window).then_some(entity))
            .ok_or("authentication source window is unavailable")?;
        Ok(Some(super::super::authentication::Open {
            id,
            owner,
            window,
            source: source_entity,
            view,
            url: url.to_string(),
            title: metadata.title.clone(),
            icon: metadata.icon.clone(),
        }))
    }
}

fn open(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentOpenBrowser>>,
    target: OpenResolver,
    mut responses: MessageWriter<AgentCommandResponse>,
    mut beside: MessageWriter<OpenBesideRequest>,
    mut pages: MessageWriter<PageOpenRequest>,
    mut authentication: MessageWriter<super::super::authentication::Open>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if let Err(error) = Url::parse(&request.payload.url) {
            responses.write(
                request
                    .reply
                    .response(AgentCommandResult::Error(error.to_string())),
            );
            continue;
        }
        if let CommandOrigin::Agent {
            anchor: Some(anchor),
            ..
        } = &request.origin
            && request
                .payload
                .source
                .as_deref()
                .is_none_or(|source| !target.accepts_launch(source, *anchor))
        {
            responses.write(request.reply.response(AgentCommandResult::Error(
                "browser source launch is no longer active".into(),
            )));
            continue;
        }
        match target.authentication(
            request.reply.request_id.to_string(),
            &request.payload.url,
            request.payload.source.as_deref(),
        ) {
            Ok(Some(modal)) => {
                authentication.write(modal);
                responses.write(request.reply.ok());
                continue;
            }
            Err(error) => {
                responses.write(request.reply.response(AgentCommandResult::Error(error)));
                continue;
            }
            Ok(None) => {}
        }
        match target.resolve(request.payload.source.as_deref()) {
            Ok((pane, wide)) => {
                if wide {
                    beside.write(OpenBesideRequest {
                        pane,
                        direction: Some(PaneDirection::Right),
                        url: request.payload.url.clone(),
                        request_id: None,
                        focus: true,
                    });
                } else {
                    let stack = commands
                        .spawn((
                            StackBundle::default(),
                            LastActivatedAt::now(),
                            ChildOf(pane),
                        ))
                        .id();
                    pages.write(PageOpenRequest {
                        target: PageOpenTarget::Stack(stack),
                        url: request.payload.url.clone(),
                        request_id: None,
                    });
                    commands.trigger(vmux_ecs::ActivateRequest { entity: stack });
                }
                responses.write(request.reply.ok());
            }
            Err(error) => {
                responses.write(request.reply.response(AgentCommandResult::Error(error)));
            }
        }
    }
}

fn from_page(
    mut requests: PopulatedMessageReader<BrowserOpenRequest>,
    target: OpenResolver,
    mut beside: MessageWriter<OpenBesideRequest>,
    mut pages: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if let Err(error) = Url::parse(&request.url) {
            bevy_log::warn!("browser page request refused: {error}");
            continue;
        }
        match target.page(request.source) {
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
                            LastActivatedAt::now(),
                            ChildOf(pane),
                        ))
                        .id();
                    pages.write(PageOpenRequest {
                        target: PageOpenTarget::Stack(stack),
                        url: request.url.clone(),
                        request_id: None,
                    });
                    commands.trigger(vmux_ecs::ActivateRequest { entity: stack });
                }
            }
            Err(error) => {
                bevy_log::warn!("browser page request refused: {error}");
            }
        }
    }
}

struct External(Url);

impl External {
    fn parse(raw: &str) -> Option<Self> {
        let parsed = url::Url::parse(raw).ok()?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return None;
        }
        Url::parse(raw).ok().map(Self)
    }

    fn open(self) -> std::io::Result<()> {
        let mut command = ExternalOpenCommand::from(self.0.as_str()).0;
        let mut child = command.spawn()?;
        std::thread::Builder::new()
            .name("external-browser".into())
            .spawn(move || {
                let _ = child.wait();
            })?;
        Ok(())
    }
}

fn on_external(trigger: On<UiEvent<OpenExternalBrowserRequest>>) {
    let Some(external) = External::parse(&trigger.event().payload.url) else {
        bevy_log::warn!("external browser refused unsupported URL scheme");
        return;
    };
    if let Err(error) = external.open() {
        bevy_log::warn!("external browser could not be opened: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_browser_only_accepts_http_and_https_schemes() {
        assert!(External::parse("https://example.com/path").is_some());
        assert!(External::parse("http://127.0.0.1:3000/app").is_some());
        assert!(External::parse("file:///tmp/evil.command").is_none());
        assert!(External::parse("javascript:alert(1)").is_none());
        assert!(External::parse("smb://attacker/share").is_none());
        assert!(External::parse("ssh://host.example").is_none());
    }
}
