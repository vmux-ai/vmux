use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{Commands, Entity};
use vmux_api::media::MediaKind;
use vmux_cef::prelude::{
    Browsers, MediaAllowlistPermissions, attach_media_overlay, set_media_overlay,
};
use vmux_ecs::event::{
    FileMediaEvent, FileOpenExternalRequest, FilePreviewItem, FilePreviewRequest, FilePreviewState,
    FileThumbnail, FileVideoRect, PreviewKind,
};
use vmux_ecs::{IoTask, IoTaskPlugin, TaskError, UiEvent, UiIpcEventPlugin};

use crate::host::directory::FileDirectoryNavigation;
use crate::host::editor::FileView;
use crate::host::file_lifecycle::{EditorFileLoadedSet, FileDir};
use crate::host::highlight::HighlightScheme;
use crate::host::preview::{PreviewImage, PreviewSource};
use crate::host::status::FileInitialMetaSent;
use crate::platform::{EditorPlatform, Host};
use crate::storage::LocalFs;

pub(crate) struct MediaPlugin;

impl Plugin for MediaPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            IoTaskPlugin::<ThumbOutput>::default(),
            UiIpcEventPlugin::<(FilePreviewRequest, FileOpenExternalRequest, FileVideoRect)>::default(
            ),
        ))
        .add_systems(
            Update,
            (
                sync_allowlist.after(EditorFileLoadedSet),
                send_initial
                    .after(EditorFileLoadedSet)
                    .after(sync_allowlist),
                attach_video_overlays,
                drain_thumb_tasks,
            ),
        )
        .add_observer(detach_video_overlay::<FileMedia>)
        .add_observer(detach_video_overlay::<FileDir>)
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
struct ThumbTarget {
    webview: Entity,
    root: PathBuf,
}

#[derive(Component)]
struct ThumbOutput {
    path: String,
    bytes: Vec<u8>,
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

fn sync_allowlist(
    media: Query<&FileView, With<FileMedia>>,
    dirs: Query<&FileDir>,
    mut allowlist: Option<ResMut<MediaAllowlistPermissions>>,
) {
    let Some(allowlist) = allowlist.as_deref_mut() else {
        return;
    };
    let mut paths: std::collections::HashSet<PathBuf> =
        media.iter().map(|file| file.path.clone()).collect();
    for dir in &dirs {
        for entry in &dir.entries {
            paths.insert(PathBuf::from(&entry.path));
        }
    }
    allowlist.replace_all(paths);
}

fn send_initial(
    media: Populated<(Entity, &FileView, &FileMedia), ReadyMedia>,
    If(browsers): If<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for (entity, file, media) in &media {
        if !browsers.can_emit_to(&entity) {
            continue;
        }
        commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
            entity,
            &FileMediaEvent {
                kind: media.kind,
                mime: media.mime.clone(),
                url: crate::host::editor::FileViewPath(&file.path).raw_media_url(),
                abs_path: file.path.to_string_lossy().into_owned(),
            },
        ));
        commands.entity(entity).insert(FileInitialMetaSent);
    }
}

fn attach_video_overlays(
    media: Populated<(Entity, &FileView, &FileMedia)>,
    If(browsers): If<NonSend<Browsers>>,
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
        attach_media_overlay(&browsers, &entity, &file.path.to_string_lossy());
    }
}

fn file_video_rect(
    trigger: On<UiEvent<FileVideoRect>>,
    file_views: Query<(&FileView, Option<&FileDir>)>,
    browsers: Option<NonSend<Browsers>>,
) {
    let Some(browsers) = browsers.as_deref() else {
        return;
    };
    let entity = trigger.event().page;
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
    set_media_overlay(
        browsers,
        &entity,
        &rect.path,
        (rect.x, rect.y, rect.w, rect.h),
    );
}

fn detach_video_overlay<T: Component>(removed: On<Remove<T>>, browsers: Option<NonSend<Browsers>>) {
    if let Some(browsers) = browsers.as_deref() {
        browsers.detach_media_overlay(&removed.event_target());
    }
}

