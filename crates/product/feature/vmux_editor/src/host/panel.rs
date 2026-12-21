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

struct PanelFocus;

impl From<(&mut FilePanel, FilePanelFocusTarget)> for PanelFocus {
    fn from((panel, target): (&mut FilePanel, FilePanelFocusTarget)) -> Self {
        panel.state.focus = FilePanelFocus {
            revision: panel.state.focus.revision.wrapping_add(1).max(1),
            target,
        };
        Self
    }
}

struct PanelShowReferences;

impl From<(&mut FilePanel, Vec<RefItem>)> for PanelShowReferences {
    fn from((panel, items): (&mut FilePanel, Vec<RefItem>)) -> Self {
        let returning_focus =
            matches!(&panel.source, FilePanelSource::References) && panel.state.content.is_some();
        panel.source = FilePanelSource::References;
        panel.completion = None;
        panel.state.content = (!items.is_empty()).then_some(FilePanelContent::References { items });
        panel.state.selected = 0;
        if panel.state.content.is_some() {
            let _ = PanelFocus::from((panel, FilePanelFocusTarget::References));
        } else if returning_focus {
            let _ = PanelFocus::from((panel, FilePanelFocusTarget::Editor));
        }
        Self
    }
}

struct PanelShowCompletion;

impl
    From<(
        &mut FilePanel,
        Vec<CompletionItem>,
        u32,
        u32,
        &EditReadOnlyItem<'_, '_>,
    )> for PanelShowCompletion
{
    fn from(
        (panel, items, replace_from_col, line, edit): (
            &mut FilePanel,
            Vec<CompletionItem>,
            u32,
            u32,
            &EditReadOnlyItem<'_, '_>,
        ),
    ) -> Self {
        let returning_focus =
            matches!(&panel.source, FilePanelSource::References) && panel.state.content.is_some();
        panel.source = FilePanelSource::Completion;
        panel.completion = Some(CompletionSource {
            items,
            replace_from_col,
            line,
        });
        panel.state.selected = 0;
        let _ = PanelRefresh::from((&mut *panel, edit));
        if returning_focus {
            let _ = PanelFocus::from((panel, FilePanelFocusTarget::Editor));
        }
        Self
    }
}

struct PanelRefresh(bool);

impl From<(&mut FilePanel, &EditReadOnlyItem<'_, '_>)> for PanelRefresh {
    fn from((panel, edit): (&mut FilePanel, &EditReadOnlyItem<'_, '_>)) -> Self {
        let FilePanelSource::Completion = &panel.source else {
            return Self(false);
        };
        let Some(source) = panel.completion.as_ref() else {
            return Self(false);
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
            return Self(false);
        }
        panel.state.content = content;
        panel.state.selected = selected;
        Self(true)
    }
}

struct PanelDismiss(bool);

impl From<&mut FilePanel> for PanelDismiss {
    fn from(panel: &mut FilePanel) -> Self {
        panel.origin = None;
        if panel.state.content.is_none() && matches!(&panel.source, FilePanelSource::None) {
            return Self(false);
        }
        let focused_references = matches!(panel.source, FilePanelSource::References);
        panel.source = FilePanelSource::None;
        panel.completion = None;
        panel.state.content = None;
        panel.state.selected = 0;
        if focused_references {
            let _ = PanelFocus::from((panel, FilePanelFocusTarget::Editor));
        }
        Self(true)
    }
}

struct PanelReset(bool);

impl From<&mut FilePanel> for PanelReset {
    fn from(panel: &mut FilePanel) -> Self {
        panel.origin = None;
        if panel.state.content.is_none() && matches!(&panel.source, FilePanelSource::None) {
            return Self(false);
        }
        panel.source = FilePanelSource::None;
        panel.completion = None;
        panel.state.content = None;
        panel.state.selected = 0;
        Self(true)
    }
}

struct PanelStep(bool);

impl From<(&mut FilePanel, bool)> for PanelStep {
    fn from((panel, forward): (&mut FilePanel, bool)) -> Self {
        let Some(content) = panel.state.content.as_ref() else {
            return Self(false);
        };
        let len = match content {
            FilePanelContent::References { items } => items.len(),
            FilePanelContent::Completion { items, .. } => items.len(),
        };
        if len == 0 {
            return Self(false);
        }
        let offset = if forward { 1 } else { len - 1 };
        let selected = ((panel.state.selected as usize + offset) % len) as u32;
        if selected == panel.state.selected {
            return Self(false);
        }
        panel.state.selected = selected;
        Self(true)
    }
}

struct PanelChosenReference(Option<RefItem>);

impl From<(&mut FilePanel, Option<u32>)> for PanelChosenReference {
    fn from((panel, index): (&mut FilePanel, Option<u32>)) -> Self {
        let Some(FilePanelContent::References { items }) = panel.state.content.as_ref() else {
            return Self(None);
        };
        let selected = index.unwrap_or(panel.state.selected) as usize;
        let Some(item) = items.get(selected).cloned() else {
            return Self(None);
        };
        let _ = PanelDismiss::from(panel);
        Self(Some(item))
    }
}

struct PanelChosenCompletion(Option<(CompletionItem, u32, u32)>);

impl From<(&mut FilePanel, Option<u32>)> for PanelChosenCompletion {
    fn from((panel, index): (&mut FilePanel, Option<u32>)) -> Self {
        let Some(FilePanelContent::Completion {
            items,
            replace_from_col,
            line,
        }) = panel.state.content.as_ref()
        else {
            return Self(None);
        };
        let selected = index.unwrap_or(panel.state.selected) as usize;
        let Some(item) = items.get(selected).cloned() else {
            return Self(None);
        };
        let (replace_from_col, line) = (*replace_from_col, *line);
        let _ = PanelDismiss::from(panel);
        Self(Some((item, replace_from_col, line)))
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
            core.carets = crate::host::edit::document::Carets::at(caret);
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
            let _ = PanelShowCompletion::from((
                &mut *panel,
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
            ));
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
            PanelRefresh::from((&mut *panel, &edit)).0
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

        crate::host::editor::Edit::get_mut(&mut fixture.world, fixture.entity)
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

        assert!(PanelStep::from((&mut *fixture.panel_mut(), false)).0);
        assert_eq!(fixture.panel().state.selected, 2);
        assert!(matches!(
            PanelChosenCompletion::from((&mut *fixture.panel_mut(), None)).0,
            Some((item, _, _)) if item.label == "panic"
        ));
        assert!(fixture.panel().state.content.is_none());
    }
}
