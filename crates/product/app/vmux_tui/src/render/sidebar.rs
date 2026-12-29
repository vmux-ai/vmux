use std::fmt::Write as _;

use vmux_layout::state::LayoutUiState;

use crate::theme::Theme;
use crate::world::Rect;

use super::HitMap;
use super::sidebar_panes::SidebarPanesSection;
use super::sidebar_projects::SidebarProjectsSection;

pub(super) struct SidebarCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) theme: Theme,
}

impl SidebarCanvas<'_> {
    pub(super) fn draw(self, rect: Rect, ui: &LayoutUiState, dragging: bool, hits: &mut HitMap) {
        let theme = self.theme;
        hits.sidebar_x_end = rect.x + rect.w.saturating_sub(1);
        let inner = usize::from(rect.w.saturating_sub(1));
        let active_space = SanitizedTerminalText(
            ui.side_sheet
                .as_ref()
                .and_then(|sheet| sheet.active_space.as_ref())
                .or_else(|| ui.spaces.spaces.iter().find(|space| space.is_active))
                .map(|space| space.name.as_str())
                .unwrap_or("vmux"),
        )
        .clean();
        let mut rows = Vec::new();
        hits.sidebar_space_header_row = Some(rect.y);
        rows.push(theme.space_header_row(&active_space, true, inner));
        let settings_row = rect.h.saturating_sub(1);
        let files_row = rect.h.saturating_sub(2);
        let content_end_y = rect.y + if rect.h >= 4 { files_row } else { settings_row };
        Self::push_active_session(&mut rows, rect.y, content_end_y, ui, inner, theme, hits);
        SidebarPanesSection {
            rows: &mut rows,
            theme,
        }
        .push(rect.y, content_end_y, ui, inner, hits);
        hits.sidebar_settings_row = Some(rect.y + settings_row);
        if rect.h >= 4 {
            hits.sidebar_files_row = Some(rect.y + files_row);
        }
        let files_label = format!(" ⌕ Files     {}", theme.muted("^be"));
        let settings_label = format!(" ⚙ Settings  {}", theme.muted("^b,"));
        let edge = theme.sidebar_edge(dragging);
        for row_idx in 0..rect.h {
            let y = rect.y + row_idx;
            let raw = if row_idx == settings_row {
                settings_label.as_str()
            } else if rect.h >= 4 && row_idx == files_row {
                files_label.as_str()
            } else {
                rows.get(usize::from(row_idx))
                    .map(String::as_str)
                    .unwrap_or("")
            };
            let line = theme.panel_row(raw, inner);
            let _ = write!(self.out, "\x1b[{y};{}H{line}", rect.x);
            let _ = write!(self.out, "\x1b[{y};{}H{edge}", hits.sidebar_x_end);
        }
    }

    fn push_active_session(
        rows: &mut Vec<String>,
        base_y: u16,
        content_end_y: u16,
        ui: &LayoutUiState,
        inner: usize,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        if let Some(session) = &ui.active_session {
            let title = if let Some(task) = session
                .task
                .as_ref()
                .filter(|task| !task.name.trim().is_empty())
            {
                task.name.as_str()
            } else if !session.page.title.trim().is_empty() {
                session.page.title.as_str()
            } else {
                session.page.url.as_str()
            };
            let clean_title = SanitizedTerminalText(title).clean();
            let fitted_title = Theme::short_title(&clean_title, inner.saturating_sub(3));
            rows.push(format!("  {}", theme.bold(&fitted_title)));
            if !session.page.url.is_empty() && !session.page.url.starts_with("vmux://terminal/") {
                let clean_url = SanitizedTerminalText(&session.page.url).clean();
                let fitted_url = Theme::fit_title(&clean_url, inner.saturating_sub(3));
                rows.push(format!("  {}", theme.muted(&fitted_url)));
            }
        }
        SidebarProjectsSection { rows, theme }.push(base_y, content_end_y, ui, inner, hits);
    }
}

pub(crate) struct SanitizedTerminalText<'a>(pub(crate) &'a str);

impl SanitizedTerminalText<'_> {
    pub(crate) fn clean(&self) -> String {
        let mut out = String::with_capacity(self.0.len());
        for ch in self.0.chars() {
            if ch == '\t' {
                out.push_str("  ");
            } else if !ch.is_control() {
                out.push(ch);
            }
        }
        out
    }
}

#[cfg(test)]
mod sanitize_tests {
    use std::slice;

    use bevy_ecs::prelude::Entity;
    use vmux_api::space::{SpaceRow, SpacesListEvent};
    use vmux_layout::event::{SideSheetPane, SideSheetState, StackNode};
    use vmux_layout::state::LayoutUiState;

    use crate::session::{SpacePickerModal, SpacePickerMode};
    use crate::theme::{Theme, ThemePreset};
    use crate::world::{PaneView, Rect};

    use super::super::HitMap;
    use super::super::boxed_pane::BoxedPaneCanvas;
    use super::super::space_switcher::SpaceSwitcherCanvas;
    use super::super::status_bar::StatusBarCanvas;
    use super::{SanitizedTerminalText, SidebarCanvas};

