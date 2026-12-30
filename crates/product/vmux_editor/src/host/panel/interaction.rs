use std::path::PathBuf;
use vmux_ecs::UiEvent;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::event::{FilePanelContent, FilePanelFocus, FilePanelFocusTarget, FilePanelPick};

use super::{
    FilePanel, FilePanelChooseRequest, FilePanelDismissRequest, FilePanelNextRequest,
    FilePanelPreviousRequest, FilePanelSource,
};
use crate::host::editing::document::CompletionInsertRequest;
use crate::host::editor::{Edit, FileView};
use crate::lsp::manager::{DocumentOriginCurrent, LspGoto, LspLine, OriginCurrent};
use vmux_lsp::Lookup;

pub(super) struct InteractionPlugin;

impl Plugin for InteractionPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(select_next_item)
            .add_observer(select_previous_item)
            .add_observer(choose_item)
            .add_observer(dismiss)
            .add_observer(receive_pick);
    }
}

fn receive_pick(trigger: On<UiEvent<FilePanelPick>>, mut commands: Commands) {
    commands.trigger(FilePanelChooseRequest {
        entity: trigger.event().page,
        index: Some(trigger.event().payload.index),
    });
}

fn select_next_item(
    trigger: On<FilePanelNextRequest>,
    mut panels: Query<&mut FilePanel>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(mut panel) = panels.get_mut(entity) else {
        return;
    };
    let len = match panel.state.content.as_ref() {
        Some(FilePanelContent::References { items }) => items.len(),
        Some(FilePanelContent::Completion { items, .. }) => items.len(),
        None => 0,
    };
    if len == 0 {
        return;
    }
    let selected = ((panel.state.selected as usize + 1) % len) as u32;
    if selected == panel.state.selected {
        return;
    }
    panel.state.selected = selected;
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(
        entity,
        &panel.state,
    ));
}

fn select_previous_item(
    trigger: On<FilePanelPreviousRequest>,
    mut panels: Query<&mut FilePanel>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(mut panel) = panels.get_mut(entity) else {
        return;
    };
    let len = match panel.state.content.as_ref() {
        Some(FilePanelContent::References { items }) => items.len(),
        Some(FilePanelContent::Completion { items, .. }) => items.len(),
        None => 0,
    };
    if len == 0 {
        return;
    }
    let selected = ((panel.state.selected as usize + len - 1) % len) as u32;
    if selected == panel.state.selected {
        return;
    }
    panel.state.selected = selected;
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(
        entity,
        &panel.state,
    ));
}

fn choose_item(
    trigger: On<FilePanelChooseRequest>,
    mut panels: Query<(&mut FilePanel, Option<&FileView>, Edit)>,
    lookup: Lookup,
    mut goto: MessageWriter<LspGoto>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((mut panel, view, edit)) = panels.get_mut(entity) else {
        return;
    };
    let origin = panel.origin;
    let is_completion = matches!(panel.source, FilePanelSource::Completion);
    let stale = origin.is_some_and(|origin| {
        origin.owner != entity
            || view.is_none_or(|view| {
                if is_completion {
                    !DocumentOriginCurrent::from((&origin, view.path.as_path(), &lookup)).0
                } else {
                    !OriginCurrent::from((
                        &origin,
                        view.path.as_path(),
                        edit.core.revision.content,
                        &lookup,
                    ))
                    .0
                }
            })
    });
    if stale {
        panel.origin = None;
        panel.source = FilePanelSource::None;
        panel.completion = None;
        panel.state.content = None;
        panel.state.selected = 0;
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(
            entity,
            &panel.state,
        ));
        return;
    }
    let selected = trigger.event().index.unwrap_or(panel.state.selected) as usize;
    let choice = match panel.state.content.as_ref() {
        Some(FilePanelContent::References { items }) => items.get(selected).cloned().map(Ok),
        Some(FilePanelContent::Completion {
            items,
            replace_from_col,
            line,
        }) => items
            .get(selected)
            .cloned()
            .map(|item| Err((item, *replace_from_col, *line))),
        None => None,
    };
    let Some(choice) = choice else {
        return;
    };
    let focused_references = matches!(panel.source, FilePanelSource::References);
    panel.origin = None;
    panel.source = FilePanelSource::None;
    panel.completion = None;
    panel.state.content = None;
    panel.state.selected = 0;
    if focused_references {
        panel.state.focus = FilePanelFocus {
            revision: panel.state.focus.revision.wrapping_add(1).max(1),
            target: FilePanelFocusTarget::Editor,
        };
    }
    match choice {
        Ok(item) => {
            let path = PathBuf::from(item.path);
            let utf16_col = LspLine::from((path.as_path(), item.line))
                .as_ref()
                .chars()
                .take(item.col as usize)
                .map(|character| character.len_utf16() as u32)
                .sum();
            goto.write(LspGoto {
                entity,
                path,
                line: item.line,
                utf16_col,
                origin,
            });
        }
        Err((item, replace_from_col, line)) => {
            commands.trigger(CompletionInsertRequest {
                entity,
                document: Some(edit.core.revision.identity),
                text: item.insert_text,
                line,
                replace_from_col,
            });
        }
    }
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(
        entity,
        &panel.state,
    ));
}

fn dismiss(
    trigger: On<FilePanelDismissRequest>,
    mut panels: Query<&mut FilePanel>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(mut panel) = panels.get_mut(entity) else {
        return;
    };
    panel.origin = None;
    if panel.state.content.is_none() && matches!(&panel.source, FilePanelSource::None) {
        return;
    }
    let focused_references = matches!(panel.source, FilePanelSource::References);
    panel.source = FilePanelSource::None;
    panel.completion = None;
    panel.state.content = None;
    panel.state.selected = 0;
    if focused_references {
        panel.state.focus = FilePanelFocus {
            revision: panel.state.focus.revision.wrapping_add(1).max(1),
            target: FilePanelFocusTarget::Editor,
        };
    }
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(
        entity,
        &panel.state,
    ));
}
