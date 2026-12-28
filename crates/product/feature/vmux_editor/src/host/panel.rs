use crate::host::editor::EditReadOnlyItem;
use vmux_ecs::UiIpcEventPlugin;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::event::{
    CompletionItem, FilePanelContent, FilePanelPick, FilePanelState, RefItem,
};

use crate::lsp::manager::LspOrigin;
use crate::rope::LineSlice;

mod interaction;
mod updates;

pub(super) struct PanelPlugin;

impl Plugin for PanelPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiIpcEventPlugin::<(FilePanelPick,)>::default(),
            updates::UpdatesPlugin,
            interaction::InteractionPlugin,
        ));
    }
}

#[derive(Clone)]
struct CompletionSource {
    items: Vec<CompletionItem>,
    replace_from_col: u32,
    line: u32,
}

impl CompletionSource {
    fn content(&self, edit: &EditReadOnlyItem<'_, '_>) -> Option<FilePanelContent> {
        let head = edit.core.primary().head;
        let (line, caret) = {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((edit.core.buffer, head));
            (line, col)
        };
        if line as u32 != self.line {
            return None;
        }
        let line_text = LineSlice::from((&edit.core.buffer.rope, line))
            .0
            .into_iter()
            .filter(|character| *character != '\n' && *character != '\r')
            .collect::<Vec<_>>();
        let from = self.replace_from_col as usize;
        if from > caret || from > line_text.len() {
            return None;
        }
        let prefix = line_text[from..caret.min(line_text.len())]
            .iter()
            .collect::<String>()
            .to_lowercase();
        let mut items = Vec::new();
        for item in &self.items {
            if item.label.to_lowercase().starts_with(&prefix) {
                items.push(item.clone());
            }
        }
        if items.is_empty() {
            return None;
        }
        Some(FilePanelContent::Completion {
            items,
            replace_from_col: self.replace_from_col,
            line: self.line,
        })
    }
}

#[derive(Default)]
enum FilePanelSource {
    #[default]
    None,
    References,
    Completion,
}

#[derive(Component, Default)]
pub(super) struct FilePanel {
    origin: Option<LspOrigin>,
    source: FilePanelSource,
    completion: Option<CompletionSource>,
    state: FilePanelState,
}

#[derive(EntityEvent)]
pub(super) struct FilePanelNextRequest {
    #[event_target]
    pub(super) entity: Entity,
}

#[derive(EntityEvent)]
pub(super) struct FilePanelPreviousRequest {
    #[event_target]
    pub(super) entity: Entity,
}

#[derive(EntityEvent)]
pub(super) struct FilePanelChooseRequest {
    #[event_target]
    pub(super) entity: Entity,
    pub(super) index: Option<u32>,
}

#[derive(EntityEvent)]
pub(super) struct FilePanelDismissRequest {
    #[event_target]
    pub(super) entity: Entity,
}

#[derive(EntityEvent)]
pub(super) struct CompletionResult {
    #[event_target]
    entity: Entity,
    items: Vec<CompletionItem>,
    replace_from_col: u32,
    line: u32,
    origin: Option<LspOrigin>,
}

impl CompletionResult {
    pub(super) fn from_knowledge(
        entity: Entity,
        entries: Vec<(String, String)>,
        replace_from_col: u32,
        line: u32,
    ) -> Self {
        let mut items = Vec::new();
        for (title, relative) in entries {
            items.push(CompletionItem {
                label: title.clone(),
                insert_text: format!("{title}]]"),
                detail: relative,
                kind: "knowledge".to_string(),
            });
        }
        Self::new(entity, items, replace_from_col, line)
    }

    pub(super) fn new(
        entity: Entity,
        items: Vec<CompletionItem>,
        replace_from_col: u32,
        line: u32,
    ) -> Self {
        Self {
            entity,
            items,
            replace_from_col,
            line,
            origin: None,
        }
    }

    pub(super) fn with_origin(mut self, origin: LspOrigin) -> Self {
        self.origin = Some(origin);
        self
    }
}

