use std::collections::HashMap;

use bevy_app::{App, Plugin, PostUpdate, Startup};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use muda::{AboutMetadata, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu as MudaSubmenu};

use crate::platform::MenuPlatformPlugin;
use crate::{
    About, ContextMenu, Entry, EventSender, MenuBar, MenuPlugin, NativeMenuWindow, Predefined,
    Separator, Submenu, Transient,
};

pub struct NativeMenuPlugin;

impl Plugin for NativeMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<NativeMenu>()
            .add_plugins(MenuPlatformPlugin)
            .configure_sets(Startup, (NativeMenuSet::Probe, NativeMenuSet::Sync).chain())
            .configure_sets(
                PostUpdate,
                (
                    NativeMenuSet::Probe,
                    NativeMenuSet::Sync,
                    NativeMenuSet::Present,
                )
                    .chain(),
            )
            .add_systems(Startup, install_handler.in_set(NativeMenuSet::Sync))
            .add_systems(
                PostUpdate,
                (sync_bar, present_context)
                    .chain()
                    .in_set(NativeMenuSet::Sync),
            );
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<MenuPlugin>(),
            "NativeMenuPlugin requires MenuPlugin"
        );
    }
}

#[vmux_macro::system_set]
pub(crate) enum NativeMenuSet {
    Probe,
    Sync,
    Present,
}

#[derive(Default)]
pub(crate) struct NativeMenu {
    root_entity: Option<Entity>,
    context_root: Option<Entity>,
    pub(crate) menu_bar: Option<Menu>,
    submenus: HashMap<Entity, MudaSubmenu>,
    items: HashMap<Entity, MenuItem>,
    pub(crate) context_menu: Option<Menu>,
    handler_installed: bool,
    sync_generation: u64,
    pub(crate) available: bool,
    pub(crate) pending_bar_init: Option<Option<NativeMenuWindow>>,
    pub(crate) pending_context_show: Option<usize>,
}

#[derive(Clone, Copy)]
struct InstalledMenuHandler;

impl From<(&mut NativeMenu, &EventSender)> for InstalledMenuHandler {
    fn from((native, sender): (&mut NativeMenu, &EventSender)) -> Self {
        if !native.handler_installed && native.available {
            let sender = sender.clone();
            MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
                sender.send(event.id.0);
            }));
            native.handler_installed = true;
        }
        Self
    }
}

struct BuiltMenuItem(MenuItem);

impl From<(Entity, &mut Entry, &str)> for BuiltMenuItem {
    fn from((entity, entry, prefix): (Entity, &mut Entry, &str)) -> Self {
        let id = entry
            .id
            .get_or_insert_with(|| format!("{prefix}_{}", entity.to_bits()))
            .clone();
        let accel = entry.accelerator.as_deref().and_then(|v| v.parse().ok());
        Self(MenuItem::with_id(id, &entry.label, entry.enabled, accel))
    }
}

struct BuiltPredefinedMenuItem(PredefinedMenuItem);

impl From<(Predefined, Option<&About>)> for BuiltPredefinedMenuItem {
    fn from((kind, about): (Predefined, Option<&About>)) -> Self {
        let item = match kind {
            Predefined::About => PredefinedMenuItem::about(
                None,
                about.map(|metadata| AboutMetadata {
                    name: metadata.name.clone(),
                    version: metadata.version.clone(),
                    short_version: metadata.short_version.clone(),
                    copyright: metadata.copyright.clone(),
                    license: metadata.license.clone(),
                    website: metadata.website.clone(),
                    comments: metadata.comments.clone(),
                    credits: metadata.credits.clone(),
                    ..Default::default()
                }),
            ),
            Predefined::Undo => PredefinedMenuItem::undo(None),
            Predefined::Redo => PredefinedMenuItem::redo(None),
            Predefined::Cut => PredefinedMenuItem::cut(None),
            Predefined::Copy => PredefinedMenuItem::copy(None),
            Predefined::Paste => PredefinedMenuItem::paste(None),
            Predefined::SelectAll => PredefinedMenuItem::select_all(None),
            Predefined::Minimize => PredefinedMenuItem::minimize(None),
            Predefined::Maximize => PredefinedMenuItem::maximize(None),
            Predefined::Fullscreen => PredefinedMenuItem::fullscreen(None),
            Predefined::Hide => PredefinedMenuItem::hide(None),
            Predefined::HideOthers => PredefinedMenuItem::hide_others(None),
            Predefined::ShowAll => PredefinedMenuItem::show_all(None),
            Predefined::CloseWindow => PredefinedMenuItem::close_window(None),
            Predefined::Quit => PredefinedMenuItem::quit(None),
            Predefined::Services => PredefinedMenuItem::services(None),
            Predefined::BringAllToFront => PredefinedMenuItem::bring_all_to_front(None),
        };
        Self(item)
    }
}

