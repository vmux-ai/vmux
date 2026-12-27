use bevy_app::{App, Plugin, PostUpdate, Startup};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

use crate::platform::MenuPlatformPlugin;
use crate::{ContextMenu, Entry, MenuBar, MenuPlugin, NativeMenuWindow, Submenu, Transient};

pub struct NativeMenuPlugin;

impl Plugin for NativeMenuPlugin {
    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query::<&NativeMenu>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Native menu state"), NativeMenu::default()));
        }
        app.add_plugins(MenuPlatformPlugin)
            .configure_sets(Startup, NativeMenuSet::Probe)
            .configure_sets(
                PostUpdate,
                (
                    NativeMenuSet::Probe,
                    NativeMenuSet::Sync,
                    NativeMenuSet::Present,
                )
                    .chain(),
            )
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

#[derive(Component, Default)]
pub(crate) struct NativeMenu {
    root_entity: Option<Entity>,
    context_root: Option<Entity>,
    built_native: bool,
    sync_generation: u64,
    pub(crate) available: bool,
    pub(crate) pending_bar: Option<Entity>,
    pub(crate) pending_bar_window: Option<NativeMenuWindow>,
    pub(crate) pending_clear_bar: bool,
    pub(crate) pending_context: Option<(Entity, usize)>,
}

#[derive(SystemParam)]
struct BarMenuTree<'w, 's> {
    submenus: Query<'w, 's, Option<&'static Children>, With<Submenu>>,
    entries: Query<'w, 's, &'static mut Entry>,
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

    fn assign_ids(&mut self, children: &[Entity]) {
        for &child in children {
            let nested = self
                .submenus
                .get(child)
                .ok()
                .and_then(|list| list.map(|children| children.iter().collect::<Vec<_>>()));
            if let Some(nested) = nested {
                self.assign_ids(&nested);
                continue;
            }
            if let Ok(mut entry) = self.entries.get_mut(child) {
                let _ = entry
                    .id
                    .get_or_insert_with(|| format!("vmux_menu_item_{}", child.to_bits()));
            }
        }
    }
}

fn sync_bar(
    mut native: Single<&mut NativeMenu>,
    bars: Query<(
        Entity,
        Option<&Children>,
        Option<Ref<NativeMenuWindow>>,
        Ref<MenuBar>,
    )>,
    mut removed_children: RemovedComponents<Children>,
    mut tree: BarMenuTree,
) {
    let Some((bar_entity, children, window, bar)) = bars.iter().next() else {
        removed_children.read().for_each(drop);
        if native.root_entity.is_some() {
            native.root_entity = None;
            native.built_native = false;
            native.pending_bar = None;
            native.pending_bar_window = None;
            native.pending_clear_bar = true;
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
        || (available && !native.built_native)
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
        tree.assign_ids(&root_children);
        native.root_entity = Some(bar_entity);
        native.built_native = available;
        if available {
            native.pending_clear_bar = false;
            native.pending_bar = Some(bar_entity);
            native.pending_bar_window = window.map(|t| *t);
        }
    }
}

fn present_context(
    mut commands: Commands,
    mut native: Single<&mut NativeMenu>,
    context_menus: Query<(Entity, &ContextMenu, &Children), Added<ContextMenu>>,
    submenus: Query<Option<&Children>, With<Submenu>>,
    mut entries: Query<&mut Entry>,
) {
    for (root, context, children) in &context_menus {
        if let Some(previous) = native.context_root.replace(root)
            && previous != root
        {
            commands.entity(previous).try_despawn();
        }
        let mut stack: Vec<Entity> = children.iter().collect();
        while let Some(child) = stack.pop() {
            if let Ok(nested) = submenus.get(child) {
                if let Some(list) = nested {
                    stack.extend(list.iter());
                }
                continue;
            }
            if let Ok(mut entry) = entries.get_mut(child) {
                let _ = entry
                    .id
                    .get_or_insert_with(|| format!("os_context_menu_{}", child.to_bits()));
                commands.entity(child).insert(Transient);
            }
        }
        if native.available {
            native.pending_context = Some((root, context.view));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EventSender;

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
        let before = {
            let world = app.world_mut();
            world
                .query::<&NativeMenu>()
                .single(world)
                .unwrap()
                .sync_generation
        };
        app.world_mut().entity_mut(solo_child).despawn();
        app.update();
        let after = {
            let world = app.world_mut();
            world
                .query::<&NativeMenu>()
                .single(world)
                .unwrap()
                .sync_generation
        };
        assert!(
            after > before,
            "despawning last child of a MenuBar (1 -> 0) must trigger bar resync"
        );
    }
}
