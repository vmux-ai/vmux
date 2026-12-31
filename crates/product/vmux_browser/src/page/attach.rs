use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::prelude::*;
use vmux_api::{
    VmuxRoute,
    error::{ErrorPageData, FAILED_TO_LOAD, NOT_FOUND},
};
use vmux_contract::layout::ERROR_PAGE_URL;
use vmux_contract::layout::stack::Stack;
use vmux_contract::layout::surface::{HostedPageBundle, SurfaceBlocked, SurfaceHandoff};
use vmux_contract::layout::tab::Retiring;
use vmux_contract::{
    CefPageAttachRequest, PageNavigation, PageOpenDeferred, PageOpenError, PageOpenHandled,
    PageOpenTask,
};
use vmux_ecs::{PageMetadata, PageOpenSet};
use vmux_flex::prelude::Visibility;
use vmux_ui::i18n::translate;

use crate::BrowserBundle;
use crate::host::PageOpenFallbackDeferred;
pub(crate) use crate::tool::NavigationUrlPolicy;

pub(super) struct PageAttachPlugin;

impl Plugin for PageAttachPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CefPageAttachRequest>().add_systems(
            Update,
            (
                queue_cef_requests,
                classify_unclaimed,
                spawn_cef,
                spawn_error,
            )
                .chain()
                .in_set(PageOpenSet::Fallback),
        );
    }
}

#[derive(Component)]
struct CefPageAttachment {
    stack: Entity,
    url: String,
    title: String,
    bg_color: Option<String>,
}

impl From<&CefPageAttachRequest> for CefPageAttachment {
    fn from(request: &CefPageAttachRequest) -> Self {
        Self {
            stack: request.stack,
            url: request.url.clone(),
            title: request.title.clone(),
            bg_color: request.bg_color.clone(),
        }
    }
}

#[derive(Component)]
pub(super) struct ErrorPageAttachment {
    stack: Entity,
    title_message_id: String,
    message: String,
    url: String,
}

impl From<(Entity, &str, &str)> for ErrorPageAttachment {
    fn from((stack, url, message): (Entity, &str, &str)) -> Self {
        Self {
            stack,
            title_message_id: FAILED_TO_LOAD.to_string(),
            message: message.to_string(),
            url: url.to_string(),
        }
    }
}

impl From<&ErrorPageAttachment> for ErrorPageData {
    fn from(attachment: &ErrorPageAttachment) -> Self {
        Self {
            title_message_id: attachment.title_message_id.clone(),
            message: attachment.message.clone(),
            url: attachment.url.clone(),
        }
    }
}

fn queue_cef_requests(
    mut reader: PopulatedMessageReader<CefPageAttachRequest>,
    mut commands: Commands,
) {
    for request in reader.read() {
        commands.spawn(CefPageAttachment::from(request));
    }
}

fn classify_unclaimed(
    tasks: Populated<
        (
            Entity,
            &PageOpenTask,
            Option<&PageOpenError>,
            Option<&PageOpenFallbackDeferred>,
        ),
        (
            Without<PageOpenHandled>,
            Without<PageOpenDeferred>,
            Without<CefPageAttachment>,
            Without<ErrorPageAttachment>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, task, error, deferred_once) in &tasks {
        if let Some(error) = error {
            commands.entity(entity).insert(ErrorPageAttachment::from((
                task.stack,
                task.url.as_str(),
                error.message.as_str(),
            )));
        } else if VmuxRoute::try_from(task.url.as_str())
            .ok()
            .is_some_and(|route| route.as_ref().host_str() == Some("error"))
        {
            commands.entity(entity).insert(ErrorPageAttachment::from((
                task.stack,
                task.url.as_str(),
                task.url.as_str(),
            )));
        } else if VmuxRoute::try_from(task.url.as_str()).is_ok() {
            if deferred_once.is_none() {
                commands.entity(entity).insert(PageOpenFallbackDeferred);
                continue;
            }
            commands.entity(entity).insert((
                ErrorPageAttachment {
                    stack: task.stack,
                    title_message_id: NOT_FOUND.to_string(),
                    message: String::new(),
                    url: task.url.clone(),
                },
                PageOpenError {
                    message: format!("unknown vmux URL '{}'", task.url),
                },
            ));
        } else if !bool::from(NavigationUrlPolicy(&task.url)) {
            let message = format!("disallowed URL scheme '{}'", task.url);
            commands.entity(entity).insert((
                ErrorPageAttachment::from((task.stack, task.url.as_str(), message.as_str())),
                PageOpenError { message },
            ));
        } else {
            commands.entity(entity).insert(CefPageAttachment {
                stack: task.stack,
                url: task.url.clone(),
                title: task.url.clone(),
                bg_color: None,
            });
        }
    }
}

