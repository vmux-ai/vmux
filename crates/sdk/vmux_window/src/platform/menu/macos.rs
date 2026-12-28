use std::cell::RefCell;
use std::collections::HashMap;

use bevy_app::{App, Plugin, PostUpdate, Startup};
use bevy_ecs::prelude::*;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, msg_send};
use objc2_app_kit::{NSApplication, NSEvent, NSMenu, NSMenuItem, NSView};
use objc2_foundation::{MainThreadMarker, NSString};

use about::{MenuTargetIvars, VmuxMenuActionTarget};
use items::{MacosEntryItem, MacosPredefinedItem};

use crate::menu::native::{NativeMenu, NativeMenuSet};
use crate::menu::{About, Entry, EventSender, Predefined, Separator, Submenu};

mod about;
mod items;

pub(crate) struct MacosMenuPlatformPlugin;

impl Plugin for MacosMenuPlatformPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<MacosMenuHost>()
            .add_systems(Startup, probe_availability.in_set(NativeMenuSet::Probe))
            .add_systems(
                PostUpdate,
                (
                    probe_availability.in_set(NativeMenuSet::Probe),
                    (sync_bar_changes, rebuild_bar, present_context)
                        .chain()
                        .in_set(NativeMenuSet::Present),
                ),
            );
    }
}

#[derive(Default)]
struct MacosMenuHost {
    target: Option<Retained<VmuxMenuActionTarget>>,
    main_menu: Option<Retained<NSMenu>>,
    context_menu: Option<Retained<NSMenu>>,
    submenus: HashMap<Entity, Retained<NSMenuItem>>,
    items: HashMap<Entity, Retained<NSMenuItem>>,
}

fn probe_availability(mut native: Single<&mut NativeMenu>) {
    native.available = MainThreadMarker::new().is_some();
}

fn sync_bar_changes(
    native: Single<&NativeMenu>,
    host: NonSend<MacosMenuHost>,
    submenus: Query<(Entity, Ref<Submenu>)>,
    entries: Query<(Entity, Ref<Entry>)>,
) {
    if native.pending_clear_bar || native.pending_bar.is_some() || MainThreadMarker::new().is_none()
    {
        return;
    }
    for (entity, submenu) in &submenus {
        if submenu.is_changed()
            && let Some(item) = host.submenus.get(&entity)
        {
            let ns_title = NSString::from_str(&submenu.title);
            item.setTitle(&ns_title);
            item.setEnabled(submenu.enabled);
            if let Some(child_menu) = item.submenu() {
                child_menu.setTitle(&ns_title);
            }
        }
    }
    for (entity, entry) in &entries {
        if entry.is_changed()
            && let Some(item) = host.items.get(&entity)
        {
            item.setTitle(&NSString::from_str(&entry.label));
            item.setEnabled(entry.enabled);
        }
    }
}

