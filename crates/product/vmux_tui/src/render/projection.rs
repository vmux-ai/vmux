use bevy::prelude::Entity;
use vmux_layout::state::LayoutUiState;

use crate::world::{Divider, LayoutProjection, PaneView, Rect};

impl LayoutProjection<'_, '_> {
    pub(crate) fn enrich_side_sheet_titles(&self, ui: &mut LayoutUiState) {
        let Some(sheet) = ui.side_sheet.as_mut() else {
            return;
        };
        for pane in &mut sheet.panes {
            for stack in &mut pane.stacks {
                let Some(stack_entity) = Entity::try_from_bits(stack.id) else {
                    continue;
                };
                let terminal = self.terminal_of(stack_entity);
                if terminal.is_none() {
                    continue;
                }
                let title = self.terminal_title(terminal, Some(stack_entity));
                if !title.is_empty() && title != "shell" {
                    stack.title = title;
                }
            }
        }
    }

    pub(crate) fn pane_views(
        &self,
        workspace: Rect,
        pane_gap: bool,
    ) -> (Vec<PaneView>, Vec<Divider>, Option<Entity>) {
        let Some(tab) = self.active_tab() else {
            return (Vec::new(), Vec::new(), None);
        };
        let focused = self.focused_pane_in(tab);
        if let Ok(zoomed) = self.zoomed.get(tab) {
            let view = self.build_pane_view(zoomed.leaf, workspace, true);
            return (vec![view], Vec::new(), Some(zoomed.leaf));
        }
        let Some(root) = self.root_pane_of(tab) else {
            return (Vec::new(), Vec::new(), focused);
        };
        let mut rects = Vec::new();
        let mut dividers = Vec::new();
        self.layout_pane_subtree(root, workspace, pane_gap, &mut rects, &mut dividers);
        let views = rects
            .into_iter()
            .map(|(pane, rect)| self.build_pane_view(pane, rect, Some(pane) == focused))
            .collect();
        (views, dividers, focused)
    }

    fn build_pane_view(&self, pane: Entity, rect: Rect, focused: bool) -> PaneView {
        let stack = self.active_stack_of(pane);
        let terminal = stack.and_then(|s| self.terminal_of(s));
        let viewport = terminal.and_then(|t| {
            self.terminals
                .get(t)
                .ok()
                .and_then(|(_, ui, _, _, _, _)| ui)
                .and_then(|state| vmux_ecs::UiStateOps(state).current())
                .map(|ui| ui.viewport.clone())
        });
        let title = self.terminal_title(terminal, stack);
        let url = self.terminal_url(terminal, stack);
        let scroll_top = terminal.and_then(|t| self.terminal_scroll_top(t));
        PaneView {
            pane,
            terminal,
            title,
            url,
            rect,
            focused,
            viewport,
            scroll_top,
        }
    }
}