fn file_preview_request(trigger: On<UiEvent<FilePreviewRequest>>, mut commands: Commands) {
    commands.trigger(FilePreviewLoad {
        webview: trigger.event().page,
        request: trigger.event().payload.clone(),
        selected_only: false,
    });
}

fn load_file_preview(
    trigger: On<FilePreviewLoad>,
    file_views: Query<&FileView>,
    directories: Query<(&FileDir, &FileDirectoryNavigation)>,
    schemes: Query<&HighlightScheme>,
    browsers: Option<NonSend<Browsers>>,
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
        if !super::directory::SelectedDirEntry::from((navigation, directory))
            .0
            .is_some_and(|entry| entry.path == request.path)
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
    let path = PathBuf::from(scoped);
    if !MediaKind::requires_native_video(&path.to_string_lossy())
        && let Some(browsers) = browsers.as_deref()
    {
        browsers.detach_media_overlay(&entity);
    }
    if request.thumb && PreviewSource(&path).is_image() {
        let within_cap = LocalFs::metadata(&path)
            .map(|metadata| metadata.is_file() && metadata.len() <= PreviewImage::BYTES_CAP)
            .unwrap_or(false);
        if !within_cap {
            return;
        }
        let requested_path = request.path.clone();
        let task = IoTask::<ThumbOutput>::spawn(async move {
            let bytes = Host::read_bounded_regular(&path, PreviewImage::BYTES_CAP)
                .map_err(|error| error.to_string())
                .and_then(|bytes| bytes.ok_or_else(|| "image exceeds size limit".to_string()))
                .and_then(|bytes| PreviewImage(&bytes).thumbnail(PreviewImage::THUMB_MAX_EDGE))?;
            Ok(ThumbOutput {
                path: requested_path,
                bytes,
            })
        });
        commands.spawn((
            ThumbTarget {
                webview: entity,
                root,
            },
            task,
        ));
        return;
    }
    if !browsers
        .as_deref()
        .is_some_and(|browsers| browsers.can_emit_to(&entity))
    {
        return;
    }
    let dark = schemes.iter().next().is_none_or(|scheme| scheme.dark);
    let mut kind = PreviewSource(&path).build(dark);
    if let PreviewKind::Dir(entries) = &mut kind
        && let Some(navigation) = selected_navigation
    {
        *entries =
            super::directory::VisibleDirEntries::from((entries.as_slice(), navigation.show_hidden))
                .0;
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
    tasks: Populated<
        (
            Entity,
            &ThumbTarget,
            Option<&ThumbOutput>,
            Option<&TaskError<ThumbOutput>>,
        ),
        Or<(Added<ThumbOutput>, Added<TaskError<ThumbOutput>>)>,
    >,
    files: Query<(), With<FileView>>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for (task_entity, target, output, failed) in &tasks {
        let _ = failed;
        let webview = target.webview;
        let root = target.root.clone();
        commands.entity(task_entity).despawn();
        if let Some(output) = output
            && files.contains(webview)
            && browsers
                .as_deref()
                .is_some_and(|browsers| browsers.can_emit_to(&webview))
        {
            commands.trigger(FilePreviewReady {
                webview,
                root,
                path: output.path.clone(),
                thumb: true,
                kind: PreviewKind::Image {
                    url: PreviewImage(&output.bytes).data_url("image/png"),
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
    trigger: On<UiEvent<FileOpenExternalRequest>>,
    media: Query<&FileView, With<FileMedia>>,
) {
    let entity = trigger.event().page;
    let Ok(file) = media.get(entity) else {
        return;
    };
    let path = PathBuf::from(&trigger.event().payload.path);
    if file.path != path {
        return;
    }
    let mut command = Host::open_external_command(&path);
    if let Ok(mut child) = command.spawn() {
        let _ = std::thread::Builder::new()
            .name("vmux-open-external".into())
            .spawn(move || {
                let _ = child.wait();
            });
    }
}
