use std::path::PathBuf;

use super::browse::{NavigatorListing, NavigatorPreview, NavigatorSnapshot};
use super::{DirRow, FileNavigator, NavigatorAction, NavigatorMode};

impl From<&FileNavigator> for NavigatorAction {
    fn from(nav: &FileNavigator) -> Self {
        let chosen = PathBuf::from(NavigatorListing::from(nav));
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

pub struct NavigatorNavigation<'a>(pub &'a mut FileNavigator, pub isize, pub Option<&'a str>);

impl TryFrom<NavigatorNavigation<'_>> for NavigatorAction {
    type Error = ();

    fn try_from(
        NavigatorNavigation(nav, delta, select_name): NavigatorNavigation<'_>,
    ) -> Result<Self, Self::Error> {
        if delta == 0 {
            let snap = NavigatorSnapshot::from((
                nav.current_dir.as_path(),
                nav.show_hidden,
                nav.filter.as_str(),
                select_name,
            ));
            nav.entries = snap.entries;
            nav.parent_entries = snap.parent_entries;
            nav.selected = snap.selected;
            nav.scroll = 0;
            nav.preview_lines = snap.preview.lines;
            nav.preview_is_dir = snap.preview.is_dir;
            return Err(());
        }
        let len = Vec::<usize>::from(NavigatorListing::from(&*nav)).len();
        if len == 0 {
            nav.selected = 0;
            return Err(());
        }
        let next = (nav.selected as isize + delta).clamp(0, len as isize - 1) as usize;
        if next != nav.selected {
            nav.selected = next;
            let _ = Self::try_from((nav, ()));
        }
        Err(())
    }
}

impl TryFrom<(&mut FileNavigator, ())> for NavigatorAction {
    type Error = ();

    fn try_from((nav, ()): (&mut FileNavigator, ())) -> Result<Self, Self::Error> {
        let entry = Option::<&DirRow>::from(NavigatorListing::from(&*nav)).cloned();
        let preview = NavigatorPreview::from((entry.as_ref(), nav.show_hidden));
        nav.preview_lines = preview.lines;
        nav.preview_is_dir = preview.is_dir;
        Err(())
    }
}

impl TryFrom<&mut FileNavigator> for NavigatorAction {
    type Error = ();

    fn try_from(nav: &mut FileNavigator) -> Result<Self, Self::Error> {
        let Some((_, path, is_dir)) =
            Option::<&DirRow>::from(NavigatorListing::from(&*nav)).cloned()
        else {
            return Ok(NavigatorAction::from(&*nav));
        };
        if is_dir {
            nav.current_dir = path;
            nav.filter.clear();
            let _ = Self::try_from(NavigatorNavigation(nav, 0, None));
            return Err(());
        }
        Ok(match &nav.mode {
            NavigatorMode::PickSettingPath { setting_path } => NavigatorAction::SetSettingPath {
                setting_path: setting_path.clone(),
                value: path,
            },
            NavigatorMode::PickProject => NavigatorAction::ActivateProject(nav.current_dir.clone()),
            NavigatorMode::Explore => NavigatorAction::CdTerminal(nav.current_dir.clone()),
        })
    }
}
