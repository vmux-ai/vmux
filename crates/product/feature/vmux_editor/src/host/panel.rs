use crate::host::editor::EditReadOnlyItem;
use vmux_ecs::UiIpcEventPlugin;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::event::{
    CompletionItem, FilePanelContent, FilePanelFocus, FilePanelFocusTarget, FilePanelPick,
    FilePanelState, RefItem,
};

use crate::lsp::manager::LspOrigin;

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
        let line_text = edit
            .core
            .buffer
            .rope
            .line(line)
            .chars()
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

#[derive(bevy_ecs::system::SystemParam)]
struct PanelWriter<'w, 's> {
    commands: Commands<'w, 's>,
}

impl PanelWriter<'_, '_> {
    fn focus(panel: &mut FilePanel, target: FilePanelFocusTarget) {
        panel.state.focus = FilePanelFocus {
            revision: panel.state.focus.revision.wrapping_add(1).max(1),
            target,
        };
    }

    fn show_references(&mut self, entity: Entity, panel: &mut FilePanel, items: Vec<RefItem>) {
        let returning_focus =
            matches!(&panel.source, FilePanelSource::References) && panel.state.content.is_some();
        panel.source = FilePanelSource::References;
        panel.completion = None;
        panel.state.content = (!items.is_empty()).then_some(FilePanelContent::References { items });
        panel.state.selected = 0;
        if panel.state.content.is_some() {
            Self::focus(panel, FilePanelFocusTarget::References);
        } else if returning_focus {
            Self::focus(panel, FilePanelFocusTarget::Editor);
        }
        self.commands
            .trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &panel.state));
    }

    fn show_completion(
        &mut self,
        entity: Entity,
        panel: &mut FilePanel,
        items: Vec<CompletionItem>,
        replace_from_col: u32,
        line: u32,
        edit: &EditReadOnlyItem<'_, '_>,
    ) {
        let returning_focus =
            matches!(&panel.source, FilePanelSource::References) && panel.state.content.is_some();
        panel.source = FilePanelSource::Completion;
        panel.completion = Some(CompletionSource {
            items,
            replace_from_col,
            line,
        });
        panel.state.selected = 0;
        Self::refresh_state(panel, edit);
        if returning_focus {
            Self::focus(panel, FilePanelFocusTarget::Editor);
        }
        self.commands
            .trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &panel.state));
    }

    fn refresh_state(panel: &mut FilePanel, edit: &EditReadOnlyItem<'_, '_>) -> bool {
        let FilePanelSource::Completion = &panel.source else {
            return false;
        };
        let Some(source) = panel.completion.as_ref() else {
            return false;
        };
        let content = source.content(edit);
        let last_index = match content.as_ref() {
            Some(FilePanelContent::References { items }) => items.len().saturating_sub(1) as u32,
            Some(FilePanelContent::Completion { items, .. }) => {
                items.len().saturating_sub(1) as u32
            }
            None => 0,
        };
        let selected = panel.state.selected.min(last_index);
        if panel.state.content == content && panel.state.selected == selected {
            return false;
        }
        panel.state.content = content;
        panel.state.selected = selected;
        true
    }

    fn emit(&mut self, entity: Entity, panel: &FilePanel) {
        self.commands
            .trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &panel.state));
    }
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