fn rebuild_bar(
    mut native: Single<&mut NativeMenu>,
    mut host: NonSendMut<MacosMenuHost>,
    sender: Res<EventSender>,
    children_q: Query<&Children>,
    submenus: Query<&Submenu>,
    entries: Query<&Entry>,
    predefined: Query<(&Predefined, Option<&About>)>,
    separators: Query<(), With<Separator>>,
) {
    let Some(mtm) = MainThreadMarker::new() else {
        native.pending_clear_bar = false;
        native.pending_bar = None;
        native.pending_bar_window = None;
        return;
    };
    if native.pending_clear_bar {
        native.pending_clear_bar = false;
        host.main_menu = None;
        host.submenus.clear();
        host.items.clear();
        NSApplication::sharedApplication(mtm).setMainMenu(None);
    }
    let Some(bar_entity) = native.pending_bar.take() else {
        return;
    };
    let _ = native.pending_bar_window.take();
    let target = host.target.get_or_insert_with(|| {
        let allocated = mtm
            .alloc::<VmuxMenuActionTarget>()
            .set_ivars(MenuTargetIvars {
                sender: sender.clone(),
                about: RefCell::new(None),
            });
        unsafe { msg_send![super(allocated), init] }
    });
    *target.ivars().about.borrow_mut() = None;
    let empty = NSString::from_str("");
    let root_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &empty);
    root_menu.setAutoenablesItems(false);
    let mut built_submenus = HashMap::new();
    let mut built_items = HashMap::new();
    let mut stack = vec![(root_menu.clone(), bar_entity)];
    while let Some((menu, parent_entity)) = stack.pop() {
        let Ok(children) = children_q.get(parent_entity) else {
            continue;
        };
        for child in children.iter() {
            if let Ok(submenu) = submenus.get(child) {
                let ns_title = NSString::from_str(&submenu.title);
                let parent_item = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &ns_title,
                        None,
                        &empty,
                    )
                };
                parent_item.setEnabled(submenu.enabled);
                let child_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns_title);
                child_menu.setAutoenablesItems(false);
                parent_item.setSubmenu(Some(&child_menu));
                menu.addItem(&parent_item);
                built_submenus.insert(child, parent_item);
                stack.push((child_menu, child));
            } else if let Ok(entry) = entries.get(child) {
                let item = MacosEntryItem::from((mtm, entry, target.as_ref(), true)).0;
                menu.addItem(&item);
                built_items.insert(child, item);
            } else if let Ok((kind, about)) = predefined.get(child) {
                let item = MacosPredefinedItem::from((mtm, *kind, about, target.as_ref())).0;
                menu.addItem(&item);
            } else if separators.contains(child) {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
            }
        }
    }
    NSApplication::sharedApplication(mtm).setMainMenu(Some(&root_menu));
    host.main_menu = Some(root_menu);
    host.submenus = built_submenus;
    host.items = built_items;
}

fn present_context(
    mut native: Single<&mut NativeMenu>,
    mut host: NonSendMut<MacosMenuHost>,
    sender: Res<EventSender>,
    children_q: Query<&Children>,
    submenus: Query<&Submenu>,
    entries: Query<&Entry>,
    separators: Query<(), With<Separator>>,
) {
    let Some((root, view_addr)) = native.pending_context.take() else {
        return;
    };
    if view_addr == 0 {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let target = host.target.get_or_insert_with(|| {
        let allocated = mtm
            .alloc::<VmuxMenuActionTarget>()
            .set_ivars(MenuTargetIvars {
                sender: sender.clone(),
                about: RefCell::new(None),
            });
        unsafe { msg_send![super(allocated), init] }
    });
    let empty = NSString::from_str("");
    let root_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &empty);
    root_menu.setAutoenablesItems(false);
    let mut stack = vec![(root_menu.clone(), root)];
    while let Some((menu, parent_entity)) = stack.pop() {
        let Ok(children) = children_q.get(parent_entity) else {
            continue;
        };
        for child in children.iter() {
            if let Ok(submenu) = submenus.get(child) {
                let ns_title = NSString::from_str(&submenu.title);
                let parent_item = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &ns_title,
                        None,
                        &empty,
                    )
                };
                parent_item.setEnabled(submenu.enabled);
                let child_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns_title);
                child_menu.setAutoenablesItems(false);
                parent_item.setSubmenu(Some(&child_menu));
                menu.addItem(&parent_item);
                stack.push((child_menu, child));
            } else if let Ok(entry) = entries.get(child) {
                let item = MacosEntryItem::from((mtm, entry, target.as_ref(), false)).0;
                menu.addItem(&item);
            } else if separators.contains(child) {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
            }
        }
    }
    let view = unsafe { &*(view_addr as *const NSView) };
    let screen_point = NSEvent::mouseLocation();
    let location = if let Some(window) = view.window() {
        let window_point = window.convertPointFromScreen(screen_point);
        view.convertPoint_fromView(window_point, None)
    } else {
        screen_point
    };
    let _ = root_menu.popUpMenuPositioningItem_atLocation_inView(None, location, Some(view));
    host.context_menu = Some(root_menu);
}
