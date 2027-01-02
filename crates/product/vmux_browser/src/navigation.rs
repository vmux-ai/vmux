use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::Changed;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::Commands;
use vmux_api::VmuxRoute;
use vmux_cef::core::prelude::WebviewCommittedNavigationEvent;
use vmux_cef::prelude::*;
use vmux_contract::Visit;
use vmux_contract::layout::pane::{Pane, PaneSplit};
use vmux_contract::layout::stack::{
    ActivatePane, ActiveStack, FocusedStack, LayoutFocus, ProfileId, Stack, StackBundle,
};
use vmux_contract::layout::surface::{Browser, StackSurface};
use vmux_contract::layout::tab::Retiring;
use vmux_contract::layout::{
    BrowserGoBackRequest, BrowserGoForwardRequest, BrowserNavigateRequest, OpenInNewStackRequest,
};
use vmux_contract::layout::{Header, SideSheet};
use vmux_ecs::page::{HostHistory, HostHistoryDelta, HostHistoryStep};
use vmux_ecs::time::{Clock, Instant};
use vmux_ecs::{CreatedAt, DomainSet, LastActivatedAt, PipelinePlugin};
use vmux_ecs::{PageMetadata, PageOpenRequest, PageOpenTarget};
use vmux_manifest::command::CommandMessagePlugin;
#[cfg(test)]
use vmux_manifest::command::{CommandDefinition, CommandInvocation, CommandRuntimePlugin};
#[cfg(test)]
use vmux_manifest::manifest::ManifestPlugin;

use crate::host::PageOpenResponse;
use crate::input::{RECENT_INTERACTION_WINDOW, RecentBrowserInteraction};
use crate::scroll::PageInteractionTargets;
use crate::targets::{BrowserTarget, BrowserTargetKind};

pub(crate) struct NavigationPlugin;

impl Plugin for NavigationPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(ManifestPlugin::new(crate::Feature::MANIFEST));
        app.add_message::<vmux_transport::ServiceRequest>()
            .add_message::<WebviewCommittedNavigationEvent>()
            .add_message::<HostHistoryStep>()
            .add_message::<ActivatePane>()
            .add_message::<BrowserGoBackRequest>()
            .add_message::<BrowserGoForwardRequest>()
            .add_message::<BrowserNavigateRequest>()
            .add_message::<OpenInNewStackRequest>()
            .add_plugins((
                PipelinePlugin,
                CommandMessagePlugin {
                    registrations: &[OpenHistoryRequest::COMMAND_MESSAGE],
                },
            ))
            .add_message::<OpenHistoryRequest>()
            .configure_sets(
                Update,
                crate::BrowserSystemSet::Navigate
                    .after(vmux_transport::ServiceMessageSet)
                    .before(vmux_ecs::PageOpenSet::ResolveTarget),
            )
            .add_systems(
                Update,
                (
                    drain_committed,
                    navigate.in_set(crate::BrowserSystemSet::Navigate),
                    go_back.in_set(crate::BrowserSystemSet::Navigate),
                    go_forward.in_set(crate::BrowserSystemSet::Navigate),
                    open_in_new_stack.in_set(crate::BrowserSystemSet::Navigate),
                    open_history.in_set(DomainSet::Domain),
                ),
            )
            .add_systems(
                Update,
                (sync_tab_metadata, record_visits)
                    .chain()
                    .after(crate::BrowserSystemSet::ApplyFallbackPageIcons),
            );
    }
}

#[vmux_manifest::command::command("browser_open_history")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenHistoryRequest;

fn drain_committed(
    receiver: Res<WebviewCommittedNavigationReceiver>,
    browsers: Option<NonSend<Browsers>>,
    infrastructure: Query<(), With<crate::InfrastructureWebview>>,
    retired_infrastructure: Query<&crate::RetiredInfrastructureWebview>,
    mut commands: Commands,
    mut writer: MessageWriter<WebviewCommittedNavigationEvent>,
) {
    while let Some(ev) = receiver.0.try_recv() {
        if infrastructure.contains(ev.webview)
            || retired_infrastructure
                .iter()
                .any(|retired| retired.0 == ev.webview)
        {
            continue;
        }
        if ev.is_main_frame
            && let Some(browsers) = browsers.as_ref()
            && has_browser(browsers, ev.webview)
        {
            let Some((generation, revision)) =
                commit_navigation(browsers, &ev.webview, &ev.url, ev.navigation_epoch)
            else {
                continue;
            };
            commands
                .entity(ev.webview)
                .try_remove::<crate::snapshot::LastSnapshotRefs>()
                .try_insert((
                    BinIpcSurfaceGeneration(generation),
                    BinIpcNavigationRevision(revision),
                ));
        }
        writer.write(ev);
    }
}