#[derive(SystemParam)]
struct BarMenuTree<'w, 's> {
    submenus: Query<'w, 's, (Entity, Ref<'static, Submenu>, Option<&'static Children>)>,
    entries: Query<'w, 's, (Entity, &'static mut Entry)>,
    separators: Query<'w, 's, (), With<Separator>>,
    predefined: Query<'w, 's, (&'static Predefined, Option<&'static About>)>,
    parents: Query<'w, 's, &'static ChildOf>,
    changed_children:
        Query<'w, 's, Entity, (Or<(With<MenuBar>, With<Submenu>)>, Changed<Children>)>,
}

impl BarMenuTree<'_, '_> {
    fn in_bar(&self, mut entity: Entity, root: Entity) -> bool {
        loop {
            if entity == root {
                return true;
            }
            let Ok(parent) = self.parents.get(entity) else {
                return false;
            };
            entity = parent.parent();
        }
    }

    fn submenu_snapshot(&self, entity: Entity) -> Option<(String, bool, Option<Vec<Entity>>)> {
        self.submenus.get(entity).ok().map(|(_, submenu, nested)| {
            (
                submenu.title.clone(),
                submenu.enabled,
                nested.map(|list| list.iter().collect::<Vec<_>>()),
            )
        })
    }

    fn populate_submenu(
        &mut self,
        native: &mut NativeMenu,
        parent: &MudaSubmenu,
        children: &[Entity],
    ) {
        for &child in children {
            if let Some((title, enabled, nested)) = self.submenu_snapshot(child) {
                let submenu = MudaSubmenu::new(title, enabled);
                if let Some(nested) = nested {
                    self.populate_submenu(native, &submenu, &nested);
                }
                let _ = parent.append(&submenu);
                native.submenus.insert(child, submenu);
            } else if let Ok((_, mut entry)) = self.entries.get_mut(child) {
                let item = BuiltMenuItem::from((child, &mut *entry, "vmux_menu_item")).0;
                let _ = parent.append(&item);
                native.items.insert(child, item);
            } else if let Ok((kind, about)) = self.predefined.get(child) {
                let _ = parent.append(&BuiltPredefinedMenuItem::from((*kind, about)).0);
            } else if self.separators.contains(child) {
                let _ = parent.append(&PredefinedMenuItem::separator());
            }
        }
    }

    fn rebuild_bar(
        &mut self,
        native: &mut NativeMenu,
        bar_entity: Entity,
        window: Option<NativeMenuWindow>,
        children: &[Entity],
    ) {
        native.root_entity = None;
        native.menu_bar = None;
        native.submenus.clear();
        native.items.clear();
        let menu = Menu::new();
        for &child in children {
            if let Some((title, enabled, nested)) = self.submenu_snapshot(child) {
                let submenu = MudaSubmenu::new(title, enabled);
                if let Some(nested) = nested {
                    self.populate_submenu(native, &submenu, &nested);
                }
                let _ = menu.append(&submenu);
                native.submenus.insert(child, submenu);
            } else if let Ok((_, mut entry)) = self.entries.get_mut(child) {
                let item = BuiltMenuItem::from((child, &mut *entry, "vmux_menu_item")).0;
                let _ = menu.append(&item);
                native.items.insert(child, item);
            } else if let Ok((kind, about)) = self.predefined.get(child) {
                let _ = menu.append(&BuiltPredefinedMenuItem::from((*kind, about)).0);
            } else if self.separators.contains(child) {
                let _ = menu.append(&PredefinedMenuItem::separator());
            }
        }
        native.root_entity = Some(bar_entity);
        native.menu_bar = Some(menu);
        native.pending_bar_init = Some(window);
    }

