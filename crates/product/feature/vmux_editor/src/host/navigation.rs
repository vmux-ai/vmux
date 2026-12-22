use crate::host::editor::EditItem;
use crate::lsp::manager::LspLine;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::event::RecordVisitRequest;
use vmux_git::RepoInfoLookup;

use crate::host::viewport::FileViewport;

mod checkout;
mod goto;

pub(crate) struct NavigationPlugin;

impl Plugin for NavigationPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<crate::lsp::manager::LspGoto>()
            .add_message::<RecordVisitRequest>()
            .add_plugins((checkout::CheckoutPlugin, goto::GotoPlugin));
    }
}

#[derive(Component, Clone, PartialEq)]
pub(crate) struct CheckoutPreview(pub(crate) vmux_ecs::event::FileCheckoutState);

#[derive(bevy_ecs::system::SystemParam)]
pub(crate) struct CheckoutContext<'w, 's> {
    info: Query<'w, 's, &'static vmux_git::RepoInfoCache>,
    hierarchy: vmux_layout::tab::TabHierarchy<'w, 's>,
    tabs: Query<
        'w,
        's,
        (
            Ref<'static, vmux_layout::tab::Tab>,
            Option<&'static vmux_layout::tab::TabWorktree>,
            Option<&'static vmux_layout::tab::TabWorkspace>,
        ),
    >,
}

impl CheckoutContext<'_, '_> {
    pub(crate) fn preview(
        &self,
        entity: Entity,
        path: &Path,
    ) -> Option<vmux_ecs::event::FileCheckoutState> {
        let tab = self.hierarchy.entity(entity)?;
        let (tab, worktree, workspace) = self.tabs.get(tab).ok()?;
        let cwd = PathBuf::from(tab.startup_dir.as_ref()?);
        let repository = worktree
            .map(|worktree| PathBuf::from(&worktree.repo_root))
            .or_else(|| workspace.map(|workspace| PathBuf::from(&workspace.project_dir)))?;
        let cwd = vmux_path::PathIdentity::resolve(&cwd);
        let repository = vmux_path::PathIdentity::resolve(&repository);
        let file = vmux_path::PathIdentity::resolve(path);
        let known_project = self
            .info
            .single()
            .ok()
            .and_then(|info| info.cached_main_worktree_root(file.as_path()));
        if !file.as_path().starts_with(repository.as_path())
            && known_project.as_deref() != Some(repository.as_path())
        {
            return None;
        }
        let checkout = file
            .as_path()
            .ancestors()
            .find(|path| path.join(".git").exists())?;
        let current = cwd
            .as_path()
            .ancestors()
            .find(|path| path.join(".git").exists())?;
        if checkout == current {
            return None;
        }
        Some(vmux_ecs::event::FileCheckoutState {
            path: path.to_string_lossy().into_owned(),
            repository: repository.as_path().to_string_lossy().into_owned(),
            checkout: checkout.to_string_lossy().into_owned(),
            read_only: true,
        })
    }

    fn is_current(&self, entity: Entity, checkout: &Path) -> bool {
        let Some(cwd) = self.hierarchy.startup_dir(entity) else {
            return false;
        };
        let cwd = vmux_path::PathIdentity::resolve(Path::new(&cwd));
        let checkout = vmux_path::PathIdentity::resolve(checkout);
        cwd.as_path()
            .ancestors()
            .find(|path| path.join(".git").exists())
            == Some(checkout.as_path())
    }

    fn changed(&self, entity: Entity) -> bool {
        self.hierarchy
            .entity(entity)
            .and_then(|tab| self.tabs.get(tab).ok())
            .is_some_and(|(tab, _, _)| tab.is_changed())
    }
}

#[derive(Component)]
pub(super) struct PendingGoto {
    line: u32,
    utf16_col: u32,
    select_end_col: Option<u32>,
}

impl PendingGoto {
    #[cfg(test)]
    pub(super) fn line(&self) -> u32 {
        self.line
    }

    pub(super) fn from_url(url: &str) -> Option<Self> {
        let body = url.split_once('#')?.1.strip_prefix('L')?;
        let (line, selection) = match body.split_once(':') {
            Some((line, selection)) => (line, Some(selection)),
            None => (body, None),
        };
        let line = line.parse::<u32>().ok()?.saturating_sub(1);
        let (utf16_col, select_end_col) = match selection.and_then(|value| value.split_once('-')) {
            Some((start, end)) => (start.parse().unwrap_or(0), end.parse::<u32>().ok()),
            None => (0, None),
        };
        Some(Self {
            line,
            utf16_col,
            select_end_col,
        })
    }

