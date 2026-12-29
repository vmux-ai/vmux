use std::path::{Path, PathBuf};
#[cfg(test)]
use vmux_ecs::UiEvent;
use vmux_ecs::UiIpcEventPlugin;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::event::{
    FileBreadcrumbRequest, FileBreadcrumbState, FileDirEntry, FileDirectoryActivateRequest,
    FileDirectoryAscendRequest, FileDirectoryBackRequest, FileDirectoryDescendRequest,
    FileDirectoryNextRequest, FileDirectoryOpenRequest, FileDirectoryParentRequest,
    FileDirectoryPreviousRequest, FileDirectorySelectRequest, FileDirectoryState,
    FileDirectoryToggleHiddenRequest,
};

use crate::host::editor::FileView;
use crate::host::file_lifecycle::FileDir;
use crate::platform::{DirectoryEntries, FileMetadata};

mod navigation;
mod projection;

pub(crate) struct DirectoryPlugin;

impl Plugin for DirectoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(
            FileDirectorySelectRequest,
            FileDirectoryNextRequest,
            FileDirectoryPreviousRequest,
            FileDirectoryAscendRequest,
            FileDirectoryDescendRequest,
            FileDirectoryActivateRequest,
            FileDirectoryParentRequest,
            FileDirectoryOpenRequest,
            FileDirectoryBackRequest,
            FileDirectoryToggleHiddenRequest,
            FileBreadcrumbRequest,
        )>::default())
            .add_plugins((projection::ProjectionPlugin, navigation::NavigationPlugin));
    }
}

#[derive(Component)]
pub(crate) struct FileDirectoryNavigation {
    path: PathBuf,
    parent_path: PathBuf,
    parent_entries: Vec<FileDirEntry>,
    selected: usize,
    pub(crate) show_hidden: bool,
}

impl Default for FileDirectoryNavigation {
    fn default() -> Self {
        Self {
            path: PathBuf::new(),
            parent_path: PathBuf::new(),
            parent_entries: Vec::new(),
            selected: 0,
            show_hidden: true,
        }
    }
}

pub(crate) struct VisibleDirEntries(pub(crate) Vec<FileDirEntry>);

impl From<(&[FileDirEntry], bool)> for VisibleDirEntries {
    fn from((entries, show_hidden): (&[FileDirEntry], bool)) -> Self {
        if show_hidden {
            return Self(entries.to_vec());
        }
        Self(
            entries
                .iter()
                .filter(|entry| !entry.name.starts_with('.'))
                .cloned()
                .collect(),
        )
    }
}

pub(crate) struct SelectedDirEntry<'a>(pub(crate) Option<&'a FileDirEntry>);

impl<'a> From<(&FileDirectoryNavigation, &'a FileDir)> for SelectedDirEntry<'a> {
    fn from((navigation, directory): (&FileDirectoryNavigation, &'a FileDir)) -> Self {
        if navigation.show_hidden {
            return Self(directory.entries.get(navigation.selected));
        }
        Self(
            directory
                .entries
                .iter()
                .filter(|entry| !entry.name.starts_with('.'))
                .nth(navigation.selected),
        )
    }
}

pub(crate) struct DirectoryStateSnapshot(pub(crate) FileDirectoryState);

impl From<(&FileDirectoryNavigation, &FileView, &FileDir)> for DirectoryStateSnapshot {
    fn from(
        (navigation, file, directory): (&FileDirectoryNavigation, &FileView, &FileDir),
    ) -> Self {
        Self(FileDirectoryState {
            path: crate::host::editor::FileViewPath(&file.path).directory_title(),
            abs_path: file.path.to_string_lossy().into_owned(),
            entries: VisibleDirEntries::from((
                directory.entries.as_slice(),
                navigation.show_hidden,
            ))
            .0,
            parent_entries: VisibleDirEntries::from((
                navigation.parent_entries.as_slice(),
                navigation.show_hidden,
            ))
            .0,
            selected: u32::try_from(navigation.selected).unwrap_or(u32::MAX),
            show_hidden: navigation.show_hidden,
        })
    }
}

#[derive(Component)]
struct FileBackDirectory {
    path: PathBuf,
    select: String,
}

