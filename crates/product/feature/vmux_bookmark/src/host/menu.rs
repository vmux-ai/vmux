use super::{
    AddRequest, BookmarkMenuKind, MoveFolderRequest, MoveRequest, PinRequest, RemoveFolderRequest,
    RemoveRequest, ShowBookmarkMenuRequest, ToggleFolderRequest, UnpinRequest,
};
use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::{NonSendMarker, SystemParam};
use bevy::prelude::*;
use bevy::winit::WINIT_WINDOWS;
use dispatch::{BookmarkMenuDispatchPlugin, BookmarkMenuMessage};
use prompt::{BookmarkMenuInputPlugin, NewFolderInputRequest, RenameInputRequest};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::collections::HashSet;
use vmux_ecs::{
    Active, Bookmark, Collapsed, Folder, OpenPolicy, OpenRequest, PageMetadata, Pin, Uuid,
};
use vmux_i18n::{Locale, TranslationValue};
use vmux_menu::{ContextMenu, Entry, Separator};

mod dispatch;
mod prompt;

pub(super) struct BookmarkMenuPlugin;

impl Plugin for BookmarkMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((BookmarkMenuInputPlugin, BookmarkMenuDispatchPlugin))
            .add_systems(Update, show);
    }
}

#[derive(Clone)]
struct FolderMenuRow {
    entity: Entity,
    uuid: String,
    name: String,
    parent: Option<Entity>,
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
    appearance: Option<Res<'w, vmux_ecs::AppearanceState>>,
    context_menus: Query<'w, 's, Entity, With<ContextMenu>>,
    commands: Commands<'w, 's>,
}

impl BookmarkMenuBuilder<'_, '_> {
    fn entry(
        &mut self,
        menu: Entity,
        locale: &Locale,
        folders: &[FolderMenuRow],
        uuid: &str,
        webview: Entity,
    ) {
        let Some((_, _, _, Some(metadata), pinned, true, _, _, parent)) =
            self.entries.iter().find(|(_, id, ..)| id.0 == uuid)
        else {
            return;
        };
        self.commands.spawn((
            Entry::new(locale.translate("common-open"), true),
            ChildOf(menu),
            BookmarkMenuMessage(OpenRequest {
                url: Some(metadata.url.clone()),
                policy: OpenPolicy::FocusExact,
            }),
        ));
        self.commands.spawn((
            Entry::new(locale.translate("common-rename"), true),
            ChildOf(menu),
            BookmarkMenuMessage(RenameInputRequest {
                webview,
                uuid: uuid.to_string(),
            }),
        ));
        if pinned {
            self.commands.spawn((
                Entry::new(locale.translate("layout-unpin-page"), true),
                ChildOf(menu),
                BookmarkMenuMessage(UnpinRequest {
                    uuid: uuid.to_string(),
                }),
            ));
        } else {
            self.commands.spawn((
                Entry::new(locale.translate("layout-pin"), true),
                ChildOf(menu),
                BookmarkMenuMessage(PinRequest {
                    uuid: uuid.to_string(),
                }),
            ));
        }
        self.commands.spawn((Separator, ChildOf(menu)));
        if parent.is_some() {
            self.commands.spawn((
                Entry::new(locale.translate("layout-move-to-bookmarks"), true),
                ChildOf(menu),
                BookmarkMenuMessage(MoveRequest {
                    uuid: uuid.to_string(),
                    folder: None,
                }),
            ));
        }
        for folder in FolderMenuRow::choices(folders) {
            if parent.is_some_and(|parent| parent.parent() == folder.entity) {
                continue;
            }
            self.commands.spawn((
                Entry::new(
                    locale.translate_with(
                        "layout-move-to",
                        &[("folder", TranslationValue::String(&folder.label))],
                    ),
                    true,
                ),
                ChildOf(menu),
                BookmarkMenuMessage(MoveRequest {
                    uuid: uuid.to_string(),
                    folder: Some(folder.uuid.to_string()),
                }),
            ));
        }
        self.commands.spawn((Separator, ChildOf(menu)));
        self.commands.spawn((
            Entry::new(locale.translate("common-remove"), true),
            ChildOf(menu),
            BookmarkMenuMessage(RemoveRequest {
                uuid: uuid.to_string(),
            }),
        ));
    }

