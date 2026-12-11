use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use bevy::prelude::*;
use bevy::prelude::{App, Commands, Entity, Plugin};
use bevy::tasks::{IoTaskPool, Task};
use bevy_cef::prelude::{UiEventPlugin, UiInput, set_media_allowlist};
use vmux_api::media::MediaKind;
use vmux_ecs::event::{
    FileMediaEvent, FileOpenExternalRequest, FilePreviewItem, FilePreviewRequest, FilePreviewState,
    FileThumbnail, FileVideoRect, PreviewKind,
};

use crate::host::directory::FileDirectoryNavigation;
use crate::host::editor::FileView;
use crate::host::file_lifecycle::{EditorFileLoadedSet, FileDir};
use crate::host::highlight::HighlightScheme;
use crate::host::preview::PreviewBuilder;
use crate::host::status::FileInitialMetaSent;

pub(crate) struct MediaPlugin;

impl Plugin for MediaPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiEventPlugin::<(
            FilePreviewRequest,
            FileOpenExternalRequest,
            FileVideoRect,
        )>::default())
            .add_systems(
                Update,
                (
                    sync_allowlist.after(EditorFileLoadedSet),
                    send_initial
                        .after(EditorFileLoadedSet)
                        .after(sync_allowlist),
                    (detach_video_overlays, attach_video_overlays).chain(),
                    drain_thumb_tasks,
                ),
            )
            .add_observer(file_preview_request)
            .add_observer(load_file_preview)
            .add_observer(project_preview)
            .add_observer(file_open_external)
            .add_observer(file_video_rect);
    }
}

#[derive(Component, Clone, Debug)]
pub struct FileMedia {
    pub kind: MediaKind,
    pub mime: String,
}

#[derive(Component)]
struct ThumbTask {
    webview: Entity,
    root: PathBuf,
    task: Task<(String, std::result::Result<Vec<u8>, String>)>,
}

#[derive(Component, Clone, Default)]
struct FilePreviewProjection {
    root: PathBuf,
    selected: Option<FilePreviewItem>,
    thumbnails: BTreeMap<String, String>,
}

#[derive(EntityEvent)]
pub(crate) struct FilePreviewLoad {
    #[event_target]
    pub(crate) webview: Entity,
    pub(crate) request: FilePreviewRequest,
    pub(crate) selected_only: bool,
}

#[derive(EntityEvent)]
struct FilePreviewReady {
    #[event_target]
    webview: Entity,
    root: PathBuf,
    path: String,
    thumb: bool,
    kind: PreviewKind,
}

type ReadyMedia = (
    Without<FileInitialMetaSent>,
    With<vmux_ecs::page::PageReady>,
);

fn sync_allowlist(media: Query<&FileView, With<FileMedia>>, dirs: Query<&FileDir>) {
    let mut paths: std::collections::HashSet<PathBuf> =
        media.iter().map(|file| file.path.clone()).collect();
    for dir in &dirs {
        for entry in &dir.entries {
            paths.insert(PathBuf::from(&entry.path));
        }
    }
    set_media_allowlist(paths);
}

fn send_initial(
    media: Query<(Entity, &FileView, &FileMedia), ReadyMedia>,
    browsers: crate::host::delivery::Surface,
    mut commands: Commands,
) {
    if !browsers.available() {
        return;
    }
    for (entity, file, media) in &media {
        if !browsers.can_emit_to(&entity) {
            continue;
        }
        commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
            entity,
            &FileMediaEvent {
                kind: media.kind,
                mime: media.mime.clone(),
                url: crate::host::editor::FileViewOps(file).raw_media_url(),
                abs_path: file.path.to_string_lossy().into_owned(),
            },
        ));
        commands.entity(entity).insert(FileInitialMetaSent);
    }
}

fn attach_video_overlays(
    media: Query<(Entity, &FileView, &FileMedia)>,
    browsers: crate::host::delivery::Surface,
) {
    for (entity, file, media) in &media {
        if media.kind != MediaKind::Video
            || !MediaKind::requires_native_video(&file.path.to_string_lossy())
        {
            continue;
        }
        if !browsers.has_browser(entity) {
            continue;
        }
        browsers.attach_media_overlay(&entity, &file.path.to_string_lossy());
    }
}

fn file_video_rect(
    trigger: On<UiInput<FileVideoRect>>,
    file_views: Query<(&FileView, Option<&FileDir>)>,
    browsers: crate::host::delivery::Surface,
) {
    let entity = trigger.event().webview;
    let Ok((file, dir)) = file_views.get(entity) else {
        return;
    };
    if !browsers.has_browser(entity) {
        return;
    }
    let rect = &trigger.event().payload;
    if !MediaKind::requires_native_video(&rect.path) || rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let requested = Path::new(&rect.path);
    let listed = dir.is_some_and(|dir| dir.entries.iter().any(|entry| entry.path == rect.path));
    let allowed = listed
        || requested == file.path
        || vmux_path::ScopedPath::resolve(&file.path, requested).is_ok();
    if !allowed {
        return;
    }
    browsers.set_media_overlay(&entity, &rect.path, (rect.x, rect.y, rect.w, rect.h));
}

fn detach_video_overlays(
    mut removed_media: RemovedComponents<FileMedia>,
    mut removed_dir: RemovedComponents<FileDir>,
    browsers: crate::host::delivery::Surface,
) {
    for entity in removed_media.read().chain(removed_dir.read()) {
        browsers.detach_media_overlay(&entity);
    }
}