    #[test]
    fn strips_osc_and_csi_control_sequences_from_untrusted_text() {
        let malicious = "readme\x1b]52;c;YWJj\x07\t\x1b[31mred\u{009b}2J\r\n";
        assert_eq!(
            SanitizedTerminalText(malicious).clean(),
            "readme]52;c;YWJj  [31mred2J"
        );
    }

    #[test]
    fn renderers_strip_osc_sequences_from_space_pane_and_url_metadata() {
        let ui = LayoutUiState {
            spaces: SpacesListEvent {
                spaces: vec![SpaceRow {
                    id: "s1".into(),
                    name: "work\x1b]52;c;YWJj\x07".into(),
                    startup_dir: "/tmp/\x1b]52;c;ZGVm\x07".into(),
                    is_active: true,
                    tab_count: 1,
                    ..Default::default()
                }],
                selected: 0,
            },
            ..Default::default()
        };
        let pane = PaneView {
            pane: Entity::PLACEHOLDER,
            terminal: None,
            rect: Rect {
                x: 1,
                y: 1,
                w: 40,
                h: 5,
            },
            title: "pane\x1b]52;c;MTIz\x07".into(),
            url: "https://example.com/\x1b]52;c;NDU2\x07".into(),
            focused: true,
            viewport: None,
            scroll_top: None,
        };
        let mut out = String::new();
        let rect = Rect {
            x: 1,
            y: 1,
            w: 60,
            h: 12,
        };
        let theme = Theme::new(ThemePreset::default(), true);
        StatusBarCanvas {
            out: &mut out,
            theme,
        }
        .draw(rect, &ui, slice::from_ref(&pane), false, false);
        BoxedPaneCanvas {
            out: &mut out,
            theme,
        }
        .draw_boxed_pane(&pane);
        let picker = SpacePickerModal {
            selected: 0,
            mode: SpacePickerMode::Browse,
        };
        SpaceSwitcherCanvas {
            out: &mut out,
            theme,
        }
        .draw(rect, &ui, &picker);
        assert!(!out.contains("\x1b]52;"));
    }

    #[test]
    fn status_bar_and_sidebar_hide_raw_terminal_uri_and_show_stack_count() {
        let ui = LayoutUiState {
            side_sheet: Some(SideSheetState {
                panes: vec![SideSheetPane {
                    id: 1,
                    is_active: true,
                    collapsed: false,
                    bookmarks_expanded: false,
                    any_loading: false,
                    collapsed_stack: None,
                    stacks: vec![
                        StackNode {
                            id: 10,
                            agent_id: None,
                            title: "Git Review".into(),
                            url: "vmux://git/".into(),
                            icon: Default::default(),
                            is_active: false,
                            is_loading: false,
                            is_dirty: false,
                            bg_color: None,
                        },
                        StackNode {
                            id: 11,
                            agent_id: None,
                            title: "src/router.rs".into(),
                            url: "file:///repo/src/router.rs".into(),
                            icon: Default::default(),
                            is_active: true,
                            is_loading: false,
                            is_dirty: false,
                            bg_color: None,
                        },
                    ],
                }],
                ..Default::default()
            }),
            ..Default::default()
        };
        let pane = PaneView {
            pane: Entity::PLACEHOLDER,
            terminal: None,
            rect: Rect {
                x: 1,
                y: 1,
                w: 60,
                h: 10,
            },
            title: "Claude Code".into(),
            url: "vmux://terminal/30253".into(),
            focused: true,
            viewport: None,
            scroll_top: None,
        };
        let mut out = String::new();
        let theme = Theme::new(ThemePreset::GithubLight, true);
        let mut hits = HitMap::default();
        SidebarCanvas {
            out: &mut out,
            theme,
        }
        .draw(
            Rect {
                x: 1,
                y: 1,
                w: 28,
                h: 12,
            },
            &ui,
            false,
            &mut hits,
        );
        assert!(
            out.contains("2 stacks"),
            "sidebar must show stack count badge: {out}"
        );

        let mut bar_out = String::new();
        StatusBarCanvas {
            out: &mut bar_out,
            theme,
        }
        .draw(
            Rect {
                x: 1,
                y: 1,
                w: 60,
                h: 1,
            },
            &ui,
            slice::from_ref(&pane),
            false,
            false,
        );
        assert!(bar_out.contains("Claude Code"), "{bar_out}");
        assert!(
            !bar_out.contains("vmux://terminal/30253"),
            "status bar must hide raw terminal URI: {bar_out}"
        );

        let temp_pane = PaneView {
            title: "/private/tmp/vmux-tui-parity-54191/pulse-api".into(),
            url: "vmux://terminal/99".into(),
            ..pane
        };
        let mut temp_bar = String::new();
        StatusBarCanvas {
            out: &mut temp_bar,
            theme,
        }
        .draw(
            Rect {
                x: 1,
                y: 1,
                w: 60,
                h: 1,
            },
            &ui,
            slice::from_ref(&temp_pane),
            false,
            false,
        );
        assert!(temp_bar.contains("pulse-api"), "{temp_bar}");
        assert!(
            !temp_bar.contains("/private/tmp/"),
            "status bar must shorten temp paths: {temp_bar}"
        );
    }
}
