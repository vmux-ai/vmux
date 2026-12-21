use std::path::PathBuf;
use vmux_ecs::UiEvent;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::event::FilePanelPick;

use super::{
    FilePanel, FilePanelChooseRequest, FilePanelDismissRequest, FilePanelNextRequest,
    FilePanelPreviousRequest, PanelChosenCompletion, PanelChosenReference, PanelDismiss,
    PanelReset, PanelStep,
};
use crate::host::editor::Edit;
use crate::lsp::manager::LspLine;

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
    if !PanelStep::from((&mut *panel, true)).0 {
        return;
    }
    commands.trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &panel.state));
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
    if !PanelStep::from((&mut *panel, false)).0 {
        return;
    }
    commands.trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &panel.state));
}

fn choose_item(
    trigger: On<FilePanelChooseRequest>,
    mut panel_params: ParamSet<(
        crate::lsp::manager::LspManager,
        Query<(&mut FilePanel, Edit)>,
    )>,
    mut goto: MessageWriter<crate::lsp::manager::LspGoto>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let (origin, is_completion) = {
        let panels = panel_params.p1();
        let Ok((panel, _)) = panels.get(entity) else {
            return;
        };
        (
            panel.origin,
            matches!(panel.source, super::FilePanelSource::Completion),
        )
    };
    let stale = origin.is_some_and(|origin| {
        if is_completion {
            !panel_params.p0().origin_document_current(&origin)
        } else {
            !panel_params.p0().origin_current(&origin)
        }
    });
    let mut panels = panel_params.p1();
    let Ok((mut panel, edit)) = panels.get_mut(entity) else {
        return;
    };
    if stale {
        let _ = PanelReset::from(&mut *panel);
        commands.trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &panel.state));
        return;
    }
    let mut chosen = false;
    if let Some(item) = PanelChosenReference::from((&mut *panel, trigger.event().index)).0 {
        chosen = true;
        let path = PathBuf::from(item.path);
        let line_text = LspLine::read(&path, item.line);
        let utf16_col = line_text.utf16_col(item.col);
        goto.write(crate::lsp::manager::LspGoto {
            entity,
            path,
            line: item.line,
            utf16_col,
            origin,
        });
    } else if let Some((item, replace_from_col, line)) =
        PanelChosenCompletion::from((&mut *panel, trigger.event().index)).0
    {
        chosen = true;
        let request = crate::host::editing::document::CompletionInsertRequest {
            entity,
            document: Some(edit.core.revision.identity),
            text: item.insert_text,
            line,
            replace_from_col,
        };
        commands.trigger(request);
    }
    if chosen {
        commands.trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &panel.state));
    }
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
    if !PanelDismiss::from(&mut *panel).0 {
        return;
    }
    commands.trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &panel.state));
}
