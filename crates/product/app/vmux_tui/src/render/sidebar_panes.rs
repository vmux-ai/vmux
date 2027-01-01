use bevy_ecs::prelude::Entity;
use vmux_shell::state::LayoutUiState;

use crate::theme::{AnsiBold, AnsiMuted, AnsiPrimary, ShortTitle, SurfaceRow, Theme};

use super::{HitMap, SanitizedTerminalText};

pub(super) struct SidebarPanesSection<'a> {
    pub(super) rows: &'a mut Vec<String>,
    pub(super) theme: Theme,
    pub(super) base_y: u16,
    pub(super) content_end_y: u16,
    pub(super) ui: &'a LayoutUiState,
    pub(super) inner: usize,
    pub(super) hits: &'a mut HitMap,
}

impl From<SidebarPanesSection<'_>> for () {
    fn from(section: SidebarPanesSection<'_>) -> Self {
        let SidebarPanesSection {
            rows,
            theme,
            base_y,
            content_end_y,
            ui,
            inner,
            hits,
        } = section;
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
                rows.push(String::from(AnsiBold(theme, &header)));
            } else {
                rows.push(String::from(AnsiMuted(theme, &header)));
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
                let clean_title = String::from(SanitizedTerminalText(&stack.title));
                let fitted_title = String::from(ShortTitle(&clean_title, inner.saturating_sub(4)));
                if active {
                    let label = format!(
                        "{} {}",
                        String::from(AnsiPrimary(theme, "▍")),
                        String::from(AnsiBold(theme, &fitted_title))
                    );
                    rows.push(String::from(SurfaceRow(theme, &label, inner)));
                } else {
                    let label = format!("  {}", String::from(AnsiMuted(theme, &fitted_title)));
                    rows.push(label);
                }
            }
        }
    }
}