#[derive(Component)]
struct LastRecordedVisit(String);

fn record_visits(
    changed_tabs: Populated<
        (Entity, &PageMetadata, Option<&LastRecordedVisit>),
        (With<Stack>, Changed<PageMetadata>),
    >,
    mut commands: Commands,
) {
    for (entity, meta, previous) in &changed_tabs {
        if meta.url.is_empty() || meta.url == "about:blank" {
            continue;
        }

        if let Some(previous) = previous
            && previous.0 == meta.url
        {
            continue;
        }
        commands
            .entity(entity)
            .insert(LastRecordedVisit(meta.url.clone()));
        commands.spawn((
            Visit,
            meta.clone(),
            CreatedAt(vmux_ecs::UnixMillis::now().0),
        ));
    }
}

fn sync_tab_metadata(
    browser_q: Populated<
        (
            Entity,
            &PageMetadata,
            Option<&vmux_ecs::PageIdentity>,
            &ChildOf,
        ),
        (
            With<Browser>,
            Or<(Changed<PageMetadata>, Changed<vmux_ecs::PageIdentity>)>,
        ),
    >,
    tab_q: Query<Option<&PageMetadata>, With<Stack>>,
    status_q: Query<(), With<Header>>,
    side_sheet_q: Query<(), With<SideSheet>>,
    surfaces: StackSurface,
    mut commands: Commands,
) {
    for (browser, meta, identity, child_of) in &browser_q {
        let parent = child_of.get();
        if !surfaces.is_settled(parent, browser) {
            continue;
        }
        let Ok(parent_meta) = tab_q.get(parent) else {
            continue;
        };
        if status_q.contains(parent) || side_sheet_q.contains(parent) {
            continue;
        }
        let content_is_web = meta.url.starts_with("http://") || meta.url.starts_with("https://");
        let content_is_agent = VmuxRoute::try_from(meta.url.as_str())
            .ok()
            .is_some_and(|route| route.as_ref().host_str() == Some("sessions"));
        if parent_meta.as_ref().is_some_and(|metadata| {
            VmuxRoute::try_from(metadata.url.as_str())
                .ok()
                .is_some_and(|route| route.as_ref().host_str() == Some("sessions"))
        }) && !content_is_web
            && !content_is_agent
        {
            continue;
        }
        if let Some(parent_url) = parent_meta.as_ref().map(|m| m.url.as_str())
            && VmuxRoute::try_from(parent_url).is_ok()
            && (meta.url.starts_with("data:") || meta.url.is_empty())
        {
            continue;
        }
        if let Ok(mut ecmds) = commands.get_entity(parent) {
            ecmds.insert(meta.clone());
            match identity {
                Some(identity) => ecmds.insert(identity.clone()),
                None => ecmds.remove::<vmux_ecs::PageIdentity>(),
            };
        }
    }
}

fn go_back(
    mut reader: PopulatedMessageReader<BrowserGoBackRequest>,
    targets: PageInteractionTargets,
    histories: Query<&HostHistory>,
    child_of: Query<&ChildOf>,
    mut host_history_steps: MessageWriter<HostHistoryStep>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve_webview(request.pane.as_deref()) else {
            continue;
        };
        let owner = child_of.get(webview).ok().and_then(|parent| {
            let stack = parent.get();
            if histories.get(stack).is_ok_and(|h| h.cursor > 0) {
                Some(stack)
            } else {
                histories
                    .get(webview)
                    .is_ok_and(|h| h.cursor > 0)
                    .then_some(webview)
            }
        });
        if let Some(owner) = owner {
            host_history_steps.write(HostHistoryStep {
                webview: owner,
                delta: HostHistoryDelta::Back,
            });
            continue;
        }
        commands.trigger(RequestGoBack { webview });
    }
}

