use std::collections::HashSet;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_api::protocol::ProcessId;
use vmux_ecs::event::TerminalUiState;
use vmux_ecs::{Active, Order, PageIdentity, PageMetadata, UiState};
use vmux_history::LastActivatedAt;
use vmux_layout::pane::{DisplayPanesOverlay, Pane, PaneSplit, SynchronizePanes};
use vmux_layout::presentation::Retiring;
use vmux_layout::space::{Space, SpaceId};
use vmux_layout::stack::Stack;
use vmux_layout::tab::Tab;
use vmux_terminal::{ProcessExited, Terminal};

use super::types::{FindWindowEntry, TreeEntry, TreeEntryKind};

type TreeTabQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Tab,
        &'static LastActivatedAt,
        Option<&'static ChildOf>,
        Option<&'static Order>,
    ),
    (With<Tab>, Without<Retiring>),
>;

type TreeTerminalQuery<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static ProcessId>,
        Option<&'static UiState<TerminalUiState>>,
        Option<&'static PageIdentity>,
        Option<&'static PageMetadata>,
        Option<&'static vmux_ecs::Cwd>,
        Has<ProcessExited>,
    ),
    With<Terminal>,
>;

#[derive(SystemParam)]
pub(crate) struct WorkspaceNodeReader<'w, 's> {
    spaces: Query<'w, 's, (Entity, &'static SpaceId, Has<Active>), With<Space>>,
    tabs: TreeTabQuery<'w, 's>,
    children: Query<'w, 's, &'static Children>,
    panes: Query<'w, 's, (Has<PaneSplit>, Option<&'static LastActivatedAt>), With<Pane>>,
    stacks: Query<'w, 's, &'static LastActivatedAt, (With<Stack>, Without<Retiring>)>,
    terminals: TreeTerminalQuery<'w, 's>,
    metadata: Query<'w, 's, &'static PageMetadata>,
}

impl WorkspaceNodeReader<'_, '_> {
    pub(crate) fn active_tab(&self) -> Option<Entity> {
        let active_space = self
            .spaces
            .iter()
            .find(|(_, _, active)| *active)
            .map(|(entity, _, _)| entity);
        self.tabs
            .iter()
            .filter(|(_, _, _, parent, _)| {
                active_space.is_none() || parent.is_some_and(|p| Some(p.parent()) == active_space)
            })
            .max_by_key(|(_, _, ts, _, _)| ts.0)
            .map(|(entity, _, _, _, _)| entity)
    }

    pub(crate) fn collect_leaves(&self, root: Entity, out: &mut Vec<Entity>) {
        if let Ok((is_split, _)) = self.panes.get(root)
            && !is_split
        {
            out.push(root);
            return;
        }
        let Ok(children) = self.children.get(root) else {
            return;
        };
        for child in children.iter() {
            self.collect_leaves(child, out);
        }
    }

    fn focused_pane_in(&self, tab: Entity) -> Option<Entity> {
        let mut leaves = Vec::new();
        self.collect_leaves(tab, &mut leaves);
        leaves.into_iter().max_by_key(|&leaf| {
            self.panes
                .get(leaf)
                .ok()
                .and_then(|(_, ts)| ts)
                .map_or(0, |t| t.0)
        })
    }

    fn active_stack_of(&self, pane: Entity) -> Option<Entity> {
        let children = self.children.get(pane).ok()?;
        children
            .iter()
            .filter_map(|child| self.stacks.get(child).ok().map(|ts| (child, ts.0)))
            .max_by_key(|(_, ts)| *ts)
            .map(|(stack, _)| stack)
    }

    fn terminal_of(&self, stack: Entity) -> Option<Entity> {
        let children = self.children.get(stack).ok()?;
        children
            .iter()
            .find(|&child| self.terminals.contains(child))
    }

    fn sorted_space_tabs(&self, space: Entity) -> Vec<(Entity, String, String)> {
        let mut tabs: Vec<(Entity, String, String, u32)> = self
            .tabs
            .iter()
            .filter(|(_, _, _, parent, _)| parent.is_some_and(|p| p.parent() == space))
            .map(|(e, tab, _, _, order)| {
                let label = if tab.name.is_empty() {
                    "Tab".to_string()
                } else {
                    tab.name.clone()
                };
                (
                    e,
                    label,
                    tab.startup_dir.clone().unwrap_or_default(),
                    order.map_or(u32::MAX, |o| o.0),
                )
            })
            .collect();
        tabs.sort_by_key(|(e, _, _, order)| (*order, e.to_bits()));
        tabs.into_iter()
            .map(|(e, label, dir, _)| (e, label, dir))
            .collect()
    }
}

#[derive(SystemParam)]
pub(crate) struct PaneMetadataReader<'w, 's> {
    nodes: WorkspaceNodeReader<'w, 's>,
}

impl PaneMetadataReader<'_, '_> {
    fn pane_info(&self, pane: Entity) -> (String, String, String, Vec<String>) {
        let Some(stack) = self.nodes.active_stack_of(pane) else {
            return ("Pane".to_string(), String::new(), String::new(), Vec::new());
        };
        if let Some(terminal) = self.nodes.terminal_of(stack)
            && let Ok((_, ui, identity, meta, cwd, _)) = self.nodes.terminals.get(terminal)
        {
            let title = identity
                .and_then(|id| id.title.clone())
                .filter(|t| !t.is_empty())
                .or_else(|| meta.map(|m| m.title.clone()))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "Terminal".to_string());
            let url = meta.map(|m| m.url.clone()).unwrap_or_default();
            let cwd_str = cwd
                .map(|c| c.0.to_string_lossy().into_owned())
                .unwrap_or_default();
            let preview = ui
                .and_then(|state| vmux_ecs::UiStateOps(state).current())
                .map(|state| {
                    state
                        .viewport
                        .rows
                        .iter()
                        .rev()
                        .filter_map(|(_, line)| {
                            let text: String = line.spans.iter().map(|s| s.text.as_str()).collect();
                            let trimmed = text.trim();
                            (!trimmed.is_empty()).then(|| trimmed.to_string())
                        })
                        .take(3)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect()
                })
                .unwrap_or_default();
            return (title, url, cwd_str, preview);
        }
        if let Ok(meta) = self.nodes.metadata.get(stack) {
            let title = if meta.title.is_empty() {
                meta.url.clone()
            } else {
                meta.title.clone()
            };
            return (title, meta.url.clone(), String::new(), Vec::new());
        }
        ("Pane".to_string(), String::new(), String::new(), Vec::new())
    }
}

#[derive(SystemParam)]
pub(crate) struct PowerOverlayState<'w, 's> {
    nodes: WorkspaceNodeReader<'w, 's>,
    sync_panes: Query<'w, 's, (), With<SynchronizePanes>>,
    display_panes: Query<'w, 's, &'static DisplayPanesOverlay>,
}

impl PowerOverlayState<'_, '_> {
    pub(crate) fn is_synchronized(&self) -> bool {
        self.nodes
            .active_tab()
            .is_some_and(|tab| self.sync_panes.contains(tab))
    }

