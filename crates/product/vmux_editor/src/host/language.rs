use std::time::Duration;

use crate::event::*;
use crate::host::edit::buffer::BufferCoords;
use crate::host::edit::core::PrimarySelection;
use crate::host::editor::EditReadOnlyItem;
use crate::lsp::manager::LspLine;
use crate::rope::{LineCount, LineSlice};
use crate::text::CellCharIndex;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::event::*;
use vmux_ecs::UiIpcEventPlugin;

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
pub(crate) struct LspChangeElapsed(Duration);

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

struct LspPosition {
    line: u32,
    utf16_col: u32,
    char_col: usize,
    line_text: String,
}

impl From<(u32, String, usize)> for LspPosition {
    fn from((line, line_text, char_col): (u32, String, usize)) -> Self {
        let char_col = char_col.min(line_text.chars().count());
        let text = LspLine::from(line_text);
        let utf16_col = text
            .as_ref()
            .chars()
            .take(char_col)
            .map(|character| character.len_utf16() as u32)
            .sum();
        Self {
            line,
            utf16_col,
            char_col,
            line_text: text.into(),
        }
    }
}

impl From<(&EditReadOnlyItem<'_, '_>, u32, usize)> for LspPosition {
    fn from((edit, line, char_col): (&EditReadOnlyItem<'_, '_>, u32, usize)) -> Self {
        let line = line.min(LineCount::from(&edit.core.buffer.rope).0.saturating_sub(1) as u32);
        let line_text = LineSlice::from((&edit.core.buffer.rope, line as usize))
            .0
            .into_iter()
            .filter(|character| *character != '\n' && *character != '\r')
            .collect();
        Self::from((line, line_text, char_col))
    }
}

impl From<(&EditReadOnlyItem<'_, '_>, u32, u32)> for LspPosition {
    fn from((edit, line, cell): (&EditReadOnlyItem<'_, '_>, u32, u32)) -> Self {
        let line = line.min(LineCount::from(&edit.core.buffer.rope).0.saturating_sub(1) as u32);
        let line_text: String = LineSlice::from((&edit.core.buffer.rope, line as usize))
            .0
            .into_iter()
            .filter(|character| *character != '\n' && *character != '\r')
            .collect();
        let char_col = CellCharIndex::from((line_text.as_str(), cell)).0;
        Self::from((line, line_text, char_col))
    }
}

impl From<&EditReadOnlyItem<'_, '_>> for LspPosition {
    fn from(edit: &EditReadOnlyItem<'_, '_>) -> Self {
        let head = PrimarySelection::from(edit.core.carets).0.head;
        let BufferCoords(line, char_col) = BufferCoords::from((edit.core.buffer, head));
        Self::from((edit, line as u32, char_col))
    }
}

#[derive(Clone, Copy)]
struct WordStartCol(u32);

impl From<(&str, usize)> for WordStartCol {
    fn from((line_text, char_col): (&str, usize)) -> Self {
        let chars: Vec<char> = line_text.chars().collect();
        let mut start = char_col.min(chars.len());
        while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') {
            start -= 1;
        }
        Self(start as u32)
    }
}

#[derive(Clone, Copy)]
struct IdentifierSpan(usize, usize);

impl From<(&str, usize)> for IdentifierSpan {
    fn from((line_text, char_col): (&str, usize)) -> Self {
        let chars: Vec<char> = line_text.chars().collect();
        let start = WordStartCol::from((line_text, char_col)).0 as usize;
        let mut end = char_col.min(chars.len());
        while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') {
            end += 1;
        }
        Self(start, end)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::edit::highlight_cache::HighlightCache;
    use crate::host::editor::{EditorBundle, FileView};
    use bevy_time::Time;
    use vmux_ecs::time::TimePlugin;

    #[test]
    fn dirty_views_flush_on_their_own_interval_and_release_the_timer() {
        let mut app = App::new();
        app.init_resource::<Time>()
            .add_message::<vmux_lsp::ChangeDocument>()
            .add_plugins((TimePlugin, LanguagePlugin));
        let mut views = Vec::new();
        for name in ["first", "second"] {
            let path = PathBuf::from(format!("/workspace/{name}.rs"));
            let entity = app
                .world_mut()
                .spawn((
                    FileView { path: path.clone() },
                    EditorBundle::from((
                        crate::edit::Document::from((
                            path.clone(),
                            "Rust".into(),
                            name,
                            crate::edit::EditMode::Normal,
                        )),
                        HighlightCache::from((path.as_path(), true, true)),
                        crate::fold::FoldState::default(),
                    )),
                ))
                .id();
            views.push(entity);
        }
        app.world_mut()
            .entity_mut(views[0])
            .insert(vmux_ecs::Dirty::<LspChangeElapsed>::default());
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_millis(100));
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
            .insert(vmux_ecs::Dirty::<LspChangeElapsed>::default());
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_millis(50));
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
            .advance_by(Duration::from_millis(100));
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
        let slice = |col: usize| -> String {
            let IdentifierSpan(start, end) = IdentifierSpan::from((text, col));
            text.chars().skip(start).take(end - start).collect()
        };

        assert_eq!(slice(8), "some_name");
        assert_eq!(slice(4), "some_name");
        assert_eq!(slice(13), "some_name");
        assert_eq!(slice(14), "");
    }
}
