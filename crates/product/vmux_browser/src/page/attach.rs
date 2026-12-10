use bevy::prelude::*;
use vmux_api::{
    VmuxRoute,
    error::{ErrorPageData, FAILED_TO_LOAD, NOT_FOUND},
};
use vmux_ecs::{
    CefPageAttachRequest, PageMetadata, PageNavigation, PageOpenDeferred, PageOpenError,
    PageOpenHandled, PageOpenSet, PageOpenTask,
};
use vmux_flex::prelude::Visibility;
use vmux_layout::Browser;
use vmux_layout::hosted_page::SurfaceBlocked;
use vmux_layout::stack::Stack;
use vmux_ui::i18n::translate;

use crate::host::PageOpenFallbackDeferred;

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

impl ErrorPageAttachment {
    pub(super) fn failed(stack: Entity, url: &str, message: &str) -> Self {
        Self {
            stack,
            title_message_id: FAILED_TO_LOAD.to_string(),
            message: message.to_string(),
            url: url.to_string(),
        }
    }

    fn not_found(stack: Entity, url: &str) -> Self {
        Self {
            stack,
            title_message_id: NOT_FOUND.to_string(),
            message: String::new(),
            url: url.to_string(),
        }
    }
}

struct ErrorPageAttachmentOps<'a>(&'a ErrorPageAttachment);

impl ErrorPageAttachmentOps<'_> {
    fn data(&self) -> ErrorPageData {
        ErrorPageData {
            title_message_id: self.0.title_message_id.clone(),
            message: self.0.message.clone(),
            url: self.0.url.clone(),
        }
    }
}

fn queue_cef_requests(mut reader: MessageReader<CefPageAttachRequest>, mut commands: Commands) {
    for request in reader.read() {
        commands.spawn(CefPageAttachment::from(request));
    }
}

pub(crate) struct NavigationUrlPolicy<'a>(pub(crate) &'a str);

impl NavigationUrlPolicy<'_> {
    pub(crate) fn is_allowed(&self) -> bool {
        let trimmed = self.0.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return false;
        }
        if trimmed.eq_ignore_ascii_case("about:blank") {
            return true;
        }
        let Ok(parsed) = url::Url::parse(trimmed) else {
            return false;
        };
        matches!(parsed.scheme(), "http" | "https" | "file" | "vmux" | "git")
    }
}

fn classify_unclaimed(
    tasks: Query<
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
            commands.entity(entity).insert(ErrorPageAttachment::failed(
                task.stack,
                &task.url,
                &error.message,
            ));
        } else if VmuxRoute::parse(&task.url).is_some_and(|route| route.is_host("error")) {
            commands.entity(entity).insert(ErrorPageAttachment::failed(
                task.stack, &task.url, &task.url,
            ));
        } else if VmuxRoute::parse(&task.url).is_some() {
            if deferred_once.is_none() {
                commands.entity(entity).insert(PageOpenFallbackDeferred);
                continue;
            }
            commands.entity(entity).insert((
                ErrorPageAttachment::not_found(task.stack, &task.url),
                PageOpenError {
                    message: format!("unknown vmux URL '{}'", task.url),
                },
            ));
        } else if !NavigationUrlPolicy(&task.url).is_allowed() {
            let message = format!("disallowed URL scheme '{}'", task.url);
            commands.entity(entity).insert((
                ErrorPageAttachment::failed(task.stack, &task.url, &message),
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
    attachments: Query<(Entity, &CefPageAttachment, Option<&PageOpenTask>)>,
    stacks: Query<(), (With<Stack>, Without<vmux_layout::presentation::Retiring>)>,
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
                ..default()
            });
        let committed = stack_metadata
            .get(attachment.stack)
            .ok()
            .filter(|metadata| !metadata.url.is_empty() && metadata.url != attachment.url)
            .cloned();
        if task.is_none() {
            commands
                .entity(attachment.stack)
                .try_insert(PageNavigation::new(navigation));
        }
        commands
            .entity(attachment.stack)
            .try_insert(metadata.clone());
        let browser = commands
            .spawn((
                Browser::new_with_title(&attachment.url, &metadata.title),
                ChildOf(attachment.stack),
            ))
            .id();
        commands.entity(browser).insert((
            metadata,
            Visibility::Hidden,
            vmux_layout::hosted_page::SurfaceHandoff::new(previous, navigation, 0, time.elapsed())
                .with_fallback(committed),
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
    attachments: Query<(Entity, &ErrorPageAttachment, Option<&PageOpenTask>)>,
    stacks: Query<(), (With<Stack>, Without<vmux_layout::presentation::Retiring>)>,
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
            ..default()
        };
        let committed = stack_metadata
            .get(attachment.stack)
            .ok()
            .filter(|current| !current.url.is_empty() && current.url != metadata.url)
            .cloned();
        if task.is_none() {
            commands
                .entity(attachment.stack)
                .try_insert(PageNavigation::new(navigation));
        }
        commands
            .entity(attachment.stack)
            .try_insert(metadata.clone());
        let browser = commands
            .spawn((
                Browser::hosted_page(vmux_layout::ErrorPage::url(), &title),
                ErrorPageAttachmentOps(attachment).data(),
                ChildOf(attachment.stack),
            ))
            .id();
        commands.entity(browser).insert((
            metadata,
            Visibility::Hidden,
            vmux_layout::hosted_page::SurfaceHandoff::new(previous, navigation, 0, time.elapsed())
                .with_fallback(committed),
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
