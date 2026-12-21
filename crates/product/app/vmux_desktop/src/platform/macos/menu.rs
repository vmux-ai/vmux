use bevy::prelude::*;
use objc2::rc::Retained;
use objc2::{runtime::Sel, sel};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::MainThreadMarker;
use vmux_browser::{HostFocusIntent, HostFocusIntentOps, HostFocusTarget};
use vmux_command::ReadCommandRequests;
use vmux_ecs::page::BindsEditingChords;

pub(crate) struct MacosMenuPlugin;

impl Plugin for MacosMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<EditMenuHandles>()
            .init_resource::<EditMenuEnabled>()
            .add_systems(Update, sync_edit_items.after(ReadCommandRequests));
    }
}

#[derive(Default)]
pub(crate) struct EditMenuHandles {
    main_menu: Option<Retained<NSMenu>>,
    items: Vec<Retained<NSMenuItem>>,
}

pub(crate) trait EditMenuControl {
    fn current_main_menu() -> Option<Retained<NSMenu>>;

    fn collect(main_menu: &NSMenu) -> Vec<Retained<NSMenuItem>>;

    fn items_enabled(intent: HostFocusIntent, binds_chords: bool) -> bool;
}

impl EditMenuControl for EditMenuHandles {
    fn current_main_menu() -> Option<Retained<NSMenu>> {
        let mtm = MainThreadMarker::new()?;
        NSApplication::sharedApplication(mtm).mainMenu()
    }

    fn collect(main_menu: &NSMenu) -> Vec<Retained<NSMenuItem>> {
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

    fn items_enabled(intent: HostFocusIntent, binds_chords: bool) -> bool {
        match HostFocusIntentOps(&intent).kind() {
            HostFocusTarget::WinitHost => false,
            HostFocusTarget::HostedPane => !binds_chords,
            HostFocusTarget::Windowed | HostFocusTarget::LayoutView => true,
        }
    }
}

#[derive(Resource, Default)]
struct EditMenuEnabled(Option<bool>);

fn sync_edit_items(
    mut handles: NonSendMut<EditMenuHandles>,
    mut last_enabled: ResMut<EditMenuEnabled>,
    intent: Query<&HostFocusIntent>,
    chord_panes: Query<(), With<BindsEditingChords>>,
) {
    let Ok(intent) = intent.single() else {
        return;
    };
    let current = EditMenuHandles::current_main_menu();
    let same_menu = handles.main_menu.as_deref().map(std::ptr::from_ref)
        == current.as_deref().map(std::ptr::from_ref);
    let refreshed = if !same_menu || handles.items.is_empty() {
        handles.main_menu = current;
        handles.items = handles
            .main_menu
            .as_deref()
            .map(EditMenuHandles::collect)
            .unwrap_or_default();
        last_enabled.0 = None;
        !handles.items.is_empty()
    } else {
        false
    };
    if handles.items.is_empty() {
        return;
    }
    let binds_chords = HostFocusIntentOps(intent)
        .hosted_pane_entity()
        .is_some_and(|pane| chord_panes.contains(pane));
    let enabled = EditMenuHandles::items_enabled(*intent, binds_chords);
    if !refreshed && last_enabled.0 == Some(enabled) {
        return;
    }
    last_enabled.0 = Some(enabled);
    for item in &handles.items {
        item.setEnabled(enabled);
    }
}
