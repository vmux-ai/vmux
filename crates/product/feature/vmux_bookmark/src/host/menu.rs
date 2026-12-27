use super::{
    AddRequest, MoveFolderRequest, MoveRequest, PinRequest, RemoveFolderRequest, RemoveRequest,
    ShowBookmarkMenuRequest, ToggleFolderRequest, UnpinRequest,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::{NonSendMarker, SystemParam};
use bevy_window::prelude::*;
use bevy_winit::WINIT_WINDOWS;
use contributions::{
    BookmarkMenuPayload, BookmarkMenuPlan, EntrySnapshot, FolderMenuRow, MOVE_ENTRY_PREFIX,
    MOVE_FOLDER_PREFIX,
};
use dispatch::{BookmarkMenuDispatchPlugin, BookmarkMenuMessage};
use prompt::{BookmarkMenuInputPlugin, NewFolderInputRequest, RenameInputRequest};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use vmux_ecs::{
    Active, Bookmark, Collapsed, Folder, OpenPolicy, OpenRequest, PageMetadata, Pin, Uuid,
};
use vmux_feature::command::{ResolvedMenuItem, ResolvedMenuItemKind};
use vmux_i18n::Locale;
use vmux_menu::{ContextMenu, Entry, Separator};

mod contributions;
mod dispatch;
mod prompt;
#[cfg(test)]
mod tests;

pub(super) struct BookmarkMenuPlugin;

impl Plugin for BookmarkMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((BookmarkMenuInputPlugin, BookmarkMenuDispatchPlugin))
            .add_systems(Update, show);
    }
}

#[derive(SystemParam)]
struct BookmarkMenuBuilder<'w, 's> {
    entries: Query<
        'w,
        's,
        (
            Entity,
            &'static Uuid,
            Option<&'static Name>,
            Option<&'static PageMetadata>,
            Has<Pin>,
            Has<Bookmark>,
            Has<Folder>,
            Has<Collapsed>,
            Option<&'static ChildOf>,
        ),
    >,
    appearances: Query<'w, 's, &'static vmux_contract::AppearanceState>,
    context_menus: Query<'w, 's, Entity, With<ContextMenu>>,
    commands: Commands<'w, 's>,
}

impl BookmarkMenuBuilder<'_, '_> {
    fn folders(&self) -> Vec<FolderMenuRow> {
        let mut folders = Vec::new();
        for (entity, uuid, name, _, _, _, folder, _, parent) in &self.entries {
            if folder {
                folders.push(FolderMenuRow {
                    entity,
                    uuid: uuid.0.clone(),
                    name: name.map(Name::as_str).unwrap_or_default().to_string(),
                    parent: parent.map(Relationship::get),
                });
            }
        }
        folders
    }

    fn snapshot(&self, uuid: &str) -> Option<EntrySnapshot> {
        self.entries.iter().find(|(_, id, ..)| id.0 == uuid).map(
            |(entity, _, _, meta, pinned, bookmarked, folder, collapsed, parent)| EntrySnapshot {
                entity,
                url: meta.map(|m| m.url.clone()),
                pinned,
                bookmarked,
                folder,
                collapsed,
                parent: parent.map(Relationship::get),
            },
        )
    }
}

struct SpawnBookmarkMenu {
    menu: Entity,
    items: Vec<ResolvedMenuItem>,
    payload: BookmarkMenuPayload,
}

impl Command for SpawnBookmarkMenu {
    type Out = ();

