use std::path::PathBuf;

use bevy::prelude::Component;

mod actions;
mod browse;
mod columns;
mod footer;
mod input;
mod keys;
mod render;

pub(crate) type DirRow = (String, PathBuf, bool);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavigatorMode {
    Explore,
    PickProject,
    PickSettingPath { setting_path: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavigatorAction {
    Close,
    CdTerminal(PathBuf),
    ActivateProject(PathBuf),
    SetSettingPath {
        setting_path: String,
        value: PathBuf,
    },
}

#[derive(Component, Clone, Debug)]
pub struct FileNavigator {
    pub(crate) mode: NavigatorMode,
    pub(crate) current_dir: PathBuf,
    pub(crate) show_hidden: bool,
    pub(crate) filter: String,
    pub(crate) filtering: bool,
    pub(crate) parent_entries: Vec<DirRow>,
    pub(crate) entries: Vec<DirRow>,
    pub(crate) selected: usize,
    pub(crate) scroll: usize,
    pub(crate) preview_lines: Vec<String>,
    pub(crate) preview_is_dir: bool,
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::render::HitMap;
    use crate::theme::{Theme, ThemePreset};
    use crate::world::Rect;

    #[test]
    fn navigator_navigates_miller_columns_previews_files_and_picks_directories() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("alpha");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("notes.txt"), "hello miller\nsecond line\n").unwrap();
        fs::write(dir.path().join(".hidden"), "secret").unwrap();

        let mut nav = FileNavigator::open(dir.path().to_path_buf(), NavigatorMode::PickProject);
        assert_eq!(nav.entries.len(), 1);
        assert_eq!(nav.entries[0].0, "alpha");
        nav.handle_key(b"l");
        assert_eq!(nav.current_dir, sub);
        assert_eq!(nav.entries.len(), 1);
        assert_eq!(nav.entries[0].0, "notes.txt");
        assert_eq!(nav.preview_lines[0], "hello miller");

        nav.handle_key(b"h");
        assert_eq!(nav.current_dir, dir.path());
        nav.handle_key(b".");
        assert_eq!(nav.entries.len(), 2);

        let (_, action) = nav.handle_key(b" ");
        assert_eq!(action, Some(NavigatorAction::ActivateProject(sub)));

        let mut out = String::new();
        let mut hits = HitMap::default();
        nav.draw(
            &mut out,
            Rect {
                x: 1,
                y: 1,
                w: 90,
                h: 22,
            },
            Theme::new(ThemePreset::CatppuccinMocha, false),
            &mut hits,
        );
        assert!(out.contains("Add Project"));
        assert!(out.contains("alpha/"));
    }
}
