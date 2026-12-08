use std::path::PathBuf;

use bevy::prelude::Component;

pub use input::NavigatorClick;
pub use keys::NavigatorKeys;
pub use render::NavigatorRenderer;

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
        NavigatorKeys(&mut nav).handle_key(b"l");
        assert_eq!(nav.current_dir, sub);
        assert_eq!(nav.entries.len(), 1);
        assert_eq!(nav.entries[0].0, "notes.txt");
        assert_eq!(nav.preview_lines[0], "hello miller");

        NavigatorKeys(&mut nav).handle_key(b"h");
        assert_eq!(nav.current_dir, dir.path());
        NavigatorKeys(&mut nav).handle_key(b".");
        assert_eq!(nav.entries.len(), 2);

        let (_, action) = NavigatorKeys(&mut nav).handle_key(b" ");
        assert_eq!(action, Some(NavigatorAction::ActivateProject(sub)));

        let mut out = String::new();
        let mut hits = HitMap::default();
        NavigatorRenderer(&nav).draw(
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
        let (consumed, action) = NavigatorKeys(&mut nav).handle_key(b"jj");
        assert_eq!((consumed, action), (1, None));
        assert_eq!(nav.selected, 1);

        let (consumed_csi, action_csi) = NavigatorKeys(&mut nav).handle_key(b"\x1b[5~");
        assert_eq!((consumed_csi, action_csi), (4, None));

        let (consumed_slash, _) = NavigatorKeys(&mut nav).handle_key(b"/a");
        assert_eq!(consumed_slash, 1);
        assert!(nav.filtering);
        let (consumed_arrow, _) = NavigatorKeys(&mut nav).handle_key(b"\x1b[D");
        assert_eq!(consumed_arrow, 3);
        assert!(nav.filtering);
        assert_eq!(nav.filter, "");
        NavigatorKeys(&mut nav).handle_key(b"a");
        assert_eq!(nav.filter, "a");
        let (consumed_bs, _) = NavigatorKeys(&mut nav).handle_key(b"\x7f!");
        assert_eq!(consumed_bs, 1);
        assert_eq!(nav.filter, "");
        let (consumed_enter, _) = NavigatorKeys(&mut nav).handle_key(b"\r!");
        assert_eq!(consumed_enter, 1);
        assert!(!nav.filtering);
    }

    #[test]
    fn navigator_decodes_kitty_csi_u_and_preserves_filtered_selection_on_hidden_toggle() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".dotfile"), "hidden").unwrap();
        fs::write(dir.path().join("alpha.txt"), "a").unwrap();
        fs::write(dir.path().join("beta.txt"), "b").unwrap();
        fs::write(dir.path().join("match_target.txt"), "target").unwrap();

        let mut nav = FileNavigator::open(dir.path().to_path_buf(), NavigatorMode::Explore);
        let (consumed, action) = NavigatorKeys(&mut nav).handle_key(b"\x1b[110;5u");
        assert_eq!((consumed, action), (8, None));
        assert_eq!(nav.selected, 1);
        let (consumed, action) = NavigatorKeys(&mut nav).handle_key(b"\x1b[112;5u");
        assert_eq!((consumed, action), (8, None));
        assert_eq!(nav.selected, 0);

        NavigatorKeys(&mut nav).handle_key(b"/");
        for byte in b"match" {
            NavigatorKeys(&mut nav).handle_key(std::slice::from_ref(byte));
        }
        let (consumed, _) = NavigatorKeys(&mut nav).handle_key(b"\x1b[13u");
        assert_eq!(consumed, 5);
        assert!(!nav.filtering);
        assert_eq!(
            browse::NavigatorBrowse(&nav)
                .selected_entry()
                .map(|e| e.0.as_str()),
            Some("match_target.txt")
        );

        NavigatorKeys(&mut nav).handle_key(b".");
        assert!(nav.show_hidden);
        assert!(nav.selected < actions::NavigatorActions(&nav).visible_indices().len());
        assert_eq!(
            browse::NavigatorBrowse(&nav)
                .selected_entry()
                .map(|e| e.0.as_str()),
            Some("match_target.txt")
        );

        NavigatorKeys(&mut nav).handle_key(b"/");
        let (consumed, action) = NavigatorKeys(&mut nav).handle_key(b"\x1b[27u");
        assert_eq!((consumed, action), (5, None));
        assert!(!nav.filtering);
        assert!(nav.filter.is_empty());

        let (consumed, action) = NavigatorKeys(&mut nav).handle_key(b"\x1b[27u");
        assert_eq!((consumed, action), (5, Some(NavigatorAction::Close)));
    }
}
