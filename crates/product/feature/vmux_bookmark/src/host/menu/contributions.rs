use std::collections::HashSet;

use bevy_ecs::prelude::Entity;
use vmux_ecs::PageMetadata;
use vmux_feature::command::{
    CommandContext, MenuContribution, MenuResolveInput, MenuSection, MenuSurface, ResolvedMenu,
    When,
};
use vmux_i18n::{Locale, TranslationValue};

use crate::BookmarkMenuKind;

use super::ShowBookmarkMenuRequest;

pub(super) const SCOPE_ROOT: &str = "bookmark.root";
pub(super) const SCOPE_PIN: &str = "bookmark.pin";
pub(super) const SCOPE_ENTRY: &str = "bookmark.entry";
pub(super) const SCOPE_FOLDER: &str = "bookmark.folder";
pub(super) const MOVE_ENTRY_PREFIX: &str = "bookmark.move:";
pub(super) const MOVE_FOLDER_PREFIX: &str = "bookmark.move_folder:";

#[derive(Clone)]
pub(super) struct FolderMenuRow {
    pub(super) entity: Entity,
    pub(super) uuid: String,
    pub(super) name: String,
    pub(super) parent: Option<Entity>,
}

pub(super) struct FolderChoice<'a> {
    pub(super) entity: Entity,
    pub(super) uuid: &'a str,
    pub(super) label: String,
}

pub(super) struct BookmarkMenuPayload {
    pub(super) webview: Entity,
    pub(super) uuid: String,
    pub(super) url: String,
    pub(super) collapsed: bool,
    pub(super) active_page: Option<PageMetadata>,
}

pub(super) struct EntrySnapshot {
    pub(super) entity: Entity,
    pub(super) url: Option<String>,
    pub(super) pinned: bool,
    pub(super) bookmarked: bool,
    pub(super) folder: bool,
    pub(super) collapsed: bool,
    pub(super) parent: Option<Entity>,
}

impl FolderMenuRow {
    pub(super) fn choices(folders: &[Self]) -> Vec<FolderChoice<'_>> {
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

    pub(super) fn is_descendant(candidate: Entity, ancestor: Entity, folders: &[Self]) -> bool {
        let mut current = Some(candidate);
        let mut visited = HashSet::new();
        while let Some(entity) = current {
            if !visited.insert(entity) {
                return false;
            }
            let Some(parent) = folders
                .iter()
                .find(|folder| folder.entity == entity)
                .and_then(|folder| folder.parent)
            else {
                return false;
            };
            if parent == ancestor {
                return true;
            }
            current = Some(parent);
        }
        false
    }

