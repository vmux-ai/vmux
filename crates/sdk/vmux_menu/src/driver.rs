use std::collections::HashMap;

use bevy_app::{App, Plugin, PostUpdate, Startup};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use muda::ContextMenu as MudaContextMenu;
use muda::{AboutMetadata, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu as MudaSubmenu};
#[cfg(target_os = "macos")]
use objc2_foundation::MainThreadMarker;

use crate::{
    About, ContextMenu, Entry, EventDispatch, EventSender, MenuBar, MenuPlugin, NativeMenuWindow,
    Predefined, Separator, Submenu, Transient,
};

pub struct NativeMenuPlugin;

impl Plugin for NativeMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<NativeMenu>()
            .add_systems(Startup, install_handler)
            .add_systems(PostUpdate, (sync_bar, present_context).chain());
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<MenuPlugin>(),
            "NativeMenuPlugin requires MenuPlugin"
        );
    }
}

#[derive(Default)]
struct NativeMenu {
    root_entity: Option<Entity>,
    context_root: Option<Entity>,
    menu_bar: Option<Menu>,
    submenus: HashMap<Entity, MudaSubmenu>,
    items: HashMap<Entity, MenuItem>,
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    context_menu: Option<Menu>,
    handler_installed: bool,
    sync_generation: u64,
}

impl NativeMenu {
    fn available() -> bool {
        #[cfg(target_os = "macos")]
        {
            MainThreadMarker::new().is_some()
        }
        #[cfg(target_os = "linux")]
        {
            gtk::is_initialized()
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            true
        }
    }

    fn build_predefined(kind: Predefined, about: Option<&About>) -> PredefinedMenuItem {
        match kind {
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
        }
    }

    fn entry_id(entity: Entity, entry: &mut Entry, prefix: &str) -> String {
        if let Some(id) = entry.id.as_deref() {
            return id.to_string();
        }
        let generated = format!("{prefix}_{}", entity.to_bits());
        entry.id = Some(generated.clone());
        generated
    }

    fn build_item(entity: Entity, entry: &mut Entry, prefix: &str) -> MenuItem {
        let id = Self::entry_id(entity, entry, prefix);
        let accel = entry.accelerator.as_deref().and_then(|v| v.parse().ok());
        MenuItem::with_id(id, &entry.label, entry.enabled, accel)
    }
}

struct NativeMenuIo;

impl NativeMenuIo {
    fn ensure_handler(native: &mut NativeMenu, sender: &EventSender) {
        if native.handler_installed || !NativeMenu::available() {
            return;
        }
        let sender = sender.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            EventDispatch(&sender).send(event.id.0);
        }));
        native.handler_installed = true;
    }
}