fn file_preview_request(trigger: On<UiInput<FilePreviewRequest>>, mut commands: Commands) {
    commands.trigger(FilePreviewLoad {
        webview: trigger.event().webview,
        request: trigger.event().payload.clone(),
        selected_only: false,
    });
}

fn load_file_preview(
    trigger: On<FilePreviewLoad>,
    file_views: Query<&FileView>,
    directories: Query<(&FileDir, &FileDirectoryNavigation)>,
    scheme: Option<Res<HighlightScheme>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    browsers: crate::host::delivery::Surface,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(file) = file_views.get(entity) else {
        return;
    };
    let root = file.path.clone();
    let request = trigger.event().request.clone();
    let selected_navigation = if trigger.event().selected_only {
        let Ok((directory, navigation)) = directories.get(entity) else {
            return;
        };
        if !super::directory::FileDirectoryNavigationOps(navigation)
            .selects(directory, &request.path)
        {
            return;
        }
        Some(navigation)
    } else {
        None
    };
    let Ok(scoped) = vmux_path::ScopedPath::resolve(&root, Path::new(&request.path)) else {
        return;
    };
    let path = scoped.into_path_buf();
    if !MediaKind::requires_native_video(&path.to_string_lossy()) {
        browsers.detach_media_overlay(&entity);
    }
    if request.thumb && PreviewBuilder::is_image(&path) {
        let within_cap = std::fs::metadata(&path)
            .map(|metadata| metadata.is_file() && metadata.len() <= PreviewBuilder::IMAGE_BYTES_CAP)
            .unwrap_or(false);
        if !within_cap {
            return;
        }
        let requested_path = request.path.clone();
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
        let task = IoTaskPool::get().spawn(async move {
            let result = crate::driver::fs::EditorFsIo::read_bounded_regular(
                &path,
                PreviewBuilder::IMAGE_BYTES_CAP,
            )
            .map_err(|error| error.to_string())
            .and_then(|bytes| bytes.ok_or_else(|| "image exceeds size limit".to_string()))
            .and_then(|bytes| PreviewBuilder::thumbnail(&bytes, PreviewBuilder::THUMB_MAX_EDGE));
            if let Some(wake) = wake {
                wake.wake();
            }
            (requested_path, result)
        });
        commands.spawn(ThumbTask {
            webview: entity,
            root,
            task,
        });
        return;
    }
    if !browsers.can_emit_to(&entity) {
        return;
    }
    let dark = scheme.as_deref().is_none_or(|scheme| scheme.dark);
    let mut kind = PreviewBuilder::build(&path, dark);
    if let PreviewKind::Dir(entries) = &mut kind
        && let Some(navigation) = selected_navigation
    {
        *entries =
            super::directory::FileDirectoryNavigationOps::visible(entries, navigation.show_hidden);
    }
    commands.trigger(FilePreviewReady {
        webview: entity,
        root,
        path: request.path,
        thumb: false,
        kind,
    });
}

fn drain_thumb_tasks(
    mut tasks: Query<(Entity, &mut ThumbTask)>,
    browsers: crate::host::delivery::Surface,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (task_entity, mut task) in &mut tasks {
        let Poll::Ready((path, result)) = Future::poll(Pin::new(&mut task.task), &mut context)
        else {
            continue;
        };
        let webview = task.webview;
        let root = task.root.clone();
        commands.entity(task_entity).despawn();
        if let Ok(bytes) = result
            && browsers.can_emit_to(&webview)
        {
            commands.trigger(FilePreviewReady {
                webview,
                root,
                path,
                thumb: true,
                kind: PreviewKind::Image {
                    url: PreviewBuilder::image_url("image/png", &bytes),
                },
            });
        }
    }
}

fn project_preview(
    trigger: On<FilePreviewReady>,
    files: Query<&FileView>,
    projections: Query<&FilePreviewProjection>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let event = trigger.event();
    let Ok(file) = files.get(entity) else {
        return;
    };
    if file.path != event.root {
        return;
    }
    let mut projection = projections.get(entity).cloned().unwrap_or_default();
    if projection.root != event.root {
        projection = FilePreviewProjection {
            root: event.root.clone(),
            ..Default::default()
        };
    }
    if event.thumb {
        if let PreviewKind::Image { url } = &event.kind {
            projection
                .thumbnails
                .insert(event.path.clone(), url.clone());
        }
    } else {
        projection.selected = Some(FilePreviewItem {
            path: event.path.clone(),
            kind: event.kind.clone(),
        });
    }
    let state = FilePreviewState {
        selected: projection.selected.clone(),
        thumbnails: projection
            .thumbnails
            .iter()
            .map(|(path, url)| FileThumbnail {
                path: path.clone(),
                url: url.clone(),
            })
            .collect(),
    };
    commands.entity(entity).insert(projection);
    commands.trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &state));
}

fn file_open_external(
    trigger: On<UiInput<FileOpenExternalRequest>>,
    media: Query<&FileView, With<FileMedia>>,
) {
    let entity = trigger.event().webview;
    let Ok(file) = media.get(entity) else {
        return;
    };
    let path = PathBuf::from(&trigger.event().payload.path);
    if file.path != path {
        return;
    }
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(not(target_os = "macos"))]
    let program = "xdg-open";
    if let Ok(mut child) = std::process::Command::new(program).arg(&path).spawn() {
        let _ = std::thread::Builder::new()
            .name("vmux-open-external".into())
            .spawn(move || {
                let _ = child.wait();
            });
    }
}
