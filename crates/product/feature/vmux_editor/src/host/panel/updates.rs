use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::{CompletionResult, FilePanel, FilePanelSource, PanelWriter, ReferencesResult};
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
    mut writer: PanelWriter,
) {
    let event = trigger.event();
    let entity = trigger.event_target();
    let Ok((edit, mut panel)) = panels.get_mut(entity) else {
        return;
    };
    panel.origin = event.origin;
    writer.show_completion(
        entity,
        &mut panel,
        event.items.clone(),
        event.replace_from_col,
        event.line,
        &edit,
    );
}

fn receive_references(
    trigger: On<ReferencesResult>,
    mut panels: Query<&mut FilePanel>,
    mut writer: PanelWriter,
) {
    let entity = trigger.event_target();
    let Ok(mut panel) = panels.get_mut(entity) else {
        return;
    };
    panel.origin = trigger.event().origin;
    writer.show_references(entity, &mut panel, trigger.event().items.clone());
}

type PanelChanges = Or<(
    Changed<crate::edit::buffer::TextBuffer>,
    Changed<crate::edit::document::Carets>,
    Changed<Editor>,
)>;

fn refresh_changed(
    mut panels: Query<(Entity, EditReadOnly, &mut FilePanel), PanelChanges>,
    mut writer: PanelWriter,
) {
    for (entity, edit, mut panel) in &mut panels {
        if !PanelWriter::refresh_state(&mut panel, &edit) {
            continue;
        }
        writer.emit(entity, &panel);
    }
}

fn clear_navigated(
    mut panels: Query<(Entity, &mut FilePanel), Changed<FileView>>,
    mut writer: PanelWriter,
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
        writer.emit(entity, &panel);
    }
}