    fn folder(
        &mut self,
        menu: Entity,
        locale: &Locale,
        folders: &[FolderMenuRow],
        uuid: &str,
        active_page: Option<PageMetadata>,
        webview: Entity,
    ) {
        let Some((entity, _, _, _, _, _, true, collapsed, parent)) =
            self.entries.iter().find(|(_, id, ..)| id.0 == uuid)
        else {
            return;
        };
        self.commands.spawn((
            Entry::new(
                locale.translate(if collapsed {
                    "common-expand"
                } else {
                    "common-collapse"
                }),
                true,
            ),
            ChildOf(menu),
            BookmarkMenuMessage(ToggleFolderRequest {
                uuid: uuid.to_string(),
            }),
        ));
        let current_page_enabled = active_page.is_some();
        let current_page = active_page.unwrap_or_default();
        self.commands.spawn((
            Entry::new(
                locale.translate("layout-bookmark-current-page"),
                current_page_enabled,
            ),
            ChildOf(menu),
            BookmarkMenuMessage(AddRequest {
                metadata: current_page,
                folder: Some(uuid.to_string()),
            }),
        ));
        let mut new_folder = self.commands.spawn((
            Entry::new(locale.translate("layout-new-folder"), true),
            ChildOf(menu),
            BookmarkMenuMessage(NewFolderInputRequest {
                webview,
                parent: Some(uuid.to_string()),
            }),
        ));
        if collapsed {
            new_folder.insert(BookmarkMenuMessage(ToggleFolderRequest {
                uuid: uuid.to_string(),
            }));
        }
        self.commands.spawn((
            Entry::new(locale.translate("layout-rename-folder"), true),
            ChildOf(menu),
            BookmarkMenuMessage(RenameInputRequest {
                webview,
                uuid: uuid.to_string(),
            }),
        ));
        self.commands.spawn((Separator, ChildOf(menu)));
        self.folder_moves(menu, locale, folders, uuid, entity, parent.is_some());
    }

    fn folder_moves(
        &mut self,
        menu: Entity,
        locale: &Locale,
        folders: &[FolderMenuRow],
        uuid: &str,
        entity: Entity,
        nested: bool,
    ) {
        if nested {
            self.commands.spawn((
                Entry::new(locale.translate("layout-move-to-bookmarks"), true),
                ChildOf(menu),
                BookmarkMenuMessage(MoveFolderRequest {
                    uuid: uuid.to_string(),
                    parent: None,
                }),
            ));
        }
        for folder in FolderMenuRow::choices(folders) {
            if folder.entity == entity
                || FolderMenuRow::is_descendant(folder.entity, entity, folders)
            {
                continue;
            }
            self.commands.spawn((
                Entry::new(
                    locale.translate_with(
                        "layout-move-to",
                        &[("folder", TranslationValue::String(&folder.label))],
                    ),
                    true,
                ),
                ChildOf(menu),
                BookmarkMenuMessage(MoveFolderRequest {
                    uuid: uuid.to_string(),
                    parent: Some(folder.uuid.to_string()),
                }),
            ));
        }
        self.commands.spawn((Separator, ChildOf(menu)));
        self.commands.spawn((
            Entry::new(locale.translate("layout-remove-folder"), true),
            ChildOf(menu),
            BookmarkMenuMessage(RemoveFolderRequest {
                uuid: uuid.to_string(),
            }),
        ));
    }

    fn folders(&self) -> Vec<FolderMenuRow> {
        let mut folders = Vec::new();
        for (entity, uuid, name, _, _, _, folder, _, parent) in &self.entries {
            if !folder {
                continue;
            }
            folders.push(FolderMenuRow {
                entity,
                uuid: uuid.0.clone(),
                name: name
                    .map(|name| name.as_str())
                    .unwrap_or_default()
                    .to_string(),
                parent: parent.map(Relationship::get),
            });
        }
        folders
    }
}