    pub(super) fn selection(line: u32, utf16_col: u32, select_end_col: u32) -> Self {
        Self {
            line,
            utf16_col,
            select_end_col: Some(select_end_col),
        }
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct GotoActions<'w, 's> {
    browsers: crate::host::delivery::Surface<'w, 's>,
    commands: Commands<'w, 's>,
}

impl GotoActions<'_, '_> {
    fn caret(
        &mut self,
        entity: Entity,
        edit: &mut EditItem<'_, '_>,
        line: u32,
        utf16_col: u32,
        viewport: &mut FileViewport,
    ) {
        if !self.browsers.available() {
            return;
        }
        let line = (line as usize).min(
            crate::host::edit::buffer::TextBufferOps(&edit.core.buffer)
                .len_lines()
                .saturating_sub(1),
        );
        let line_text = edit
            .core
            .buffer
            .rope
            .line(line)
            .chars()
            .filter(|character| *character != '\n' && *character != '\r')
            .collect::<String>();
        let character_column = LspLine::new(line_text).char_col(utf16_col);
        let caret = crate::host::edit::buffer::TextBufferOps(&edit.core.buffer)
            .coords_to_char(line, character_column as usize);
        edit.core.set_caret(caret);
        if let Some(top) = super::viewport::AutoscrollTarget::from((&*viewport, &mut *edit)).0
            && let Some(scroll) =
                super::viewport::ViewportScrollDelta::from((&mut *viewport, top)).0
            && self.browsers.can_emit_to(&entity)
        {
            self.commands
                .trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &scroll));
        }
        edit.core.viewport.top_row = viewport.top_row;
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct FileVisitRecorder<'w> {
    visits: MessageWriter<'w, RecordVisitRequest>,
}

impl FileVisitRecorder<'_> {
    fn record(&mut self, path: &Path) {
        if !path.is_file() {
            return;
        }
        let title = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string());
        self.visits.write(RecordVisitRequest {
            url: vmux_path::FileUrl::from_path(path, None, None, None),
            title,
        });
    }
}

#[derive(EntityEvent)]
struct Navigated {
    #[event_target]
    entity: Entity,
    path: PathBuf,
    keymap: Entity,
    previous: Option<Entity>,
}

#[derive(EntityEvent)]
struct Resume {
    #[event_target]
    entity: Entity,
    path: PathBuf,
    keymap: Entity,
}

#[cfg(test)]
mod tests {
    use crate::host::editor::FileView;
    use std::path::Path;
    use vmux_ecs::PageMetadata;

    use super::*;
    use crate::edit::highlight_cache::HighlightCache;
    use crate::keymap::EditorKeymap;
    use bevy_cef::prelude::Browsers;
    use std::sync::{Arc, Mutex};
    use vmux_api::BinEvent;
    use vmux_ecs::event::FileUiState;

    struct GotoSession {
        app: App,
        view: Entity,
        emitted: Arc<Mutex<Vec<FileUiState>>>,
    }

    impl GotoSession {
        fn scrolled_to_the_top_of(path: &Path) -> Self {
            let text = (0..600)
                .map(|index| format!("let v{index} = {index};\n"))
                .collect::<String>();
            let core = crate::edit::Document::new(
                path.to_path_buf(),
                "Rust".into(),
                &text,
                crate::edit::EditMode::Normal,
            );
            let edit = crate::host::editor::EditorBundle::new(
                core,
                HighlightCache::new(path),
                crate::fold::FoldState::default(),
            );
            let emitted = Arc::new(Mutex::new(Vec::new()));
            let sink = emitted.clone();
            let mut app = App::new();
            app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
                .add_message::<crate::lsp::manager::LspGoto>()
                .add_plugins((
                    NavigationPlugin,
                    vmux_ecs::UiStatePlugin::<FileUiState>::default(),
                ))
                .add_observer(move |trigger: On<vmux_ecs::UiEmitEvent>| {
                    if trigger.event().id != FileUiState::id() {
                        return;
                    }
                    trigger.event().receipt.mark_delivered();
                    let frame = rkyv::from_bytes::<
                        vmux_api::UiStateFrame<
                            FileUiState,
                            <FileUiState as vmux_api::UiState>::Update,
                        >,
                        rkyv::rancor::Error,
                    >(
                        vmux_ecs::UiEmitEventOps(trigger.event()).payload()
                    )
                    .unwrap();
                    let mut list = sink.lock().unwrap();
                    let event = match frame {
                        vmux_api::UiStateFrame::Snapshot(state) => state,
                        vmux_api::UiStateFrame::Updates(updates) => {
                            <FileUiState as vmux_api::UiState>::from_updates(
                                list.last().cloned(),
                                updates,
                            )
                        }
                    };
                    list.push(event);
                });

            let view = app
                .world_mut()
                .spawn((
                    edit,
                    FileView {
                        path: path.to_path_buf(),
                    },
                    FileViewport {
                        top_row: 0,
                        rows: 40,
                        wrap_columns: 0,
                        word_wrap: vmux_api::editor::WordWrap::Off,
                        word_wrap_column: 80,
                        scroll_revision: 0,
                    },
                    EditorKeymap(vmux_api::editor::KeymapKind::Vscode),
                    vmux_ecs::UiIpcGeneration(1),
                    vmux_ecs::UiIpcNavigationRevision(1),
                    vmux_ecs::UiIpcEpoch(1),
                    vmux_ecs::UiIpcReady,
                    PageMetadata {
                        title: String::new(),
                        url: "file:///tmp/goto.rs".to_string(),
                        icon: vmux_api::PageIcon::None,
                        bg_color: None,
                    },
                ))
                .id();
            let mut browsers = Browsers::default();
            browsers.set_externally_hosted(view);
            app.world_mut().insert_non_send(browsers);
            app.world_mut().spawn(vmux_api::UiEventPermissions {
                url: "file:///tmp/goto.rs",
                owns_subtree: false,
                permissions: &["FileUiState"],
            });
            Self { app, view, emitted }
        }

