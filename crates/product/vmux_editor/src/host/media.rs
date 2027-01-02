use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::thread;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{Commands, Entity};
use vmux_api::media::{MediaKind, TypedMediaPath};
use vmux_cef::prelude::{
    Browsers, MediaAllowlistPermissions, attach_media_overlay, can_emit_to, detach_media_overlay,
    has_browser, set_media_overlay,
};
use vmux_contract::event::{
    FileMediaEvent, FileOpenExternalRequest, FilePreviewItem, FilePreviewRequest, FilePreviewState,
    FileThumbnail, FileVideoRect, PreviewKind,
};
use vmux_ecs::page::PageReady;
use vmux_ecs::{AsyncIoTask, AsyncIoTaskPlugin, TaskError, UiEvent, UiIpcEventPlugin};

use crate::host::directory::{FileDirectoryNavigation, SelectedDirEntry, VisibleDirEntries};
use crate::host::editor::{FileView, FileViewPath};
use crate::host::file_lifecycle::{EditorFileLoadedSet, FileDir};
use crate::host::highlight::HighlightScheme;
use crate::host::preview::{PreviewImage, PreviewSource};
use crate::host::status::FileInitialMetaSent;
use crate::platform::{BoundedRegularFile, ExternalOpenCommand, FileMetadata};

const MAX_PREVIEW_THUMBNAILS: usize = 256;

pub(crate) struct MediaPlugin;

