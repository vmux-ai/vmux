use std::collections::HashSet;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::ProcessId;
use vmux_contract::event::TerminalUiState;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::{Active, Order, PageIdentity, PageMetadata, UiState};
use vmux_layout::pane::{DisplayPanesOverlay, Pane, PaneSplit, SynchronizePanes};
use vmux_layout::presentation::Retiring;
use vmux_layout::space::{Space, SpaceId};
use vmux_layout::stack::Stack;
use vmux_layout::tab::Tab;
use vmux_terminal::{ProcessExited, Terminal};

use super::types::{FindWindowEntry, TreeEntry, TreeEntryKind};

#[derive(SystemParam)]
pub(crate) struct PowerOverlayState<'w, 's> {
    spaces: Query<'w, 's, (Entity, &'static SpaceId, Has<Active>), With<Space>>,
    tabs: Query<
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
    >,
    children: Query<'w, 's, &'static Children>,
    panes: Query<'w, 's, (Has<PaneSplit>, Option<&'static LastActivatedAt>), With<Pane>>,
    stacks: Query<'w, 's, &'static LastActivatedAt, (With<Stack>, Without<Retiring>)>,
    terminals: Query<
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
    >,
    metadata: Query<'w, 's, &'static PageMetadata>,
    sync_panes: Query<'w, 's, (), With<SynchronizePanes>>,
    display_panes: Query<'w, 's, &'static DisplayPanesOverlay>,
}

impl PowerOverlayState<'_, '_> {
    pub(crate) fn is_synchronized(&self) -> bool {
        self.active_tab()
            .is_some_and(|tab| self.sync_panes.contains(tab))
    }

    pub(crate) fn active_display_panes(&self) -> Option<Vec<Entity>> {
        self.active_tab()
            .and_then(|tab| self.display_panes.get(tab).ok())
            .map(|overlay| overlay.panes.clone())
    }

    pub(crate) fn live_terminals(&self) -> Vec<(Entity, ProcessId)> {
        let Some(tab) = self.active_tab() else {
            return Vec::new();
        };
        let mut leaves = Vec::new();
        self.collect_leaves(tab, &mut leaves);
        let mut out = Vec::new();
        for pane in leaves {
            let Some(stack) = self.active_stack_of(pane) else {
                continue;
            };
            let Some(terminal) = self.terminal_of(stack) else {
                continue;
            };
            let Ok((Some(pid), _, _, _, _, exited)) = self.terminals.get(terminal) else {
                continue;
            };
            if !exited {
                out.push((terminal, *pid));
            }
        }
        out
    }

    pub(crate) fn active_tab(&self) -> Option<Entity> {
        let space = self.spaces.iter().find(|(_, _, a)| *a).map(|(e, _, _)| e);
        self.tabs
            .iter()
            .filter(|(_, _, _, p, _)| {
                space.is_none() || p.is_some_and(|p| Some(p.parent()) == space)
            })
            .max_by_key(|(_, _, ts, _, _)| ts.0)
            .map(|(e, _, _, _, _)| e)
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
        self.children
            .get(pane)
            .ok()?
            .iter()
            .filter_map(|c| self.stacks.get(c).ok().map(|ts| (c, ts.0)))
            .max_by_key(|(_, ts)| *ts)
            .map(|(s, _)| s)
    }

    fn terminal_of(&self, stack: Entity) -> Option<Entity> {
        self.children
            .get(stack)
            .ok()?
            .iter()
            .find(|&c| self.terminals.contains(c))
    }
}

struct SpaceTabsQuery<'a, 'w, 's>(&'a PowerOverlayState<'w, 's>, Entity);

impl From<SpaceTabsQuery<'_, '_, '_>> for Vec<(Entity, String, String)> {
    fn from(SpaceTabsQuery(state, space): SpaceTabsQuery<'_, '_, '_>) -> Self {
        let mut tabs: Vec<_> = state
            .tabs
            .iter()
            .filter(|(_, _, _, parent, _)| parent.is_some_and(|p| p.parent() == space))
            .map(|(e, tab, _, _, order)| {
                let label = if tab.name.is_empty() {
                    "Tab"
                } else {
                    &tab.name
                };
                let dir = tab.startup_dir.clone().unwrap_or_default();
                (order.map_or(u32::MAX, |o| o.0), e, label.to_string(), dir)
            })
            .collect();
        tabs.sort_by_key(|(order, e, _, _)| (*order, e.to_bits()));
        tabs.into_iter().map(|(_, e, l, d)| (e, l, d)).collect()
    }
}

