use std::cell::RefCell;
use std::ptr::{NonNull, copy_nonoverlapping, null_mut};

use objc2::rc::Retained;
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSBitmapImageRep, NSControlStateValueOff, NSControlStateValueOn, NSDeviceRGBColorSpace,
    NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{MainThreadMarker, NSData, NSObject, NSSize, NSString};
use vmux_ecs::channel::MessageSender;

use super::{TrayIconImageApplied, TrayRemoved, TrayUpdated};
use crate::tray::model::{
    IconImage, InjectTrayMenuClick, TrayHandleGuard, TrayIcon, TrayId, TrayMenuItemId,
    TrayMenuItemKind,
};

const TRAY_ICON_POINTS: f64 = 16.0;

struct TrayMenuTargetIvars {
    sender: MessageSender<InjectTrayMenuClick>,
    tray_id: TrayId,
    items: RefCell<Vec<TrayMenuItemId>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "VmuxTrayMenuTarget"]
    #[ivars = TrayMenuTargetIvars]
    struct TrayMenuTarget;

    impl TrayMenuTarget {
        #[unsafe(method(onTrayMenuItem:))]
        fn on_tray_menu_item(&self, sender: &NSMenuItem) {
            let tag = sender.tag();
            if tag < 0 {
                return;
            }
            let ivars = self.ivars();
            if let Some(item_id) = ivars.items.borrow().get(tag as usize).cloned() {
                let _ = ivars.sender.send(InjectTrayMenuClick {
                    tray_id: ivars.tray_id.clone(),
                    item_id,
                });
            }
        }
    }
);

#[derive(Debug)]
pub(crate) struct Handle {
    status_item: NonNull<NSStatusItem>,
    target: NonNull<TrayMenuTarget>,
}

unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

struct NativeImage(Option<Retained<NSImage>>);

impl From<&IconImage> for NativeImage {
    fn from(image: &IconImage) -> Self {
        if !image.png.is_empty() {
            let data = NSData::with_bytes(&image.png);
            let Some(ns_image) = NSImage::initWithData(NSImage::alloc(), &data) else {
                return Self(None);
            };
            ns_image.setSize(NSSize::new(TRAY_ICON_POINTS, TRAY_ICON_POINTS));
            ns_image.setTemplate(image.as_template);
            return Self(Some(ns_image));
        }
        if image.rgba.is_empty() || image.width == 0 || image.height == 0 {
            return Self(None);
        }
        let Some(expected) = (image.width as usize)
            .checked_mul(image.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
        else {
            return Self(None);
        };
        if image.rgba.len() != expected {
            return Self(None);
        }
        let Some(rep) = (unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                null_mut(),
                image.width as isize,
                image.height as isize,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                (image.width as isize) * 4,
                32,
            )
        }) else {
            return Self(None);
        };
        let dst = rep.bitmapData();
        if dst.is_null() {
            return Self(None);
        }
        unsafe {
            copy_nonoverlapping(image.rgba.as_ptr(), dst, image.rgba.len());
        }
        let ns_image = NSImage::initWithSize(
            NSImage::alloc(),
            NSSize::new(TRAY_ICON_POINTS, TRAY_ICON_POINTS),
        );
        ns_image.addRepresentation(&rep);
        ns_image.setTemplate(image.as_template);
        Self(Some(ns_image))
    }
}

struct NativeMenu(Retained<NSMenu>);