#[derive(SystemParam)]
struct MenuTree<'w, 's> {
    submenus: Query<'w, 's, (Entity, Ref<'static, Submenu>, Option<&'static Children>)>,
    entries: Query<'w, 's, (Entity, &'static mut Entry)>,
    separators: Query<'w, 's, (), With<Separator>>,
    predefined: Query<'w, 's, (&'static Predefined, Option<&'static About>)>,
    parents: Query<'w, 's, &'static ChildOf>,
    changed_children: ChangedTreeChildren<'w, 's>,
}

impl MenuTree<'_, '_> {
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
                continue;
            }
            if let Ok((_, mut entry)) = self.entries.get_mut(child) {
                let item = NativeMenu::build_item(child, &mut entry, "vmux_menu_item");
                let _ = parent.append(&item);
                native.items.insert(child, item);
                continue;
            }
            if let Ok((kind, about)) = self.predefined.get(child) {
                let item = NativeMenu::build_predefined(*kind, about);
                let _ = parent.append(&item);
                continue;
            }
            if self.separators.contains(child) {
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
                continue;
            }
            if let Ok((_, mut entry)) = self.entries.get_mut(child) {
                let item = NativeMenu::build_item(child, &mut entry, "vmux_menu_item");
                let _ = menu.append(&item);
                native.items.insert(child, item);
                continue;
            }
            if let Ok((kind, about)) = self.predefined.get(child) {
                let item = NativeMenu::build_predefined(*kind, about);
                let _ = menu.append(&item);
                continue;
            }
            if self.separators.contains(child) {
                let _ = menu.append(&PredefinedMenuItem::separator());
            }
        }
        #[cfg(target_os = "macos")]
        {
            let _ = window;
            menu.init_for_nsapp();
        }
        #[cfg(target_os = "windows")]
        if let Some(NativeMenuWindow(hwnd)) = window
            && hwnd != 0
        {
            let _ = unsafe { menu.init_for_hwnd(hwnd) };
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let _ = window;
        native.root_entity = Some(bar_entity);
        native.menu_bar = Some(menu);
    }

    #[allow(clippy::type_complexity)]
    fn sync_bar(
        &mut self,
        native: &mut NativeMenu,
        bar: Option<(
            Entity,
            Option<&Children>,
            Option<Ref<NativeMenuWindow>>,
            Ref<MenuBar>,
        )>,
        removed_children: &mut RemovedComponents<Children>,
    ) {
        let Some((bar_entity, children, window, bar)) = bar else {
            removed_children.read().for_each(drop);
            if native.root_entity.is_some() {
                native.root_entity = None;
                native.menu_bar = None;
                native.submenus.clear();
                native.items.clear();
            }
            return;
        };
        let children_changed = self
            .changed_children
            .iter()
            .any(|entity| self.in_bar(entity, bar_entity));
        let children_removed = removed_children.read().fold(false, |hit, e| {
            hit || e == bar_entity || self.submenus.contains(e)
        });
        let available = NativeMenu::available();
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
                self.rebuild_bar(native, bar_entity, window.map(|t| *t), &root_children);
            } else {
                native.root_entity = Some(bar_entity);
                native.submenus.clear();
                native.items.clear();
                self.mark_headless_tree(&root_children);
            }
            return;
        }
        if !available {
            return;
        }
        for (entity, submenu, _) in &self.submenus {
            if submenu.is_changed()
                && let Some(handle) = native.submenus.get(&entity)
            {
                handle.set_text(&submenu.title);
                handle.set_enabled(submenu.enabled);
            }
        }
        for (entity, entry) in &mut self.entries {
            if entry.is_changed()
                && let Some(handle) = native.items.get(&entity)
            {
                handle.set_text(&entry.label);
                handle.set_enabled(entry.enabled);
            }
        }
    }

    fn mark_headless_tree(&mut self, children: &[Entity]) {
        for &child in children {
            let nested = self
                .submenus
                .get(child)
                .ok()
                .and_then(|(_, _, nested)| nested.map(|list| list.iter().collect::<Vec<_>>()));
            if let Some(nested) = nested {
                self.mark_headless_tree(&nested);
                continue;
            }
            if let Ok((_, mut entry)) = self.entries.get_mut(child) {
                let _ = NativeMenu::entry_id(child, &mut entry, "vmux_menu_item");
            }
        }
    }

    fn populate_context_submenu(
        &mut self,
        parent: &MudaSubmenu,
        children: &[Entity],
        commands: &mut Commands,
    ) {
        for &child in children {
            if let Some((title, enabled, nested)) = self.submenu_snapshot(child) {
                let submenu = MudaSubmenu::new(title, enabled);
                if let Some(nested) = nested {
                    self.populate_context_submenu(&submenu, &nested, commands);
                }
                let _ = parent.append(&submenu);
                continue;
            }
            if let Ok((_, mut entry)) = self.entries.get_mut(child) {
                let id = NativeMenu::entry_id(child, &mut entry, "os_context_menu");
                let item = MenuItem::with_id(id, &entry.label, entry.enabled, None);
                let _ = parent.append(&item);
                commands.entity(child).insert(Transient);
                continue;
            }
            if self.separators.contains(child) {
                let _ = parent.append(&PredefinedMenuItem::separator());
            }
        }
    }

    fn build_context_menu(&mut self, children: &[Entity], commands: &mut Commands) -> Menu {
        let menu = Menu::new();
        for &child in children {
            if let Some((title, enabled, nested)) = self.submenu_snapshot(child) {
                let submenu = MudaSubmenu::new(title, enabled);
                if let Some(nested) = nested {
                    self.populate_context_submenu(&submenu, &nested, commands);
                }
                let _ = menu.append(&submenu);
                continue;
            }
            if let Ok((_, mut entry)) = self.entries.get_mut(child) {
                let id = NativeMenu::entry_id(child, &mut entry, "os_context_menu");
                let item = MenuItem::with_id(id, &entry.label, entry.enabled, None);
                let _ = menu.append(&item);
                commands.entity(child).insert(Transient);
                continue;
            }
            if self.separators.contains(child) {
                let _ = menu.append(&PredefinedMenuItem::separator());
            }
        }
        menu
    }

    fn mark_headless_context(&mut self, children: &[Entity], commands: &mut Commands) {
        for &child in children {
            let nested = self
                .submenus
                .get(child)
                .ok()
                .and_then(|(_, _, nested)| nested.map(|list| list.iter().collect::<Vec<_>>()));
            if let Some(nested) = nested {
                self.mark_headless_context(&nested, commands);
                continue;
            }
            if let Ok((_, mut entry)) = self.entries.get_mut(child) {
                let _ = NativeMenu::entry_id(child, &mut entry, "os_context_menu");
                commands.entity(child).insert(Transient);
            }
        }
    }
}