struct PaneSummaryQuery<'a, 'w, 's>(&'a PowerOverlayState<'w, 's>, Entity);

impl From<PaneSummaryQuery<'_, '_, '_>> for (String, String, String) {
    fn from(PaneSummaryQuery(state, pane): PaneSummaryQuery<'_, '_, '_>) -> Self {
        let Some(stack) = state.active_stack_of(pane) else {
            return ("Pane".into(), String::new(), String::new());
        };
        if let Some(terminal) = state.terminal_of(stack)
            && let Ok((_, _, id, meta, cwd, _)) = state.terminals.get(terminal)
        {
            let title = id
                .and_then(|id| id.title.as_deref())
                .filter(|t| !t.is_empty())
                .or_else(|| meta.map(|m| m.title.as_str()).filter(|t| !t.is_empty()))
                .unwrap_or("Terminal");
            let url = meta.map(|m| m.url.clone()).unwrap_or_default();
            let cwd = cwd
                .map(|c| c.0.to_string_lossy().into_owned())
                .unwrap_or_default();
            return (title.into(), url, cwd);
        }
        if let Ok(meta) = state.metadata.get(stack) {
            let title = if meta.title.is_empty() {
                &meta.url
            } else {
                &meta.title
            };
            return (title.clone(), meta.url.clone(), String::new());
        }
        ("Pane".into(), String::new(), String::new())
    }
}

pub(crate) struct WorkspaceTreeQuery<'a, 'w, 's>(
    pub(crate) &'a PowerOverlayState<'w, 's>,
    pub(crate) &'a HashSet<Entity>,
);

impl From<WorkspaceTreeQuery<'_, '_, '_>> for Vec<TreeEntry> {
    fn from(WorkspaceTreeQuery(nodes, collapsed): WorkspaceTreeQuery<'_, '_, '_>) -> Self {
        let pane_preview = |pane: Entity| {
            let Some(stack) = nodes.active_stack_of(pane) else {
                return Vec::new();
            };
            let Some(terminal) = nodes.terminal_of(stack) else {
                return Vec::new();
            };
            let Ok((_, ui, _, _, _, _)) = nodes.terminals.get(terminal) else {
                return Vec::new();
            };
            let mut lines: Vec<String> = ui
                .and_then(|state| state.retained.as_ref())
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
                        .collect()
                })
                .unwrap_or_default();
            lines.reverse();
            lines
        };
        let active_tab = nodes.active_tab();
        let mut spaces: Vec<(Entity, String, bool)> = nodes
            .spaces
            .iter()
            .map(|(entity, id, active)| (entity, id.0.clone(), active))
            .collect();
        spaces.sort_by(|a, b| a.1.cmp(&b.1));
        let mut entries = Vec::new();
        for (space, space_name, space_active) in spaces {
            let space_tabs = Vec::<(Entity, String, String)>::from(SpaceTabsQuery(nodes, space));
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
                let tab_preview = focused_pane.map(pane_preview).unwrap_or_default();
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
                    let (title, url, cwd) =
                        <(String, String, String)>::from(PaneSummaryQuery(nodes, pane));
                    let detail = if !cwd.is_empty() { cwd } else { url };
                    entries.push(TreeEntry {
                        kind: TreeEntryKind::Pane { space, tab, pane },
                        label: title,
                        detail,
                        active: space_active
                            && active_tab == Some(tab)
                            && focused_pane == Some(pane),
                        preview: pane_preview(pane),
                    });
                }
            }
        }
        entries
    }
}

pub(crate) struct WorkspaceWindowQuery<'a, 'w, 's>(
    pub(crate) &'a PowerOverlayState<'w, 's>,
    pub(crate) &'a str,
);

impl From<WorkspaceWindowQuery<'_, '_, '_>> for Vec<FindWindowEntry> {
    fn from(WorkspaceWindowQuery(nodes, query): WorkspaceWindowQuery<'_, '_, '_>) -> Self {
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
            for (tab, tab_name, tab_dir) in
                Vec::<(Entity, String, String)>::from(SpaceTabsQuery(nodes, space))
            {
                let mut leaves = Vec::new();
                nodes.collect_leaves(tab, &mut leaves);
                let focused_pane = nodes.focused_pane_in(tab);
                for pane in leaves {
                    let (title, url, cwd) =
                        <(String, String, String)>::from(PaneSummaryQuery(nodes, pane));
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