    pub(crate) fn active_display_panes(&self) -> Option<Vec<Entity>> {
        self.nodes
            .active_tab()
            .and_then(|tab| self.display_panes.get(tab).ok())
            .map(|overlay| overlay.panes.clone())
    }

    pub(crate) fn live_terminals(&self) -> Vec<(Entity, ProcessId)> {
        let Some(tab) = self.nodes.active_tab() else {
            return Vec::new();
        };
        let mut leaves = Vec::new();
        self.nodes.collect_leaves(tab, &mut leaves);
        let mut out = Vec::new();
        for pane in leaves {
            let Some(stack) = self.nodes.active_stack_of(pane) else {
                continue;
            };
            let Some(terminal) = self.nodes.terminal_of(stack) else {
                continue;
            };
            let Ok((Some(pid), _, _, _, _, exited)) = self.nodes.terminals.get(terminal) else {
                continue;
            };
            if !exited {
                out.push((terminal, *pid));
            }
        }
        out
    }
}

#[derive(SystemParam)]
pub(crate) struct WorkspaceTreeQuery<'w, 's> {
    meta: PaneMetadataReader<'w, 's>,
}

impl WorkspaceTreeQuery<'_, '_> {
    pub(crate) fn entries(&self, collapsed: &HashSet<Entity>) -> Vec<TreeEntry> {
        let nodes = &self.meta.nodes;
        let active_tab = nodes.active_tab();
        let mut spaces: Vec<(Entity, String, bool)> = nodes
            .spaces
            .iter()
            .map(|(entity, id, active)| (entity, id.0.clone(), active))
            .collect();
        spaces.sort_by(|a, b| a.1.cmp(&b.1));
        let mut entries = Vec::new();
        for (space, space_name, space_active) in spaces {
            let space_tabs = nodes.sorted_space_tabs(space);
            let space_collapsed = collapsed.contains(&space);
            entries.push(TreeEntry {
                kind: TreeEntryKind::Space {
                    space,
                    tab_count: space_tabs.len(),
                    collapsed: space_collapsed,
                },
                label: space_name.clone(),
                detail: format!("{} tabs", space_tabs.len()),
                active: space_active,
                preview: Vec::new(),
            });
            if space_collapsed {
                continue;
            }
            for (tab, tab_name, _) in space_tabs {
                let mut leaves = Vec::new();
                nodes.collect_leaves(tab, &mut leaves);
                let focused_pane = nodes.focused_pane_in(tab);
                let tab_collapsed = collapsed.contains(&tab);
                let tab_preview = focused_pane
                    .map(|p| self.meta.pane_info(p).3)
                    .unwrap_or_default();
                entries.push(TreeEntry {
                    kind: TreeEntryKind::Tab {
                        space,
                        tab,
                        pane_count: leaves.len(),
                        collapsed: tab_collapsed,
                    },
                    label: tab_name,
                    detail: format!("{} panes", leaves.len()),
                    active: space_active && active_tab == Some(tab),
                    preview: tab_preview,
                });
                if tab_collapsed {
                    continue;
                }
                for pane in leaves {
                    let (title, url, cwd, preview) = self.meta.pane_info(pane);
                    let detail = if !cwd.is_empty() { cwd } else { url };
                    entries.push(TreeEntry {
                        kind: TreeEntryKind::Pane { space, tab, pane },
                        label: title,
                        detail,
                        active: space_active
                            && active_tab == Some(tab)
                            && focused_pane == Some(pane),
                        preview,
                    });
                }
            }
        }
        entries
    }
}

#[derive(SystemParam)]
pub(crate) struct WorkspaceWindowQuery<'w, 's> {
    meta: PaneMetadataReader<'w, 's>,
}

impl WorkspaceWindowQuery<'_, '_> {
    pub(crate) fn entries(&self, query: &str) -> Vec<FindWindowEntry> {
        let nodes = &self.meta.nodes;
        let needle = query.trim().to_ascii_lowercase();
        let active_tab = nodes.active_tab();
        let mut spaces: Vec<(Entity, String, bool)> = nodes
            .spaces
            .iter()
            .map(|(entity, id, active)| (entity, id.0.clone(), active))
            .collect();
        spaces.sort_by(|a, b| a.1.cmp(&b.1));
        let mut results = Vec::new();
        for (space, space_name, space_active) in spaces {
            for (tab, tab_name, tab_dir) in nodes.sorted_space_tabs(space) {
                let mut leaves = Vec::new();
                nodes.collect_leaves(tab, &mut leaves);
                let focused_pane = nodes.focused_pane_in(tab);
                for pane in leaves {
                    let (title, url, cwd, _) = self.meta.pane_info(pane);
                    let haystack = format!("{space_name} {tab_name} {title} {url} {cwd} {tab_dir}")
                        .to_ascii_lowercase();
                    if !needle.is_empty() && !haystack.contains(&needle) {
                        continue;
                    }
                    let detail = if !cwd.is_empty() {
                        cwd
                    } else if !url.is_empty() {
                        url
                    } else {
                        tab_dir.clone()
                    };
                    results.push(FindWindowEntry {
                        space,
                        tab,
                        pane,
                        space_name: space_name.clone(),
                        tab_name: tab_name.clone(),
                        title,
                        detail,
                        active: space_active
                            && active_tab == Some(tab)
                            && focused_pane == Some(pane),
                    });
                }
            }
        }
        results
    }
}
