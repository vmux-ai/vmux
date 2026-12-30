use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::event::{FilePanelContent, FilePanelFocus, FilePanelFocusTarget};

use super::{
    CompletionProjected, CompletionResult, CompletionSource, FilePanel, FilePanelSource,
    ReferencesResult,
};
use crate::edit::buffer::TextBuffer;
use crate::edit::document::Carets;
use crate::host::editor::{EditReadOnly, Editor, FileView};

pub(super) struct UpdatesPlugin;

impl Plugin for UpdatesPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(receive_completion)
            .add_observer(receive_references)
            .add_systems(PostUpdate, (clear_navigated, refresh_changed));
    }
}

fn receive_completion(
    trigger: On<CompletionResult>,
    mut panels: Query<(EditReadOnly, &mut FilePanel)>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let entity = trigger.event_target();
    let Ok((edit, mut panel)) = panels.get_mut(entity) else {
        return;
    };
    let returning_focus =
        matches!(&panel.source, FilePanelSource::References) && panel.state.content.is_some();
    let source = CompletionSource {
        items: event.items.clone(),
        replace_from_col: event.replace_from_col,
        line: event.line,
    };
    let mut content = None;
    let _ = CompletionProjected::from((&source, &edit, &mut content));
    panel.origin = event.origin;
    panel.source = FilePanelSource::Completion;
    panel.completion = Some(source);
    panel.state.content = content;
    panel.state.selected = 0;
    if returning_focus {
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

fn receive_references(
    trigger: On<ReferencesResult>,
    mut panels: Query<&mut FilePanel>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(mut panel) = panels.get_mut(entity) else {
        return;
    };
    let returning_focus =
        matches!(&panel.source, FilePanelSource::References) && panel.state.content.is_some();
    let items = trigger.event().items.clone();
    panel.origin = trigger.event().origin;
    panel.source = FilePanelSource::References;
    panel.completion = None;
    panel.state.content = (!items.is_empty()).then_some(FilePanelContent::References { items });
    panel.state.selected = 0;
    if panel.state.content.is_some() {
        panel.state.focus = FilePanelFocus {
            revision: panel.state.focus.revision.wrapping_add(1).max(1),
            target: FilePanelFocusTarget::References,
        };
    } else if returning_focus {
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

fn refresh_changed(
    mut panels: Populated<
        (Entity, EditReadOnly, &mut FilePanel),
        Or<(Changed<TextBuffer>, Changed<Carets>, Changed<Editor>)>,
    >,
    mut commands: Commands,
) {
    for (entity, edit, mut panel) in &mut panels {
        let FilePanelSource::Completion = &panel.source else {
            continue;
        };
        let Some(source) = panel.completion.as_ref() else {
            continue;
        };
        let mut content = None;
        let _ = CompletionProjected::from((source, &edit, &mut content));
        let last_index = match content.as_ref() {
            Some(FilePanelContent::References { items }) => items.len().saturating_sub(1) as u32,
            Some(FilePanelContent::Completion { items, .. }) => {
                items.len().saturating_sub(1) as u32
            }
            None => 0,
        };
        let selected = panel.state.selected.min(last_index);
        if panel.state.content == content && panel.state.selected == selected {
            continue;
        }
        panel.state.content = content;
        panel.state.selected = selected;
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(
            entity,
            &panel.state,
        ));
    }
}

fn clear_navigated(
    mut panels: Populated<(Entity, &mut FilePanel), Changed<FileView>>,
    mut commands: Commands,
) {
    for (entity, mut panel) in &mut panels {
        panel.origin = None;
        if panel.state.content.is_none() && matches!(&panel.source, FilePanelSource::None) {
            continue;
        }
        panel.source = FilePanelSource::None;
        panel.completion = None;
        panel.state.content = None;
        panel.state.selected = 0;
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(
            entity,
            &panel.state,
        ));
    }
}
