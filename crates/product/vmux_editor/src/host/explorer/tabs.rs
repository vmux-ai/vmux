use std::collections::HashMap;
use std::mem;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{Changed, Commands};
use bevy_reflect::prelude::*;
use vmux_cef::prelude::*;
use vmux_contract::FileUiStateWrite;
use vmux_contract::event::{
    ExplorerCloseEditor, FileCheckoutState, OpenEditorItem, OpenEditorsEvent,
};
use vmux_contract::layout::stack::{CloseStackReason, CloseStackRequest, Stack};
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_ecs::page::{
    ArchiveCaptureRequest, ArchiveRestoreRequest, CloseItemRequest, PageItemHistory, PageReady,
    ReopenItemRequest,
};
use vmux_ecs::{Dirty, PageMetadata, UiEvent, UnixMillis};
use vmux_git::DiffSource;

use super::{ExplorerState, TabsPlugin};
use crate::EditorSettings;
use crate::host::editor::{EditReadOnly, EditorBundle, FileNavigateRequest, FileView};
use crate::host::fold_preferences::FileId;
use crate::host::keymap::{EditorKeymap, KeymapConfig};
use crate::host::navigation::CheckoutPreview;
use crate::host::parked_edits::{
    Modified, Parked, ResumeParkedBuffer, RetainParkedBuffer, TransferParkedBuffers,
};

impl Plugin for TabsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CloseStackRequest>()
            .add_plugins(WorkspaceStoredPlugin::<ArchivedEditorState>::default())
            .add_systems(Update, (sync_open_editors, emit_open_editors).chain())
            .add_observer(close)
            .add_observer(close_item)
            .add_observer(reopen_item)
            .add_observer(capture)
            .add_observer(retain)
            .add_observer(restore)
            .add_observer(restore_buffers)
            .add_observer(resume);
    }
}

#[derive(Component, Reflect, Clone, Default)]
#[reflect(Component)]
#[type_path = "vmux_editor"]
pub(crate) struct ArchivedEditorState {
    pub(crate) paths: Vec<String>,
    pub(crate) active: String,
    preview_repository: String,
    preview_checkout: String,
}

#[derive(Component, Default)]
struct ClosedEditors(Vec<(PathBuf, i64)>);

#[derive(EntityEvent)]
pub(crate) struct RestoreEditors {
    pub(crate) stack: Entity,
    #[event_target]
    pub(crate) view: Entity,
}

impl Command for RestoreEditors {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.trigger(self);
    }
}

#[derive(EntityEvent)]
struct ResumeEditors {
    #[event_target]
    view: Entity,
    path: PathBuf,
}

fn restore_buffers(
    request: On<RestoreEditors>,
    mut archives: Query<(&mut ArchivedEditorState, Option<&mut ClosedEditors>)>,
    mut views: Query<(&FileView, Option<&mut ExplorerState>)>,
    mut commands: Commands,
) {
    let stack = request.stack;
    let view = request.view;
    let Ok((file, explorer)) = views.get_mut(view) else {
        return;
    };
    let Ok((mut state, closed)) = archives.get_mut(stack) else {
        return;
    };
    let path = file.path.clone();
    let state = mem::take(&mut *state);
    let closed = match closed {
        Some(mut closed) => mem::take(&mut *closed),
        None => ClosedEditors::default(),
    };
    commands
        .entity(stack)
        .remove::<(ArchivedEditorState, ClosedEditors)>();
    commands.queue(TransferParkedBuffers {
        source: stack,
        target: view,
    });
    if let Some(mut explorer) = explorer {
        explorer.open_editors = state.paths.iter().map(PathBuf::from).collect();
        let _ = super::OpenEditorNoted::from((&mut *explorer, path.as_path()));
        explorer.active_editor = Some(path.clone());
        explorer.active_editor_is_dir = path.is_dir();
    }
    if let Some((_, closed_at)) = closed.0.last() {
        commands.entity(view).insert(PageItemHistory {
            closed_at: *closed_at,
        });
    }
    commands
        .entity(view)
        .insert((closed, Dirty::<ExplorerState>::default()));
    if !state.preview_checkout.is_empty() {
        commands
            .entity(view)
            .insert(CheckoutPreview(FileCheckoutState {
                path: path.to_string_lossy().into_owned(),
                repository: state.preview_repository,
                checkout: state.preview_checkout,
                read_only: true,
            }));
    }
    commands.trigger(ResumeEditors { view, path });
}

