use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use vmux_ecs::Disabled;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum MenuPhase {
    Navigation,
    Selection,
}

pub struct MenuStatePlugin;

impl Plugin for MenuStatePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<MenuSetOpenRequest>()
            .add_message::<MenuOpenSubmenuRequest>()
            .add_message::<MenuCloseSubmenuRequest>()
            .add_message::<MenuToggleCheckRequest>()
            .add_message::<MenuSelectRadioRequest>()
            .configure_sets(Update, MenuStateSet::Apply)
            .configure_sets(
                Update,
                (MenuPhase::Navigation, MenuPhase::Selection)
                    .chain()
                    .in_set(MenuStateSet::Apply),
            )
            .add_systems(
                Update,
                (set_open, open_submenu, close_submenu)
                    .chain()
                    .in_set(MenuPhase::Navigation),
            )
            .add_systems(
                Update,
                (toggle_check, select_radio)
                    .chain()
                    .in_set(MenuPhase::Selection),
            );
    }
}

#[vmux_ecs::system_set]
pub enum MenuStateSet {
    Apply,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct MenuTreeEntry {
    pub id: String,
    pub open: bool,
    pub submenu_path: Vec<String>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct MenuCheckItem {
    pub menu_id: String,
    pub item_id: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuItemChecked;

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct MenuRadioOption {
    pub menu_id: String,
    pub group_id: String,
    pub value: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct MenuSetOpenRequest {
    pub menu_id: String,
    pub open: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct MenuOpenSubmenuRequest {
    pub menu_id: String,
    pub submenu_id: String,
    pub depth: usize,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct MenuCloseSubmenuRequest {
    pub menu_id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct MenuToggleCheckRequest {
    pub menu_id: String,
    pub item_id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct MenuSelectRadioRequest {
    pub menu_id: String,
    pub group_id: String,
    pub value: String,
}

fn set_open(
    mut requests: MessageReader<MenuSetOpenRequest>,
    mut menus: Query<(&mut MenuTreeEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        for (mut menu, disabled) in &mut menus {
            if menu.id != request.menu_id {
                continue;
            }
            menu.open = !disabled && request.open;
            if !menu.open {
                menu.submenu_path.clear();
            }
        }
    }
}

fn open_submenu(
    mut requests: MessageReader<MenuOpenSubmenuRequest>,
    mut menus: Query<(&mut MenuTreeEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        for (mut menu, disabled) in &mut menus {
            if disabled || menu.id != request.menu_id {
                continue;
            }
            menu.open = true;
            menu.submenu_path.truncate(request.depth);
            menu.submenu_path.push(request.submenu_id.clone());
        }
    }
}

fn close_submenu(
    mut requests: MessageReader<MenuCloseSubmenuRequest>,
    mut menus: Query<&mut MenuTreeEntry>,
) {
    for request in requests.read() {
        for mut menu in &mut menus {
            if menu.id == request.menu_id {
                menu.submenu_path.pop();
            }
        }
    }
}

fn toggle_check(
    mut requests: MessageReader<MenuToggleCheckRequest>,
    items: Query<(Entity, &MenuCheckItem, Has<MenuItemChecked>, Has<Disabled>)>,
    mut commands: Commands,
) {
    let mut states = std::collections::HashMap::<Entity, bool>::new();
    for request in requests.read() {
        for (entity, item, checked, disabled) in &items {
            if !disabled && item.menu_id == request.menu_id && item.item_id == request.item_id {
                let next = !states.get(&entity).copied().unwrap_or(checked);
                states.insert(entity, next);
            }
        }
    }
    for (entity, next) in states {
        if next {
            commands.entity(entity).try_insert(MenuItemChecked);
        } else {
            commands.entity(entity).try_remove::<MenuItemChecked>();
        }
    }
}

fn select_radio(
    mut requests: MessageReader<MenuSelectRadioRequest>,
    items: Query<(
        Entity,
        &MenuRadioOption,
        Has<MenuItemChecked>,
        Has<Disabled>,
    )>,
    mut commands: Commands,
) {
    let mut winners = std::collections::HashMap::<(String, String), Entity>::new();
    for request in requests.read() {
        if let Some((winner, _, _, _)) = items.iter().find(|(_, opt, _, disabled)| {
            !disabled
                && opt.menu_id == request.menu_id
                && opt.group_id == request.group_id
                && opt.value == request.value
        }) {
            winners.insert((request.menu_id.clone(), request.group_id.clone()), winner);
        }
    }
    for ((menu_id, group_id), winner) in winners {
        for (entity, opt, checked, _) in &items {
            if opt.menu_id != menu_id || opt.group_id != group_id {
                continue;
            }
            if entity == winner {
                if !checked {
                    commands.entity(entity).try_insert(MenuItemChecked);
                }
            } else if checked {
                commands.entity(entity).try_remove::<MenuItemChecked>();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_state_tracks_nested_submenus_checkboxes_and_radio_groups() {
        let mut app = App::new();
        app.add_plugins(MenuStatePlugin);

        let menu = app
            .world_mut()
            .spawn(MenuTreeEntry {
                id: "view".into(),
                open: true,
                submenu_path: Vec::new(),
            })
            .id();
        let wrap = app
            .world_mut()
            .spawn(MenuCheckItem {
                menu_id: "view".into(),
                item_id: "wrap".into(),
            })
            .id();
        let light = app
            .world_mut()
            .spawn(MenuRadioOption {
                menu_id: "view".into(),
                group_id: "theme".into(),
                value: "light".into(),
            })
            .id();
        let dark = app
            .world_mut()
            .spawn(MenuRadioOption {
                menu_id: "view".into(),
                group_id: "theme".into(),
                value: "dark".into(),
            })
            .id();

        app.world_mut().write_message(MenuOpenSubmenuRequest {
            menu_id: "view".into(),
            submenu_id: "appearance".into(),
            depth: 0,
        });
        app.world_mut().write_message(MenuToggleCheckRequest {
            menu_id: "view".into(),
            item_id: "wrap".into(),
        });
        app.world_mut().write_message(MenuSelectRadioRequest {
            menu_id: "view".into(),
            group_id: "theme".into(),
            value: "dark".into(),
        });
        app.update();

        assert_eq!(
            app.world().get::<MenuTreeEntry>(menu).unwrap().submenu_path,
            vec!["appearance".to_string()]
        );
        assert!(app.world().get::<MenuItemChecked>(wrap).is_some());
        assert!(app.world().get::<MenuItemChecked>(light).is_none());
        assert!(app.world().get::<MenuItemChecked>(dark).is_some());
    }
}
