use std::path::PathBuf;

use bevy_ecs::prelude::Component;

pub use actions::NavigatorNavigation;
pub use input::NavigatorPointerInput;
pub use keys::NavigatorKeyInput;
pub use render::NavigatorCanvas;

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
    use std::slice;

    use bevy_ecs::prelude::*;
    use bevy_ecs::system::RunSystemOnce;

    use super::*;
    use crate::render::HitMap;
    use crate::theme::{Theme, ThemePreset};
    use crate::world::Rect;

    fn send_key(world: &mut World, bytes: &[u8]) -> (usize, Option<NavigatorAction>) {
        let bytes = bytes.to_vec();
        world
            .run_system_once(move |mut navs: Query<&mut FileNavigator>| {
                let mut nav = navs.single_mut().unwrap();
                <(usize, Option<NavigatorAction>)>::from(NavigatorKeyInput(&bytes, &mut nav))
            })
            .unwrap()
    }

    #[test]
    fn navigator_navigates_miller_columns_previews_files_and_picks_directories() {
        let dir = vmux_test::TempDir::new("vmux-tui-nav").unwrap();
        let sub = dir.path().join("alpha");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("notes.txt"), "hello miller\nsecond line\n").unwrap();
        fs::write(dir.path().join(".hidden"), "secret").unwrap();

        let mut world = World::new();
        let entity = world
            .spawn(FileNavigator::from((
                dir.path().to_path_buf(),
                NavigatorMode::PickProject,
            )))
            .id();
        assert_eq!(world.get::<FileNavigator>(entity).unwrap().entries.len(), 1);
        assert_eq!(
            world.get::<FileNavigator>(entity).unwrap().entries[0].0,
            "alpha"
        );
        send_key(&mut world, b"l");
        let nav = world.get::<FileNavigator>(entity).unwrap();
        assert_eq!(nav.current_dir, sub);
        assert_eq!(nav.entries.len(), 1);
        assert_eq!(nav.entries[0].0, "notes.txt");
        assert_eq!(nav.preview_lines[0], "hello miller");

        send_key(&mut world, b"h");
        assert_eq!(
            world.get::<FileNavigator>(entity).unwrap().current_dir,
            dir.path()
        );
        send_key(&mut world, b".");
        assert_eq!(world.get::<FileNavigator>(entity).unwrap().entries.len(), 2);

        let (_, action) = send_key(&mut world, b" ");
        assert_eq!(action, Some(NavigatorAction::ActivateProject(sub)));

        let nav = world.get::<FileNavigator>(entity).unwrap();
        let mut out = String::new();
        let mut hits = HitMap::default();
        () = <()>::from(NavigatorCanvas {
            out: &mut out,
            ws: Rect {
                x: 1,
                y: 1,
                w: 90,
                h: 22,
            },
            theme: Theme::new(ThemePreset::CatppuccinMocha, false),
            nav,
            hits: &mut hits,
        });
        assert!(out.contains("Add Project"));
        assert!(out.contains("alpha/"));
    }

    #[test]
    fn navigator_handles_multibyte_chunks_and_consumes_csi_in_filter() {
        let dir = vmux_test::TempDir::new("vmux-tui-nav").unwrap();
        fs::create_dir_all(dir.path().join("alpha")).unwrap();
        fs::create_dir_all(dir.path().join("beta")).unwrap();

        let mut world = World::new();
        let entity = world
            .spawn(FileNavigator::from((
                dir.path().to_path_buf(),
                NavigatorMode::Explore,
            )))
            .id();
        assert_eq!(world.get::<FileNavigator>(entity).unwrap().selected, 0);
        let (consumed, action) = send_key(&mut world, b"jj");
        assert_eq!((consumed, action), (1, None));
        assert_eq!(world.get::<FileNavigator>(entity).unwrap().selected, 1);

        let (consumed_csi, action_csi) = send_key(&mut world, b"\x1b[5~");
        assert_eq!((consumed_csi, action_csi), (4, None));

        let (consumed_slash, _) = send_key(&mut world, b"/a");
        assert_eq!(consumed_slash, 1);
        assert!(world.get::<FileNavigator>(entity).unwrap().filtering);
        let (consumed_arrow, _) = send_key(&mut world, b"\x1b[D");
        assert_eq!(consumed_arrow, 3);
        assert!(world.get::<FileNavigator>(entity).unwrap().filtering);
        assert_eq!(world.get::<FileNavigator>(entity).unwrap().filter, "");
        send_key(&mut world, b"a");
        assert_eq!(world.get::<FileNavigator>(entity).unwrap().filter, "a");
        let (consumed_bs, _) = send_key(&mut world, b"\x7f!");
        assert_eq!(consumed_bs, 1);
        assert_eq!(world.get::<FileNavigator>(entity).unwrap().filter, "");
        let (consumed_enter, _) = send_key(&mut world, b"\r!");
        assert_eq!(consumed_enter, 1);
        assert!(!world.get::<FileNavigator>(entity).unwrap().filtering);
    }

    #[test]
    fn navigator_decodes_kitty_csi_u_and_preserves_filtered_selection_on_hidden_toggle() {
        let dir = vmux_test::TempDir::new("vmux-tui-nav").unwrap();
        fs::write(dir.path().join(".dotfile"), "hidden").unwrap();
        fs::write(dir.path().join("alpha.txt"), "a").unwrap();
        fs::write(dir.path().join("beta.txt"), "b").unwrap();
        fs::write(dir.path().join("match_target.txt"), "target").unwrap();

        let mut world = World::new();
        let entity = world
            .spawn(FileNavigator::from((
                dir.path().to_path_buf(),
                NavigatorMode::Explore,
            )))
            .id();
        let (consumed, action) = send_key(&mut world, b"\x1b[110;5u");
        assert_eq!((consumed, action), (8, None));
        assert_eq!(world.get::<FileNavigator>(entity).unwrap().selected, 1);
        let (consumed, action) = send_key(&mut world, b"\x1b[112;5u");
        assert_eq!((consumed, action), (8, None));
        assert_eq!(world.get::<FileNavigator>(entity).unwrap().selected, 0);

        send_key(&mut world, b"/");
        for byte in b"match" {
            send_key(&mut world, slice::from_ref(byte));
        }
        let (consumed, _) = send_key(&mut world, b"\x1b[13u");
        assert_eq!(consumed, 5);
        let nav = world.get::<FileNavigator>(entity).unwrap();
        assert!(!nav.filtering);
        assert_eq!(
            browse::NavigatorListing::from(nav)
                .selected_entry()
                .map(|e| e.0.as_str()),
            Some("match_target.txt")
        );

        send_key(&mut world, b".");
        let nav = world.get::<FileNavigator>(entity).unwrap();
        assert!(nav.show_hidden);
        assert!(nav.selected < browse::NavigatorListing::from(nav).visible_indices().len());
        assert_eq!(
            browse::NavigatorListing::from(nav)
                .selected_entry()
                .map(|e| e.0.as_str()),
            Some("match_target.txt")
        );

        send_key(&mut world, b"/");
        let (consumed, action) = send_key(&mut world, b"\x1b[27u");
        assert_eq!((consumed, action), (5, None));
        let nav = world.get::<FileNavigator>(entity).unwrap();
        assert!(!nav.filtering);
        assert!(nav.filter.is_empty());

        let (consumed, action) = send_key(&mut world, b"\x1b[27u");
        assert_eq!((consumed, action), (5, Some(NavigatorAction::Close)));
    }
}
