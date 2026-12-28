use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;

use super::TraySet;
use super::model::{
    IconImage, InjectTrayIconClick, InjectTrayMenuClick, TrayBackend, TrayHandleGuard, TrayIcon,
    TrayIconClicked, TrayMenuItemClicked, TrayMenuItemKind, TrayRecordedAction,
    TrayRecordedActions,
};
use crate::platform::tray::TrayUpdated;

pub(crate) struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                icon_clicks
                    .pipe(emit_icon_clicks)
                    .run_if(on_message::<InjectTrayIconClick>),
                menu_clicks
                    .pipe(apply_menu_clicks)
                    .run_if(on_message::<InjectTrayMenuClick>),
            )
                .in_set(TraySet::Dispatch),
        );
    }
}

fn icon_clicks(
    mut injected: MessageReader<InjectTrayIconClick>,
    trays: Query<&TrayIcon>,
) -> Vec<TrayIconClicked> {
    let mut events = Vec::new();
    for click in injected.read() {
        let Some(icon) = trays.iter().find(|icon| icon.id == click.id) else {
            continue;
        };
        if !icon.visible {
            continue;
        }
        events.push(TrayIconClicked {
            id: click.id.clone(),
        });
    }
    events
}

fn emit_icon_clicks(
    In(events): In<Vec<TrayIconClicked>>,
    mut commands: Commands,
    mut clicked: MessageWriter<TrayIconClicked>,
) {
    for event in events {
        clicked.write(event.clone());
        commands.trigger(event);
    }
}

fn menu_clicks(
    _main_thread: NonSendMarker,
    mut injected: MessageReader<InjectTrayMenuClick>,
    backend: Res<TrayBackend>,
    mut trays: Query<(
        &mut TrayIcon,
        Option<&IconImage>,
        Option<&mut TrayHandleGuard>,
    )>,
) -> (Vec<TrayRecordedAction>, Vec<TrayMenuItemClicked>) {
    let mut actions = Vec::new();
    let mut events = Vec::new();
    for click in injected.read() {
        let Some((mut icon, image, guard)) = trays
            .iter_mut()
            .find(|(icon, _, _)| icon.id == click.tray_id)
        else {
            continue;
        };
        let mut stack: Vec<&mut TrayMenuItemKind> = icon.menu.iter_mut().collect();
        let mut matched = false;
        let mut toggled = false;
        while let Some(item) = stack.pop() {
            match item {
                TrayMenuItemKind::Action { id, enabled, .. } => {
                    if *id == click.item_id {
                        matched = *enabled;
                        break;
                    }
                }
                TrayMenuItemKind::Checkbox {
                    id,
                    checked,
                    enabled,
                    ..
                } => {
                    if *id == click.item_id {
                        if *enabled {
                            *checked = !*checked;
                            matched = true;
                            toggled = true;
                        }
                        break;
                    }
                }
                TrayMenuItemKind::Separator => {}
                TrayMenuItemKind::Submenu { items, .. } => {
                    stack.extend(items.iter_mut());
                }
            }
        }
        if toggled {
            match *backend {
                TrayBackend::Headless => actions.push(TrayRecordedAction::Update {
                    id: icon.id.clone(),
                    tooltip: icon.tooltip.clone(),
                    title: icon.title.clone(),
                    icon_name: icon.icon_name.clone(),
                    visible: icon.visible,
                    menu: icon.menu.clone(),
                }),
                TrayBackend::Native => {
                    if let Some(mut guard) = guard
                        && let Some(handle) = guard.handle.as_mut()
                    {
                        let _ = TrayUpdated::from((handle, &*icon, image));
                    }
                }
            }
        }
        if matched {
            events.push(TrayMenuItemClicked {
                tray_id: click.tray_id.clone(),
                item_id: click.item_id.clone(),
            });
        }
    }
    (actions, events)
}

fn apply_menu_clicks(
    In((actions, events)): In<(Vec<TrayRecordedAction>, Vec<TrayMenuItemClicked>)>,
    mut commands: Commands,
    mut recorded: Single<&mut TrayRecordedActions>,
    mut clicked: MessageWriter<TrayMenuItemClicked>,
) {
    recorded.actions.extend(actions);
    for event in events {
        clicked.write(event.clone());
        commands.trigger(event);
    }
}
