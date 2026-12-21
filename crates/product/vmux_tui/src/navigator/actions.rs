use bevy::ecs::system::SystemParam;
use bevy::prelude::{Entity, Query};

use super::browse::{NavigatorListing, NavigatorPreview, NavigatorSnapshot};
use super::{FileNavigator, NavigatorAction, NavigatorMode};

impl From<&FileNavigator> for NavigatorAction {
    fn from(nav: &FileNavigator) -> Self {
        let chosen = NavigatorListing::from(nav).target_dir(&nav.current_dir);
        match &nav.mode {
            NavigatorMode::Explore => Self::CdTerminal(chosen),
            NavigatorMode::PickProject => Self::ActivateProject(chosen),
            NavigatorMode::PickSettingPath { setting_path } => Self::SetSettingPath {
                setting_path: setting_path.clone(),
                value: chosen,
            },
        }
    }
}

#[derive(SystemParam)]
pub struct NavigatorNavigation<'w, 's> {
    pub(crate) navigators: Query<'w, 's, (Entity, &'static mut FileNavigator)>,
}

impl NavigatorNavigation<'_, '_> {
    pub(super) fn reload(nav: &mut FileNavigator, select_name: Option<&str>) {
        let snap =
            NavigatorSnapshot::load(&nav.current_dir, nav.show_hidden, &nav.filter, select_name);
        nav.entries = snap.entries;
        nav.parent_entries = snap.parent_entries;
        nav.selected = snap.selected;
        nav.scroll = 0;
        nav.preview_lines = snap.preview.lines;
        nav.preview_is_dir = snap.preview.is_dir;
    }

    pub(super) fn move_selection(nav: &mut FileNavigator, delta: isize) {
        let len = NavigatorListing::from(&*nav).visible_indices().len();
        if len == 0 {
            nav.selected = 0;
            return;
        }
        let next = (nav.selected as isize + delta).clamp(0, len as isize - 1) as usize;
        if next != nav.selected {
            nav.selected = next;
            Self::refresh_preview(nav);
        }
    }

    pub(super) fn refresh_preview(nav: &mut FileNavigator) {
        let entry = NavigatorListing::from(&*nav).selected_entry().cloned();
        let preview = NavigatorPreview::load(entry.as_ref(), nav.show_hidden);
        nav.preview_lines = preview.lines;
        nav.preview_is_dir = preview.is_dir;
    }

    pub(super) fn enter(nav: &mut FileNavigator) -> Option<NavigatorAction> {
        let Some((_, path, is_dir)) = NavigatorListing::from(&*nav).selected_entry().cloned()
        else {
            return Some(NavigatorAction::from(&*nav));
        };
        if is_dir {
            nav.current_dir = path;
            nav.filter.clear();
            Self::reload(nav, None);
            return None;
        }
        match &nav.mode {
            NavigatorMode::PickSettingPath { setting_path } => {
                Some(NavigatorAction::SetSettingPath {
                    setting_path: setting_path.clone(),
                    value: path,
                })
            }
            NavigatorMode::PickProject => {
                Some(NavigatorAction::ActivateProject(nav.current_dir.clone()))
            }
            NavigatorMode::Explore => Some(NavigatorAction::CdTerminal(nav.current_dir.clone())),
        }
    }

    pub(super) fn enter_selected(nav: &mut FileNavigator) {
        if let Some((_, path, is_dir)) = NavigatorListing::from(&*nav).selected_entry().cloned()
            && is_dir
        {
            nav.current_dir = path;
            nav.filter.clear();
            Self::reload(nav, None);
        }
    }

    pub(super) fn go_parent(nav: &mut FileNavigator) {
        let Some(parent) = nav.current_dir.parent() else {
            return;
        };
        let prev_name = nav
            .current_dir
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned);
        nav.current_dir = parent.to_path_buf();
        nav.filter.clear();
        Self::reload(nav, prev_name.as_deref());
    }
}
