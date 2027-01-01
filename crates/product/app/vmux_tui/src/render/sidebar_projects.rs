use vmux_api::space::ProjectRowKind;
use vmux_shell::state::LayoutUiState;

use crate::theme::{AnsiBold, AnsiMuted, AnsiPrimary, SurfaceRow, Theme};

use super::{HitMap, SanitizedTerminalText};

pub(super) struct SidebarProjectsSection<'a> {
    pub(super) rows: &'a mut Vec<String>,
    pub(super) theme: Theme,
    pub(super) base_y: u16,
    pub(super) content_end_y: u16,
    pub(super) ui: &'a LayoutUiState,
    pub(super) inner: usize,
    pub(super) hits: &'a mut HitMap,
}

impl From<SidebarProjectsSection<'_>> for () {
    fn from(section: SidebarProjectsSection<'_>) -> Self {
        let SidebarProjectsSection {
            rows,
            theme,
            base_y,
            content_end_y,
            ui,
            inner,
            hits,
        } = section;
        let active_project = ui
            .active_session
            .as_ref()
            .and_then(|session| session.project.as_ref());
        let mut items: Vec<(&str, &str, &str, bool)> = Vec::new();
        if let Some(project) = active_project {
            let active_path = project.root.path.as_str();
            for choice in &project.choices {
                let label = if !choice.label.is_empty() {
                    choice.label.as_str()
                } else {
                    choice.display_path.as_str()
                };
                let is_active = choice.is_active || choice.path == active_path;
                let branch = if is_active {
                    project.branch.as_str()
                } else {
                    choice.branch.as_str()
                };
                items.push((choice.path.as_str(), label, branch, is_active));
            }
            if items.is_empty() && !project.root.path.is_empty() {
                let label = if !project.root.label.is_empty() {
                    project.root.label.as_str()
                } else {
                    project.root.display_path.as_str()
                };
                items.push((
                    project.root.path.as_str(),
                    label,
                    project.branch.as_str(),
                    true,
                ));
            }
        }
        if items.is_empty() {
            for project in &ui.projects.projects {
                if project.depth != 0 || project.missing || project.kind != ProjectRowKind::Project
                {
                    continue;
                }
                let label = if !project.label.is_empty() {
                    project.label.as_str()
                } else {
                    project.display_path.as_str()
                };
                items.push((
                    project.path.as_str(),
                    label,
                    project.branch.as_str(),
                    project.is_active,
                ));
            }
        }
        rows.push(String::new());
        for (path, label, branch, is_active) in items.into_iter().take(8) {
            let row_y = base_y + rows.len() as u16;
            if row_y < content_end_y {
                hits.sidebar_project_rows.push((row_y, path.to_owned()));
            }
            let dot = if is_active {
                String::from(AnsiPrimary(theme, "●"))
            } else {
                String::from(AnsiMuted(theme, "○"))
            };
            let clean_label = String::from(SanitizedTerminalText(label));
            let clean_branch = String::from(SanitizedTerminalText(branch));
            let branch_text = if !clean_branch.is_empty() {
                format!(" {}", String::from(AnsiMuted(theme, &clean_branch)))
            } else {
                String::new()
            };
            let line = format!(" {dot} {clean_label}{branch_text}");
            if is_active {
                rows.push(String::from(SurfaceRow(
                    theme,
                    &String::from(AnsiBold(theme, &line)),
                    inner,
                )));
            } else {
                rows.push(String::from(AnsiMuted(theme, &line)));
            }
        }
        let add_y = base_y + rows.len() as u16;
        if add_y < content_end_y {
            hits.sidebar_add_project_row = Some(add_y);
        }
        rows.push(String::from(AnsiMuted(theme, " + Add project")));
    }
}
