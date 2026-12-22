use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::TraySet;
use crate::model::{
    InjectTrayIconClick, InjectTrayMenuClick, TrayBackend, TrayHandleGuard, TrayIcon,
    TrayIconClicked, TrayMenuItemClicked, TrayMenuItemKind, TrayRecordedAction,
    TrayRecordedActions,
};
use crate::platform::{Host, TrayPlatform};

pub(crate) struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (icon_clicks, menu_clicks).in_set(TraySet::Dispatch));
    }
}

fn icon_clicks(
    mut commands: Commands,
    mut injected: MessageReader<InjectTrayIconClick>,
    trays: Query<&TrayIcon>,
    mut clicked: MessageWriter<TrayIconClicked>,
) {
    for click in injected.read() {
        let Some(icon) = trays.iter().find(|icon| icon.id == click.id) else {
            continue;
        };
        if !icon.visible {
            continue;
        }
        let event = TrayIconClicked {
            id: click.id.clone(),
        };
        clicked.write(event.clone());
        commands.trigger(event);
    }
}

fn menu_clicks(
    mut commands: Commands,
    mut injected: MessageReader<InjectTrayMenuClick>,
    backend: Res<TrayBackend>,
    mut recorded: ResMut<TrayRecordedActions>,
    mut trays: Query<(&mut TrayIcon, Option<&mut TrayHandleGuard>)>,
    mut clicked: MessageWriter<TrayMenuItemClicked>,
) {
    for click in injected.read() {
        let Some((mut icon, guard)) = trays.iter_mut().find(|(icon, _)| icon.id == click.tray_id)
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
                TrayBackend::Headless => recorded.actions.push(TrayRecordedAction::Update {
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
                        Host::update_tray(handle, &icon);
                    }
                }
            }
        }
        if matched {
            let event = TrayMenuItemClicked {
                tray_id: click.tray_id.clone(),
                item_id: click.item_id.clone(),
            };
            clicked.write(event.clone());
            commands.trigger(event);
        }
    }
}