#[derive(Component)]
struct DirectorySelectionTarget(String);

#[derive(Component)]
struct BreadcrumbPath(String);

#[derive(EntityEvent)]
struct BreadcrumbReady {
    #[event_target]
    entity: Entity,
    state: FileBreadcrumbState,
}

impl Command for BreadcrumbReady {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.trigger(self);
    }
}

pub(crate) struct DirectoryPath<'a>(pub(crate) &'a Path);

impl TryFrom<DirectoryPath<'_>> for Vec<FileDirEntry> {
    type Error = String;

    fn try_from(path: DirectoryPath<'_>) -> Result<Self, Self::Error> {
        let read = DirectoryEntries::try_from(path.0)
            .map(|entries| entries.0)
            .map_err(|error| error.to_string())?;
        let mut entries: Vec<FileDirEntry> = read
            .into_iter()
            .flatten()
            .map(|entry| {
                let path = entry.path();
                let is_dir = entry
                    .file_type()
                    .map(|kind| {
                        kind.is_dir()
                            || kind.is_symlink()
                                && FileMetadata::try_from(path.as_path())
                                    .map(|metadata| metadata.0.is_dir())
                                    .unwrap_or(false)
                    })
                    .unwrap_or(false);
                FileDirEntry {
                    name: entry.file_name().to_string_lossy().to_string(),
                    path: path.to_string_lossy().to_string(),
                    is_dir,
                }
            })
            .collect();
        entries.sort_by(|left, right| {
            right
                .is_dir
                .cmp(&left.is_dir)
                .then(left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        });
        Ok(entries)
    }
}

struct ProjectRoot(PathBuf);

impl From<(&Path, &Path)> for ProjectRoot {
    fn from((path, knowledge): (&Path, &Path)) -> Self {
        let base = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        if base.starts_with(knowledge) {
            return Self(knowledge.to_path_buf());
        }
        let mut directory = base;
        loop {
            if directory.join(".git").exists() {
                return Self(directory.to_path_buf());
            }
            match directory.parent() {
                Some(parent) => directory = parent,
                None => break,
            }
        }
        Self(base.to_path_buf())
    }
}