type ChangedTreeChildren<'w, 's> =
    Query<'w, 's, Entity, (Or<(With<MenuBar>, With<Submenu>)>, Changed<Children>)>;

type MenuBarQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static Children>,
        Option<Ref<'static, NativeMenuWindow>>,
        Ref<'static, MenuBar>,
    ),
>;

fn install_handler(mut native: NonSendMut<NativeMenu>, sender: Res<EventSender>) {
    NativeMenuIo::ensure_handler(&mut native, &sender);
}

fn sync_bar(
    mut native: NonSendMut<NativeMenu>,
    sender: Res<EventSender>,
    bars: MenuBarQuery,
    mut removed_children: RemovedComponents<Children>,
    mut tree: MenuTree,
) {
    NativeMenuIo::ensure_handler(&mut native, &sender);
    tree.sync_bar(&mut native, bars.iter().next(), &mut removed_children);
}

fn present_context(
    mut commands: Commands,
    mut native: NonSendMut<NativeMenu>,
    sender: Res<EventSender>,
    context_menus: Query<(Entity, &ContextMenu, &Children), Added<ContextMenu>>,
    mut tree: MenuTree,
) {
    NativeMenuIo::ensure_handler(&mut native, &sender);
    for (root, context, children) in &context_menus {
        if let Some(previous) = native.context_root.replace(root)
            && previous != root
        {
            commands.entity(previous).try_despawn();
        }
        let root_children = children.iter().collect::<Vec<_>>();
        if !NativeMenu::available() {
            tree.mark_headless_context(&root_children, &mut commands);
            continue;
        }
        let menu = tree.build_context_menu(&root_children, &mut commands);
        #[cfg(target_os = "macos")]
        {
            native.context_menu = Some(menu);
            if context.view != 0
                && let Some(menu) = native.context_menu.as_ref()
            {
                unsafe {
                    menu.show_context_menu_for_nsview(context.view as *mut std::ffi::c_void, None);
                }
            }
        }
        #[cfg(target_os = "windows")]
        {
            native.context_menu = Some(menu);
            if context.view != 0
                && let Some(menu) = native.context_menu.as_ref()
            {
                unsafe {
                    menu.show_context_menu_for_hwnd(context.view as isize, None);
                }
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let _ = (context, menu);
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
        EventDispatch(&sender).send(bar_id);
        EventDispatch(&sender).send(context_id);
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
        EventDispatch(&sender).send(selected_id);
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