    fn apply(self, world: &mut World) {
        for item in &self.items {
            if item.kind == ResolvedMenuItemKind::Separator {
                world.spawn((Separator, ChildOf(self.menu)));
                continue;
            }
            if item.kind != ResolvedMenuItemKind::Command {
                continue;
            }
            let mut entry =
                world.spawn((Entry::new(&item.label, item.enabled), ChildOf(self.menu)));
            let uuid = self.payload.uuid.clone();
            if let Some(folder_uuid) = item.command_id.strip_prefix(MOVE_ENTRY_PREFIX) {
                entry.insert(BookmarkMenuMessage(MoveRequest {
                    uuid,
                    folder: Some(folder_uuid.to_string()),
                }));
            } else if let Some(folder_uuid) = item.command_id.strip_prefix(MOVE_FOLDER_PREFIX) {
                entry.insert(BookmarkMenuMessage(MoveFolderRequest {
                    uuid,
                    parent: Some(folder_uuid.to_string()),
                }));
            } else {
                match item.command_id.as_str() {
                    "bookmark.open" => {
                        entry.insert(BookmarkMenuMessage(OpenRequest {
                            url: Some(self.payload.url.clone()),
                            policy: OpenPolicy::FocusExact,
                        }));
                    }
                    "bookmark.rename" | "bookmark.rename_folder" => {
                        entry.insert(BookmarkMenuMessage(RenameInputRequest {
                            webview: self.payload.webview,
                            uuid,
                        }));
                    }
                    "bookmark.pin" => {
                        entry.insert(BookmarkMenuMessage(PinRequest { uuid }));
                    }
                    "bookmark.unpin" => {
                        entry.insert(BookmarkMenuMessage(UnpinRequest { uuid }));
                    }
                    "bookmark.move_root" => {
                        entry.insert(BookmarkMenuMessage(MoveRequest { uuid, folder: None }));
                    }
                    "bookmark.move_folder_root" => {
                        entry.insert(BookmarkMenuMessage(MoveFolderRequest {
                            uuid,
                            parent: None,
                        }));
                    }
                    "bookmark.remove" => {
                        entry.insert(BookmarkMenuMessage(RemoveRequest { uuid }));
                    }
                    "bookmark.toggle_folder" => {
                        entry.insert(BookmarkMenuMessage(ToggleFolderRequest { uuid }));
                    }
                    "bookmark.add_current" => {
                        entry.insert(BookmarkMenuMessage(AddRequest {
                            metadata: self.payload.active_page.clone().unwrap_or_default(),
                            folder: Some(uuid),
                        }));
                    }
                    "bookmark.new_folder" => {
                        let parent = (!uuid.is_empty()).then_some(uuid.clone());
                        entry.insert(BookmarkMenuMessage(NewFolderInputRequest {
                            webview: self.payload.webview,
                            parent,
                        }));
                        if self.payload.collapsed {
                            entry.insert(BookmarkMenuMessage(ToggleFolderRequest { uuid }));
                        }
                    }
                    "bookmark.remove_folder" => {
                        entry.insert(BookmarkMenuMessage(RemoveFolderRequest { uuid }));
                    }
                    _ => {}
                }
            }
        }
    }
}

fn show(
    _non_send: NonSendMarker,
    mut reader: PopulatedMessageReader<ShowBookmarkMenuRequest>,
    windows: Query<(Entity, &Window, Has<Active>), Without<vmux_ecs::TuiWindow>>,
    mut builder: BookmarkMenuBuilder,
) {
    let Some(request) = reader.read().last().cloned() else {
        return;
    };
    let Some(window_entity) = windows
        .iter()
        .find_map(|(entity, window, _)| (window.visible && window.focused).then_some(entity))
        .or_else(|| {
            windows
                .iter()
                .find_map(|(entity, window, active)| (active && window.visible).then_some(entity))
        })
        .or_else(|| {
            windows
                .iter()
                .find_map(|(entity, window, _)| window.visible.then_some(entity))
        })
        .or_else(|| windows.iter().next().map(|(entity, _, _)| entity))
    else {
        return;
    };
    let view_ptr = WINIT_WINDOWS.with_borrow(|windows| {
        let id = windows.entity_to_winit.get(&window_entity)?;
        let wrapper = windows.windows.get(id)?;
        let handle = wrapper.window_handle().ok()?;
        match handle.as_raw() {
            RawWindowHandle::AppKit(handle) => Some(handle.ns_view.as_ptr()),
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as *mut std::ffi::c_void),
            _ => None,
        }
    });
    let Some(view_ptr) = view_ptr else {
        return;
    };

    for entity in &builder.context_menus {
        builder.commands.entity(entity).despawn();
    }
    let locale = builder
        .appearances
        .iter()
        .next()
        .map(|appearance| Locale::requested(Some(&appearance.locale)))
        .unwrap_or_else(Locale::current);
    let folders = builder.folders();
    let snapshot = request
        .target
        .uuid
        .as_deref()
        .and_then(|uuid| builder.snapshot(uuid));
    let Ok(plan) = BookmarkMenuPlan::try_from((&request, snapshot, folders.as_slice(), &locale))
    else {
        return;
    };
    let menu = builder.commands.spawn(ContextMenu::new(view_ptr)).id();
    builder.commands.queue(SpawnBookmarkMenu {
        menu,
        items: plan.resolved.items,
        payload: plan.payload,
    });
}