#[derive(EntityEvent)]
pub(super) struct ReferencesResult {
    #[event_target]
    entity: Entity,
    items: Vec<RefItem>,
    origin: Option<LspOrigin>,
}

impl ReferencesResult {
    pub(super) fn new(entity: Entity, items: Vec<RefItem>) -> Self {
        Self {
            entity,
            items,
            origin: None,
        }
    }

    pub(super) fn with_origin(mut self, origin: LspOrigin) -> Self {
        self.origin = Some(origin);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::EditMode;
    use crate::host::edit::highlight_cache::HighlightCache;
    use std::path::PathBuf;

    struct CompletionFixture {
        app: App,
        entity: Entity,
        inserted: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl CompletionFixture {
        fn new(text: &str, caret: usize) -> Self {
            let path = PathBuf::from("completion.rs");
            let mut core =
                crate::edit::Document::new(path.clone(), "Rust".into(), text, EditMode::Insert);
            core.carets = crate::host::edit::document::Carets::at(caret);
            let inserted = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let capture = inserted.clone();
            let mut app = App::new();
            app.add_plugins((updates::UpdatesPlugin, interaction::InteractionPlugin))
                .add_message::<crate::lsp::manager::LspGoto>()
                .add_observer(
                    move |trigger: On<crate::host::editing::document::CompletionInsertRequest>| {
                        capture.lock().unwrap().push(trigger.text.clone());
                    },
                );
            let entity = app
                .world_mut()
                .spawn((
                    crate::host::editor::EditorBundle::new(
                        core,
                        HighlightCache::new(&path),
                        crate::fold::FoldState::default(),
                    ),
                    FilePanel::default(),
                ))
                .id();
            Self {
                app,
                entity,
                inserted,
            }
        }

        fn show(&mut self) {
            self.app.world_mut().trigger(CompletionResult::new(
                self.entity,
                vec![
                    CompletionItem {
                        label: "print".into(),
                        insert_text: "print".into(),
                        detail: String::new(),
                        kind: String::new(),
                    },
                    CompletionItem {
                        label: "println".into(),
                        insert_text: "println".into(),
                        detail: String::new(),
                        kind: String::new(),
                    },
                    CompletionItem {
                        label: "panic".into(),
                        insert_text: "panic".into(),
                        detail: String::new(),
                        kind: String::new(),
                    },
                ],
                0,
                0,
            ));
        }

        fn panel(&self) -> &FilePanel {
            self.app.world().get::<FilePanel>(self.entity).unwrap()
        }
    }

    #[test]
    fn completion_projection_follows_the_host_buffer_and_caret() {
        let mut fixture = CompletionFixture::new("pri", 3);
        fixture.show();

        let Some(FilePanelContent::Completion { items, .. }) = &fixture.panel().state.content
        else {
            panic!("completion panel is closed");
        };
        assert_eq!(
            items
                .iter()
                .map(|item| item.label.as_str())
                .collect::<Vec<_>>(),
            ["print", "println"]
        );

        crate::host::editor::Edit::get_mut(fixture.app.world_mut(), fixture.entity)
            .unwrap()
            .core
            .set_caret(1);
        fixture.app.update();
        let Some(FilePanelContent::Completion { items, .. }) = &fixture.panel().state.content
        else {
            panic!("completion panel is closed");
        };
        assert_eq!(items.len(), 3);
    }

    #[test]
    fn panel_selection_wraps_and_choice_closes_the_panel() {
        let mut fixture = CompletionFixture::new("p", 1);
        fixture.show();

        fixture.app.world_mut().trigger(FilePanelPreviousRequest {
            entity: fixture.entity,
        });
        assert_eq!(fixture.panel().state.selected, 2);
        fixture.app.world_mut().trigger(FilePanelChooseRequest {
            entity: fixture.entity,
            index: None,
        });
        fixture.app.world_mut().flush();
        assert_eq!(fixture.inserted.lock().unwrap().as_slice(), &["panic"]);
        assert!(fixture.panel().state.content.is_none());
    }
}
