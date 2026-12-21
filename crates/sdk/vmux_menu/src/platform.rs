use bevy_ecs::prelude::Entity;
use muda::{AboutMetadata, Menu, MenuEvent, MenuItem, PredefinedMenuItem};

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use fallback::Host;
#[cfg(target_os = "linux")]
pub(crate) use linux::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Host;

use crate::{About, Entry, EventDispatch, EventSender, NativeMenuWindow, Predefined};

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) trait MenuPlatform {
    fn available() -> bool;

    fn init_menu_bar(menu: &Menu, window: Option<NativeMenuWindow>);

    fn show_context_menu(menu: &Menu, view: usize);

    fn install_event_handler(sender: &EventSender) {
        let sender = sender.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            EventDispatch(&sender).send(event.id.0);
        }));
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
