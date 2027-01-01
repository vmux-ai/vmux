use std::collections::HashSet;

use bevy_ecs::prelude::Entity;
use vmux_ecs::PageMetadata;
use vmux_i18n::{FormattedText, Locale, LocalizedText, TranslationValue};
use vmux_manifest::command::{
    CommandContext, MenuContribution, MenuResolveInput, MenuSection, MenuSurface, ResolvedMenu,
    When,
};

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

struct FolderChoices<'a>(&'a [FolderMenuRow]);

impl<'a> From<FolderChoices<'a>> for Vec<FolderChoice<'a>> {
    fn from(input: FolderChoices<'a>) -> Self {
        let mut choices = Vec::new();
        let mut visited = HashSet::new();
        let mut stack: Vec<(&FolderMenuRow, String)> = input
            .0
            .iter()
            .filter(|folder| folder.parent.is_none())
            .rev()
            .map(|folder| (folder, String::new()))
            .collect();
        while let Some((folder, prefix)) = stack.pop() {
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
            for child in input
                .0
                .iter()
                .filter(|child| child.parent == Some(folder.entity))
                .rev()
            {
                stack.push((child, label.clone()));
            }
        }
        choices
    }
}

struct FolderDescendant<'a> {
    candidate: Entity,
    ancestor: Entity,
    folders: &'a [FolderMenuRow],
}

impl From<FolderDescendant<'_>> for bool {
    fn from(check: FolderDescendant<'_>) -> Self {
        let mut current = Some(check.candidate);
        let mut visited = HashSet::new();
        while let Some(entity) = current {
            if !visited.insert(entity) {
                return false;
            }
            let Some(parent) = check
                .folders
                .iter()
                .find(|folder| folder.entity == entity)
                .and_then(|folder| folder.parent)
            else {
                return false;
            };
            if parent == check.ancestor {
                return true;
            }
            current = Some(parent);
        }
        false
    }
}

struct FolderMoves<'a> {
    folders: &'a [FolderMenuRow],
    scope: &'a str,
    prefix: &'a str,
    locale: &'a Locale,
    excluded_parent: Option<Entity>,
    excluded_subtree: Option<Entity>,
}

impl From<FolderMoves<'_>> for Vec<MenuContribution> {
    fn from(input: FolderMoves<'_>) -> Self {
        let mut out = Vec::new();
        let mut order = 1;
        for folder in Vec::<FolderChoice<'_>>::from(FolderChoices(input.folders)) {
            if input.excluded_parent == Some(folder.entity) {
                continue;
            }
            if let Some(ancestor) = input.excluded_subtree
                && (folder.entity == ancestor
                    || bool::from(FolderDescendant {
                        candidate: folder.entity,
                        ancestor,
                        folders: input.folders,
                    }))
            {
                continue;
            }
            let label = String::from(FormattedText(
                input.locale,
                "layout-move-to",
                &[("folder", TranslationValue::String(&folder.label))],
            ));
            out.push(MenuContribution {
                surface: MenuSurface::ContextMenu,
                scope: input.scope.to_string(),
                command_id: format!("{}{}", input.prefix, folder.uuid),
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
        out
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
                extra.extend(Vec::<MenuContribution>::from(FolderMoves {
                    folders,
                    scope: SCOPE_ENTRY,
                    prefix: MOVE_ENTRY_PREFIX,
                    locale,
                    excluded_parent: entry.parent,
                    excluded_subtree: None,
                }));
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
                extra.extend(Vec::<MenuContribution>::from(FolderMoves {
                    folders,
                    scope: SCOPE_FOLDER,
                    prefix: MOVE_FOLDER_PREFIX,
                    locale,
                    excluded_parent: None,
                    excluded_subtree: Some(entry.entity),
                }));
                SCOPE_FOLDER
            }
        };
        let resolved = ResolvedMenu::from(ScopeMenu {
            scope,
            extra: &extra,
            context: &context,
            locale,
        });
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

pub(super) struct ScopeMenu<'a> {
    pub(super) scope: &'a str,
    pub(super) extra: &'a [MenuContribution],
    pub(super) context: &'a CommandContext,
    pub(super) locale: &'a Locale,
}

impl From<ScopeMenu<'_>> for ResolvedMenu {
    fn from(input: ScopeMenu<'_>) -> Self {
        let rows = match input.scope {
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
                    scope: input.scope.to_string(),
                    command_id: command_id.to_string(),
                    section: MenuSection {
                        group: section.0.to_string(),
                        order: section.1,
                    },
                    order: section.2,
                    label_override: Some(String::from(LocalizedText(input.locale, message_id))),
                    when: when.and_then(|s| When::try_from(s).ok()),
                    disabled_when: disabled.and_then(|s| When::try_from(s).ok()),
                    ..Default::default()
                },
            )
            .collect();
        contributions.extend(input.extra.iter().cloned());
        let refs: Vec<&MenuContribution> = contributions.iter().collect();
        Self::from(MenuResolveInput {
            surface: MenuSurface::ContextMenu,
            scope: input.scope,
            definitions: &[],
            contributions: &refs,
            keymap: None,
            context: input.context,
            locale: input.locale,
            include_default_definitions: false,
            excluded_command_ids: &[],
        })
    }
}
