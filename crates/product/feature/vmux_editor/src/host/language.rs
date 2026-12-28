use crate::text::DisplayCells;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::event::*;
use vmux_ecs::UiIpcEventPlugin;

use crate::event::*;
use crate::host::editor::EditReadOnlyItem;
use crate::lsp::manager::LspLine;
use crate::rope::{LineCount, LineSlice};

mod input;
mod queries;

pub(super) struct LanguagePlugin;

impl Plugin for LanguagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(
            FileHoverRequest,
            FileHoverDismissRequest,
            FileDefinitionRequest,
            FileReferencesRequest,
            FileRenameRequest,
            FileRenameDraftRequest,
            FileRenameDismissRequest,
            FileCodeActionMoveRequest,
            FileCodeActionPick,
            FileCodeActionDismissRequest,
            FileCompletionRequest,
        )>::default())
            .add_plugins((
                UiIpcEventPlugin::<FileEditorOperationRequests>::default(),
                queries::QueriesPlugin,
                input::InputPlugin,
            ));
    }
}

#[derive(Component, Default)]
struct FileRenamePrompt {
    open: bool,
    line: u32,
    col: u32,
    current: String,
    draft: String,
}

impl From<&FileRenamePrompt> for FileRenameState {
    fn from(prompt: &FileRenamePrompt) -> Self {
        Self {
            open: prompt.open,
            line: prompt.line,
            col: prompt.col,
            current: prompt.current.clone(),
            draft: prompt.draft.clone(),
        }
    }
}

#[derive(Component, Default)]
pub(super) struct LspChangeElapsed(std::time::Duration);

