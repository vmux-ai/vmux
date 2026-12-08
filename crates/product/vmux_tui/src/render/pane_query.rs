use bevy::prelude::{Entity, RelationshipTarget};
use vmux_ecs::UiState;
use vmux_layout::pane::PaneSplitDirection;
use vmux_terminal::TerminalPlugin;

use crate::world::{LayoutProjection, SplitAxis};

impl LayoutProjection<'_, '_> {
    pub(super) fn terminal_url(&self, terminal: Option<Entity>, stack: Option<Entity>) -> String {
        if let Some(entity) = terminal
            && let Ok((_, _, _, Some(meta), _, _)) = self.terminals.get(entity)
            && !meta.url.is_empty()
        {
            return meta.url.clone();
        }
        if let Some(entity) = stack
            && let Ok(meta) = self.metadata.get(entity)
            && !meta.url.is_empty()
        {
            return meta.url.clone();
        }
        TerminalPlugin::url().to_string()
    }

    pub(super) fn terminal_title(&self, terminal: Option<Entity>, stack: Option<Entity>) -> String {
        if let Some(entity) = terminal
            && let Ok((_, ui, id, meta, _, _)) = self.terminals.get(entity)
        {
            if let Some(title) = id.and_then(|id| id.title.as_deref())
                && !title.is_empty()
            {
                return title.to_owned();
            }
            if let Some(ui) = ui.and_then(|state| vmux_ecs::UiStateOps(state).current())
                && !ui.title.is_empty()
            {
                return ui.title.clone();
            }
            if let Some(meta) = meta
                && !meta.title.is_empty()
            {
                return meta.title.clone();
            }
        }
        if let Some(entity) = stack
            && let Ok(meta) = self.metadata.get(entity)
            && !meta.title.is_empty()
        {
            return meta.title.clone();
        }
        "shell".into()
    }

    pub(crate) fn split_weights(
        &self,
        split: Entity,
        previous: Entity,
        next: Entity,
        axis: SplitAxis,
    ) -> Option<(f32, f32, f32)> {
        let (pane_split, _, _) = self.panes.get(split).ok()?;
        let expected = match pane_split?.direction {
            PaneSplitDirection::Row => SplitAxis::Vertical,
            PaneSplitDirection::Column => SplitAxis::Horizontal,
        };
        if expected != axis {
            return None;
        }
        let children: Vec<Entity> = self
            .children
            .get(split)
            .ok()?
            .iter()
            .filter(|&child| self.panes.contains(child))
            .collect();
        let adjacent = children
            .windows(2)
            .any(|pair| pair[0] == previous && pair[1] == next);
        if !adjacent {
            return None;
        }
        let mut total = 0.0f32;
        let mut prev_grow = 1.0f32;
        let mut next_grow = 1.0f32;
        for &child in &children {
            let weight = self
                .panes
                .get(child)
                .ok()
                .and_then(|(_, node, _)| node.map(|n| n.flex_grow.max(0.05)))
                .unwrap_or(1.0);
            if child == previous {
                prev_grow = weight;
            } else if child == next {
                next_grow = weight;
            }
            total += weight;
        }
        Some((prev_grow, next_grow, total.max(0.05)))
    }
}