impl DirectoryPath<'_> {
    pub(crate) fn read(self) -> Vec<FileDirEntry> {
        Vec::try_from(self).unwrap_or_default()
    }

    pub(crate) fn parent(self) -> (String, Vec<FileDirEntry>) {
        match self.0.parent() {
            Some(parent) => (
                parent.to_string_lossy().to_string(),
                DirectoryPath(parent).read(),
            ),
            None => (String::new(), Vec::new()),
        }
    }

    pub(crate) fn project_root(self) -> PathBuf {
        let knowledge = vmux_profile::Paths::current().config().join("knowledge");
        ProjectRoot::from((self.0, knowledge.as_path())).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use vmux_cef::prelude::Browsers;
    use vmux_ecs::{AsyncTask, TaskOutcome, TaskToken};

    struct BreadcrumbFixture {
        app: App,
        entity: Entity,
        root: vmux_test::TempDir,
    }

    impl BreadcrumbFixture {
        fn new() -> Self {
            let root = vmux_test::TempDir::new("vmux-ed-src-host-directory").unwrap();
            fs::create_dir(root.path().join("child")).unwrap();
            fs::write(root.path().join("child/file.rs"), "").unwrap();
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                DirectoryPlugin,
                vmux_ecs::UiStatePlugin::<vmux_contract::event::FileUiState>::default(),
            ))
            .insert_non_send(Browsers::default())
            .add_observer(Self::deliver);
            let entity = app
                .world_mut()
                .spawn((
                    vmux_ecs::PageMetadata {
                        url: "file:///fixture/child/file.rs".into(),
                        ..Default::default()
                    },
                    FileView {
                        path: root.path().join("child/file.rs"),
                    },
                    vmux_ecs::UiIpcGeneration(1),
                    vmux_ecs::UiIpcNavigationRevision(1),
                    vmux_ecs::UiIpcEpoch(1),
                    vmux_ecs::UiIpcReady,
                ))
                .id();
            app.world_mut()
                .non_send_mut::<Browsers>()
                .set_externally_hosted(entity);
            app.world_mut().spawn(vmux_api::UiEventPermissions {
                url: "file://",
                owns_subtree: true,
                permissions: &["FileUiState"],
            });
            Self { app, entity, root }
        }

        fn request(&mut self, path: &Path) -> TaskToken {
            self.app.world_mut().trigger(UiEvent {
                page: self.entity,
                payload: FileBreadcrumbRequest {
                    path: path.to_string_lossy().into_owned(),
                },
            });
            self.app.world_mut().flush();
            self.app
                .world()
                .get::<TaskToken>(self.entity)
                .unwrap()
                .clone()
        }

        fn wait(&mut self, path: &Path) -> FileBreadcrumbState {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            loop {
                self.app.update();
                if let Some(state) = self
                    .app
                    .world()
                    .get::<vmux_ecs::UiState<vmux_contract::event::FileUiState>>(self.entity)
                    .and_then(|state| state.retained.as_ref())
                {
                    let state = &state.document.breadcrumb;
                    if state.path == path.to_string_lossy() && !state.pending {
                        return state.clone();
                    }
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        fn deliver(event: On<vmux_ecs::UiEmitEvent>) {
            event.receipt.mark_delivered();
        }

        fn entry(name: &str, is_dir: bool) -> FileDirEntry {
            FileDirEntry {
                name: name.to_string(),
                path: format!("/tmp/{name}"),
                is_dir,
            }
        }
    }

    #[test]
    fn queued_breadcrumb_completion_rechecks_document_scope_and_retirement() {
        for changed in 0..3 {
            let mut fixture = BreadcrumbFixture::new();
            let path = fixture.root.path().join("child");
            fixture.app.world_mut().commands().queue(BreadcrumbReady {
                entity: fixture.entity,
                state: FileBreadcrumbState {
                    path: path.to_string_lossy().into_owned(),
                    entries: vec![FileDirEntry {
                        name: "file.rs".into(),
                        path: path.join("file.rs").to_string_lossy().into_owned(),
                        is_dir: false,
                    }],
                    pending: false,
                },
            });
            match changed {
                1 => {
                    fixture
                        .app
                        .world_mut()
                        .get_mut::<FileView>(fixture.entity)
                        .unwrap()
                        .path = PathBuf::from("/other/file.rs");
                }
                2 => {
                    fixture.app.world_mut().despawn(fixture.entity);
                }
                _ => {}
            }
            fixture.app.world_mut().flush();
            fixture.app.update();
            let state = fixture
                .app
                .world()
                .get::<vmux_ecs::UiState<vmux_contract::event::FileUiState>>(fixture.entity)
                .and_then(|state| state.retained.as_ref());
            if changed == 0 {
                let state = &state.unwrap().document.breadcrumb;
                assert_eq!(state.path, path.to_string_lossy());
                assert_eq!(state.entries[0].name, "file.rs");
                assert!(!state.pending);
            } else {
                assert!(state.is_none());
            }
        }
    }

    #[test]
    fn successive_breadcrumb_requests_publish_only_the_latest_directory() {
        let mut fixture = BreadcrumbFixture::new();
        let first = fixture.root.path().to_path_buf();
        let latest = first.join("child");
        let previous = fixture.request(&first);
        fixture.request(&latest);
        let state = fixture.wait(&latest);
        assert!(previous.is_canceled());
        let names = state
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["file.rs"]);
        assert!(
            fixture
                .app
                .world()
                .get::<AsyncTask<FileBreadcrumbState>>(fixture.entity)
                .is_none()
        );
    }

    #[test]
    fn leaving_the_document_scope_cancels_its_breadcrumb_read() {
        let mut fixture = BreadcrumbFixture::new();
        let path = fixture.root.path().to_path_buf();
        let token = fixture.request(&path);
        fixture
            .app
            .world_mut()
            .get_mut::<FileView>(fixture.entity)
            .unwrap()
            .path = PathBuf::from("/different/file.rs");
        for _ in 0..3 {
            fixture.app.update();
        }
        assert!(token.is_canceled());
        assert!(
            fixture
                .app
                .world()
                .get::<AsyncTask<FileBreadcrumbState>>(fixture.entity)
                .is_none()
        );
        assert!(
            fixture
                .app
                .world()
                .get::<TaskOutcome<FileBreadcrumbState>>(fixture.entity)
                .is_none()
        );
        let state = fixture
            .app
            .world()
            .get::<vmux_ecs::UiState<vmux_contract::event::FileUiState>>(fixture.entity)
            .and_then(|state| state.retained.as_ref())
            .unwrap();
        assert!(state.document.breadcrumb.entries.is_empty());
    }

    #[test]
    fn projection_filters_hidden_entries_before_indexing() {
        let file = FileView {
            path: PathBuf::from("/tmp"),
        };
        let directory = FileDir {
            entries: vec![
                BreadcrumbFixture::entry(".hidden", true),
                BreadcrumbFixture::entry("visible", false),
            ],
        };
        let navigation = FileDirectoryNavigation {
            path: file.path.clone(),
            parent_path: PathBuf::from("/"),
            parent_entries: vec![
                BreadcrumbFixture::entry(".parent", true),
                BreadcrumbFixture::entry("sibling", true),
            ],
            selected: 0,
            show_hidden: false,
        };

        let state = DirectoryStateSnapshot::from((&navigation, &file, &directory)).0;

        assert_eq!(
            state.entries,
            vec![BreadcrumbFixture::entry("visible", false)]
        );
        assert_eq!(
            state.parent_entries,
            vec![BreadcrumbFixture::entry("sibling", true)]
        );
        assert_eq!(
            SelectedDirEntry::from((&navigation, &directory)).0,
            Some(&BreadcrumbFixture::entry("visible", false))
        );
    }

    #[test]
    fn lists_dir_includes_dotfiles_dirs_first() {
        let tmp = vmux_test::TempDir::new("vmux-ed-src-host-directory").unwrap();
        fs::create_dir(tmp.path().join("zdir")).unwrap();
        fs::write(tmp.path().join("a.txt"), "x").unwrap();
        fs::write(tmp.path().join(".hidden"), "x").unwrap();
        let entries = DirectoryPath(tmp.path()).read();
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["zdir", ".hidden", "a.txt"]);
    }

    #[test]
    fn project_root_walks_up_to_git_dir() {
        let tmp = vmux_test::TempDir::new("vmux-ed-src-host-directory").unwrap();
        let root = tmp.path();
        fs::create_dir(root.join(".git")).unwrap();
        let sub = root.join("crates").join("x");
        fs::create_dir_all(&sub).unwrap();
        let file = sub.join("lib.rs");
        fs::write(&file, "x").unwrap();
        assert_eq!(DirectoryPath(&file).project_root(), root);
        assert_eq!(DirectoryPath(&sub).project_root(), root);
    }

    #[test]
    fn project_root_falls_back_to_containing_dir() {
        let tmp = vmux_test::TempDir::new("vmux-ed-src-host-directory").unwrap();
        let sub = tmp.path().join("nogit");
        fs::create_dir(&sub).unwrap();
        let file = sub.join("a.txt");
        fs::write(&file, "x").unwrap();
        assert_eq!(DirectoryPath(&file).project_root(), sub);
    }

    #[test]
    fn project_root_uses_full_knowledge_vault() {
        let tmp = vmux_test::TempDir::new("vmux-ed-src-host-directory").unwrap();
        let knowledge = tmp.path().join("knowledge");
        let projects = knowledge.join("projects");
        fs::create_dir_all(&projects).unwrap();
        let file = projects.join("note.md");
        fs::write(&file, "# Note").unwrap();
        assert_eq!(
            ProjectRoot::from((file.as_path(), knowledge.as_path())).0,
            knowledge
        );
    }

    #[test]
    fn parent_listing_of_nested_is_some_root_is_empty() {
        let tmp = vmux_test::TempDir::new("vmux-ed-src-host-directory").unwrap();
        let child = tmp.path().join("child");
        fs::create_dir(&child).unwrap();
        let (pp, pe) = DirectoryPath(&child).parent();
        assert_eq!(pp, tmp.path().to_string_lossy());
        assert!(pe.iter().any(|e| e.name == "child"));

        let (rp, re) = DirectoryPath(Path::new("/")).parent();
        assert!(rp.is_empty());
        assert!(re.is_empty());
    }
}