fn go_forward(
    mut reader: PopulatedMessageReader<BrowserGoForwardRequest>,
    targets: PageInteractionTargets,
    histories: Query<&HostHistory>,
    child_of: Query<&ChildOf>,
    mut host_history_steps: MessageWriter<HostHistoryStep>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve_webview(request.pane.as_deref()) else {
            continue;
        };
        let owner = child_of.get(webview).ok().and_then(|parent| {
            let stack = parent.get();
            let can_forward = |h: &HostHistory| h.cursor + 1 < h.entries.len();
            if histories.get(stack).is_ok_and(can_forward) {
                Some(stack)
            } else {
                histories
                    .get(webview)
                    .is_ok_and(can_forward)
                    .then_some(webview)
            }
        });
        if let Some(owner) = owner {
            host_history_steps.write(HostHistoryStep {
                webview: owner,
                delta: HostHistoryDelta::Forward,
            });
            continue;
        }
        commands.trigger(RequestGoForward { webview });
    }
}

fn open_history(
    mut reader: PopulatedMessageReader<OpenHistoryRequest>,
    focus: FocusedStack,
    mut writer: MessageWriter<PageOpenRequest>,
) {
    for _ in reader.read() {
        let Some(pane) = focus.pane else {
            continue;
        };
        writer.write(PageOpenRequest {
            target: PageOpenTarget::NewStackInPane(pane),
            url: "vmux://history/".to_string(),
            request_id: None,
        });
    }
}

fn open_in_new_stack(
    mut reader: PopulatedMessageReader<OpenInNewStackRequest>,
    focus: FocusedStack,
    panes: Query<Entity, (With<Pane>, Without<PaneSplit>)>,
    mut page_open_writer: MessageWriter<PageOpenRequest>,
) {
    for request in reader.read() {
        let Some(pane) = focus.pane.filter(|p| panes.contains(*p)) else {
            continue;
        };
        page_open_writer.write(PageOpenRequest {
            target: PageOpenTarget::NewStackInPane(pane),
            url: request.url.clone(),
            request_id: None,
        });
    }
}

#[derive(QueryData)]
struct NavigateNode {
    is_pane: Has<Pane>,
    is_split: Has<PaneSplit>,
    is_stack: Has<Stack>,
    is_retiring: Has<Retiring>,
    parent: Option<&'static ChildOf>,
    interaction: Option<&'static RecentBrowserInteraction>,
}

