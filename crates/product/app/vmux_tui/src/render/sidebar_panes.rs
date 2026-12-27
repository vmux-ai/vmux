use bevy_ecs::prelude::Entity;
use vmux_layout::state::LayoutUiState;

use crate::theme::Theme;

use super::{HitMap, SanitizedTerminalText};

pub(super) struct SidebarPanesSection<'a> {
    pub(super) rows: &'a mut Vec<String>,
    pub(super) theme: Theme,
}

impl SidebarPanesSection<'_> {
    pub(super) fn push(
        self,
        base_y: u16,
        content_end_y: u16,
        ui: &LayoutUiState,
        inner: usize,
        hits: &mut HitMap,
    ) {
        let rows = self.rows;
        let theme = self.theme;
        let Some(sheet) = &ui.side_sheet else {
            return;
        };
        if sheet.panes.is_empty() {
            return;
        }
        rows.push(String::new());
        for (index, pane) in sheet.panes.iter().enumerate() {
            let header_y = base_y + rows.len() as u16;
            if header_y < content_end_y {
                hits.sidebar_pane_rows
                    .push((header_y, Entity::from_bits(pane.id), None));
            }
            let header = if pane.stacks.len() > 1 {
                format!(" Pane {} · {} stacks", index + 1, pane.stacks.len())
            } else {
                format!(" Pane {}", index + 1)
            };
            if pane.is_active {
                rows.push(theme.bold(&header));
            } else {
                rows.push(theme.muted(&header));
            }
            for stack in &pane.stacks {
                let row_y = base_y + rows.len() as u16;
                if row_y < content_end_y {
                    hits.sidebar_pane_rows.push((
                        row_y,
                        Entity::from_bits(pane.id),
                        Some(Entity::from_bits(stack.id)),
                    ));
                }
                let active = pane.is_active && stack.is_active;
                let clean_title = SanitizedTerminalText(&stack.title).clean();
                let fitted_title = Theme::short_title(&clean_title, inner.saturating_sub(4));
                if active {
                    let label = format!("{} {}", theme.primary("▍"), theme.bold(&fitted_title));
                    rows.push(theme.surface_row(&label, inner));
                } else {
                    let label = format!("  {}", theme.muted(&fitted_title));
                    rows.push(label);
                }
            }
        }
    }
}
