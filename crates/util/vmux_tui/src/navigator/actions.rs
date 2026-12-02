use std::path::{Path, PathBuf};

use super::{FileNavigator, NavigatorAction, NavigatorMode};

impl FileNavigator {
    pub fn shell_quote_path(path: &Path) -> String {
        let raw = path.to_string_lossy();
        let escaped = raw.replace('\'', "'\\''");
        format!("'{escaped}'")
    }

    pub(super) fn visible_indices(&self) -> Vec<usize> {
        if self.filter.is_empty() {
            return (0..self.entries.len()).collect();
        }
        let needle = self.filter.to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.0.to_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect()
    }

    pub(super) fn handle_enter(&mut self) -> Option<NavigatorAction> {
        let Some((_, path, is_dir)) = self.selected_entry().cloned() else {
            return Some(self.confirm_current_dir());
        };
        if is_dir {
            self.current_dir = path;
            self.filter.clear();
            self.reload(None);
            return None;
        }
        match &self.mode {
            NavigatorMode::PickSettingPath { setting_path } => {
                Some(NavigatorAction::SetSettingPath {
                    setting_path: setting_path.clone(),
                    value: path,
                })
            }
            NavigatorMode::PickProject => {
                Some(NavigatorAction::ActivateProject(self.current_dir.clone()))
            }
            NavigatorMode::Explore => Some(NavigatorAction::CdTerminal(self.current_dir.clone())),
        }
    }

    pub(super) fn confirm_current_dir(&self) -> NavigatorAction {
        let chosen = self.target_dir();
        match &self.mode {
            NavigatorMode::Explore => NavigatorAction::CdTerminal(chosen),
            NavigatorMode::PickProject => NavigatorAction::ActivateProject(chosen),
            NavigatorMode::PickSettingPath { setting_path } => NavigatorAction::SetSettingPath {
                setting_path: setting_path.clone(),
                value: chosen,
            },
        }
    }

    pub(super) fn target_dir(&self) -> PathBuf {
        if let Some((_, path, is_dir)) = self.selected_entry()
            && *is_dir
        {
            return path.clone();
        }
        self.current_dir.clone()
    }

    pub(super) fn enter_selected(&mut self) {
        if let Some((_, path, is_dir)) = self.selected_entry().cloned()
            && is_dir
        {
            self.current_dir = path;
            self.filter.clear();
            self.reload(None);
        }
    }

    pub(super) fn go_parent(&mut self) {
        let Some(parent) = self.current_dir.parent() else {
            return;
        };
        let prev_name = self
            .current_dir
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned);
        self.current_dir = parent.to_path_buf();
        self.filter.clear();
        self.reload(prev_name.as_deref());
    }
}
