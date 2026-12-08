use std::path::PathBuf;

use super::browse::{NavigatorBrowse, NavigatorBrowseMut};
use super::{FileNavigator, NavigatorAction, NavigatorMode};

#[derive(Clone, Copy)]
pub(super) struct NavigatorActions<'a>(pub(super) &'a FileNavigator);

impl NavigatorActions<'_> {
    pub(super) fn visible_indices(self) -> Vec<usize> {
        if self.0.filter.is_empty() {
            return (0..self.0.entries.len()).collect();
        }
        let needle = self.0.filter.to_lowercase();
        self.0
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.0.to_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect()
    }

    pub(super) fn confirm_current_dir(self) -> NavigatorAction {
        let chosen = self.target_dir();
        match &self.0.mode {
            NavigatorMode::Explore => NavigatorAction::CdTerminal(chosen),
            NavigatorMode::PickProject => NavigatorAction::ActivateProject(chosen),
            NavigatorMode::PickSettingPath { setting_path } => NavigatorAction::SetSettingPath {
                setting_path: setting_path.clone(),
                value: chosen,
            },
        }
    }

    pub(super) fn target_dir(&self) -> PathBuf {
        if let Some((_, path, is_dir)) = NavigatorBrowse(self.0).selected_entry()
            && *is_dir
        {
            return path.clone();
        }
        self.0.current_dir.clone()
    }
}

pub(super) struct NavigatorActionsMut<'a>(pub(super) &'a mut FileNavigator);

impl NavigatorActionsMut<'_> {
    pub(super) fn handle_enter(self) -> Option<NavigatorAction> {
        let Some((_, path, is_dir)) = NavigatorBrowse(self.0).selected_entry().cloned() else {
            return Some(NavigatorActions(self.0).confirm_current_dir());
        };
        if is_dir {
            self.0.current_dir = path;
            self.0.filter.clear();
            NavigatorBrowseMut(self.0).reload(None);
            return None;
        }
        match &self.0.mode {
            NavigatorMode::PickSettingPath { setting_path } => {
                Some(NavigatorAction::SetSettingPath {
                    setting_path: setting_path.clone(),
                    value: path,
                })
            }
            NavigatorMode::PickProject => {
                Some(NavigatorAction::ActivateProject(self.0.current_dir.clone()))
            }
            NavigatorMode::Explore => Some(NavigatorAction::CdTerminal(self.0.current_dir.clone())),
        }
    }

    pub(super) fn enter_selected(self) {
        if let Some((_, path, is_dir)) = NavigatorBrowse(self.0).selected_entry().cloned()
            && is_dir
        {
            self.0.current_dir = path;
            self.0.filter.clear();
            NavigatorBrowseMut(self.0).reload(None);
        }
    }

    pub(super) fn go_parent(self) {
        let Some(parent) = self.0.current_dir.parent() else {
            return;
        };
        let prev_name = self
            .0
            .current_dir
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned);
        self.0.current_dir = parent.to_path_buf();
        self.0.filter.clear();
        NavigatorBrowseMut(self.0).reload(prev_name.as_deref());
    }
}