fn resume(
    request: On<ResumeEditors>,
    views: Query<&FileView>,
    settings: Query<&EditorSettings>,
    mut commands: Commands,
) {
    let Ok(file) = views.get(request.view) else {
        return;
    };
    if file.path != request.path {
        return;
    }
    let keymap = EditorKeymap(KeymapConfig::from(settings.iter().next()).kind);
    commands.queue(ResumeParkedBuffer {
        owner: request.view,
        path: request.path.clone(),
        keymap,
    });
}

fn close_item(
    request: On<CloseItemRequest>,
    editors: Query<(&FileView, &ExplorerState)>,
    mut commands: Commands,
) {
    let entity = request.entity;
    let Ok((file, state)) = editors.get(entity) else {
        return;
    };
    if state.open_editors.len() <= 1 {
        return;
    }
    request.event().handled.store(true, Ordering::Release);
    commands.trigger(UiEvent {
        page: entity,
        payload: ExplorerCloseEditor {
            path: file.path.to_string_lossy().into_owned(),
        },
    });
}

fn reopen_item(
    request: On<ReopenItemRequest>,
    mut closed: Query<(&mut ClosedEditors, &ExplorerState)>,
    mut commands: Commands,
) {
    let entity = request.entity;
    let Ok((mut closed, state)) = closed.get_mut(entity) else {
        return;
    };
    while let Some((path, closed_at)) = closed.0.last().cloned() {
        if closed_at < request.closed_after {
            return;
        }
        closed.0.pop();
        if state.open_editors.contains(&path) {
            continue;
        }
        request.event().handled.store(true, Ordering::Release);
        commands.trigger(FileNavigateRequest {
            entity,
            path,
            top_line: 0,
            page_url: None,
        });
        if let Some((_, closed_at)) = closed.0.last() {
            commands.entity(entity).insert(PageItemHistory {
                closed_at: *closed_at,
            });
        } else {
            commands.entity(entity).remove::<PageItemHistory>();
        }
        return;
    }
    commands.entity(entity).remove::<PageItemHistory>();
}

#[derive(EntityEvent)]
struct Captured {
    source: Entity,
    #[event_target]
    archive: Entity,
    state: ArchivedEditorState,
    closed: ClosedEditors,
    buffer: Option<Entity>,
}

fn capture(
    request: On<ArchiveCaptureRequest>,
    documents: Query<(
        &FileView,
        &ExplorerState,
        Option<&CheckoutPreview>,
        &PageMetadata,
    )>,
    mut commands: Commands,
) {
    let source = request.source;
    let archive = request.archive;
    let Ok((file, explorer, preview, metadata)) = documents.get(source) else {
        return;
    };
    if !metadata.url.starts_with("file:") {
        return;
    }
    let state = ArchivedEditorState {
        paths: explorer
            .open_editors
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect(),
        active: file.path.to_string_lossy().into_owned(),
        preview_repository: preview
            .map(|preview| preview.0.repository.clone())
            .unwrap_or_default(),
        preview_checkout: preview
            .map(|preview| preview.0.checkout.clone())
            .unwrap_or_default(),
    };
    commands.queue(move |world: &mut World| {
        if world.get_entity(archive).is_err() {
            return;
        }
        let Ok(mut document) = world.get_entity_mut(source) else {
            return;
        };
        let editor = document.take::<EditorBundle>();
        let diff = if editor.is_some() {
            document.take::<DiffSource>()
        } else {
            None
        };
        let closed = document.take::<ClosedEditors>().unwrap_or_default();
        let buffer = match editor {
            Some(editor) => {
                let mut buffer = world.spawn((editor, ChildOf(source)));
                if let Some(diff) = diff {
                    buffer.insert(diff);
                }
                Some(buffer.id())
            }
            None => None,
        };
        world.trigger(Captured {
            source,
            archive,
            state,
            closed,
            buffer,
        });
    });
}