#[derive(EntityEvent)]
pub(super) struct WikiCompletionRequest(#[event_target] Entity);

impl From<Entity> for WikiCompletionRequest {
    fn from(entity: Entity) -> Self {
        Self(entity)
    }
}

#[derive(EntityEvent)]
pub(super) struct EditorHoverRequest(#[event_target] Entity);

impl From<Entity> for EditorHoverRequest {
    fn from(entity: Entity) -> Self {
        Self(entity)
    }
}

#[derive(EntityEvent)]
pub(super) struct EditorDefinitionRequest(#[event_target] Entity);

impl From<Entity> for EditorDefinitionRequest {
    fn from(entity: Entity) -> Self {
        Self(entity)
    }
}

#[derive(EntityEvent)]
pub(super) struct EditorReferencesRequest(#[event_target] Entity);

impl From<Entity> for EditorReferencesRequest {
    fn from(entity: Entity) -> Self {
        Self(entity)
    }
}

#[derive(EntityEvent)]
pub(super) struct EditorRenameRequest(#[event_target] Entity);

impl From<Entity> for EditorRenameRequest {
    fn from(entity: Entity) -> Self {
        Self(entity)
    }
}

#[derive(EntityEvent)]
pub(super) struct EditorCompletionRequest(#[event_target] Entity);

impl From<Entity> for EditorCompletionRequest {
    fn from(entity: Entity) -> Self {
        Self(entity)
    }
}

#[derive(EntityEvent)]
struct EditorDeclarationRequest(#[event_target] Entity);

impl From<Entity> for EditorDeclarationRequest {
    fn from(entity: Entity) -> Self {
        Self(entity)
    }
}

#[derive(EntityEvent)]
struct EditorTypeDefinitionRequest(#[event_target] Entity);

impl From<Entity> for EditorTypeDefinitionRequest {
    fn from(entity: Entity) -> Self {
        Self(entity)
    }
}

#[derive(EntityEvent)]
pub(super) struct EditorImplementationRequest(#[event_target] Entity);

impl From<Entity> for EditorImplementationRequest {
    fn from(entity: Entity) -> Self {
        Self(entity)
    }
}

#[derive(EntityEvent)]
pub(super) struct EditorFormatDocumentRequest(#[event_target] Entity);

impl From<Entity> for EditorFormatDocumentRequest {
    fn from(entity: Entity) -> Self {
        Self(entity)
    }
}

#[derive(EntityEvent)]
struct EditorFormatSelectionRequest(#[event_target] Entity);

impl From<Entity> for EditorFormatSelectionRequest {
    fn from(entity: Entity) -> Self {
        Self(entity)
    }
}

#[derive(EntityEvent)]
pub(super) struct EditorCodeActionRequest(#[event_target] Entity);

impl From<Entity> for EditorCodeActionRequest {
    fn from(entity: Entity) -> Self {
        Self(entity)
    }
}

impl EditReadOnlyItem<'_, '_> {
    fn from_char_col(line: u32, line_text: String, char_col: usize) -> (u32, u32, usize, String) {
        let char_col = char_col.min(line_text.chars().count());
        let text = LspLine::new(line_text);
        (line, text.utf16_col(char_col as u32), char_col, text.into())
    }

    fn word_start_col(line_text: &str, char_col: usize) -> u32 {
        let chars: Vec<char> = line_text.chars().collect();
        let mut start = char_col.min(chars.len());
        while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') {
            start -= 1;
        }
        start as u32
    }

    fn word_at(line_text: &str, char_col: usize) -> String {
        let chars: Vec<char> = line_text.chars().collect();
        let start = Self::word_start_col(line_text, char_col) as usize;
        let mut end = char_col.min(chars.len());
        while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') {
            end += 1;
        }
        chars[start..end].iter().collect()
    }

    fn caret_lsp_position(&self) -> (u32, u32, usize, String) {
        let head = self.core.primary().head;
        let (line, char_col) = {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((self.core.buffer, head));
            (line, col)
        };
        self.lsp_position_at_char(line as u32, char_col)
    }

    fn lsp_position_at_cell(&self, line: u32, cell: u32) -> (u32, u32, usize, String) {
        let line = line.min(LineCount::from(&self.core.buffer.rope).0.saturating_sub(1) as u32);
        let line_text = self.line_text(line);
        let char_col = DisplayCells::from(line_text.as_str()).char_at(cell);
        Self::from_char_col(line, line_text, char_col)
    }

    fn lsp_position_at_char(&self, line: u32, char_col: usize) -> (u32, u32, usize, String) {
        let line = line.min(LineCount::from(&self.core.buffer.rope).0.saturating_sub(1) as u32);
        Self::from_char_col(line, self.line_text(line), char_col)
    }

    fn line_text(&self, line: u32) -> String {
        LineSlice::from((&self.core.buffer.rope, line as usize))
            .0
            .into_iter()
            .filter(|character| *character != '\n' && *character != '\r')
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::editor::FileView;
    use bevy_time::Time;

    #[test]
    fn dirty_views_flush_on_their_own_interval_and_release_the_timer() {
        let mut app = App::new();
        app.init_resource::<Time>()
            .add_message::<vmux_lsp::ChangeDocument>()
            .add_plugins((vmux_ecs::time::TimePlugin, LanguagePlugin));
        let mut views = Vec::new();
        for name in ["first", "second"] {
            let path = std::path::PathBuf::from(format!("/workspace/{name}.rs"));
            let entity = app
                .world_mut()
                .spawn((
                    FileView { path: path.clone() },
                    crate::host::editor::EditorBundle::new(
                        crate::edit::Document::new(
                            path.clone(),
                            "Rust".into(),
                            name,
                            crate::edit::EditMode::Normal,
                        ),
                        crate::edit::highlight_cache::HighlightCache::plain(&path),
                        crate::fold::FoldState::default(),
                    ),
                ))
                .id();
            views.push(entity);
        }
        app.world_mut()
            .entity_mut(views[0])
            .insert(vmux_ecs::Dirty::<LspChangeElapsed>::new());
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_millis(100));
        app.update();
        assert!(
            app.world_mut()
                .resource_mut::<Messages<vmux_lsp::ChangeDocument>>()
                .drain()
                .next()
                .is_none()
        );
        app.world_mut()
            .entity_mut(views[1])
            .insert(vmux_ecs::Dirty::<LspChangeElapsed>::new());
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_millis(50));
        app.update();
        let changes: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<vmux_lsp::ChangeDocument>>()
            .drain()
            .collect();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].owner, views[0]);
        assert_eq!(changes[0].text, "first");
        assert!(app.world().get::<LspChangeElapsed>(views[0]).is_none());
        assert!(
            app.world()
                .get::<vmux_ecs::Dirty<LspChangeElapsed>>(views[1])
                .is_some()
        );
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_millis(100));
        app.update();
        let changes: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<vmux_lsp::ChangeDocument>>()
            .drain()
            .collect();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].owner, views[1]);
        assert_eq!(changes[0].text, "second");
        assert!(app.world().get::<LspChangeElapsed>(views[1]).is_none());
    }

    #[test]
    fn rename_prefill_is_the_identifier_around_the_caret() {
        let text = "let some_name = 1;";

        assert_eq!(EditReadOnlyItem::word_at(text, 8), "some_name");
        assert_eq!(EditReadOnlyItem::word_at(text, 4), "some_name");
        assert_eq!(EditReadOnlyItem::word_at(text, 13), "some_name");
        assert_eq!(EditReadOnlyItem::word_at(text, 14), "");
    }
}