    pub(super) fn append_moves(
        folders: &[Self],
        out: &mut Vec<MenuContribution>,
        scope: &str,
        prefix: &str,
        locale: &Locale,
        include: impl Fn(&FolderChoice<'_>) -> bool,
    ) {
        let mut order = 1;
        for folder in Self::choices(folders) {
            if !include(&folder) {
                continue;
            }
            let label = locale.translate_with(
                "layout-move-to",
                &[("folder", TranslationValue::String(&folder.label))],
            );
            out.push(MenuContribution {
                surface: MenuSurface::ContextMenu,
                scope: scope.to_string(),
                command_id: format!("{prefix}{}", folder.uuid),
                section: MenuSection {
                    group: "move".to_string(),
                    order: 10,
                },
                order,
                label_override: Some(label),
                ..Default::default()
            });
            order += 1;
        }
    }
}

pub(super) struct BookmarkMenuPlan {
    pub(super) resolved: ResolvedMenu,
    pub(super) payload: BookmarkMenuPayload,
}

impl
    TryFrom<(
        &ShowBookmarkMenuRequest,
        Option<EntrySnapshot>,
        &[FolderMenuRow],
        &Locale,
    )> for BookmarkMenuPlan
{
    type Error = ();

    fn try_from(
        (request, snapshot, folders, locale): (
            &ShowBookmarkMenuRequest,
            Option<EntrySnapshot>,
            &[FolderMenuRow],
            &Locale,
        ),
    ) -> Result<Self, ()> {
        let mut context = CommandContext::default();
        let mut extra = Vec::new();
        let mut payload = BookmarkMenuPayload {
            webview: request.webview,
            uuid: request.target.uuid.clone().unwrap_or_default(),
            url: String::new(),
            collapsed: false,
            active_page: None,
        };
        let scope = match request.target.kind {
            BookmarkMenuKind::Root => SCOPE_ROOT,
            BookmarkMenuKind::Pin => {
                let entry = snapshot.ok_or(())?;
                payload.url = entry.url.filter(|_| entry.pinned).ok_or(())?;
                if entry.bookmarked {
                    context.keys.insert("bookmark.bookmarked".to_string());
                }
                SCOPE_PIN
            }
            BookmarkMenuKind::Entry => {
                let entry = snapshot.ok_or(())?;
                payload.url = entry.url.filter(|_| entry.bookmarked).ok_or(())?;
                if entry.pinned {
                    context.keys.insert("bookmark.pinned".to_string());
                }
                if entry.parent.is_some() {
                    context.keys.insert("bookmark.nested".to_string());
                }
                FolderMenuRow::append_moves(
                    folders,
                    &mut extra,
                    SCOPE_ENTRY,
                    MOVE_ENTRY_PREFIX,
                    locale,
                    |folder| entry.parent != Some(folder.entity),
                );
                SCOPE_ENTRY
            }
            BookmarkMenuKind::Folder => {
                let entry = snapshot.filter(|item| item.folder).ok_or(())?;
                payload.collapsed = entry.collapsed;
                payload.active_page = request.target.active_page.clone();
                if entry.collapsed {
                    context.keys.insert("folder.collapsed".to_string());
                }
                if entry.parent.is_some() {
                    context.keys.insert("bookmark.nested".to_string());
                }
                if payload.active_page.is_some() {
                    context.keys.insert("page.active".to_string());
                }
                FolderMenuRow::append_moves(
                    folders,
                    &mut extra,
                    SCOPE_FOLDER,
                    MOVE_FOLDER_PREFIX,
                    locale,
                    |folder| {
                        folder.entity != entry.entity
                            && !FolderMenuRow::is_descendant(folder.entity, entry.entity, folders)
                    },
                );
                SCOPE_FOLDER
            }
        };
        let resolved = Self::resolve_scope(scope, &extra, &context, locale);
        Ok(Self { resolved, payload })
    }
}

type ScopeRow = (
    &'static str,
    &'static str,
    (&'static str, i32, i32),
    (Option<&'static str>, Option<&'static str>),
);

const ROOT_ROWS: &[ScopeRow] = &[(
    "bookmark.new_folder",
    "layout-new-folder",
    ("primary", 0, 0),
    (None, None),
)];

const PIN_ROWS: &[ScopeRow] = &[
    (
        "bookmark.open",
        "common-open",
        ("primary", 0, 0),
        (None, None),
    ),
    (
        "bookmark.unpin",
        "layout-unpin-page",
        ("primary", 0, 1),
        (None, None),
    ),
    (
        "bookmark.remove",
        "layout-remove-bookmark",
        ("danger", 20, 0),
        (Some("bookmark.bookmarked"), None),
    ),
];

const ENTRY_ROWS: &[ScopeRow] = &[
    (
        "bookmark.open",
        "common-open",
        ("primary", 0, 0),
        (None, None),
    ),
    (
        "bookmark.rename",
        "common-rename",
        ("primary", 0, 1),
        (None, None),
    ),
    (
        "bookmark.unpin",
        "layout-unpin-page",
        ("primary", 0, 2),
        (Some("bookmark.pinned"), None),
    ),
    (
        "bookmark.pin",
        "layout-pin",
        ("primary", 0, 2),
        (Some("!bookmark.pinned"), None),
    ),
    (
        "bookmark.move_root",
        "layout-move-to-bookmarks",
        ("move", 10, 0),
        (Some("bookmark.nested"), None),
    ),
    (
        "bookmark.remove",
        "common-remove",
        ("danger", 20, 0),
        (None, None),
    ),
];

const FOLDER_ROWS: &[ScopeRow] = &[
    (
        "bookmark.toggle_folder",
        "common-expand",
        ("primary", 0, 0),
        (Some("folder.collapsed"), None),
    ),
    (
        "bookmark.toggle_folder",
        "common-collapse",
        ("primary", 0, 0),
        (Some("!folder.collapsed"), None),
    ),
    (
        "bookmark.add_current",
        "layout-bookmark-current-page",
        ("primary", 0, 1),
        (None, Some("!page.active")),
    ),
    (
        "bookmark.new_folder",
        "layout-new-folder",
        ("primary", 0, 2),
        (None, None),
    ),
    (
        "bookmark.rename_folder",
        "layout-rename-folder",
        ("primary", 0, 3),
        (None, None),
    ),
    (
        "bookmark.move_folder_root",
        "layout-move-to-bookmarks",
        ("move", 10, 0),
        (Some("bookmark.nested"), None),
    ),
    (
        "bookmark.remove_folder",
        "layout-remove-folder",
        ("danger", 20, 0),
        (None, None),
    ),
];

impl BookmarkMenuPlan {
    pub(super) fn resolve_scope(
        scope: &str,
        extra: &[MenuContribution],
        context: &CommandContext,
        locale: &Locale,
    ) -> ResolvedMenu {
        let rows = match scope {
            SCOPE_ROOT => ROOT_ROWS,
            SCOPE_PIN => PIN_ROWS,
            SCOPE_ENTRY => ENTRY_ROWS,
            SCOPE_FOLDER => FOLDER_ROWS,
            _ => &[],
        };
        let mut contributions: Vec<MenuContribution> = rows
            .iter()
            .map(
                |&(command_id, message_id, section, (when, disabled))| MenuContribution {
                    surface: MenuSurface::ContextMenu,
                    scope: scope.to_string(),
                    command_id: command_id.to_string(),
                    section: MenuSection {
                        group: section.0.to_string(),
                        order: section.1,
                    },
                    order: section.2,
                    label_override: Some(locale.translate(message_id)),
                    when: when.and_then(When::parse),
                    disabled_when: disabled.and_then(When::parse),
                    ..Default::default()
                },
            )
            .collect();
        contributions.extend(extra.iter().cloned());
        let refs: Vec<&MenuContribution> = contributions.iter().collect();
        ResolvedMenu::from(MenuResolveInput {
            surface: MenuSurface::ContextMenu,
            scope,
            definitions: &[],
            contributions: &refs,
            keymap: None,
            context,
            locale,
            include_default_definitions: false,
            excluded_command_ids: &[],
        })
    }
}
