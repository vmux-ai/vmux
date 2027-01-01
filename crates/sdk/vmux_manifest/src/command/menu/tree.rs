use vmux_i18n::{Locale, LocalizedText};

use super::{MenuSection, MenuSurface, ResolvedMenuItem, ResolvedMenuItemKind};

#[derive(Default)]
pub(super) struct TreeNode {
    entries: Vec<TreeEntry>,
    submenus: Vec<SubmenuNode>,
}

struct TreeEntry {
    section: MenuSection,
    order: i32,
    sequence: usize,
    item: ResolvedMenuItem,
    nested: Option<TreeNode>,
}

struct SubmenuNode {
    key: String,
    label: String,
    message_id: Option<String>,
    section: MenuSection,
    order: i32,
    sequence: usize,
    tree: TreeNode,
}

#[derive(Clone, Copy)]
pub(super) struct TreeLocales<'a> {
    pub(super) english: &'a Locale,
    pub(super) locale: &'a Locale,
}

pub(super) struct TreeInsert<'a> {
    pub(super) surface: MenuSurface,
    pub(super) path: &'a [String],
    pub(super) path_message_ids: &'a [String],
    pub(super) section: MenuSection,
    pub(super) order: i32,
    pub(super) sequence: usize,
}

impl<'a> From<(TreeLocales<'a>, Vec<(TreeInsert<'a>, ResolvedMenuItem)>)> for TreeNode {
    fn from(
        (locales, inserts): (TreeLocales<'a>, Vec<(TreeInsert<'a>, ResolvedMenuItem)>),
    ) -> Self {
        let mut root = Self::default();
        for (insert, item) in inserts {
            let mut current = &mut root;
            let path = if insert.surface == MenuSurface::CommandPalette {
                &[][..]
            } else {
                insert.path
            };
            for (index, segment) in path.iter().enumerate() {
                let message_id = GroupMessageId::from((
                    segment.as_str(),
                    index,
                    insert.path_message_ids,
                    locales.english,
                ))
                .0;
                let label = match &message_id {
                    Some(id) => String::from(LocalizedText(locales.locale, id)),
                    None => segment.clone(),
                };
                let position = current
                    .submenus
                    .iter()
                    .position(|submenu| submenu.key == *segment);
                let next_index = match position {
                    Some(existing) => existing,
                    None => {
                        current.submenus.push(SubmenuNode {
                            key: segment.clone(),
                            label,
                            message_id,
                            section: MenuSection::default(),
                            order: 0,
                            sequence: insert.sequence,
                            tree: Self::default(),
                        });
                        current.submenus.len() - 1
                    }
                };
                current = &mut current.submenus[next_index].tree;
            }
            current.entries.push(TreeEntry {
                section: insert.section,
                order: insert.order,
                sequence: insert.sequence,
                item,
                nested: None,
            });
        }
        root
    }
}

pub(super) struct FlattenedMenu(pub(super) Vec<ResolvedMenuItem>);

impl From<TreeNode> for FlattenedMenu {
    fn from(root: TreeNode) -> Self {
        let mut items = Vec::new();
        let mut stack: Vec<(Option<usize>, TreeNode)> = vec![(None, root)];
        while let Some((parent, node)) = stack.pop() {
            let mut combined = node.entries;
            for submenu in node.submenus {
                let mut check = vec![&submenu.tree];
                let mut has_commands = false;
                while let Some(candidate) = check.pop() {
                    if !candidate.entries.is_empty() {
                        has_commands = true;
                        break;
                    }
                    check.extend(candidate.submenus.iter().map(|child| &child.tree));
                }
                if !has_commands {
                    continue;
                }
                combined.push(TreeEntry {
                    section: submenu.section,
                    order: submenu.order,
                    sequence: submenu.sequence,
                    item: ResolvedMenuItem {
                        kind: ResolvedMenuItemKind::Submenu,
                        parent,
                        command_id: String::new(),
                        label: submenu.label.clone(),
                        full_label: submenu.label,
                        message_id: submenu.message_id,
                        accelerator: None,
                        shortcut_label: String::new(),
                        icon: None,
                        enabled: true,
                        checked: None,
                        section: String::new(),
                    },
                    nested: Some(submenu.tree),
                });
            }
            combined.sort_by(|left, right| {
                left.section
                    .order
                    .cmp(&right.section.order)
                    .then_with(|| left.section.group.cmp(&right.section.group))
                    .then_with(|| left.order.cmp(&right.order))
                    .then_with(|| left.sequence.cmp(&right.sequence))
            });

            let mut last_section: Option<(i32, String)> = None;
            let mut wrote_any = false;
            let mut pending_children = Vec::new();
            for mut entry in combined {
                let current_section = (entry.section.order, entry.section.group);
                if wrote_any
                    && let Some(previous) = &last_section
                    && *previous != current_section
                {
                    items.push(ResolvedMenuItem {
                        kind: ResolvedMenuItemKind::Separator,
                        parent,
                        command_id: String::new(),
                        label: String::new(),
                        full_label: String::new(),
                        message_id: None,
                        accelerator: None,
                        shortcut_label: String::new(),
                        icon: None,
                        enabled: false,
                        checked: None,
                        section: String::new(),
                    });
                }
                entry.item.parent = parent;
                let index = items.len();
                items.push(entry.item);
                if let Some(nested) = entry.nested {
                    pending_children.push((Some(index), nested));
                }
                wrote_any = true;
                last_section = Some(current_section);
            }
            for child in pending_children.into_iter().rev() {
                stack.push(child);
            }
        }
        Self(items)
    }
}

struct GroupMessageId(Option<String>);

impl From<(&str, usize, &[String], &Locale)> for GroupMessageId {
    fn from((segment, index, explicit_ids, english): (&str, usize, &[String], &Locale)) -> Self {
        if let Some(explicit) = explicit_ids
            .get(index)
            .map(|id| id.trim())
            .filter(|id| !id.is_empty())
        {
            return Self(Some(explicit.to_string()));
        }
        let kebab = segment
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect::<Vec<_>>()
            .join("-");
        let primary = if index == 0 {
            format!("menu-{kebab}")
        } else {
            format!("command-group-{kebab}")
        };
        if String::from(LocalizedText(english, &primary)) != primary {
            return Self(Some(primary));
        }
        if index > 0 {
            let fallback = format!("menu-{kebab}");
            if String::from(LocalizedText(english, &fallback)) != fallback {
                return Self(Some(fallback));
            }
        }
        Self(None)
    }
}