    fn mark_headless(&mut self, children: &[Entity]) {
        for &child in children {
            let nested = self
                .submenus
                .get(child)
                .ok()
                .and_then(|(_, _, nested)| nested.map(|list| list.iter().collect::<Vec<_>>()));
            if let Some(nested) = nested {
                self.mark_headless(&nested);
                continue;
            }
            if let Ok((_, mut entry)) = self.entries.get_mut(child) {
                let _ = entry
                    .id
                    .get_or_insert_with(|| format!("vmux_menu_item_{}", child.to_bits()));
            }
        }
    }
}

#[derive(SystemParam)]
struct ContextMenuTree<'w, 's> {
    submenus: Query<'w, 's, (Entity, &'static Submenu, Option<&'static Children>)>,
    entries: Query<'w, 's, (Entity, &'static mut Entry)>,
    separators: Query<'w, 's, (), With<Separator>>,
}

impl ContextMenuTree<'_, '_> {
    fn submenu_snapshot(&self, entity: Entity) -> Option<(String, bool, Option<Vec<Entity>>)> {
        self.submenus.get(entity).ok().map(|(_, submenu, nested)| {
            (
                submenu.title.clone(),
                submenu.enabled,
                nested.map(|list| list.iter().collect::<Vec<_>>()),
            )
        })
    }

    fn populate_submenu(
        &mut self,
        parent: &MudaSubmenu,
        children: &[Entity],
        commands: &mut Commands,
    ) {
        for &child in children {
            if let Some((title, enabled, nested)) = self.submenu_snapshot(child) {
                let submenu = MudaSubmenu::new(title, enabled);
                if let Some(nested) = nested {
                    self.populate_submenu(&submenu, &nested, commands);
                }
                let _ = parent.append(&submenu);
            } else if let Ok((_, mut entry)) = self.entries.get_mut(child) {
                let id = entry
                    .id
                    .get_or_insert_with(|| format!("os_context_menu_{}", child.to_bits()))
                    .clone();
                let item = MenuItem::with_id(id, &entry.label, entry.enabled, None);
                let _ = parent.append(&item);
                commands.entity(child).insert(Transient);
            } else if self.separators.contains(child) {
                let _ = parent.append(&PredefinedMenuItem::separator());
            }
        }
    }

    fn build(&mut self, children: &[Entity], commands: &mut Commands) -> Menu {
        let menu = Menu::new();
        for &child in children {
            if let Some((title, enabled, nested)) = self.submenu_snapshot(child) {
                let submenu = MudaSubmenu::new(title, enabled);
                if let Some(nested) = nested {
                    self.populate_submenu(&submenu, &nested, commands);
                }
                let _ = menu.append(&submenu);
            } else if let Ok((_, mut entry)) = self.entries.get_mut(child) {
                let id = entry
                    .id
                    .get_or_insert_with(|| format!("os_context_menu_{}", child.to_bits()))
                    .clone();
                let item = MenuItem::with_id(id, &entry.label, entry.enabled, None);
                let _ = menu.append(&item);
                commands.entity(child).insert(Transient);
            } else if self.separators.contains(child) {
                let _ = menu.append(&PredefinedMenuItem::separator());
            }
        }
        menu
    }

