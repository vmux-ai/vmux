use std::ptr;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use objc2::rc::Retained;
use objc2::{runtime::Sel, sel};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::MainThreadMarker;
use vmux_browser::{HostFocusIntent, HostFocusTarget};
use vmux_ecs::CommandSet;
use vmux_ecs::page::BindsEditingChords;

pub(crate) struct MacosMenuPlugin;

impl Plugin for MacosMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<EditMenuHandles>()
            .add_systems(Update, sync_edit_items.after(CommandSet::ReadRequests));
        let world = app.world_mut();
        if world
            .query::<&EditMenuEnabled>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("macOS edit menu"), EditMenuEnabled::default()));
        }
    }
}

#[derive(Default)]
pub(crate) struct EditMenuHandles {
    main_menu: Option<Retained<NSMenu>>,
    items: Vec<Retained<NSMenuItem>>,
}

#[derive(Component, Default)]
pub(crate) struct EditMenuEnabled(pub(crate) Option<bool>);

impl From<(HostFocusIntent, bool)> for EditMenuEnabled {
    fn from((intent, binds_chords): (HostFocusIntent, bool)) -> Self {
        Self(Some(match intent.kind {
            HostFocusTarget::WinitHost => false,
            HostFocusTarget::HostedPane => !binds_chords,
            HostFocusTarget::Windowed | HostFocusTarget::LayoutView => true,
        }))
    }
}

fn sync_edit_items(
    mut handles: NonSendMut<EditMenuHandles>,
    mut last_enabled: Query<&mut EditMenuEnabled>,
    intent: Query<&HostFocusIntent>,
    chord_panes: Query<(), With<BindsEditingChords>>,
) {
    let Ok(mut last_enabled) = last_enabled.single_mut() else {
        return;
    };
    let Ok(intent) = intent.single() else {
        return;
    };
    let current =
        MainThreadMarker::new().and_then(|mtm| NSApplication::sharedApplication(mtm).mainMenu());
    let same_menu =
        handles.main_menu.as_deref().map(ptr::from_ref) == current.as_deref().map(ptr::from_ref);
    let refreshed = if !same_menu || handles.items.is_empty() {
        handles.main_menu = current;
        handles.items = handles
            .main_menu
            .as_deref()
            .map(|main_menu| {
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
                    let Some(submenu) = main_menu.itemAtIndex(top).and_then(|item| item.submenu())
                    else {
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
            })
            .unwrap_or_default();
        last_enabled.0 = None;
        !handles.items.is_empty()
    } else {
        false
    };
    if handles.items.is_empty() {
        return;
    }
    let binds_chords = (intent.kind == HostFocusTarget::HostedPane)
        .then_some(intent.entity)
        .flatten()
        .is_some_and(|pane| chord_panes.contains(pane));
    let Some(enabled) = EditMenuEnabled::from((*intent, binds_chords)).0 else {
        return;
    };
    if !refreshed && last_enabled.0 == Some(enabled) {
        return;
    }
    last_enabled.0 = Some(enabled);
    for item in &handles.items {
        item.setEnabled(enabled);
    }
}
