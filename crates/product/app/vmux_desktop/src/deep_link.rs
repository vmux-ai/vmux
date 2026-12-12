use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use bevy_cef::prelude::{JsEmitEventPlugin, Receive};
use vmux_api::deep_link::DeepLinkIntent;
use vmux_browser::{BridgeOrigin, OpenRequest};
use vmux_command::{CommandBarOpenRequest, ReadCommandRequests};
use vmux_ecs::{JobWake, PageMetadata};

use crate::ShowAllWindowsRequest;
use crate::runtime::ShowAllWindowsSet;

const BRIDGE_DEEP_LINK_CHANNEL: &str = "vmux-deep-link";

pub struct DeepLinkPlugin;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ExternalUrlOpened(pub String);

impl TryFrom<String> for ExternalUrlOpened {
    type Error = ();

    fn try_from(arg: String) -> Result<Self, Self::Error> {
        arg.get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("vmux://"))
            .then_some(Self(arg))
            .ok_or(())
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct PendingDeepLink(pub DeepLinkIntent);

#[derive(serde::Deserialize)]
struct BridgeDeepLinkRequest {
    channel: String,
    url: String,
}

impl Plugin for DeepLinkPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ExternalUrlOpened>()
            .add_plugins(JsEmitEventPlugin::<BridgeDeepLinkRequest>::default())
            .add_observer(receive_bridge)
            .add_systems(Startup, read_launch_args);
        #[cfg(target_os = "macos")]
        {
            if let Some(handler) = crate::driver::macos_url::MacOsUrlHandler::install(None) {
                app.world_mut().insert_non_send(handler);
            }
            app.add_systems(Startup, attach_macos_proxy).add_systems(
                Update,
                (drain_macos, enqueue, ApplyDeferred, dispatch)
                    .chain()
                    .before(ReadCommandRequests)
                    .before(ShowAllWindowsSet),
            );
        }
        #[cfg(not(target_os = "macos"))]
        {
            app.add_systems(
                Update,
                (enqueue, ApplyDeferred, dispatch)
                    .chain()
                    .before(ReadCommandRequests)
                    .before(ShowAllWindowsSet),
            );
        }
    }
}

fn read_launch_args(mut opened: MessageWriter<ExternalUrlOpened>) {
    for arg in std::env::args().skip(1) {
        if let Ok(url) = ExternalUrlOpened::try_from(arg) {
            opened.write(url);
        }
    }
}

#[cfg(target_os = "macos")]
fn attach_macos_proxy(
    proxy: Option<Res<EventLoopProxyWrapper>>,
    handler: Option<NonSend<crate::driver::macos_url::MacOsUrlHandler>>,
) {
    let (Some(proxy), Some(handler)) = (proxy, handler) else {
        return;
    };
    handler.attach_proxy((**proxy).clone());
}

#[cfg(target_os = "macos")]
fn drain_macos(
    handler: Option<NonSend<crate::driver::macos_url::MacOsUrlHandler>>,
    mut opened: MessageWriter<ExternalUrlOpened>,
) {
    let Some(handler) = handler else {
        return;
    };
    for url in handler.drain() {
        opened.write(ExternalUrlOpened(url));
    }
}

fn receive_bridge(
    trigger: On<Receive<BridgeDeepLinkRequest>>,
    pages: Query<&PageMetadata>,
    origins: Query<&BridgeOrigin>,
    mut opened: MessageWriter<ExternalUrlOpened>,
    wake: Option<Res<JobWake>>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
) {
    let request = &trigger.payload;
    if request.channel != BRIDGE_DEEP_LINK_CHANNEL {
        return;
    }
    let Ok(page) = pages.get(trigger.event().webview) else {
        return;
    };
    let Ok(parsed) = url::Url::parse(&page.url) else {
        return;
    };
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return;
    }
    let Some(host) = parsed.host_str() else {
        return;
    };
    let authority = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    if !origins
        .iter()
        .any(|origin| origin.0.eq_ignore_ascii_case(&authority))
    {
        return;
    }
    opened.write(ExternalUrlOpened(request.url.clone()));
    if let Some(wake) = wake {
        vmux_ecs::JobWakeOps(&wake).wake();
    } else if let Some(proxy) = proxy {
        let _ = (**proxy).send_event(WinitUserEvent::WakeUp);
    }
}

