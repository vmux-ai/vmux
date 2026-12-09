use std::path::{Path, PathBuf};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_api::protocol::ProcessId;
use vmux_ecs::event::TerminalUiState;
use vmux_ecs::{Active, PageIdentity, PageMetadata, UiState};
use vmux_flex::Node;
use vmux_history::LastActivatedAt;
use vmux_layout::LayoutCef;
use vmux_layout::pane::{Pane, PaneSplit, Zoomed};
use vmux_layout::presentation::Retiring;
use vmux_layout::space::Space;
use vmux_layout::stack::Stack;
use vmux_layout::state::LayoutUiState;
use vmux_layout::tab::Tab;
use vmux_terminal::Terminal;

use super::TerminalScrollTop;
use crate::theme::{Palette, Rgb};

type TabQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static LastActivatedAt, Option<&'static ChildOf>),
    (With<Tab>, Without<Retiring>),
>;

type PaneQuery<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static PaneSplit>,
        Option<&'static Node>,
        Option<&'static LastActivatedAt>,
    ),
    With<Pane>,
>;

type TerminalQuery<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static ProcessId>,
        Option<&'static UiState<TerminalUiState>>,
        Option<&'static PageIdentity>,
        Option<&'static PageMetadata>,
        Option<&'static TerminalScrollTop>,
        Option<&'static vmux_ecs::Cwd>,
    ),
    With<Terminal>,
>;

#[derive(SystemParam)]
pub(crate) struct LayoutProjection<'w, 's> {
    pub(crate) layouts: Query<'w, 's, (Entity, &'static UiState<LayoutUiState>), With<LayoutCef>>,
    pub(crate) spaces: Query<'w, 's, Entity, (With<Space>, With<Active>)>,
    pub(crate) tabs: TabQuery<'w, 's>,
    pub(crate) zoomed: Query<'w, 's, &'static Zoomed>,
    pub(crate) children: Query<'w, 's, &'static Children>,
    pub(crate) panes: PaneQuery<'w, 's>,
    pub(crate) stacks: Query<'w, 's, &'static LastActivatedAt, (With<Stack>, Without<Retiring>)>,
    pub(crate) terminals: TerminalQuery<'w, 's>,
    pub(crate) metadata: Query<'w, 's, &'static PageMetadata>,
}

impl LayoutProjection<'_, '_> {
    pub(crate) fn layout_ui(&self) -> Option<LayoutUiState> {
        self.layouts
            .iter()
            .find_map(|(_, state)| vmux_ecs::UiStateOps(state).current().cloned())
    }

    pub(crate) fn layout_entity(&self) -> Option<Entity> {
        self.layouts.iter().next().map(|(entity, _)| entity)
    }

    pub(crate) fn pane_count(&self) -> usize {
        self.panes
            .iter()
            .filter(|(split, _, _)| split.is_none())
            .count()
    }

    pub(crate) fn active_tab(&self) -> Option<Entity> {
        let active_space = self.spaces.iter().next();
        self.tabs
            .iter()
            .filter(|(_, _, parent)| {
                active_space.is_none() || parent.is_some_and(|p| Some(p.parent()) == active_space)
            })
            .max_by_key(|(_, ts, _)| ts.0)
            .map(|(entity, _, _)| entity)
    }

    pub(crate) fn is_zoomed(&self) -> bool {
        self.active_tab()
            .and_then(|tab| self.zoomed.get(tab).ok())
            .is_some()
    }

    pub(crate) fn focused_terminal(&self) -> Option<(Entity, ProcessId)> {
        let tab = self.active_tab()?;
        let pane = self.focused_pane_in(tab)?;
        let stack = self.active_stack_of(pane)?;
        let terminal = self.terminal_of(stack)?;
        let (pid, _, _, _, _, _) = self.terminals.get(terminal).ok()?;
        Some((terminal, *pid?))
    }

    pub(crate) fn terminal_cwd(&self, terminal: Entity) -> String {
        self.terminals
            .get(terminal)
            .ok()
            .and_then(|(_, _, _, _, _, cwd)| cwd)
            .map_or_else(String::new, |cwd| cwd.0.to_string_lossy().into_owned())
    }

    pub(crate) fn terminal_total_rows(&self, terminal: Entity) -> Option<u32> {
        let (_, ui, _, _, _, _) = self.terminals.get(terminal).ok()?;
        Some(vmux_ecs::UiStateOps(ui?).current()?.viewport.total_rows)
    }

    pub(crate) fn terminal_scroll_top(&self, terminal: Entity) -> Option<u32> {
        let (_, _, _, _, scroll, _) = self.terminals.get(terminal).ok()?;
        scroll.map(|s| s.0)
    }

    pub(crate) fn focused_terminal_copy_mode(&self) -> bool {
        let Some((terminal, _)) = self.focused_terminal() else {
            return false;
        };
        self.terminals
            .get(terminal)
            .ok()
            .and_then(|(_, ui, _, _, _, _)| ui)
            .and_then(|ui| vmux_ecs::UiStateOps(ui).current())
            .is_some_and(|ui| ui.viewport.copy_mode)
    }

    pub(crate) fn terminal_palette(&self) -> Option<Palette> {
        let (terminal, _) = self.focused_terminal()?;
        let (_, ui, _, _, _, _) = self.terminals.get(terminal).ok()?;
        let theme = vmux_ecs::UiStateOps(ui?).current()?.theme.as_ref()?;
        let [bg, fg] = [theme.background, theme.foreground].map(|c| {
            let [r, g, b] = c.components();
            Rgb(r, g, b)
        });
        let mut ansi = [Rgb(0, 0, 0); 16];
        for (slot, color) in ansi.iter_mut().zip(theme.ansi.iter()) {
            let [r, g, b] = color.components();
            *slot = Rgb(r, g, b);
        }
        Some(Palette::from_ansi(bg, fg, ansi))
    }

    pub(crate) fn active_stack_of(&self, pane: Entity) -> Option<Entity> {
        let children = self.children.get(pane).ok()?;
        children
            .iter()
            .filter_map(|child| self.stacks.get(child).ok().map(|ts| (child, ts.0)))
            .max_by_key(|(_, ts)| *ts)
            .map(|(stack, _)| stack)
    }

    pub(crate) fn active_project_dir(&self, fallback: &Path) -> PathBuf {
        if let Some(ui) = self.layout_ui()
            && let Some(project) = ui.active_session.and_then(|s| s.project)
            && !project.root.path.is_empty()
        {
            return PathBuf::from(project.root.path);
        }
        fallback.to_path_buf()
    }
}

pub(crate) struct TerminalProcessLookup<'a, 'w, 's>(pub(crate) &'a LayoutProjection<'w, 's>);

impl TerminalProcessLookup<'_, '_, '_> {
    pub(crate) fn process_id(&self, terminal: Entity) -> Option<ProcessId> {
        let (pid, _, _, _, _, _) = self.0.terminals.get(terminal).ok()?;
        pid.copied()
    }

    pub(crate) fn forwards_mouse_wheel(&self, terminal: Entity) -> bool {
        self.0
            .terminals
            .get(terminal)
            .ok()
            .and_then(|(_, ui, _, _, _, _)| ui)
            .and_then(|ui| vmux_ecs::UiStateOps(ui).current())
            .is_some_and(|ui| ui.viewport.copy_mode || ui.viewport.alt || ui.viewport.mouse)
    }
}
