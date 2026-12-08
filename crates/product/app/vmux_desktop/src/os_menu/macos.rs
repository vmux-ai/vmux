use objc2::rc::Retained;
use objc2::{runtime::Sel, sel};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::MainThreadMarker;
use vmux_browser::{HostFocusIntent, HostFocusTarget};

#[derive(Default)]
pub(super) struct EditMenuHandles {
    main_menu: Option<Retained<NSMenu>>,
    pub(super) items: Vec<Retained<NSMenuItem>>,
    pub(super) last_enabled: Option<bool>,
}

impl EditMenuHandles {
    pub(super) fn refresh(&mut self) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        let current = NSApplication::sharedApplication(mtm).mainMenu();
        let same_menu = self.main_menu.as_deref().map(std::ptr::from_ref)
            == current.as_deref().map(std::ptr::from_ref);
        if same_menu && !self.items.is_empty() {
            return false;
        }
        self.main_menu = current;
        self.items = Self::collect(self.main_menu.as_deref());
        self.last_enabled = None;
        !self.items.is_empty()
    }

    fn collect(main_menu: Option<&NSMenu>) -> Vec<Retained<NSMenuItem>> {
        let Some(main_menu) = main_menu else {
            return Vec::new();
        };
        let selectors: [Sel; 6] = [
            sel!(undo:),
            sel!(redo:),
            sel!(cut:),
            sel!(copy:),
            sel!(paste:),
            sel!(selectAll:),
        ];
        let mut items = Vec::new();
        for top in 0..main_menu.numberOfItems() {
            let Some(submenu) = main_menu.itemAtIndex(top).and_then(|item| item.submenu()) else {
                continue;
            };
            let mut found = false;
            for idx in 0..submenu.numberOfItems() {
                let Some(item) = submenu.itemAtIndex(idx) else {
                    continue;
                };
                if item
                    .action()
                    .is_some_and(|selector| selectors.contains(&selector))
                {
                    items.push(item);
                    found = true;
                }
            }
            if found {
                submenu.setAutoenablesItems(false);
            }
        }
        items
    }

    pub(super) fn items_enabled(intent: HostFocusIntent, binds_chords: bool) -> bool {
        match intent.kind() {
            HostFocusTarget::WinitHost => false,
            HostFocusTarget::HostedPane => !binds_chords,
            HostFocusTarget::Windowed | HostFocusTarget::LayoutView => true,
        }
    }
}
