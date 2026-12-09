use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use bevy::app::{App, Plugin, Update};
use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task};
use bevy_cef::prelude::UiInput;
use vmux_api::mcp::McpLinkOpenRequest;
use vmux_ecs::{JobWake, PageOpenRequest, PageOpenTarget};

use super::{ConnectionSet, McpCatalogServer, McpPageState, snapshot};

pub(super) struct LinksPlugin;

impl Plugin for LinksPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(open).add_systems(
            Update,
            (start, finish)
                .chain()
                .after(snapshot::SnapshotSet)
                .in_set(ConnectionSet),
        );
    }
}

#[derive(Component)]
pub(super) struct ExternalLink(pub(super) String);

#[derive(Component)]
struct ExternalLinkTask(Task<Result<(), String>>);

struct SystemBrowser;

impl SystemBrowser {
    fn open(url: &str) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        let program = "open";
        #[cfg(not(target_os = "macos"))]
        let program = "xdg-open";
        let status = std::process::Command::new(program)
            .arg(url)
            .status()
            .map_err(|error| error.to_string())?;
        if !status.success() {
            return Err(format!("System browser failed ({status})"));
        }
        Ok(())
    }
}

fn open(
    trigger: On<UiInput<McpLinkOpenRequest>>,
    states: Query<&McpPageState>,
    catalog: Query<&McpCatalogServer>,
    mut opens: MessageWriter<PageOpenRequest>,
    mut browsers: MessageWriter<vmux_ecs::browser::BrowserOpenRequest>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let url = &event.payload.url;
    if !url::Url::parse(url).is_ok_and(|parsed| parsed.scheme() == "https") {
        return;
    }
    let sign_in = states.get(event.webview).is_ok_and(|state| {
        state
            .authorization
            .as_ref()
            .is_some_and(|authorization| &authorization.url == url)
    });
    let setup = catalog
        .iter()
        .any(|server| server.setup_url.as_ref() == Some(url));
    if !sign_in && !setup {
        return;
    }
    if event.payload.external {
        commands.spawn((
            Name::new("Open connector link externally"),
            ExternalLink(url.clone()),
            ChildOf(event.webview),
        ));
    } else if sign_in {
        browsers.write(vmux_ecs::browser::BrowserOpenRequest {
            source: event.webview,
            url: url.clone(),
        });
    } else {
        opens.write(PageOpenRequest {
            target: PageOpenTarget::NewStack,
            url: url.clone(),
            request_id: None,
        });
    }
}

fn start(
    requests: Query<(Entity, &ExternalLink), Without<ExternalLinkTask>>,
    proxy: Option<Res<bevy::winit::EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    for (entity, link) in &requests {
        let url = link.0.clone();
        let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
        commands
            .entity(entity)
            .insert(ExternalLinkTask(IoTaskPool::get().spawn(async move {
                let result = SystemBrowser::open(&url);
                if let Some(wake) = wake {
                    let _ = wake.send_event(bevy::winit::WinitUserEvent::WakeUp);
                }
                result
            })));
    }
}

fn finish(
    mut tasks: Query<(Entity, &mut ExternalLinkTask)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (entity, mut task) in &mut tasks {
        let Poll::Ready(result) = Future::poll(Pin::new(&mut task.0), &mut context) else {
            continue;
        };
        if let Err(error) = result {
            warn!("Failed to open external connector link: {error}");
        }
        commands.entity(entity).despawn();
    }
}
