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

    #[test]
    fn navigator_handles_multibyte_chunks_and_consumes_csi_in_filter() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("alpha")).unwrap();
        fs::create_dir_all(dir.path().join("beta")).unwrap();

        let mut nav = FileNavigator::open(dir.path().to_path_buf(), NavigatorMode::Explore);
        assert_eq!(nav.selected, 0);
        let (consumed, action) = nav.handle_key(b"jj");
        assert_eq!((consumed, action), (1, None));
        assert_eq!(nav.selected, 1);

        let (consumed_csi, action_csi) = nav.handle_key(b"\x1b[5~");
        assert_eq!((consumed_csi, action_csi), (4, None));

        let (consumed_slash, _) = nav.handle_key(b"/a");
        assert_eq!(consumed_slash, 1);
        assert!(nav.filtering);
        let (consumed_arrow, _) = nav.handle_key(b"\x1b[D");
        assert_eq!(consumed_arrow, 3);
        assert!(nav.filtering);
        assert_eq!(nav.filter, "");
        nav.handle_key(b"a");
        assert_eq!(nav.filter, "a");
        let (consumed_bs, _) = nav.handle_key(b"\x7f!");
        assert_eq!(consumed_bs, 1);
        assert_eq!(nav.filter, "");
        let (consumed_enter, _) = nav.handle_key(b"\r!");
        assert_eq!(consumed_enter, 1);
        assert!(!nav.filtering);
    }
}
