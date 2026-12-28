use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_log::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use vmux_api::mcp::McpLinkOpenRequest;
use vmux_ecs::{JobWake, PageOpenRequest, PageOpenTarget, TaskPoll, UiEvent};

use super::{ConnectionSet, McpCatalogServer, McpPageState, snapshot};
use crate::platform::OpenedExternalUrl;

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

fn open(
    trigger: On<UiEvent<McpLinkOpenRequest>>,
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
    let sign_in = states.get(event.page).is_ok_and(|state| {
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
            ChildOf(event.page),
        ));
    } else if sign_in {
        browsers.write(vmux_ecs::browser::BrowserOpenRequest {
            source: event.page,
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
    proxy: Option<Res<bevy_winit::EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    for (entity, link) in &requests {
        let url = link.0.clone();
        let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
        commands
            .entity(entity)
            .insert(ExternalLinkTask(IoTaskPool::get().spawn(async move {
                let result = OpenedExternalUrl::try_from(url.as_str()).map(|_| ());
                if let Some(wake) = wake {
                    let _ = wake.send_event(bevy_winit::WinitUserEvent::WakeUp);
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
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut task) in &mut tasks {
        let Some(result) = poll.poll(&mut task.0) else {
            continue;
        };
        if let Err(error) = result {
            warn!("Failed to open external connector link: {error}");
        }
        commands.entity(entity).despawn();
    }
}
