use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadOnly, define_class};
use objc2_app_kit::{
    NSAboutPanelOptionApplicationName, NSAboutPanelOptionApplicationVersion,
    NSAboutPanelOptionCredits, NSAboutPanelOptionKey, NSAboutPanelOptionVersion, NSApplication,
    NSMenuItem,
};
use objc2_foundation::{MainThreadMarker, NSAttributedString, NSDictionary, NSString};

use crate::menu::{About, EventSender};

pub(super) struct MenuTargetIvars {
    pub(super) sender: EventSender,
    pub(super) about: RefCell<Option<About>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = MenuTargetIvars]
    pub(super) struct VmuxMenuActionTarget;

    unsafe impl NSObjectProtocol for VmuxMenuActionTarget {}

    impl VmuxMenuActionTarget {
        #[unsafe(method(menuItemActivated:))]
        fn menu_item_activated(&self, sender: &NSMenuItem) {
            let Some(represented) = sender.representedObject() else {
                return;
            };
            let Ok(id) = represented.downcast::<NSString>() else {
                return;
            };
            let _ = self.ivars().sender.send(id.to_string());
        }

        #[unsafe(method(aboutItemActivated:))]
        fn about_item_activated(&self, _sender: &NSMenuItem) {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let app = NSApplication::sharedApplication(mtm);
            let metadata = self.ivars().about.borrow().clone();
            if let Some(about) = metadata {
                let options = MacosAboutOptions::from(&about);
                unsafe {
                    app.orderFrontStandardAboutPanelWithOptions(&options.0);
                }
            } else {
                app.orderFrontStandardAboutPanel(None);
            }
        }
    }
);

struct MacosAboutOptions(Retained<NSDictionary<NSAboutPanelOptionKey, AnyObject>>);

impl From<&About> for MacosAboutOptions {
    fn from(about: &About) -> Self {
        let copyright_key = NSString::from_str("Copyright");
        let mut keys: Vec<&NSAboutPanelOptionKey> = Vec::new();
        let mut values: Vec<Retained<AnyObject>> = Vec::new();
        if let Some(name) = &about.name {
            keys.push(unsafe { NSAboutPanelOptionApplicationName });
            values.push(Retained::into_super(Retained::into_super(
                NSString::from_str(name),
            )));
        }
        match (&about.short_version, &about.version) {
            (Some(short), Some(version)) => {
                keys.push(unsafe { NSAboutPanelOptionApplicationVersion });
                values.push(Retained::into_super(Retained::into_super(
                    NSString::from_str(short),
                )));
                keys.push(unsafe { NSAboutPanelOptionVersion });
                values.push(Retained::into_super(Retained::into_super(
                    NSString::from_str(version),
                )));
            }
            (Some(short), None) => {
                keys.push(unsafe { NSAboutPanelOptionApplicationVersion });
                values.push(Retained::into_super(Retained::into_super(
                    NSString::from_str(short),
                )));
            }
            (None, Some(version)) => {
                keys.push(unsafe { NSAboutPanelOptionApplicationVersion });
                values.push(Retained::into_super(Retained::into_super(
                    NSString::from_str(version),
                )));
                keys.push(unsafe { NSAboutPanelOptionVersion });
                values.push(Retained::into_super(Retained::into_super(
                    NSString::from_str(""),
                )));
            }
            (None, None) => {}
        }
        if let Some(copyright) = &about.copyright {
            keys.push(copyright_key.as_ref());
            values.push(Retained::into_super(Retained::into_super(
                NSString::from_str(copyright),
            )));
        }
        let mut credit_parts: Vec<&str> = Vec::new();
        for part in [
            about.comments.as_deref(),
            about.credits.as_deref(),
            about.license.as_deref(),
            about.website.as_deref(),
        ] {
            if let Some(text) = part
                && !text.is_empty()
            {
                credit_parts.push(text);
            }
        }
        if !credit_parts.is_empty() {
            let combined = credit_parts.join("\n");
            let attributed = NSAttributedString::from_nsstring(&NSString::from_str(&combined));
            keys.push(unsafe { NSAboutPanelOptionCredits });
            values.push(Retained::into_super(Retained::into_super(attributed)));
        }
        let val_refs: Vec<&AnyObject> = values.iter().map(|val| &**val).collect();
        Self(NSDictionary::from_slices(&keys, &val_refs))
    }
}
