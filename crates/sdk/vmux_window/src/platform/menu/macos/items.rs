use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, sel};
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSString};

use super::about::VmuxMenuActionTarget;
use crate::menu::accelerator::{AcceleratorKey, AcceleratorSpec};
use crate::menu::{About, Entry, Predefined};

#[derive(Clone, Copy)]
struct MacosKeyEquivalent {
    ch: char,
    modifiers: NSEventModifierFlags,
}

impl From<AcceleratorSpec> for MacosKeyEquivalent {
    fn from(spec: AcceleratorSpec) -> Self {
        let mut modifiers = NSEventModifierFlags::empty();
        if spec.command || spec.cmd_or_ctrl {
            modifiers |= NSEventModifierFlags::Command;
        }
        if spec.control {
            modifiers |= NSEventModifierFlags::Control;
        }
        if spec.alt {
            modifiers |= NSEventModifierFlags::Option;
        }
        if spec.shift {
            modifiers |= NSEventModifierFlags::Shift;
        }
        let ch = match spec.key {
            AcceleratorKey::Char(byte) => char::from(byte),
            AcceleratorKey::Function(num) => {
                char::from_u32(0xF704 + u32::from(num.saturating_sub(1))).unwrap_or('\u{F704}')
            }
            AcceleratorKey::Enter => '\r',
            AcceleratorKey::Tab => '\t',
            AcceleratorKey::Space => ' ',
            AcceleratorKey::Escape => '\u{001B}',
            AcceleratorKey::Backspace => '\u{0008}',
            AcceleratorKey::Delete => '\u{F728}',
            AcceleratorKey::Up => '\u{F700}',
            AcceleratorKey::Down => '\u{F701}',
            AcceleratorKey::Left => '\u{F702}',
            AcceleratorKey::Right => '\u{F703}',
            AcceleratorKey::Home => '\u{F729}',
            AcceleratorKey::End => '\u{F72B}',
            AcceleratorKey::PageUp => '\u{F72C}',
            AcceleratorKey::PageDown => '\u{F72D}',
        };
        Self { ch, modifiers }
    }
}

pub(super) struct MacosEntryItem(pub(super) Retained<NSMenuItem>);

impl From<(MainThreadMarker, &Entry, &VmuxMenuActionTarget, bool)> for MacosEntryItem {
    fn from(
        (mtm, entry, target, include_accel): (
            MainThreadMarker,
            &Entry,
            &VmuxMenuActionTarget,
            bool,
        ),
    ) -> Self {
        let accel = include_accel
            .then_some(entry.accelerator.as_deref())
            .flatten()
            .and_then(|raw| AcceleratorSpec::try_from(raw).ok())
            .map(MacosKeyEquivalent::from);
        let key_str = accel.map_or_else(String::new, |equiv| equiv.ch.to_string());
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(&entry.label),
                Some(sel!(menuItemActivated:)),
                &NSString::from_str(&key_str),
            )
        };
        if let Some(equiv) = accel {
            item.setKeyEquivalentModifierMask(equiv.modifiers);
        }
        item.setEnabled(entry.enabled);
        if let Some(id) = &entry.id {
            let id_obj: Retained<AnyObject> =
                Retained::into_super(Retained::into_super(NSString::from_str(id)));
            unsafe {
                item.setRepresentedObject(Some(&id_obj));
            }
        }
        let target_obj: &AnyObject = target.as_ref();
        unsafe {
            item.setTarget(Some(target_obj));
        }
        Self(item)
    }
}

#[derive(Clone, Copy)]
struct MacosPredefinedSpec {
    title: &'static str,
    selector: Sel,
    key: &'static str,
    modifiers: NSEventModifierFlags,
}

impl TryFrom<Predefined> for MacosPredefinedSpec {
    type Error = ();

    fn try_from(kind: Predefined) -> Result<Self, Self::Error> {
        let cmd = NSEventModifierFlags::Command;
        let none = NSEventModifierFlags::empty();
        let (title, selector, key, modifiers) = match kind {
            Predefined::Undo => ("Undo", sel!(undo:), "z", cmd),
            Predefined::Redo => ("Redo", sel!(redo:), "z", cmd | NSEventModifierFlags::Shift),
            Predefined::Cut => ("Cut", sel!(cut:), "x", cmd),
            Predefined::Copy => ("Copy", sel!(copy:), "c", cmd),
            Predefined::Paste => ("Paste", sel!(paste:), "v", cmd),
            Predefined::SelectAll => ("Select All", sel!(selectAll:), "a", cmd),
            Predefined::Minimize => ("Minimize", sel!(performMiniaturize:), "m", cmd),
            Predefined::Maximize => ("Zoom", sel!(performZoom:), "", none),
            Predefined::Fullscreen => (
                "Enter Full Screen",
                sel!(toggleFullScreen:),
                "f",
                cmd | NSEventModifierFlags::Control,
            ),
            Predefined::Hide => ("Hide", sel!(hide:), "h", cmd),
            Predefined::HideOthers => (
                "Hide Others",
                sel!(hideOtherApplications:),
                "h",
                cmd | NSEventModifierFlags::Option,
            ),
            Predefined::ShowAll => ("Show All", sel!(unhideAllApplications:), "", none),
            Predefined::CloseWindow => ("Close Window", sel!(performClose:), "w", cmd),
            Predefined::Quit => ("Quit", sel!(terminate:), "q", cmd),
            Predefined::BringAllToFront => ("Bring All to Front", sel!(arrangeInFront:), "", none),
            Predefined::About | Predefined::Services => return Err(()),
        };
        Ok(Self {
            title,
            selector,
            key,
            modifiers,
        })
    }
}

pub(super) struct MacosPredefinedItem(pub(super) Retained<NSMenuItem>);

impl
    From<(
        MainThreadMarker,
        Predefined,
        Option<&About>,
        &VmuxMenuActionTarget,
    )> for MacosPredefinedItem
{
    fn from(
        (mtm, kind, about, target): (
            MainThreadMarker,
            Predefined,
            Option<&About>,
            &VmuxMenuActionTarget,
        ),
    ) -> Self {
        let empty = NSString::from_str("");
        if kind == Predefined::About {
            let title = about
                .and_then(|meta| meta.name.as_deref())
                .map_or_else(|| "About".to_string(), |name| format!("About {name}"));
            let action = if about.is_some() {
                Some(sel!(aboutItemActivated:))
            } else {
                Some(sel!(orderFrontStandardAboutPanel:))
            };
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(&title),
                    action,
                    &empty,
                )
            };
            if let Some(meta) = about {
                *target.ivars().about.borrow_mut() = Some(meta.clone());
                let target_obj: &AnyObject = target.as_ref();
                unsafe { item.setTarget(Some(target_obj)) };
            }
            return Self(item);
        }
        if kind == Predefined::Services {
            let label = NSString::from_str("Services");
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &label,
                    None,
                    &empty,
                )
            };
            let services_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &label);
            item.setSubmenu(Some(&services_menu));
            NSApplication::sharedApplication(mtm).setServicesMenu(Some(&services_menu));
            return Self(item);
        }
        let Ok(spec) = MacosPredefinedSpec::try_from(kind) else {
            return Self(NSMenuItem::separatorItem(mtm));
        };
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(spec.title),
                Some(spec.selector),
                &NSString::from_str(spec.key),
            )
        };
        if !spec.modifiers.is_empty() {
            item.setKeyEquivalentModifierMask(spec.modifiers);
        }
        Self(item)
    }
}