        fn goto(&mut self, line: u32) {
            let entity = self.view;
            let path = self
                .app
                .world()
                .get::<FileView>(entity)
                .expect("a file view")
                .path
                .clone();
            self.app
                .world_mut()
                .write_message(crate::lsp::manager::LspGoto {
                    entity,
                    path,
                    line,
                    utf16_col: 0,
                    origin: None,
                });
            self.app.update();
        }
    }

    #[test]
    fn deferred_lsp_goto_keeps_its_origin_until_navigation() {
        for change in 0..3 {
            let path = Path::new("/tmp/goto.rs");
            let mut fixture = GotoSession::scrolled_to_the_top_of(path);
            let scope = crate::lsp::manager::DocumentFixture::open(
                fixture.app.world_mut(),
                fixture.view,
                path,
                1,
            );
            let origin = scope.origin(fixture.app.world_mut(), fixture.view, path);
            fixture
                .app
                .world_mut()
                .write_message(crate::lsp::manager::LspGoto {
                    entity: fixture.view,
                    path: path.into(),
                    line: 5,
                    utf16_col: 0,
                    origin: Some(origin),
                });
            match change {
                0 => {}
                1 => {
                    crate::host::editor::Edit::get_mut(fixture.app.world_mut(), fixture.view)
                        .unwrap()
                        .core
                        .apply(crate::edit::EditCommand::InsertText("mine".into()));
                }
                2 => {
                    fixture.app.world_mut().entity_mut(scope.document).despawn();
                    crate::lsp::manager::DocumentFixture::open(
                        fixture.app.world_mut(),
                        fixture.view,
                        path,
                        1,
                    );
                }
                _ => unreachable!(),
            }
            let before = crate::host::editor::Edit::read(fixture.app.world(), fixture.view)
                .unwrap()
                .core
                .primary();
            fixture.app.update();
            let editor =
                crate::host::editor::Edit::read(fixture.app.world(), fixture.view).unwrap();
            if change == 0 {
                assert_eq!(editor.core.cursor_pos().line, 5);
            } else {
                assert_eq!(editor.core.primary(), before);
            }
        }
    }

    #[test]
    fn goto_fragment_carries_line_and_selection() {
        let goto = PendingGoto::from_url("file:///a/b.rs#L10").unwrap();
        assert_eq!(
            (goto.line, goto.utf16_col, goto.select_end_col),
            (9, 0, None)
        );
        let goto = PendingGoto::from_url("file:///a/b.rs#L10:5-12").unwrap();
        assert_eq!(
            (goto.line, goto.utf16_col, goto.select_end_col),
            (9, 5, Some(12))
        );
        assert!(PendingGoto::from_url("file:///a/b.rs").is_none());
        assert!(PendingGoto::from_url("file:///a/b.rs#x").is_none());
    }

    #[test]
    fn a_jump_that_moves_the_viewport_tells_the_page_where_it_went() {
        let mut session = GotoSession::scrolled_to_the_top_of(Path::new("/tmp/goto.rs"));
        session.goto(500);

        let top = session
            .app
            .world()
            .get::<FileViewport>(session.view)
            .expect("a viewport")
            .top_row;
        assert!(top > 0, "jumping to line 500 has to move the window");
        assert!(
            session
                .emitted
                .lock()
                .unwrap()
                .iter()
                .any(|state| state.viewport.scroll_by.is_some()),
            "the window was repainted at row {top}, so a page still parked at row 0 \
             would render the band off screen unless the move is announced: {:?}",
            session.emitted.lock().unwrap()
        );
    }
}