fn navigate(
    mut reader: PopulatedMessageReader<BrowserNavigateRequest>,
    focus: FocusedStack,
    layout: LayoutFocus,
    nodes: Query<NavigateNode>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(|| Instant::from(&Clock::default()), Instant::from);
    for request in reader.read() {
        let BrowserNavigateRequest {
            url,
            pane,
            request_id,
            new_stack,
            profile,
        } = request.clone();
        if let Some(s) = pane.as_deref() {
            let resolved = BrowserTarget::try_from(s).ok().and_then(|target| {
                let item = nodes.get(target.entity).ok()?;
                match target.kind {
                    BrowserTargetKind::Pane if item.is_pane && !item.is_split => {
                        Some((target.entity, None))
                    }
                    BrowserTargetKind::Stack if item.is_stack && !item.is_retiring => {
                        let parent = item.parent?.parent();
                        let p = nodes.get(parent).ok()?;
                        (p.is_pane && !p.is_split).then_some((parent, Some(target.entity)))
                    }
                    _ => None,
                }
            });
            let Some((target, explicit_stack)) = resolved else {
                let err = format!("browser_navigate: invalid pane id '{s}'");
                if let Ok(response) =
                    vmux_transport::ServiceRequest::try_from(PageOpenResponse(request_id, Err(err)))
                {
                    commands.write_message(response);
                }
                continue;
            };
            let active_stack = explicit_stack.or_else(|| layout.stack(target));
            let open_target = if new_stack {
                let activate_new = active_stack.is_none_or(|stack| {
                    nodes
                        .get(stack)
                        .ok()
                        .and_then(|item| item.interaction)
                        .is_none_or(|i| {
                            now.saturating_duration_since(i.at) >= RECENT_INTERACTION_WINDOW
                        })
                });
                let activated = if activate_new {
                    LastActivatedAt(vmux_ecs::UnixMillis::now().0)
                } else {
                    LastActivatedAt(0)
                };
                let stack = commands
                    .spawn((StackBundle::default(), activated, ChildOf(target)))
                    .id();
                if let Some(profile) = profile {
                    commands.write_message(ActivatePane {
                        profile: ProfileId::from(profile),
                        active: ActiveStack {
                            tab: None,
                            pane: Some(target),
                            stack: Some(stack),
                        },
                    });
                }
                PageOpenTarget::Stack(stack)
            } else {
                active_stack
                    .map(PageOpenTarget::Stack)
                    .unwrap_or(PageOpenTarget::NewStackInPane(target))
            };
            commands.write_message(PageOpenRequest {
                target: open_target,
                url,
                request_id,
            });
        } else if !new_stack && let Some(stack) = focus.stack {
            commands.write_message(PageOpenRequest {
                target: PageOpenTarget::Stack(stack),
                url,
                request_id,
            });
        } else if let Some(pane) = focus
            .pane
            .filter(|pane| nodes.get(*pane).is_ok_and(|n| n.is_pane && !n.is_split))
        {
            commands.write_message(PageOpenRequest {
                target: PageOpenTarget::NewStackInPane(pane),
                url,
                request_id,
            });
        } else if let Ok(response) = vmux_transport::ServiceRequest::try_from(PageOpenResponse(
            request_id,
            Err("browser_navigate: no focused pane".to_string()),
        )) {
            commands.write_message(response);
        }
    }
}

#[cfg(test)]
mod visit_tests {
    use super::*;
    use vmux_contract::layout::surface::Current;
    use vmux_ecs::channel::ChannelSender;

    struct Visits {
        app: App,
        stack: Entity,
        page: Entity,
    }

    impl Visits {
        fn new() -> Self {
            let mut app = App::new();
            let (_, receiver) = ChannelSender::unbounded();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                CommandRuntimePlugin,
                NavigationPlugin,
            ))
            .insert_resource(WebviewCommittedNavigationReceiver(receiver.0))
            .add_message::<PageOpenRequest>()
            .add_message::<BrowserNavigateRequest>()
            .add_message::<BrowserGoBackRequest>()
            .add_message::<BrowserGoForwardRequest>()
            .add_message::<OpenInNewStackRequest>()
            .add_message::<ActivatePane>();
            let stack = app.world_mut().spawn(StackBundle::default()).id();
            let page = app
                .world_mut()
                .spawn((Browser, PageMetadata::default(), ChildOf(stack)))
                .id();
            app.world_mut().entity_mut(stack).insert(Current {
                surface: Some(page),
                metadata: PageMetadata::default(),
            });
            Self { app, stack, page }
        }

        fn navigate(&mut self, url: &str, title: &str) {
            self.app
                .world_mut()
                .entity_mut(self.page)
                .insert(PageMetadata {
                    url: url.to_string(),
                    title: title.to_string(),
                    ..Default::default()
                });
            self.app.update();
        }

        fn urls(&mut self) -> Vec<String> {
            let mut visits = self
                .app
                .world_mut()
                .query_filtered::<&PageMetadata, With<Visit>>();
            let mut urls = Vec::new();
            for visit in visits.iter(self.app.world()) {
                urls.push(visit.url.clone());
            }
            urls.sort();
            urls
        }
    }

    #[test]
    fn visit_recording_follows_url_transitions_and_ignores_metadata_updates() {
        let mut visits = Visits::new();
        visits.navigate("", "");
        visits.navigate("about:blank", "Empty");
        visits.navigate("https://a.example/", "A");
        visits.navigate("https://a.example/", "A renamed");
        visits.navigate("https://b.example/", "B");
        visits.navigate("https://a.example/", "A returned");
        assert_eq!(
            visits.urls(),
            [
                "https://a.example/",
                "https://a.example/",
                "https://b.example/"
            ]
        );
    }

    #[test]
    fn replacing_a_stack_drops_its_visit_cursor() {
        let mut visits = Visits::new();
        visits.navigate("https://a.example/", "A");
        visits.app.world_mut().despawn(visits.stack);
        visits.stack = visits.app.world_mut().spawn(StackBundle::default()).id();
        visits.page = visits
            .app
            .world_mut()
            .spawn((Browser, ChildOf(visits.stack)))
            .id();
        visits
            .app
            .world_mut()
            .entity_mut(visits.stack)
            .insert(Current {
                surface: Some(visits.page),
                metadata: PageMetadata::default(),
            });
        visits.navigate("https://a.example/", "A reopened");
        assert_eq!(visits.urls(), ["https://a.example/", "https://a.example/"]);
    }
}