impl Plugin for MediaPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            AsyncIoTaskPlugin::<ThumbOutput>::default(),
            UiIpcEventPlugin::<(FilePreviewRequest, FileOpenExternalRequest, FileVideoRect)>::default(
            ),
        ))
        .add_systems(
            Update,
            (
                sync_allowlist.after(EditorFileLoadedSet),
                sync_preview_root.after(EditorFileLoadedSet),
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
    thumbnail_order: VecDeque<String>,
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

fn sync_allowlist(
    media: Query<&FileView, With<FileMedia>>,
    dirs: Query<&FileDir>,
    mut allowlist: Option<ResMut<MediaAllowlistPermissions>>,
) {
    let Some(allowlist) = allowlist.as_deref_mut() else {
        return;
    };
    let mut paths: HashSet<PathBuf> = media.iter().map(|file| file.path.clone()).collect();
    for dir in &dirs {
        for entry in &dir.entries {
            paths.insert(PathBuf::from(&entry.path));
        }
    }
    *allowlist = MediaAllowlistPermissions::from(paths);
}

fn send_initial(
    media: Populated<
        (Entity, &FileView, &FileMedia),
        (Without<FileInitialMetaSent>, With<PageReady>),
    >,
    If(browsers): If<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for (entity, file, media) in &media {
        if !can_emit_to(&browsers, &entity) {
            continue;
        }
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(
            entity,
            &FileMediaEvent {
                kind: media.kind,
                mime: media.mime.clone(),
                url: format!("{}?vmux-raw=1", String::from(FileViewPath(&file.path))),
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
        let is_native_video = file
            .path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                ext.eq_ignore_ascii_case("mp4")
                    || ext.eq_ignore_ascii_case("m4v")
                    || ext.eq_ignore_ascii_case("mov")
            });
        if media.kind != MediaKind::Video || !is_native_video {
            continue;
        }
        if !has_browser(&browsers, entity) {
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
    if !has_browser(browsers, entity) {
        return;
    }
    let rect = &trigger.event().payload;
    let requested = Path::new(&rect.path);
    let is_native_video = requested
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("mp4")
                || ext.eq_ignore_ascii_case("m4v")
                || ext.eq_ignore_ascii_case("mov")
        });
    if !is_native_video || rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let listed = dir.is_some_and(|dir| dir.entries.iter().any(|entry| entry.path == rect.path));
    let allowed = listed
        || requested == file.path
        || vmux_path::ScopedPath::try_from((file.path.as_ref(), requested)).is_ok();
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
        detach_media_overlay(browsers, &removed.event_target());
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
        if !SelectedDirEntry::from((navigation, directory))
            .0
            .is_some_and(|entry| entry.path == request.path)
        {
            return;
        }
        Some(navigation)
    } else {
        None
    };
    let Ok(scoped) = vmux_path::ScopedPath::try_from((root.as_ref(), Path::new(&request.path)))
    else {
        return;
    };
    let path = PathBuf::from(scoped);
    let is_native_video = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("mp4")
                || ext.eq_ignore_ascii_case("m4v")
                || ext.eq_ignore_ascii_case("mov")
        });
    if !is_native_video && let Some(browsers) = browsers.as_deref() {
        detach_media_overlay(browsers, &entity);
    }
    if request.thumb
        && Option::<&str>::from(TypedMediaPath(MediaKind::Image, &path.to_string_lossy())).is_some()
    {
        let within_cap = FileMetadata::try_from(path.as_path())
            .map(|metadata| metadata.0.is_file() && metadata.0.len() <= PreviewImage::BYTES_CAP)
            .unwrap_or(false);
        if !within_cap {
            return;
        }
        let requested_path = request.path.clone();
        let task = AsyncIoTask::<ThumbOutput>::spawn(async move {
            let bytes = BoundedRegularFile::try_from((&path, PreviewImage::BYTES_CAP))
                .map(|file| file.0)
                .map_err(|error| error.to_string())
                .and_then(|bytes| bytes.ok_or_else(|| "image exceeds size limit".to_string()))
                .and_then(|bytes| Vec::try_from(PreviewImage(&bytes)))?;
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
        .is_some_and(|browsers| can_emit_to(browsers, &entity))
    {
        return;
    }
    let dark = schemes.iter().next().is_none_or(|scheme| scheme.dark);
    let mut kind = PreviewKind::from(PreviewSource {
        path: &path,
        cap: PreviewImage::BYTES_CAP,
        dark,
    });
    if let PreviewKind::Dir(entries) = &mut kind
        && let Some(navigation) = selected_navigation
    {
        *entries = VisibleDirEntries::from((entries.as_slice(), navigation.show_hidden)).0;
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
                .is_some_and(|browsers| can_emit_to(browsers, &webview))
        {
            commands.trigger(FilePreviewReady {
                webview,
                root,
                path: output.path.clone(),
                thumb: true,
                kind: PreviewKind::Image {
                    url: format!("data:image/png;base64,{}", STANDARD.encode(&output.bytes)),
                },
            });
        }
    }
}

fn sync_preview_root(
    mut projections: Query<(&FileView, &mut FilePreviewProjection), Changed<FileView>>,
) {
    for (file, mut projection) in &mut projections {
        if projection.root != file.path {
            projection.root.clone_from(&file.path);
            projection.selected = None;
            projection.thumbnails.clear();
            projection.thumbnail_order.clear();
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
        projection.root = event.root.clone();
        projection.selected = None;
        projection.thumbnails.clear();
        projection.thumbnail_order.clear();
    }
    if event.thumb {
        if let PreviewKind::Image { url } = &event.kind {
            if projection.thumbnails.contains_key(&event.path) {
                projection
                    .thumbnail_order
                    .retain(|existing| existing != &event.path);
            }
            projection
                .thumbnails
                .insert(event.path.clone(), url.clone());
            projection.thumbnail_order.push_back(event.path.clone());
            while projection.thumbnails.len() > MAX_PREVIEW_THUMBNAILS {
                let Some(oldest) = projection.thumbnail_order.pop_front() else {
                    break;
                };
                projection.thumbnails.remove(&oldest);
            }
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
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &state));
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
    let mut command = ExternalOpenCommand::from(path.as_path()).0;
    if let Ok(mut child) = command.spawn() {
        let _ = thread::Builder::new()
            .name("vmux-open-external".into())
            .spawn(move || {
                let _ = child.wait();
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trigger_thumb(app: &mut App, webview: Entity, root: &Path, path: &str, url: &str) {
        app.world_mut().trigger(FilePreviewReady {
            webview,
            root: root.to_path_buf(),
            path: path.to_string(),
            thumb: true,
            kind: PreviewKind::Image {
                url: url.to_string(),
            },
        });
        app.world_mut().flush();
    }

    #[test]
    fn preview_thumbnails_stay_bounded_with_oldest_first_eviction() {
        let mut harness = vmux_test::App::new(1_000).with_plugin(MediaPlugin);
        let root = PathBuf::from("/tmp/gallery");
        let webview = harness
            .app
            .world_mut()
            .spawn(FileView { path: root.clone() })
            .id();

        let total = MAX_PREVIEW_THUMBNAILS + 32;
        for index in 0..total {
            trigger_thumb(
                &mut harness.app,
                webview,
                &root,
                &format!("img_{index:04}.png"),
                &format!("data:image/png;base64,{index}"),
            );
        }

        let projection = harness
            .app
            .world()
            .get::<FilePreviewProjection>(webview)
            .expect("projection exists");
        assert_eq!(projection.thumbnails.len(), MAX_PREVIEW_THUMBNAILS);
        assert_eq!(projection.thumbnail_order.len(), MAX_PREVIEW_THUMBNAILS);
        assert!(!projection.thumbnails.contains_key("img_0000.png"));
        assert!(!projection.thumbnails.contains_key("img_0031.png"));
        assert!(projection.thumbnails.contains_key("img_0032.png"));
        assert!(
            projection
                .thumbnails
                .contains_key(&format!("img_{:04}.png", total - 1))
        );

        trigger_thumb(
            &mut harness.app,
            webview,
            &root,
            "img_0032.png",
            "data:image/png;base64,refreshed",
        );
        trigger_thumb(
            &mut harness.app,
            webview,
            &root,
            "img_extra.png",
            "data:image/png;base64,extra",
        );

        let projection = harness
            .app
            .world()
            .get::<FilePreviewProjection>(webview)
            .expect("projection exists");
        assert_eq!(projection.thumbnails.len(), MAX_PREVIEW_THUMBNAILS);
        assert_eq!(
            projection
                .thumbnails
                .get("img_0032.png")
                .map(String::as_str),
            Some("data:image/png;base64,refreshed")
        );
        assert!(!projection.thumbnails.contains_key("img_0033.png"));
        assert!(projection.thumbnails.contains_key("img_extra.png"));
    }

    #[test]
    fn preview_thumbnails_clear_when_directory_root_changes() {
        let mut harness = vmux_test::App::new(1_000).with_plugin(MediaPlugin);
        let dir_a = PathBuf::from("/tmp/dir_a");
        let dir_b = PathBuf::from("/tmp/dir_b");
        let dir_c = PathBuf::from("/tmp/dir_c");
        let webview = harness
            .app
            .world_mut()
            .spawn(FileView {
                path: dir_a.clone(),
            })
            .id();

        trigger_thumb(&mut harness.app, webview, &dir_a, "a1.png", "url-a1");
        trigger_thumb(&mut harness.app, webview, &dir_a, "a2.png", "url-a2");
        assert_eq!(
            harness
                .app
                .world()
                .get::<FilePreviewProjection>(webview)
                .expect("projection exists")
                .thumbnails
                .len(),
            2
        );

        harness
            .app
            .world_mut()
            .get_mut::<FileView>(webview)
            .expect("file view exists")
            .path = dir_b.clone();
        harness.update();

        let projection = harness
            .app
            .world()
            .get::<FilePreviewProjection>(webview)
            .expect("projection exists");
        assert_eq!(projection.root, dir_b);
        assert!(projection.thumbnails.is_empty());
        assert!(projection.thumbnail_order.is_empty());

        trigger_thumb(&mut harness.app, webview, &dir_b, "b1.png", "url-b1");
        harness
            .app
            .world_mut()
            .get_mut::<FileView>(webview)
            .expect("file view exists")
            .path = dir_c.clone();
        trigger_thumb(&mut harness.app, webview, &dir_c, "c1.png", "url-c1");

        let projection = harness
            .app
            .world()
            .get::<FilePreviewProjection>(webview)
            .expect("projection exists");
        assert_eq!(projection.root, dir_c);
        assert_eq!(projection.thumbnails.len(), 1);
        assert!(!projection.thumbnails.contains_key("b1.png"));
        assert!(projection.thumbnails.contains_key("c1.png"));
    }
}
