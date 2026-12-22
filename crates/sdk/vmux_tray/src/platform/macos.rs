use std::ptr::NonNull;

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSControlStateValueOff, NSControlStateValueOn, NSImage, NSMenu, NSMenuItem, NSStatusBar,
    NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{MainThreadMarker, NSString};

use super::TrayPlatform;
use crate::model::{TrayIcon, TrayMenuItemKind};

#[derive(Debug)]
pub(crate) struct Handle {
    status_item: NonNull<NSStatusItem>,
}

unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

pub(crate) struct Platform;

impl TrayPlatform for Platform {
    fn create_tray(icon: &TrayIcon) -> Option<Handle> {
        let _mtm = MainThreadMarker::new()?;
        let status_bar = NSStatusBar::systemStatusBar();
        let status_item = status_bar.statusItemWithLength(NSVariableStatusItemLength);
        let status_item = NonNull::new(Retained::into_raw(status_item))?;
        let mut handle = Handle { status_item };
        Self::update_tray(&mut handle, icon);
        Some(handle)
    }

    fn update_tray(handle: &mut Handle, icon: &TrayIcon) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let item = unsafe { handle.status_item.as_ref() };
        item.setVisible(icon.visible);
        if let Some(button) = item.button(mtm) {
            let title = icon.title.as_deref().unwrap_or("");
            button.setTitle(&NSString::from_str(title));
            if icon.tooltip.is_empty() {
                button.setToolTip(None);
            } else {
                button.setToolTip(Some(&NSString::from_str(&icon.tooltip)));
            }
            let image = icon.icon_name.as_deref().and_then(|name| {
                NSImage::imageWithSystemSymbolName_accessibilityDescription(
                    &NSString::from_str(name),
                    None,
                )
            });
            button.setImage(image.as_deref());
        }
        if icon.menu.is_empty() {
            item.setMenu(None);
            return;
        }
        let root_menu =
            NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(&icon.tooltip));
        root_menu.setAutoenablesItems(false);
        let empty = NSString::from_str("");
        let mut pending = vec![(root_menu.clone(), icon.menu.as_slice())];
        while let Some((menu, entries)) = pending.pop() {
            for entry in entries {
                match entry {
                    TrayMenuItemKind::Action { label, enabled, .. } => {
                        let menu_item = unsafe {
                            NSMenuItem::initWithTitle_action_keyEquivalent(
                                NSMenuItem::alloc(mtm),
                                &NSString::from_str(label),
                                None,
                                &empty,
                            )
                        };
                        menu_item.setEnabled(*enabled);
                        menu.addItem(&menu_item);
                    }
                    TrayMenuItemKind::Checkbox {
                        label,
                        checked,
                        enabled,
                        ..
                    } => {
                        let menu_item = unsafe {
                            NSMenuItem::initWithTitle_action_keyEquivalent(
                                NSMenuItem::alloc(mtm),
                                &NSString::from_str(label),
                                None,
                                &empty,
                            )
                        };
                        menu_item.setEnabled(*enabled);
                        menu_item.setState(if *checked {
                            NSControlStateValueOn
                        } else {
                            NSControlStateValueOff
                        });
                        menu.addItem(&menu_item);
                    }
                    TrayMenuItemKind::Separator => {
                        menu.addItem(&NSMenuItem::separatorItem(mtm));
                    }
                    TrayMenuItemKind::Submenu { label, items } => {
                        let parent_item = unsafe {
                            NSMenuItem::initWithTitle_action_keyEquivalent(
                                NSMenuItem::alloc(mtm),
                                &NSString::from_str(label),
                                None,
                                &empty,
                            )
                        };
                        let submenu =
                            NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(label));
                        submenu.setAutoenablesItems(false);
                        parent_item.setSubmenu(Some(&submenu));
                        menu.addItem(&parent_item);
                        pending.push((submenu, items.as_ref()));
                    }
                }
            }
        }
        item.setMenu(Some(&root_menu));
    }

    fn remove_tray(handle: Handle) {
        let status_item = unsafe { Retained::from_raw(handle.status_item.as_ptr()) };
        if let Some(item) = status_item
            && MainThreadMarker::new().is_some()
        {
            NSStatusBar::systemStatusBar().removeStatusItem(&item);
        }
    }
}
