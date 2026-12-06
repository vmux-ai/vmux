use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use vmux_api::deep_link::DeepLinkIntent;
use vmux_browser::OpenRequest;
use vmux_command::CommandBarOpenRequest;

use crate::ShowAllWindowsRequest;

pub struct DeepLinkPlugin;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ExternalUrlOpened(pub String);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct PendingDeepLink(pub DeepLinkIntent);

impl Plugin for DeepLinkPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ExternalUrlOpened>()
            .add_systems(Startup, read_launch_args);
        #[cfg(target_os = "macos")]
        {
            app.add_systems(Startup, install_macos_handler)
                .add_systems(Update, (drain_macos, enqueue, dispatch).chain());
        }
        #[cfg(not(target_os = "macos"))]
        {
            app.add_systems(Update, (enqueue, dispatch).chain());
        }
    }
}

fn read_launch_args(mut opened: MessageWriter<ExternalUrlOpened>) {
    for arg in std::env::args().skip(1) {
        if arg.len() >= 7 && arg[..7].eq_ignore_ascii_case("vmux://") {
            opened.write(ExternalUrlOpened(arg));
        }
    }
}

#[cfg(target_os = "macos")]
fn install_macos_handler(world: &mut World) {
    let proxy = world
        .get_resource::<bevy::winit::EventLoopProxyWrapper>()
        .map(|wrapper| (**wrapper).clone());
    if let Some(handler) = crate::driver::macos_url::MacOsUrlHandler::install(proxy) {
        world.insert_non_send(handler);
    }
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
    pending: Query<(Entity, &PendingDeepLink)>,
    mut show_windows: MessageWriter<ShowAllWindowsRequest>,
    mut open_requests: MessageWriter<OpenRequest>,
    mut command_bar: MessageWriter<CommandBarOpenRequest>,
    mut commands: Commands,
) {
    if windows.is_empty() || pending.is_empty() {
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
            DeepLinkIntent::OpenUrl { url } => {
                open_requests.write(OpenRequest::focused(Some(url.clone())));
            }
        }
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> App {
        let mut app = App::new();
        app.add_message::<ShowAllWindowsRequest>()
            .add_message::<OpenRequest>()
            .add_message::<CommandBarOpenRequest>()
            .add_plugins(DeepLinkPlugin);
        app
    }

    #[test]
    fn queues_cold_start_deep_link_until_primary_window_is_ready() {
        let mut app = test_app();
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

        app.world_mut().spawn(PrimaryWindow);
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&PendingDeepLink>()
                .iter(app.world())
                .count(),
            0
        );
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
}
