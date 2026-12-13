use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use vmux_ecs::UiEvent;

use bevy_cef::prelude::*;
use vmux_api::{BinEvent, UiEventPermissions};
use vmux_ecs::event::{ExplorerReveal, FileUiState};

use super::*;

mod panel;
mod tree;

impl ExplorerState {
    fn holding(paths: &[&str]) -> Self {
        Self {
            open_editors: paths.iter().map(PathBuf::from).collect(),
            ..Self::default()
        }
    }
}

struct ExplorerApp;

impl ExplorerApp {
    fn git_repo() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join(".git")).unwrap();
        fs::create_dir(tmp.path().join("src")).unwrap();
        fs::write(tmp.path().join("README.md"), "# hi\n").unwrap();
        fs::write(tmp.path().join("src").join("lib.rs"), "fn main(){}\n").unwrap();
        tmp
    }

    fn toggle(app: &mut App, e: Entity, path: &Path) {
        app.world_mut().trigger(UiEvent {
            page: e,
            payload: ExplorerTreeToggle {
                path: path.to_string_lossy().to_string(),
            },
        });
    }

    fn tree_entity(app: &App, root: &Path) -> Entity {
        app.world()
            .iter_entities()
            .find_map(|entity| {
                let tree = entity.get::<ExplorerTree>()?;
                super::ExplorerTreeOps(tree)
                    .answers_for(root)
                    .then_some(entity.id())
            })
            .unwrap_or_else(|| panic!("no explorer tree for {}", root.display()))
    }

    fn directory_entity(app: &App, root: &Path, path: &Path) -> Option<Entity> {
        let tree = Self::tree_entity(app, root);
        app.world().iter_entities().find_map(|entity| {
            let parent = entity.get::<ChildOf>()?;
            let dir = entity.get::<ExplorerDirectory>()?;
            (parent.parent() == tree && dir.path == path).then_some(entity.id())
        })
    }

    fn is_expanded(app: &App, root: &Path, path: &Path) -> bool {
        Self::directory_entity(app, root, path).is_some_and(|entity| {
            app.world()
                .get::<ExplorerDirectoryExpanded>(entity)
                .is_some()
        })
    }

    fn expanded_paths(app: &App, root: &Path) -> HashSet<PathBuf> {
        let tree = Self::tree_entity(app, root);
        let mut expanded = HashSet::new();
        for entity in app.world().iter_entities() {
            if entity.get::<ChildOf>().is_some_and(|p| p.parent() == tree)
                && entity.get::<ExplorerDirectoryExpanded>().is_some()
                && let Some(dir) = entity.get::<ExplorerDirectory>()
            {
                expanded.insert(dir.path.clone());
            }
        }
        expanded
    }

    fn entries<'a>(app: &'a App, root: &Path, path: &Path) -> Option<&'a [FileDirEntry]> {
        let entity = Self::directory_entity(app, root, path)?;
        app.world()
            .get::<ExplorerDirectoryEntries>(entity)
            .map(|entries| entries.0.as_slice())
    }

    fn any_loading(app: &App, root: &Path) -> bool {
        let tree = Self::tree_entity(app, root);
        app.world().iter_entities().any(|entity| {
            entity.get::<ChildOf>().is_some_and(|p| p.parent() == tree)
                && entity.get::<ExplorerDirectoryLoading>().is_some()
        })
    }

    fn wait_for_children(app: &mut App, root: &Path, path: &Path) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            app.update();
            let loaded = app.world().iter_entities().any(|entity| {
                entity
                    .get::<ExplorerTree>()
                    .is_some_and(|tree| super::ExplorerTreeOps(tree).answers_for(root))
            }) && Self::entries(app, root, path).is_some()
                && !Self::any_loading(app, root);
            if loaded {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("directory load did not finish: {}", path.display());
    }

    fn hidden() -> App {
        Self::with(false)
    }

    fn visible() -> App {
        Self::with(true)
    }

    fn with(default_visible: bool) -> App {
        let mut app = App::new();
        app.world_mut().spawn(ExplorerPanelDefaults {
            default_visible,
            width: 240,
            loaded: true,
        });
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TreePlugin,
        ));
        app
    }
}

#[derive(Resource, Default)]
struct SentReveals {
    revision: u64,
    reveals: Vec<ExplorerReveal>,
    state: Option<FileUiState>,
}

impl SentReveals {
    fn watch(app: &mut App, webview: Entity) {
        let mut browsers = Browsers::default();
        browsers.set_externally_hosted(webview);
        app.add_plugins((vmux_ecs::UiStatePlugin::<FileUiState>::default(),))
            .insert_non_send(browsers)
            .init_resource::<Self>()
            .add_observer(Self::record);
        app.world_mut().entity_mut(webview).insert((
            vmux_ecs::UiIpcGeneration(1),
            vmux_ecs::UiIpcNavigationRevision(1),
            vmux_ecs::UiIpcEpoch(1),
            vmux_ecs::UiIpcReady,
            vmux_ecs::PageMetadata {
                url: "file:///repo".to_string(),
                ..Default::default()
            },
        ));
        app.world_mut().spawn(UiEventPermissions {
            url: "file:///repo",
            owns_subtree: false,
            permissions: &["FileUiState"],
        });
    }

    fn record(emit: On<vmux_ecs::UiEmitEvent>, mut sent: ResMut<Self>) {
        if emit.id != FileUiState::id() {
            return;
        }
        emit.receipt.mark_delivered();
        let frame = rkyv::from_bytes::<
            vmux_api::UiStateFrame<FileUiState, <FileUiState as vmux_api::UiState>::Update>,
            rkyv::rancor::Error,
        >(vmux_ecs::UiEmitEventOps(&emit).payload())
        .unwrap();
        let event = match frame {
            vmux_api::UiStateFrame::Snapshot(state) => state,
            vmux_api::UiStateFrame::Updates(updates) => {
                <FileUiState as vmux_api::UiState>::from_updates(sent.state.take(), updates)
            }
        };
        sent.state = Some(event.clone());
        let Some(focus) = event.explorer.explorer_focus else {
            return;
        };
        if focus.revision <= sent.revision {
            return;
        }
        sent.revision = focus.revision;
        sent.reveals.push(focus.reveal);
    }

    fn drain(app: &mut App) -> Vec<ExplorerReveal> {
        std::mem::take(&mut app.world_mut().resource_mut::<Self>().reveals)
    }
}