fn enqueue(mut reader: MessageReader<ExternalUrlOpened>, mut commands: Commands) {
    for ExternalUrlOpened(raw) in reader.read() {
        match DeepLinkIntent::parse(raw) {
            Ok(intent) => {
                commands.spawn((Name::new("Pending deep link"), PendingDeepLink(intent)));
            }
            Err(error) => {
                bevy::log::warn!("ignoring invalid deep link: {error}");
            }
        }
    }
}

fn dispatch(
    windows: Query<(), With<PrimaryWindow>>,
    focus: vmux_layout::active_pane::FocusedStack,
    splash: Query<&crate::boot_status::SplashStatus>,
    pending: Query<(Entity, &PendingDeepLink)>,
    mut show_windows: MessageWriter<ShowAllWindowsRequest>,
    mut open_requests: MessageWriter<OpenRequest>,
    mut command_bar: MessageWriter<CommandBarOpenRequest>,
    wake: Option<Res<JobWake>>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let stack_ready = focus.as_ref().and_then(|active| active.stack).is_some();
    let splash_ready = splash.iter().all(|status| status.reveal_ready);
    if windows.is_empty() || pending.is_empty() || !stack_ready || !splash_ready {
        return;
    }
    for (entity, PendingDeepLink(intent)) in &pending {
        show_windows.write(ShowAllWindowsRequest);
        match intent {
            DeepLinkIntent::RunPrompt { prompt, url, .. } => {
                if let Some(url) = url.clone() {
                    open_requests.write(OpenRequest::focused(Some(url)));
                }
                command_bar.write(CommandBarOpenRequest::query(prompt.clone()));
            }
            DeepLinkIntent::OpenUrl { url } | DeepLinkIntent::OpenPage { url } => {
                open_requests.write(OpenRequest::focused(Some(url.clone())));
            }
        }
        commands.entity(entity).despawn();
    }
    if let Some(wake) = wake {
        vmux_ecs::JobWakeOps(&wake).wake();
    } else if let Some(proxy) = proxy {
        let _ = (**proxy).send_event(WinitUserEvent::WakeUp);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Wake, Waker};

    use bevy::ecs::schedule::{NodeId, Schedules};

    use super::*;

    struct WakeCounter(AtomicUsize);

    impl Wake for WakeCounter {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn test_app() -> App {
        let mut app = App::new();
        app.add_message::<ShowAllWindowsRequest>()
            .add_message::<OpenRequest>()
            .add_message::<CommandBarOpenRequest>()
            .add_plugins(DeepLinkPlugin);
        app
    }

    fn probe_consumer() {}

    #[test]
    fn non_ascii_cli_arguments_do_not_panic() {
        assert_eq!(ExternalUrlOpened::try_from("あああ".to_string()), Err(()));
        assert_eq!(
            ExternalUrlOpened::try_from("🚀vmux://run?prompt=hi".to_string()),
            Err(())
        );
        assert_eq!(ExternalUrlOpened::try_from("short".to_string()), Err(()));
        assert_eq!(
            ExternalUrlOpened::try_from("VMUX://run?prompt=hi".to_string()),
            Ok(ExternalUrlOpened("VMUX://run?prompt=hi".to_string()))
        );
    }

    #[test]
    fn queues_cold_start_deep_link_until_primary_window_is_ready() {
        let mut app = test_app();
        let wakes = Arc::new(WakeCounter(AtomicUsize::new(0)));
        app.insert_resource(JobWake(Waker::from(Arc::clone(&wakes))));
        app.world_mut()
            .resource_mut::<Messages<ExternalUrlOpened>>()
            .write(ExternalUrlOpened(
                "vmux://run?prompt=Compare%20laptops&url=https%3A%2F%2Fvmux.ai".to_string(),
            ));
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&PendingDeepLink>()
                .iter(app.world())
                .count(),
            1
        );
        assert_eq!(wakes.0.load(Ordering::SeqCst), 0);

        app.world_mut().spawn(PrimaryWindow);
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&PendingDeepLink>()
                .iter(app.world())
                .count(),
            1
        );

        let stack = app.world_mut().spawn_empty().id();
        app.world_mut().spawn(
            vmux_layout::active_pane::ActiveStack {
                tab: None,
                pane: None,
                stack: Some(stack),
            }
            .local_bundle(),
        );
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&PendingDeepLink>()
                .iter(app.world())
                .count(),
            0
        );
        assert_eq!(wakes.0.load(Ordering::SeqCst), 1);
        let opens: Vec<_> = app
            .world()
            .resource::<Messages<OpenRequest>>()
            .iter_current_update_messages()
            .collect();
        assert_eq!(opens.len(), 1);
        assert_eq!(opens[0].url.as_deref(), Some("https://vmux.ai"));
        let bar_opens: Vec<_> = app
            .world()
            .resource::<Messages<CommandBarOpenRequest>>()
            .iter_current_update_messages()
            .collect();
        assert_eq!(bar_opens.len(), 1);
        assert_eq!(
            bar_opens[0],
            &CommandBarOpenRequest::query("Compare laptops")
        );
    }

    #[test]
    fn rejects_invalid_deep_links_without_dispatching() {
        let mut app = test_app();
        app.world_mut().spawn(PrimaryWindow);
        app.world_mut()
            .resource_mut::<Messages<ExternalUrlOpened>>()
            .write(ExternalUrlOpened(
                "vmux://open?url=file%3A%2F%2F%2Fetc%2Fpasswd".to_string(),
            ));
        app.update();
        assert_eq!(
            app.world()
                .resource::<Messages<OpenRequest>>()
                .iter_current_update_messages()
                .count(),
            0
        );
        assert_eq!(
            app.world()
                .resource::<Messages<CommandBarOpenRequest>>()
                .iter_current_update_messages()
                .count(),
            0
        );
    }

    #[test]
    fn dispatch_runs_before_command_and_window_consumers() {
        let mut app = test_app();
        app.add_systems(
            Update,
            (
                probe_consumer.in_set(ReadCommandRequests),
                probe_consumer.in_set(ShowAllWindowsSet),
            ),
        );
        let mut schedules = app.world_mut().remove_resource::<Schedules>().unwrap();
        let mut update = schedules.remove(Update).unwrap();
        update.initialize(app.world_mut()).unwrap();
        let graph = update.graph();
        let dispatch_set = graph
            .system_sets
            .get_key(dispatch.into_system_set().intern())
            .unwrap();
        let read_set = graph
            .system_sets
            .get_key(ReadCommandRequests.intern())
            .unwrap();
        let show_set = graph
            .system_sets
            .get_key(ShowAllWindowsSet.intern())
            .unwrap();
        let dispatch_system = graph
            .systems_in_set(dispatch.into_system_set().intern())
            .unwrap()[0];

        assert!(
            graph
                .dependency()
                .graph()
                .contains_edge(NodeId::Set(dispatch_set), NodeId::Set(read_set))
                || graph
                    .dependency()
                    .graph()
                    .contains_edge(NodeId::System(dispatch_system), NodeId::Set(read_set))
        );
        assert!(
            graph
                .dependency()
                .graph()
                .contains_edge(NodeId::Set(dispatch_set), NodeId::Set(show_set))
                || graph
                    .dependency()
                    .graph()
                    .contains_edge(NodeId::System(dispatch_system), NodeId::Set(show_set))
        );
    }

    #[test]
    fn bridge_deep_link_accepts_trusted_origin_and_rejects_untrusted_origins() {
        let mut app = test_app();
        let wakes = Arc::new(WakeCounter(AtomicUsize::new(0)));
        app.insert_resource(JobWake(Waker::from(Arc::clone(&wakes))));
        app.world_mut().spawn(PrimaryWindow);
        app.world_mut().spawn(BridgeOrigin("vmux.ai"));

        let untrusted = app
            .world_mut()
            .spawn(PageMetadata {
                url: "https://evil.example/use-cases".to_string(),
                ..default()
            })
            .id();
        let spoofed_http = app
            .world_mut()
            .spawn(PageMetadata {
                url: "http://vmux.ai/use-cases".to_string(),
                ..default()
            })
            .id();
        let spoofed_suffix = app
            .world_mut()
            .spawn(PageMetadata {
                url: "https://vmux.ai.evil.example/use-cases".to_string(),
                ..default()
            })
            .id();
        let spoofed_userinfo = app
            .world_mut()
            .spawn(PageMetadata {
                url: "https://evil@vmux.ai/use-cases".to_string(),
                ..default()
            })
            .id();
        let trusted = app
            .world_mut()
            .spawn(PageMetadata {
                url: "https://vmux.ai/use-cases".to_string(),
                ..default()
            })
            .id();
        let stack = app.world_mut().spawn_empty().id();
        app.world_mut().spawn(
            vmux_layout::active_pane::ActiveStack {
                tab: None,
                pane: None,
                stack: Some(stack),
            }
            .local_bundle(),
        );

        for webview in [untrusted, spoofed_http, spoofed_suffix, spoofed_userinfo] {
            app.world_mut().trigger(Receive {
                webview,
                payload: BridgeDeepLinkRequest {
                    channel: BRIDGE_DEEP_LINK_CHANNEL.to_string(),
                    url: "vmux://run?prompt=Untrusted".to_string(),
                },
            });
        }
        app.world_mut().trigger(Receive {
            webview: trusted,
            payload: BridgeDeepLinkRequest {
                channel: "other-channel".to_string(),
                url: "vmux://run?prompt=WrongChannel".to_string(),
            },
        });
        app.update();
        assert_eq!(wakes.0.load(Ordering::SeqCst), 0);
        assert_eq!(
            app.world()
                .resource::<Messages<CommandBarOpenRequest>>()
                .iter_current_update_messages()
                .count(),
            0
        );

        app.world_mut().trigger(Receive {
            webview: trusted,
            payload: BridgeDeepLinkRequest {
                channel: BRIDGE_DEEP_LINK_CHANNEL.to_string(),
                url: "vmux://run?prompt=Review%20PR".to_string(),
            },
        });
        app.update();
        assert!(wakes.0.load(Ordering::SeqCst) >= 1);
        let bar_opens: Vec<_> = app
            .world()
            .resource::<Messages<CommandBarOpenRequest>>()
            .iter_current_update_messages()
            .collect();
        assert_eq!(bar_opens, vec![&CommandBarOpenRequest::query("Review PR")]);
    }

    #[test]
    fn internal_page_deep_links_dispatch_open_requests() {
        let mut app = test_app();
        app.world_mut().spawn(PrimaryWindow);
        let stack = app.world_mut().spawn_empty().id();
        app.world_mut().spawn(
            vmux_layout::active_pane::ActiveStack {
                tab: None,
                pane: None,
                stack: Some(stack),
            }
            .local_bundle(),
        );
        app.world_mut()
            .write_message(ExternalUrlOpened("vmux://debug/".to_string()));
        app.world_mut()
            .write_message(ExternalUrlOpened("vmux://vm/docker/containers".to_string()));
        app.update();
        let opens: Vec<_> = app
            .world()
            .resource::<Messages<OpenRequest>>()
            .iter_current_update_messages()
            .cloned()
            .collect();
        assert_eq!(
            opens,
            vec![
                OpenRequest::focused(Some("vmux://debug/".to_string())),
                OpenRequest::focused(Some("vmux://vm/docker/containers".to_string())),
            ]
        );
    }
}