impl FolderMenuRow {
    fn choices(folders: &[Self]) -> Vec<FolderChoice<'_>> {
        let mut choices = Vec::new();
        Self::append_choices(folders, None, "", &mut HashSet::new(), &mut choices);
        choices
    }

    fn append_choices<'a>(
        folders: &'a [Self],
        parent: Option<Entity>,
        prefix: &str,
        visited: &mut HashSet<Entity>,
        choices: &mut Vec<FolderChoice<'a>>,
    ) {
        for folder in folders.iter().filter(|folder| folder.parent == parent) {
            if !visited.insert(folder.entity) {
                continue;
            }
            let label = if prefix.is_empty() {
                folder.name.clone()
            } else {
                format!("{prefix} / {}", folder.name)
            };
            choices.push(FolderChoice {
                entity: folder.entity,
                uuid: folder.uuid.as_str(),
                label: label.clone(),
            });
            Self::append_choices(folders, Some(folder.entity), &label, visited, choices);
        }
    }

    fn is_descendant(candidate: Entity, ancestor: Entity, folders: &[Self]) -> bool {
        let mut current = Some(candidate);
        let mut visited = HashSet::new();
        while let Some(entity) = current {
            if !visited.insert(entity) {
                return false;
            }
            let Some(folder) = folders.iter().find(|folder| folder.entity == entity) else {
                return false;
            };
            let Some(parent) = folder.parent else {
                return false;
            };
            if parent == ancestor {
                return true;
            }
            current = Some(parent);
        }
        false
    }
}

#[derive(SystemParam)]
struct SimpleBookmarkMenu<'w, 's> {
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
    commands: Commands<'w, 's>,
}

impl SimpleBookmarkMenu<'_, '_> {
    fn root(&mut self, menu: Entity, locale: &Locale, webview: Entity) {
        self.commands.spawn((
            Entry::new(locale.translate("layout-new-folder"), true),
            ChildOf(menu),
            BookmarkMenuMessage(NewFolderInputRequest {
                webview,
                parent: None,
            }),
        ));
    }

    fn pin(&mut self, menu: Entity, locale: &Locale, uuid: &str) {
        let Some((_, _, _, Some(metadata), true, bookmarked, _, _, _)) =
            self.entries.iter().find(|(_, id, ..)| id.0 == uuid)
        else {
            return;
        };
        self.commands.spawn((
            Entry::new(locale.translate("common-open"), true),
            ChildOf(menu),
            BookmarkMenuMessage(OpenRequest {
                url: Some(metadata.url.clone()),
                policy: OpenPolicy::FocusExact,
            }),
        ));
        self.commands.spawn((
            Entry::new(locale.translate("layout-unpin-page"), true),
            ChildOf(menu),
            BookmarkMenuMessage(UnpinRequest {
                uuid: uuid.to_string(),
            }),
        ));
        if bookmarked {
            self.commands.spawn((Separator, ChildOf(menu)));
            self.commands.spawn((
                Entry::new(locale.translate("layout-remove-bookmark"), true),
                ChildOf(menu),
                BookmarkMenuMessage(RemoveRequest {
                    uuid: uuid.to_string(),
                }),
            ));
        }
    }
}

fn show(
    _non_send: NonSendMarker,
    mut reader: MessageReader<ShowBookmarkMenuRequest>,
    windows: Query<(Entity, &Window, Has<Active>), Without<vmux_ecs::TuiWindow>>,
    mut builder: BookmarkMenuBuilder,
    mut simple: SimpleBookmarkMenu,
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
        .appearance
        .as_deref()
        .map(|appearance| Locale::requested(Some(&appearance.locale)))
        .unwrap_or_else(Locale::current);
    let folders = builder.folders();
    let menu = builder.commands.spawn(ContextMenu::new(view_ptr)).id();
    match request.target.kind {
        BookmarkMenuKind::Root => simple.root(menu, &locale, request.webview),
        BookmarkMenuKind::Pin => {
            if let Some(uuid) = request.target.uuid {
                simple.pin(menu, &locale, &uuid);
            }
        }
        BookmarkMenuKind::Entry => {
            if let Some(uuid) = request.target.uuid {
                builder.entry(menu, &locale, &folders, &uuid, request.webview);
            }
        }
        BookmarkMenuKind::Folder => {
            if let Some(uuid) = request.target.uuid {
                builder.folder(
                    menu,
                    &locale,
                    &folders,
                    &uuid,
                    request.target.active_page,
                    request.webview,
                );
            }
        }
    }
}

struct FolderChoice<'a> {
    entity: Entity,
    uuid: &'a str,
    label: String,
}