#[cfg(test)]
mod committed_navigation_tests {
    use std::time::Instant;

    use super::*;
    use vmux_cef::core::prelude::{
        TransitionCore, TransitionQualifiers, WebviewCommittedNavigationEvent,
    };
    use vmux_cef::prelude::WebviewCommittedNavigationReceiver;
    use vmux_ecs::channel::ChannelSender;

    #[derive(Resource, Default)]
    struct Collected(Vec<Entity>);

    fn collect(
        mut events: MessageReader<WebviewCommittedNavigationEvent>,
        mut collected: ResMut<Collected>,
    ) {
        collected.0.extend(events.read().map(|event| event.webview));
    }

    #[test]
    fn infrastructure_navigation_is_not_forwarded() {
        let mut app = App::new();
        let infrastructure = app.world_mut().spawn((crate::InfrastructureWebview,)).id();
        let visible = app.world_mut().spawn_empty().id();
        let (sender, receiver) = ChannelSender::unbounded();
        app.insert_resource(WebviewCommittedNavigationReceiver(receiver.0))
            .init_resource::<Collected>()
            .add_message::<WebviewCommittedNavigationEvent>()
            .add_systems(Update, (drain_committed, collect).chain());
        app.world_mut().despawn(infrastructure);
        app.world_mut()
            .spawn(crate::RetiredInfrastructureWebview(infrastructure));
        for webview in [infrastructure, visible] {
            sender
                .send(WebviewCommittedNavigationEvent {
                    at: Instant::now(),
                    webview,
                    url: "https://example.com".into(),
                    is_main_frame: true,
                    navigation_epoch: None,
                    transition: TransitionCore::Link,
                    qualifiers: TransitionQualifiers::default(),
                })
                .unwrap();
        }

        app.update();

        assert_eq!(app.world().resource::<Collected>().0, [visible]);
    }
}

#[cfg(test)]
mod command_definition_tests {
    use vmux_api::protocol::AgentCommandTool;

    use super::*;

    #[test]
    fn history_mcp_definition_dispatches_to_the_typed_request() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_plugins(ManifestPlugin::new(crate::Feature::MANIFEST))
            .add_plugins(CommandRuntimePlugin)
            .add_plugins(CommandMessagePlugin {
                registrations: &[OpenHistoryRequest::COMMAND_MESSAGE],
            })
            .add_message::<OpenHistoryRequest>();
        app.update();

        let mut query = app.world_mut().query::<&CommandDefinition>();
        let tools = query
            .iter(app.world())
            .filter(|definition| {
                definition.id == "browser_open_history"
                    || definition
                        .aliases
                        .iter()
                        .any(|alias| alias == "browser_open_history")
            })
            .filter_map(|definition| AgentCommandTool::try_from(definition).ok())
            .collect::<Vec<_>>();
        assert_eq!(
            tools
                .iter()
                .map(|tool| tool.name.as_str())
                .collect::<Vec<_>>(),
            ["browser_open_history"],
        );

        app.world_mut()
            .resource_mut::<Messages<CommandInvocation>>()
            .write(CommandInvocation::from((
                Entity::PLACEHOLDER,
                "browser_open_history",
            )));
        app.update();
        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<OpenHistoryRequest>>()
                .drain()
                .count(),
            1,
        );
    }
}
