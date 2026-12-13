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
        let (line, caret) =
            crate::host::edit::buffer::TextBufferOps(edit.core.buffer).char_to_coords(head);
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

struct FilePanelMut<'a>(&'a mut FilePanel);

impl FilePanelMut<'_> {
    fn show_references(&mut self, items: Vec<RefItem>) {
        let returning_focus =
            matches!(&self.0.source, FilePanelSource::References) && self.0.state.content.is_some();
        self.0.source = FilePanelSource::References;
        self.0.completion = None;
        self.0.state.content =
            (!items.is_empty()).then_some(FilePanelContent::References { items });
        self.0.state.selected = 0;
        if self.0.state.content.is_some() {
            self.focus(FilePanelFocusTarget::References);
        } else if returning_focus {
            self.focus(FilePanelFocusTarget::Editor);
        }
    }

    fn show_completion(
        &mut self,
        items: Vec<CompletionItem>,
        replace_from_col: u32,
        line: u32,
        edit: &EditReadOnlyItem<'_, '_>,
    ) {
        let returning_focus =
            matches!(&self.0.source, FilePanelSource::References) && self.0.state.content.is_some();
        self.0.source = FilePanelSource::Completion;
        self.0.completion = Some(CompletionSource {
            items,
            replace_from_col,
            line,
        });
        self.0.state.selected = 0;
        self.refresh(edit);
        if returning_focus {
            self.focus(FilePanelFocusTarget::Editor);
        }
    }

    fn refresh(&mut self, edit: &EditReadOnlyItem<'_, '_>) -> bool {
        let FilePanelSource::Completion = &self.0.source else {
            return false;
        };
        let Some(source) = self.0.completion.as_ref() else {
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
        let selected = self.0.state.selected.min(last_index);
        if self.0.state.content == content && self.0.state.selected == selected {
            return false;
        }
        self.0.state.content = content;
        self.0.state.selected = selected;
        true
    }

    fn dismiss(&mut self) -> bool {
        self.0.origin = None;
        if self.0.state.content.is_none() && matches!(&self.0.source, FilePanelSource::None) {
            return false;
        }
        let focused_references = matches!(self.0.source, FilePanelSource::References);
        self.0.source = FilePanelSource::None;
        self.0.completion = None;
        self.0.state.content = None;
        self.0.state.selected = 0;
        if focused_references {
            self.focus(FilePanelFocusTarget::Editor);
        }
        true
    }

    fn reset(&mut self) -> bool {
        self.0.origin = None;
        if self.0.state.content.is_none() && matches!(&self.0.source, FilePanelSource::None) {
            return false;
        }
        self.0.source = FilePanelSource::None;
        self.0.completion = None;
        self.0.state.content = None;
        self.0.state.selected = 0;
        true
    }

    fn focus(&mut self, target: FilePanelFocusTarget) {
        self.0.state.focus = FilePanelFocus {
            revision: self.0.state.focus.revision.wrapping_add(1).max(1),
            target,
        };
    }
}

struct FilePanelPicker<'a>(&'a mut FilePanel);

impl FilePanelPicker<'_> {
    fn select_next(&mut self) -> bool {
        let Some(content) = self.0.state.content.as_ref() else {
            return false;
        };
        let len = match content {
            FilePanelContent::References { items } => items.len(),
            FilePanelContent::Completion { items, .. } => items.len(),
        };
        if len == 0 {
            return false;
        }
        let selected = ((self.0.state.selected as usize + 1) % len) as u32;
        if selected == self.0.state.selected {
            return false;
        }
        self.0.state.selected = selected;
        true
    }

    fn select_previous(&mut self) -> bool {
        let Some(content) = self.0.state.content.as_ref() else {
            return false;
        };
        let len = match content {
            FilePanelContent::References { items } => items.len(),
            FilePanelContent::Completion { items, .. } => items.len(),
        };
        if len == 0 {
            return false;
        }
        let selected = ((self.0.state.selected as usize + len - 1) % len) as u32;
        if selected == self.0.state.selected {
            return false;
        }
        self.0.state.selected = selected;
        true
    }

    fn choose_reference(&mut self, index: Option<u32>) -> Option<RefItem> {
        let FilePanelContent::References { items } = self.0.state.content.as_ref()? else {
            return None;
        };
        let selected = index.unwrap_or(self.0.state.selected) as usize;
        let item = items.get(selected)?.clone();
        FilePanelMut(self.0).dismiss();
        Some(item)
    }

    fn choose_completion(&mut self, index: Option<u32>) -> Option<(CompletionItem, u32, u32)> {
        let FilePanelContent::Completion {
            items,
            replace_from_col,
            line,
        } = self.0.state.content.as_ref()?
        else {
            return None;
        };
        let selected = index.unwrap_or(self.0.state.selected) as usize;
        let item = items.get(selected)?.clone();
        let (replace_from_col, line) = (*replace_from_col, *line);
        FilePanelMut(self.0).dismiss();
        Some((item, replace_from_col, line))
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
    use crate::host::editor::EditReadOnly;
    use std::path::PathBuf;

    struct CompletionFixture {
        world: World,
        entity: Entity,
    }

    impl CompletionFixture {
        fn new(text: &str, caret: usize) -> Self {
            let path = PathBuf::from("completion.rs");
            let mut core =
                crate::edit::Document::new(path.clone(), "Rust".into(), text, EditMode::Insert);
            crate::host::edit::document::CaretsMut(&mut core.carets).place(caret);
            let mut world = World::new();
            let entity = world
                .spawn((
                    crate::host::editor::EditorBundle::new(
                        core,
                        HighlightCache::new(&path),
                        crate::fold::FoldState::default(),
                    ),
                    FilePanel::default(),
                ))
                .id();
            Self { world, entity }
        }

        fn show(&mut self) {
            let (edit, mut panel) = self
                .world
                .entity_mut(self.entity)
                .into_components_mut::<(EditReadOnly, &mut FilePanel)>()
                .unwrap();
            FilePanelMut(&mut panel).show_completion(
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
                &edit,
            );
        }

        fn panel(&self) -> &FilePanel {
            self.world.get::<FilePanel>(self.entity).unwrap()
        }

        fn panel_mut(&mut self) -> Mut<'_, FilePanel> {
            self.world.get_mut::<FilePanel>(self.entity).unwrap()
        }

        fn refresh(&mut self) -> bool {
            let (edit, mut panel) = self
                .world
                .entity_mut(self.entity)
                .into_components_mut::<(EditReadOnly, &mut FilePanel)>()
                .unwrap();
            FilePanelMut(&mut panel).refresh(&edit)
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

        crate::host::editor::EditorOps::get_mut(&mut fixture.world, fixture.entity)
            .unwrap()
            .core
            .set_caret(1);
        assert!(fixture.refresh());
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

        assert!(FilePanelPicker(&mut fixture.panel_mut()).select_previous());
        assert_eq!(fixture.panel().state.selected, 2);
        assert!(matches!(
            FilePanelPicker(&mut fixture.panel_mut()).choose_completion(None),
            Some((item, _, _)) if item.label == "panic"
        ));
        assert!(fixture.panel().state.content.is_none());
    }
}