fn retain(mut request: On<Captured>, entities: Query<()>, mut commands: Commands) {
    let request = request.event_mut();
    if !entities.contains(request.archive) || !entities.contains(request.source) {
        return;
    }
    if let Some(buffer) = request.buffer.take() {
        commands.queue(RetainParkedBuffer {
            owner: request.source,
            incoming: buffer,
        });
    }
    commands.entity(request.archive).insert((
        mem::take(&mut request.state),
        mem::take(&mut request.closed),
    ));
    commands.queue(TransferParkedBuffers {
        source: request.source,
        target: request.archive,
    });
}

fn restore(
    request: On<ArchiveRestoreRequest>,
    mut archives: Query<(&mut ArchivedEditorState, Option<&mut ClosedEditors>)>,
    targets: Query<()>,
    mut commands: Commands,
) {
    let archive = request.archive;
    let stack = request.stack;
    if !targets.contains(stack) {
        return;
    }
    let Ok((mut state, closed)) = archives.get_mut(archive) else {
        return;
    };
    let state = mem::take(&mut *state);
    let closed = match closed {
        Some(mut closed) => mem::take(&mut *closed),
        None => ClosedEditors::default(),
    };
    commands
        .entity(archive)
        .remove::<(ArchivedEditorState, ClosedEditors)>();
    commands.queue(TransferParkedBuffers {
        source: archive,
        target: stack,
    });
    commands.entity(stack).insert((state, closed));
}

fn sync_open_editors(
    mut query: Populated<(Entity, &FileView, &mut ExplorerState), Changed<FileView>>,
    mut commands: Commands,
) {
    for (entity, file_view, mut state) in &mut query {
        if state.active_editor_is_dir
            && let Some(previous) = state.active_editor.clone()
        {
            state.open_editors.retain(|open| open != &previous);
        }
        let _ = super::OpenEditorNoted::from((&mut *state, file_view.path.as_path()));
        state.active_editor = Some(file_view.path.clone());
        state.active_editor_is_dir = file_view.path.is_dir();
        commands
            .entity(entity)
            .insert(Dirty::<ExplorerState>::default());
    }
}

fn emit_open_editors(
    query: Populated<
        (Entity, &FileView, &ExplorerState, Option<EditReadOnly>),
        (With<Dirty<ExplorerState>>, With<PageReady>),
    >,
    children: Query<&Children>,
    parked: Query<(&FileId, EditReadOnly, &Modified), With<Parked>>,
    If(browsers): If<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for (entity, file_view, state, edit) in &query {
        if !can_emit_to(&browsers, &entity) {
            continue;
        }
        let active_dirty = edit.map(|edit| edit.core.revision.dirty).unwrap_or(false);
        let mut name_counts = HashMap::new();
        for path in &state.open_editors {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| path.to_string_lossy().to_string());
            *name_counts.entry(name).or_insert(0usize) += 1;
        }
        let mut items = Vec::with_capacity(state.open_editors.len());
        for path in &state.open_editors {
            let active = *path == file_view.path;
            let dirty = match active {
                true => active_dirty,
                false => children.get(entity).is_ok_and(|children| {
                    children.iter().any(|child| {
                        parked.get(child).is_ok_and(|(file, edit, _)| {
                            file.0 == *path && edit.core.revision.dirty
                        })
                    })
                }),
            };
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| path.to_string_lossy().to_string());
            let context = match name_counts.get(&name).copied().unwrap_or_default() > 1 {
                true => match path.parent() {
                    Some(parent) => match parent.file_name() {
                        Some(name) => name.to_string_lossy().into_owned(),
                        None if parent.has_root() => "/".to_string(),
                        None => String::new(),
                    },
                    None => String::new(),
                },
                false => String::new(),
            };
            items.push(OpenEditorItem {
                name,
                context,
                path: path.to_string_lossy().into_owned(),
                active,
                dirty,
                is_dir: path.is_dir(),
            });
        }
        commands.trigger(FileUiStateWrite::from_event(
            entity,
            &OpenEditorsEvent { items },
        ));
        commands.entity(entity).remove::<Dirty<ExplorerState>>();
    }
}

