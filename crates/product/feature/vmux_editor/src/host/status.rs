use crate::host::editor::{Edit, EditReadOnly};
use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::Commands;
use bevy_ecs::prelude::*;
use vmux_ecs::FileUiStateWrite;
pub use vmux_ecs::event::FileViewModeRequest;
use vmux_ecs::event::*;
use vmux_ecs::page::PageReady;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};
use vmux_feature::settings::{MonospaceFont, SettingsSaveRequest};

use crate::EditorSettings;

use crate::host::editor::{Editor, FileDocumentRevision, FileView};
use crate::host::file_lifecycle::{EditorFileLoadedSet, FileBuffer};
use crate::host::keymap::KeymapConfig;
use crate::host::markdown::ParsedNote;
use crate::host::note::{NoteEditing, NoteRevealLine, NoteSent};
use crate::host::viewport::{CursorRenderRequest, FileViewport};

pub(crate) struct StatusPlugin;

impl Plugin for StatusPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_shared_file_view_mode)
            .add_message::<SettingsSaveRequest>()
            .add_message::<FileViewModeRequest>()
            .add_plugins(UiIpcEventPlugin::<(FileViewModeSet, FileKeymapSet)>::default())
            .add_systems(
                Update,
                (send_initial_meta, send_initial_text_meta).after(EditorFileLoadedSet),
            )
            .add_systems(
                Update,
                (
                    (resend_file_theme_on_change, send_file_theme).chain(),
                    apply_file_view_mode_requests.before(send_file_view_mode),
                    send_file_view_mode,
                    send_file_keymap,
                ),
            )
            .add_observer(file_view_mode_set)
            .add_observer(file_keymap_set)
            .add_observer(render_document);
    }
}