fn spawn_cef(
    attachments: Populated<(Entity, &CefPageAttachment, Option<&PageOpenTask>)>,
    stacks: Query<(), (With<Stack>, Without<Retiring>)>,
    stack_metadata: Query<&PageMetadata, With<Stack>>,
    children: Query<&Children>,
    time: Res<Time>,
    mut commands: Commands,
) {
    for (entity, attachment, task) in &attachments {
        if !stacks.contains(attachment.stack) {
            if task.is_some() {
                commands
                    .entity(entity)
                    .remove::<CefPageAttachment>()
                    .insert(PageOpenHandled);
            } else {
                commands.entity(entity).despawn();
            }
            continue;
        }
        let navigation = task.map(|task| task.id).unwrap_or_default();
        let previous = children
            .get(attachment.stack)
            .map(|children| children.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for surface in &previous {
            commands.entity(*surface).try_insert(SurfaceBlocked);
        }
        let metadata = task
            .and_then(|_| stack_metadata.get(attachment.stack).ok())
            .filter(|metadata| metadata.url == attachment.url)
            .cloned()
            .unwrap_or_else(|| PageMetadata {
                url: attachment.url.clone(),
                title: attachment.title.clone(),
                bg_color: attachment.bg_color.clone(),
                ..Default::default()
            });
        let committed = stack_metadata
            .get(attachment.stack)
            .ok()
            .filter(|metadata| !metadata.url.is_empty() && metadata.url != attachment.url)
            .cloned();
        if task.is_none() {
            commands
                .entity(attachment.stack)
                .try_insert(PageNavigation(navigation));
        }
        commands
            .entity(attachment.stack)
            .try_insert(metadata.clone());
        let browser = commands
            .spawn((
                BrowserBundle::from((attachment.url.as_str(), metadata.title.as_str())),
                ChildOf(attachment.stack),
            ))
            .id();
        commands.entity(browser).insert((
            metadata,
            Visibility::Hidden,
            SurfaceHandoff {
                fallback: committed,
                ..SurfaceHandoff::from((previous, navigation, 0, time.elapsed()))
            },
        ));
        if task.is_some() {
            commands
                .entity(entity)
                .remove::<CefPageAttachment>()
                .insert(PageOpenHandled);
        } else {
            commands.entity(entity).despawn();
        }
    }
}

fn spawn_error(
    attachments: Populated<(Entity, &ErrorPageAttachment, Option<&PageOpenTask>)>,
    stacks: Query<(), (With<Stack>, Without<Retiring>)>,
    stack_metadata: Query<&PageMetadata, With<Stack>>,
    children: Query<&Children>,
    time: Res<Time>,
    mut commands: Commands,
) {
    for (entity, attachment, task) in &attachments {
        if !stacks.contains(attachment.stack) {
            if task.is_some() {
                commands
                    .entity(entity)
                    .remove::<ErrorPageAttachment>()
                    .insert(PageOpenHandled);
            } else {
                commands.entity(entity).despawn();
            }
            continue;
        }
        let title = if attachment.title_message_id.is_empty() {
            translate("error-title")
        } else {
            translate(&attachment.title_message_id)
        };
        let navigation = task.map(|task| task.id).unwrap_or_default();
        let previous = children
            .get(attachment.stack)
            .map(|children| children.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for surface in &previous {
            commands.entity(*surface).try_insert(SurfaceBlocked);
        }
        let metadata = PageMetadata {
            url: attachment.url.clone(),
            title: title.clone(),
            ..Default::default()
        };
        let committed = stack_metadata
            .get(attachment.stack)
            .ok()
            .filter(|current| !current.url.is_empty() && current.url != metadata.url)
            .cloned();
        if task.is_none() {
            commands
                .entity(attachment.stack)
                .try_insert(PageNavigation(navigation));
        }
        commands
            .entity(attachment.stack)
            .try_insert(metadata.clone());
        let browser = commands
            .spawn((
                HostedPageBundle::from((ERROR_PAGE_URL, &title)),
                ErrorPageData::from(attachment),
                ChildOf(attachment.stack),
            ))
            .id();
        commands.entity(browser).insert((
            metadata,
            Visibility::Hidden,
            SurfaceHandoff {
                fallback: committed,
                ..SurfaceHandoff::from((previous, navigation, 0, time.elapsed()))
            },
        ));
        if task.is_some() {
            commands
                .entity(entity)
                .remove::<ErrorPageAttachment>()
                .insert(PageOpenHandled);
        } else {
            commands.entity(entity).despawn();
        }
    }
}