fn close(
    trigger: On<UiEvent<ExplorerCloseEditor>>,
    views: Query<&FileView>,
    child_of: Query<&ChildOf>,
    stacks: Query<(), With<Stack>>,
    mut states: Query<&mut ExplorerState>,
    mut closed: Query<&mut ClosedEditors>,
    mut closing: MessageWriter<CloseStackRequest>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let path = PathBuf::from(&trigger.event().payload.path);
    let Ok(mut state) = states.get_mut(entity) else {
        return;
    };
    if state.open_editors.len() > 1 && state.open_editors.contains(&path) {
        let closed_at = UnixMillis::now().0;
        if let Ok(mut history) = closed.get_mut(entity) {
            history.0.push((path.clone(), closed_at));
        } else {
            commands
                .entity(entity)
                .insert(ClosedEditors(vec![(path.clone(), closed_at)]));
        }
        commands
            .entity(entity)
            .insert(PageItemHistory { closed_at });
    }
    let next = state
        .open_editors
        .iter()
        .position(|open| open == &path)
        .and_then(|at| {
            state.open_editors.remove(at);
            let neighbour = at.min(state.open_editors.len().saturating_sub(1));
            state.open_editors.get(neighbour).cloned()
        });
    commands
        .entity(entity)
        .insert(Dirty::<ExplorerState>::default());
    let Some(next) = next else {
        let mut current = entity;
        for _ in 0..8 {
            if stacks.contains(current) {
                closing.write(CloseStackRequest {
                    stack: current,
                    reason: CloseStackReason::ByUser,
                });
                break;
            }
            let Ok(parent) = child_of.get(current) else {
                break;
            };
            current = parent.parent();
        }
        return;
    };
    let Ok(file_view) = views.get(entity) else {
        return;
    };
    if file_view.path != path {
        return;
    }
    commands.trigger(FileNavigateRequest {
        entity,
        path: next,
        top_line: 0,
        page_url: None,
    });
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    #[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
    use crate::ui::FilePage;
    #[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
    use vmux_api::page::{UiPermissionCheck, UiPermissionQuery};
    #[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
    use vmux_api::{BinEvent, UiEventPermissions};
    #[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
    use vmux_contract::event::{
        ExplorerFilesToggle, ExplorerOpenEditorsToggle, ExplorerOutlineToggle,
    };

    use super::*;

    fn holding(paths: &[&str]) -> ExplorerState {
        ExplorerState {
            open_editors: paths.iter().map(PathBuf::from).collect(),
            ..ExplorerState::default()
        }
    }

    #[test]
    #[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
    fn editor_page_allows_explorer_section_toggles() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            FilePage::plugin(),
        ));
        app.world_mut().run_schedule(PreStartup);
        let mut permissions = app.world_mut().query::<&UiEventPermissions>();
        let permissions = permissions.iter(app.world()).collect::<Vec<_>>();

        for permission in [
            ExplorerOpenEditorsToggle::PERMISSION,
            ExplorerFilesToggle::PERMISSION,
            ExplorerOutlineToggle::PERMISSION,
        ] {
            assert!(bool::from(UiPermissionCheck(
                UiPermissionQuery {
                    page_url: "file:///project/main.rs",
                    permission,
                },
                permissions.iter().copied(),
            )));
        }
    }

    #[test]
    fn closing_an_editor_hands_back_the_tab_that_takes_its_place() {
        let mut app = App::new();
        let navigated = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let capture = navigated.clone();
        app.add_plugins(TabsPlugin)
            .add_observer(move |trigger: On<FileNavigateRequest>| {
                capture.lock().unwrap().push(trigger.path.clone());
            });
        let page = app
            .world_mut()
            .spawn((
                FileView {
                    path: PathBuf::from("/b"),
                },
                holding(&["/a", "/b", "/c"]),
            ))
            .id();
        app.world_mut().trigger(UiEvent {
            page,
            payload: ExplorerCloseEditor { path: "/b".into() },
        });
        app.world_mut().flush();
        assert_eq!(
            navigated.lock().unwrap().as_slice(),
            &[PathBuf::from("/c")],
            "closing a middle tab moves right, as the tab strip reads"
        );
        app.world_mut().get_mut::<FileView>(page).unwrap().path = PathBuf::from("/c");
        app.world_mut().trigger(UiEvent {
            page,
            payload: ExplorerCloseEditor { path: "/c".into() },
        });
        app.world_mut().flush();
        assert_eq!(
            navigated.lock().unwrap().as_slice(),
            &[PathBuf::from("/c"), PathBuf::from("/a")],
            "closing the last tab falls back to the one on its left"
        );
        app.world_mut().get_mut::<FileView>(page).unwrap().path = PathBuf::from("/a");
        app.world_mut().trigger(UiEvent {
            page,
            payload: ExplorerCloseEditor { path: "/a".into() },
        });
        app.world_mut().flush();
        assert_eq!(navigated.lock().unwrap().len(), 2);
        assert!(
            app.world()
                .get::<ExplorerState>(page)
                .unwrap()
                .open_editors
                .is_empty()
        );
    }

    #[test]
    fn closing_an_editor_that_was_never_open_changes_nothing() {
        let mut app = App::new();
        let navigated = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let capture = navigated.clone();
        app.add_plugins(TabsPlugin)
            .add_observer(move |trigger: On<FileNavigateRequest>| {
                capture.lock().unwrap().push(trigger.path.clone());
            });
        let page = app
            .world_mut()
            .spawn((
                FileView {
                    path: PathBuf::from("/a"),
                },
                holding(&["/a"]),
            ))
            .id();
        app.world_mut().trigger(UiEvent {
            page,
            payload: ExplorerCloseEditor {
                path: "/zzz".into(),
            },
        });
        app.world_mut().flush();
        assert!(navigated.lock().unwrap().is_empty());
        assert_eq!(
            app.world().get::<ExplorerState>(page).unwrap().open_editors,
            vec![PathBuf::from("/a")]
        );
    }

    #[test]
    fn noting_an_open_editor_deduplicates_and_preserves_order() {
        let mut state = ExplorerState::default();
        let _ = super::super::OpenEditorNoted::from((&mut state, Path::new("/a")));
        let _ = super::super::OpenEditorNoted::from((&mut state, Path::new("/b")));
        let _ = super::super::OpenEditorNoted::from((&mut state, Path::new("/a")));
        assert_eq!(
            state.open_editors,
            vec![PathBuf::from("/a"), PathBuf::from("/b")]
        );
    }

    #[test]
    fn open_editors_track_on_navigate_and_close() {
        let tmp = vmux_test::TempDir::new("vmux-ed-tabs").unwrap();
        let dir = tmp.path().join("src");
        fs::create_dir(&dir).unwrap();
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TabsPlugin,
        ));

        let a = PathBuf::from("/proj/a.rs");
        let b = PathBuf::from("/proj/b.rs");
        let e = app
            .world_mut()
            .spawn((FileView { path: a.clone() }, ExplorerState::default()))
            .id();
        app.update();
        app.world_mut().get_mut::<FileView>(e).unwrap().path = b.clone();
        app.update();
        let st = app.world().get::<ExplorerState>(e).unwrap();
        assert_eq!(st.open_editors, vec![a.clone(), b.clone()]);
        app.world_mut().trigger(UiEvent {
            page: e,
            payload: ExplorerCloseEditor {
                path: a.to_string_lossy().to_string(),
            },
        });
        let st = app.world().get::<ExplorerState>(e).unwrap();
        assert_eq!(st.open_editors, vec![b.clone()]);
        app.world_mut().get_mut::<FileView>(e).unwrap().path = dir.clone();
        app.update();
        let st = app.world().get::<ExplorerState>(e).unwrap();
        assert_eq!(st.open_editors, vec![b.clone(), dir]);
        let c = PathBuf::from("/proj/c.rs");
        app.world_mut().get_mut::<FileView>(e).unwrap().path = c.clone();
        app.update();
        let st = app.world().get::<ExplorerState>(e).unwrap();
        assert_eq!(st.open_editors, vec![b, c]);
    }
}
