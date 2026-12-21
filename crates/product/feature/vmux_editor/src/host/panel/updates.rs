use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::{
    CompletionResult, FilePanel, PanelRefresh, PanelReset, PanelShowCompletion,
    PanelShowReferences, ReferencesResult,
};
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
    let Ok((edit, mut panel)) = panels.get_mut(trigger.event_target()) else {
        return;
    };
    let _ = PanelShowCompletion::from((
        &mut *panel,
        event.items.clone(),
        event.replace_from_col,
        event.line,
        &edit,
    ));
    panel.origin = event.origin;
    commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
        trigger.event_target(),
        &panel.state,
    ));
}

fn receive_references(
    trigger: On<ReferencesResult>,
    mut panels: Query<&mut FilePanel>,
    mut commands: Commands,
) {
    let Ok(mut panel) = panels.get_mut(trigger.event_target()) else {
        return;
    };
    let _ = PanelShowReferences::from((&mut *panel, trigger.event().items.clone()));
    panel.origin = trigger.event().origin;
    commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
        trigger.event_target(),
        &panel.state,
    ));
}

type PanelChanges = Or<(
    Changed<crate::edit::buffer::TextBuffer>,
    Changed<crate::edit::document::Carets>,
    Changed<Editor>,
)>;

fn refresh_changed(
    mut panels: Query<(Entity, EditReadOnly, &mut FilePanel), PanelChanges>,
    mut commands: Commands,
) {
    for (entity, edit, mut panel) in &mut panels {
        if !PanelRefresh::from((&mut *panel, &edit)).0 {
            continue;
        }
        commands.trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &panel.state));
    }
}

fn clear_navigated(
    mut panels: Query<(Entity, &mut FilePanel), Changed<FileView>>,
    mut commands: Commands,
) {
    for (entity, mut panel) in &mut panels {
        if !PanelReset::from(&mut *panel).0 {
            continue;
        }
        commands.trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &panel.state));
    }
}