fn spawn_shared_file_view_mode(mut commands: Commands) {
    commands.spawn((
        Name::new("Shared file view mode"),
        SharedFileViewMode::default(),
        FileViewModeRevision::default(),
    ));
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct FileInitialMetaSent;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct FileThemeSent;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SharedFileViewMode(pub(crate) FileViewMode);

impl Default for SharedFileViewMode {
    fn default() -> Self {
        Self(FileViewMode::Note)
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
struct FileViewModeRevision(pub(crate) u64);

impl Default for FileViewModeRevision {
    fn default() -> Self {
        Self(1)
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct FileViewModeSent;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct FileKeymapSent;

type ReadyUnsentMeta = (Without<FileInitialMetaSent>, With<PageReady>);
type ReadyUnsentTheme = (With<FileView>, Without<FileThemeSent>, With<PageReady>);
type ReadyUnsentViewMode = (With<FileView>, Without<FileViewModeSent>, With<PageReady>);
type ReadySentViewMode = (With<FileView>, With<FileViewModeSent>, With<PageReady>);
type ReadyUnsentKeymap = (With<FileView>, Without<FileKeymapSent>, With<PageReady>);
type ReadySentKeymap = (With<FileView>, With<FileKeymapSent>, With<PageReady>);

fn send_initial_meta(
    buffers: Query<(Entity, &FileBuffer), (ReadyUnsentMeta, With<FileView>)>,
    browsers: Option<NonSend<bevy_cef::prelude::Browsers>>,
    mut commands: Commands,
) {
    let Some(browsers) = browsers.as_deref() else {
        return;
    };
    for (entity, buffer) in &buffers {
        if !browsers.can_emit_to(&entity) {
            continue;
        }
        if let Some((reason, message)) =
            crate::host::file_lifecycle::LoadFailure::parse(&buffer.language)
        {
            commands.trigger(FileUiStateWrite::from_event(
                entity,
                &FileErrorEvent {
                    message: message.to_string(),
                    undecodable: reason == crate::host::file_lifecycle::LoadFailure::Undecodable,
                },
            ));
        }
        commands.entity(entity).insert(FileInitialMetaSent);
    }
}

fn send_initial_text_meta(
    files: Query<Entity, (ReadyUnsentMeta, With<FileView>, With<Editor>)>,
    mut commands: Commands,
) {
    for entity in &files {
        commands.trigger(DocumentRenderRequest::new(entity));
    }
}

#[derive(EntityEvent)]
pub(crate) struct DocumentRenderRequest {
    #[event_target]
    entity: Entity,
}

impl DocumentRenderRequest {
    pub(crate) fn new(entity: Entity) -> Self {
        Self { entity }
    }
}

fn render_document(
    request: On<DocumentRenderRequest>,
    mut files: Query<(&FileView, &FileDocumentRevision, Edit, &FileViewport), With<PageReady>>,
    browsers: Option<NonSend<bevy_cef::prelude::Browsers>>,
    mut commands: Commands,
) {
    let entity = request.entity;
    if !browsers
        .as_deref()
        .is_some_and(|browsers| browsers.can_emit_to(&entity))
    {
        return;
    }
    let Ok((file, revision, mut edit, viewport)) = files.get_mut(entity) else {
        return;
    };
    let shape = crate::shape::BufferShape::detect(&edit.core.buffer.rope);
    let meta = FileMetaEvent {
        revision: revision.0,
        path: crate::host::editor::FileViewPath(&file.path).display_path(),
        abs_path: file.path.to_string_lossy().into_owned(),
        kind: crate::host::editor::FileViewPath(&file.path).document_kind(),
        language: edit.core.buffer.language.clone(),
        total_lines: edit.core.buffer.rope.len_lines().max(1) as u32,
        indent: shape.indent,
        line_ending: shape.line_ending,
        encoding: edit.core.buffer.encoding,
    };
    let content = if viewport.rows > 0 {
        Some(super::viewport::ViewportPatch::from((viewport, &mut edit)).0)
    } else {
        None
    };
    commands.trigger(FileUiStateWrite::from_event(
        entity,
        &FileUiStatePatch {
            meta: Some(meta),
            viewport: content,
            ..Default::default()
        },
    ));
    commands.trigger(CursorRenderRequest::new(entity));
    commands.entity(entity).insert(FileInitialMetaSent);
    if edit.is_note() {
        commands.trigger(super::note::RenderRequest::new(entity));
    }
}

fn resend_file_theme_on_change(
    sent: Query<Entity, With<FileThemeSent>>,
    fonts: Query<Ref<MonospaceFont>>,
    mut commands: Commands,
) {
    if !fonts
        .iter()
        .next()
        .is_some_and(|font| font.is_changed() && !font.is_added())
    {
        return;
    }
    for entity in &sent {
        commands.entity(entity).remove::<FileThemeSent>();
    }
}

fn send_file_theme(
    pending: Query<Entity, ReadyUnsentTheme>,
    fonts: Query<&MonospaceFont>,
    browsers: Option<NonSend<bevy_cef::prelude::Browsers>>,
    mut commands: Commands,
) {
    let Some(browsers) = browsers.as_deref() else {
        return;
    };
    let font = fonts.iter().next();
    for entity in &pending {
        if !browsers.can_emit_to(&entity) {
            continue;
        }
        let (font_family, font_size, line_height) = font
            .map(|font| (font.font_family.clone(), font.font_size, font.line_height))
            .unwrap_or_else(|| (String::new(), 0.0, 0.0));
        commands.trigger(FileUiStateWrite::from_event(
            entity,
            &FileThemeEvent {
                font_family,
                font_size,
                line_height,
            },
        ));
        commands.entity(entity).insert(FileThemeSent);
    }
}

fn send_file_view_mode(
    state: Single<(Ref<SharedFileViewMode>, Ref<FileViewModeRevision>)>,
    pending: Query<Entity, ReadyUnsentViewMode>,
    sent: Query<Entity, ReadySentViewMode>,
    browsers: Option<NonSend<bevy_cef::prelude::Browsers>>,
    mut commands: Commands,
) {
    let Some(browsers) = browsers.as_deref() else {
        return;
    };
    let (mode, revision) = state.into_inner();
    let event = FileViewModeEvent {
        mode: mode.0,
        revision: revision.0,
    };
    for entity in &pending {
        if !browsers.can_emit_to(&entity) {
            continue;
        }
        commands.trigger(FileUiStateWrite::from_event(entity, &event));
        commands.entity(entity).insert(FileViewModeSent);
    }
    if mode.is_changed() || revision.is_changed() {
        for entity in &sent {
            if !browsers.can_emit_to(&entity) {
                continue;
            }
            commands.trigger(FileUiStateWrite::from_event(entity, &event));
        }
    }
}

fn send_file_keymap(
    settings: Query<Ref<EditorSettings>>,
    pending: Query<Entity, ReadyUnsentKeymap>,
    sent: Query<Entity, ReadySentKeymap>,
    browsers: Option<NonSend<bevy_cef::prelude::Browsers>>,
    mut commands: Commands,
) {
    let Some(browsers) = browsers.as_deref() else {
        return;
    };
    let settings = settings.iter().next();
    let event = FileKeymapEvent {
        keymap: KeymapConfig::resolve(settings.as_deref()).kind(),
    };
    for entity in &pending {
        if !browsers.can_emit_to(&entity) {
            continue;
        }
        commands.trigger(FileUiStateWrite::from_event(entity, &event));
        commands.entity(entity).insert(FileKeymapSent);
    }
    if settings
        .as_ref()
        .is_some_and(|settings| settings.is_changed())
    {
        for entity in &sent {
            if !browsers.can_emit_to(&entity) {
                continue;
            }
            commands.trigger(FileUiStateWrite::from_event(entity, &event));
        }
    }
}

fn apply_file_view_mode_requests(
    mut requests: MessageReader<FileViewModeRequest>,
    state: Single<(&mut SharedFileViewMode, &mut FileViewModeRevision)>,
    editing: Query<Entity, With<NoteEditing>>,
    mut commands: Commands,
) {
    if let Some(request) = requests.read().last() {
        let (mut mode, mut revision) = state.into_inner();
        mode.0 = request.0;
        revision.0 = revision.0.wrapping_add(1).max(1);
        if mode.0 != FileViewMode::Note {
            for entity in &editing {
                commands.entity(entity).remove::<NoteEditing>();
            }
        }
    }
}

fn file_view_mode_set(
    trigger: On<UiEvent<FileViewModeSet>>,
    files: Query<(&FileView, Option<EditReadOnly>)>,
    state: Single<(&mut SharedFileViewMode, &mut FileViewModeRevision)>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok((file, edit)) = files.get(entity) else {
        return;
    };
    let (mut mode, mut revision) = state.into_inner();
    mode.0 = trigger.event().payload.mode;
    revision.0 = revision.0.wrapping_add(1).max(1);
    if mode.0 != FileViewMode::Note || !ParsedNote::supports(&file.path) {
        commands.entity(entity).remove::<NoteEditing>();
        return;
    }
    let reveal_line = edit.map(|edit| edit.cursor_line());
    let mut entity_commands = commands.entity(entity);
    entity_commands.remove::<NoteSent>();
    if let Some(line) = reveal_line {
        entity_commands.insert(NoteRevealLine(line));
    }
}

fn file_keymap_set(
    trigger: On<UiEvent<FileKeymapSet>>,
    views: Query<(), With<FileView>>,
    mut settings: Query<&mut EditorSettings>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    if !views.contains(trigger.event().page) {
        return;
    }
    let Ok(mut settings) = settings.single_mut() else {
        return;
    };
    let keymap = trigger.event().payload.keymap;
    if settings.keymap == keymap {
        return;
    }
    settings.keymap = keymap;
    saves.write(SettingsSaveRequest);
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::host::edit::highlight_cache::HighlightCache;

    #[test]
    fn file_view_mode_is_shared_across_editors() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_observer(file_view_mode_set);
        app.world_mut().spawn((
            SharedFileViewMode::default(),
            FileViewModeRevision::default(),
        ));
        let first = app
            .world_mut()
            .spawn(FileView {
                path: PathBuf::from("/a.rs"),
            })
            .id();
        let second = app
            .world_mut()
            .spawn(FileView {
                path: PathBuf::from("/b.rs"),
            })
            .id();

        app.world_mut().trigger(UiEvent {
            page: first,
            payload: FileViewModeSet {
                mode: FileViewMode::Diff,
            },
        });

        let mut modes = app.world_mut().query::<&SharedFileViewMode>();
        assert_eq!(modes.single(app.world()).unwrap().0, FileViewMode::Diff);
        assert!(app.world().get::<FileView>(second).is_some());
        let mut revisions = app.world_mut().query::<&FileViewModeRevision>();
        assert_eq!(revisions.single(app.world()).unwrap().0, 2);

        app.world_mut().trigger(UiEvent {
            page: first,
            payload: FileViewModeSet {
                mode: FileViewMode::Diff,
            },
        });

        let mut revisions = app.world_mut().query::<&FileViewModeRevision>();
        assert_eq!(revisions.single(app.world()).unwrap().0, 3);
    }

    #[test]
    fn switching_to_note_reveals_the_current_cursor_line() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_observer(file_view_mode_set);
        app.world_mut().spawn((
            SharedFileViewMode(FileViewMode::Editor),
            FileViewModeRevision::default(),
        ));

        let path = PathBuf::from("/note.md");
        let mut core = crate::edit::Document::new(
            path.clone(),
            "Markdown".into(),
            "one\ntwo\nthree\n",
            crate::host::edit::EditMode::Normal,
        );
        core.carets = crate::host::edit::document::Carets::at(
            crate::host::edit::buffer::LineStart::from((&core.buffer, 2)).0,
        );
        let entity = app
            .world_mut()
            .spawn((
                FileView { path: path.clone() },
                crate::host::editor::EditorBundle::new(
                    core,
                    HighlightCache::new(&path),
                    crate::host::fold::FoldState::default(),
                ),
            ))
            .id();

        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: FileViewModeSet {
                mode: FileViewMode::Note,
            },
        });
        app.update();

        assert_eq!(
            app.world().get::<NoteRevealLine>(entity).map(|line| line.0),
            Some(2)
        );
    }

    #[test]
    fn file_view_mode_request_updates_shared_mode() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_message::<FileViewModeRequest>()
            .add_systems(Update, apply_file_view_mode_requests);
        app.world_mut().spawn((
            SharedFileViewMode::default(),
            FileViewModeRevision::default(),
        ));

        app.world_mut()
            .resource_mut::<Messages<FileViewModeRequest>>()
            .write(FileViewModeRequest(FileViewMode::Diff));
        app.update();

        let mut modes = app.world_mut().query::<&SharedFileViewMode>();
        assert_eq!(modes.single(app.world()).unwrap().0, FileViewMode::Diff);
        let mut revisions = app.world_mut().query::<&FileViewModeRevision>();
        assert_eq!(revisions.single(app.world()).unwrap().0, 2);

        app.world_mut()
            .resource_mut::<Messages<FileViewModeRequest>>()
            .write(FileViewModeRequest(FileViewMode::Diff));
        app.update();

        let mut revisions = app.world_mut().query::<&FileViewModeRevision>();
        assert_eq!(revisions.single(app.world()).unwrap().0, 3);
    }

    #[test]
    fn non_editor_cannot_change_file_view_mode() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_observer(file_view_mode_set);
        app.world_mut().spawn((
            SharedFileViewMode::default(),
            FileViewModeRevision::default(),
        ));
        let other = app.world_mut().spawn_empty().id();

        app.world_mut().trigger(UiEvent {
            page: other,
            payload: FileViewModeSet {
                mode: FileViewMode::Diff,
            },
        });

        let mut modes = app.world_mut().query::<&SharedFileViewMode>();
        assert_eq!(modes.single(app.world()).unwrap().0, FileViewMode::Note);
    }

    #[test]
    fn file_view_mode_defaults_to_note() {
        assert_eq!(SharedFileViewMode::default().0, FileViewMode::Note);
    }
}