    fn mark_headless(&mut self, children: &[Entity], commands: &mut Commands) {
        for &child in children {
            let nested = self
                .submenus
                .get(child)
                .ok()
                .and_then(|(_, _, nested)| nested.map(|list| list.iter().collect::<Vec<_>>()));
            if let Some(nested) = nested {
                self.mark_headless(&nested, commands);
                continue;
            }
            if let Ok((_, mut entry)) = self.entries.get_mut(child) {
                let _ = entry
                    .id
                    .get_or_insert_with(|| format!("os_context_menu_{}", child.to_bits()));
                commands.entity(child).insert(Transient);
            }
        }
    }
}

fn install_handler(mut native: NonSendMut<NativeMenu>, sender: Res<EventSender>) {
    let _ = InstalledMenuHandler::from((&mut *native, &*sender));
}

fn sync_bar(
    mut native: NonSendMut<NativeMenu>,
    sender: Res<EventSender>,
    bars: Query<(
        Entity,
        Option<&Children>,
        Option<Ref<NativeMenuWindow>>,
        Ref<MenuBar>,
    )>,
    mut removed_children: RemovedComponents<Children>,
    mut tree: BarMenuTree,
) {
    let native = &mut *native;
    let _ = InstalledMenuHandler::from((&mut *native, &*sender));
    let Some((bar_entity, children, window, bar)) = bars.iter().next() else {
        removed_children.read().for_each(drop);
        if native.root_entity.is_some() {
            native.root_entity = None;
            native.menu_bar = None;
            native.submenus.clear();
            native.items.clear();
        }
        return;
    };
    let children_changed = tree
        .changed_children
        .iter()
        .any(|entity| tree.in_bar(entity, bar_entity));
    let children_removed = removed_children.read().fold(false, |hit, e| {
        hit || e == bar_entity || tree.submenus.contains(e)
    });
    let available = native.available;
    if native.root_entity != Some(bar_entity)
        || (available && native.menu_bar.is_none())
        || bar.is_added()
        || window
            .as_ref()
            .is_some_and(|t| t.is_added() || t.is_changed())
        || children_changed
        || children_removed
    {
        let root_children = children
            .map(|l| l.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        native.sync_generation = native.sync_generation.wrapping_add(1);
        if available {
            tree.rebuild_bar(native, bar_entity, window.map(|t| *t), &root_children);
        } else {
            native.root_entity = Some(bar_entity);
            native.submenus.clear();
            native.items.clear();
            tree.mark_headless(&root_children);
        }
        return;
    }
    if !available {
        return;
    }
    for (entity, submenu, _) in &tree.submenus {
        if submenu.is_changed()
            && let Some(handle) = native.submenus.get(&entity)
        {
            handle.set_text(&submenu.title);
            handle.set_enabled(submenu.enabled);
        }
    }
    for (entity, entry) in &mut tree.entries {
        if entry.is_changed()
            && let Some(handle) = native.items.get(&entity)
        {
            handle.set_text(&entry.label);
            handle.set_enabled(entry.enabled);
        }
    }
}

fn present_context(
    mut commands: Commands,
    mut native: NonSendMut<NativeMenu>,
    sender: Res<EventSender>,
    context_menus: Query<(Entity, &ContextMenu, &Children), Added<ContextMenu>>,
    mut tree: ContextMenuTree,
) {
    let native = &mut *native;
    let _ = InstalledMenuHandler::from((&mut *native, &*sender));
    for (root, context, children) in &context_menus {
        if let Some(previous) = native.context_root.replace(root)
            && previous != root
        {
            commands.entity(previous).try_despawn();
        }
        let root_children = children.iter().collect::<Vec<_>>();
        if !native.available {
            tree.mark_headless(&root_children, &mut commands);
            continue;
        }
        let menu = tree.build(&root_children, &mut commands);
        native.context_menu = Some(menu);
        native.pending_context_show = Some(context.view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_menu_plugin_assigns_ids_and_marks_context_entries_transient() {
        let mut app = App::new();
        app.add_plugins((MenuPlugin, NativeMenuPlugin));

        let bar = app.world_mut().spawn(MenuBar).id();
        let sub = app
            .world_mut()
            .spawn((Submenu::new("File"), ChildOf(bar)))
            .id();
        let entry = app
            .world_mut()
            .spawn((Entry::new("Save", true), ChildOf(sub)))
            .id();
        let context = app
            .world_mut()
            .spawn(ContextMenu::new(std::ptr::null_mut()))
            .id();
        let context_entry = app
            .world_mut()
            .spawn((Entry::new("Inspect", true), ChildOf(context)))
            .id();

        app.update();

        let bar_id = app
            .world()
            .get::<Entry>(entry)
            .and_then(|entry| entry.id.clone())
            .expect("menu bar entry receives a presented ID");
        let context_id = app
            .world()
            .get::<Entry>(context_entry)
            .and_then(|entry| entry.id.clone())
            .expect("context entry receives a presented ID");
        assert!(app.world().get::<Transient>(context_entry).is_some());

        let sender = app.world().resource::<EventSender>().clone();
        sender.send(bar_id);
        sender.send(context_id);
        app.update();

        assert!(app.world().get_entity(entry).is_ok());
        assert!(app.world().get_entity(context_entry).is_err());
        assert!(app.world().get_entity(context).is_err());
    }

    #[test]
    fn context_menu_selection_and_replacement_reclaim_entire_menu_tree() {
        let mut app = App::new();
        app.add_plugins((MenuPlugin, NativeMenuPlugin));

        let first_root = app
            .world_mut()
            .spawn(ContextMenu::new(std::ptr::null_mut()))
            .id();
        let first_selected = app
            .world_mut()
            .spawn((Entry::new("Copy", true), ChildOf(first_root)))
            .id();
        let first_sibling = app
            .world_mut()
            .spawn((Entry::new("Paste", true), ChildOf(first_root)))
            .id();
        let first_sub = app
            .world_mut()
            .spawn((Submenu::new("More"), ChildOf(first_root)))
            .id();
        let first_nested = app
            .world_mut()
            .spawn((Entry::new("Nested", true), ChildOf(first_sub)))
            .id();
        app.update();

        let selected_id = app
            .world()
            .get::<Entry>(first_selected)
            .and_then(|entry| entry.id.clone())
            .unwrap();
        let sender = app.world().resource::<EventSender>().clone();
        sender.send(selected_id);
        app.update();

        assert!(app.world().get_entity(first_root).is_err());
        assert!(app.world().get_entity(first_selected).is_err());
        assert!(app.world().get_entity(first_sibling).is_err());
        assert!(app.world().get_entity(first_sub).is_err());
        assert!(app.world().get_entity(first_nested).is_err());

        let dismissed_root = app
            .world_mut()
            .spawn(ContextMenu::new(std::ptr::null_mut()))
            .id();
        let dismissed_child = app
            .world_mut()
            .spawn((Entry::new("Dismissed", true), ChildOf(dismissed_root)))
            .id();
        app.update();
        assert!(app.world().get_entity(dismissed_root).is_ok());

        let replacement_root = app
            .world_mut()
            .spawn(ContextMenu::new(std::ptr::null_mut()))
            .id();
        let replacement_child = app
            .world_mut()
            .spawn((Entry::new("Fresh", true), ChildOf(replacement_root)))
            .id();
        app.update();

        assert!(app.world().get_entity(dismissed_root).is_err());
        assert!(app.world().get_entity(dismissed_child).is_err());
        assert!(app.world().get_entity(replacement_root).is_ok());
        assert!(app.world().get_entity(replacement_child).is_ok());
    }

    #[test]
    fn removing_last_child_from_submenu_or_bar_triggers_menu_resync() {
        let mut app = App::new();
        app.add_plugins((MenuPlugin, NativeMenuPlugin));

        let bar = app.world_mut().spawn(MenuBar).id();
        let submenu = app
            .world_mut()
            .spawn((Submenu::new("File"), ChildOf(bar)))
            .id();
        let sole_nested = app
            .world_mut()
            .spawn((Entry::new("Only", true), ChildOf(submenu)))
            .id();
        let sentinel = app
            .world_mut()
            .spawn((Entry::new("Sentinel", true), ChildOf(bar)))
            .id();
        app.update();
        assert!(app.world().get::<Entry>(sentinel).unwrap().id.is_some());

        app.world_mut().get_mut::<Entry>(sentinel).unwrap().id = None;
        app.world_mut().entity_mut(sole_nested).despawn();
        app.update();
        assert!(
            app.world().get::<Entry>(sentinel).unwrap().id.is_some(),
            "despawning last child of a Submenu (1 -> 0) must trigger bar resync"
        );

        let solo_bar = app.world_mut().spawn(MenuBar).id();
        let solo_child = app
            .world_mut()
            .spawn((Submenu::new("Solo"), ChildOf(solo_bar)))
            .id();
        app.world_mut().entity_mut(bar).despawn();
        app.update();
        let before = app.world().non_send::<NativeMenu>().sync_generation;
        app.world_mut().entity_mut(solo_child).despawn();
        app.update();
        let after = app.world().non_send::<NativeMenu>().sync_generation;
        assert!(
            after > before,
            "despawning last child of a MenuBar (1 -> 0) must trigger bar resync"
        );
    }
}