impl From<(MainThreadMarker, &TrayMenuTarget, &str, &[TrayMenuItemKind])> for NativeMenu {
    fn from(
        (mtm, target, tooltip, entries): (
            MainThreadMarker,
            &TrayMenuTarget,
            &str,
            &[TrayMenuItemKind],
        ),
    ) -> Self {
        let root_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tooltip));
        root_menu.setAutoenablesItems(false);
        let empty = NSString::from_str("");
        let mut item_ids = target.ivars().items.borrow_mut();
        item_ids.clear();
        let mut pending = vec![(root_menu.clone(), entries)];
        while let Some((menu, entries)) = pending.pop() {
            for entry in entries {
                match entry {
                    TrayMenuItemKind::Action { id, label, enabled } => {
                        let tag = item_ids.len() as isize;
                        item_ids.push(id.clone());
                        let menu_item = unsafe {
                            NSMenuItem::initWithTitle_action_keyEquivalent(
                                NSMenuItem::alloc(mtm),
                                &NSString::from_str(label),
                                Some(sel!(onTrayMenuItem:)),
                                &empty,
                            )
                        };
                        unsafe {
                            menu_item.setTarget(Some(target));
                        }
                        menu_item.setTag(tag);
                        menu_item.setEnabled(*enabled);
                        menu.addItem(&menu_item);
                    }
                    TrayMenuItemKind::Checkbox {
                        id,
                        label,
                        checked,
                        enabled,
                    } => {
                        let tag = item_ids.len() as isize;
                        item_ids.push(id.clone());
                        let menu_item = unsafe {
                            NSMenuItem::initWithTitle_action_keyEquivalent(
                                NSMenuItem::alloc(mtm),
                                &NSString::from_str(label),
                                Some(sel!(onTrayMenuItem:)),
                                &empty,
                            )
                        };
                        unsafe {
                            menu_item.setTarget(Some(target));
                        }
                        menu_item.setTag(tag);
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
        Self(root_menu)
    }
}

impl
    From<(
        &TrayIcon,
        Option<&IconImage>,
        &MessageSender<InjectTrayMenuClick>,
    )> for TrayHandleGuard
{
    fn from(
        (icon, image, sender): (
            &TrayIcon,
            Option<&IconImage>,
            &MessageSender<InjectTrayMenuClick>,
        ),
    ) -> Self {
        let Some(mtm) = MainThreadMarker::new() else {
            return Self { handle: None };
        };
        let status_bar = NSStatusBar::systemStatusBar();
        let status_item = status_bar.statusItemWithLength(NSVariableStatusItemLength);
        let Some(status_item) = NonNull::new(Retained::into_raw(status_item)) else {
            return Self { handle: None };
        };
        let target_alloc = TrayMenuTarget::alloc(mtm).set_ivars(TrayMenuTargetIvars {
            sender: sender.clone(),
            tray_id: icon.id.clone(),
            items: RefCell::new(Vec::new()),
        });
        let target: Retained<TrayMenuTarget> = unsafe { msg_send![super(target_alloc), init] };
        let Some(target) = NonNull::new(Retained::into_raw(target)) else {
            return Self { handle: None };
        };
        let mut handle = Handle {
            status_item,
            target,
        };
        let _ = TrayUpdated::from((&mut handle, icon, image));
        Self {
            handle: Some(handle),
        }
    }
}

impl From<(&mut Handle, &TrayIcon, Option<&IconImage>)> for TrayUpdated {
    fn from((handle, icon, image): (&mut Handle, &TrayIcon, Option<&IconImage>)) -> Self {
        let Some(mtm) = MainThreadMarker::new() else {
            return Self(());
        };
        let item = unsafe { handle.status_item.as_ref() };
        let target = unsafe { handle.target.as_ref() };
        item.setVisible(icon.visible);
        if let Some(button) = item.button(mtm) {
            let title = icon.title.as_deref().unwrap_or("");
            button.setTitle(&NSString::from_str(title));
            if icon.tooltip.is_empty() {
                button.setToolTip(None);
            } else {
                button.setToolTip(Some(&NSString::from_str(&icon.tooltip)));
            }
            let ns_image = image.and_then(|img| NativeImage::from(img).0).or_else(|| {
                icon.icon_name.as_deref().and_then(|name| {
                    NSImage::imageWithSystemSymbolName_accessibilityDescription(
                        &NSString::from_str(name),
                        None,
                    )
                })
            });
            button.setImage(ns_image.as_deref());
        }
        if icon.menu.is_empty() {
            target.ivars().items.borrow_mut().clear();
            item.setMenu(None);
            return Self(());
        }
        let root_menu =
            NativeMenu::from((mtm, target, icon.tooltip.as_str(), icon.menu.as_slice())).0;
        item.setMenu(Some(&root_menu));
        Self(())
    }
}

impl From<(&mut Handle, &IconImage)> for TrayIconImageApplied {
    fn from((handle, image): (&mut Handle, &IconImage)) -> Self {
        let Some(mtm) = MainThreadMarker::new() else {
            return Self(());
        };
        let item = unsafe { handle.status_item.as_ref() };
        if let Some(button) = item.button(mtm)
            && let Some(ns_image) = NativeImage::from(image).0
        {
            button.setImage(Some(&ns_image));
        }
        Self(())
    }
}

impl From<Handle> for TrayRemoved {
    fn from(handle: Handle) -> Self {
        let status_item = unsafe { Retained::from_raw(handle.status_item.as_ptr()) };
        if let Some(item) = status_item
            && MainThreadMarker::new().is_some()
        {
            item.setMenu(None);
            NSStatusBar::systemStatusBar().removeStatusItem(&item);
        }
        let _ = unsafe { Retained::from_raw(handle.target.as_ptr()) };
        Self(())
    }
}
