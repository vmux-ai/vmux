use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use vmux_contract::event::ExplorerCreateFilePromptRequest;
use vmux_ecs::page::PageReady;
use vmux_ecs::{Dirty, UiEvent};

use super::*;

#[test]
fn explorer_tree_rows_follow_expanded_directories() {
    let tmp = ExplorerApp::git_repo();
    let src = tmp.path().join("src");
    let mut app = ExplorerApp::hidden();
    let view = app
        .world_mut()
        .spawn((
            ExplorerDocument {
                path: tmp.path().join("README.md"),
            },
            ExplorerFocusState::default(),
            PageReady {},
        ))
        .id();
    SentReveals::watch(&mut app, view);
    ExplorerApp::wait_for_children(&mut app, tmp.path(), tmp.path());
    ExplorerApp::toggle(&mut app, view, &src);
    ExplorerApp::wait_for_children(&mut app, tmp.path(), &src);
    app.update();
    let tree = app
        .world()
        .resource::<SentReveals>()
        .state
        .as_ref()
        .unwrap()
        .explorer
        .explorer_tree
        .as_ref()
        .unwrap();
    let actual: Vec<(&str, u16)> = tree
        .rows
        .iter()
        .map(|row| (row.name.as_str(), row.depth))
        .collect();
    assert_eq!(
        actual,
        vec![(".git", 0), ("src", 0), ("lib.rs", 1), ("README.md", 0)]
    );
    assert!(tree.rows[1].expanded);
    assert!(!tree.rows[1].loading);
}

#[test]
fn a_new_entry_uses_the_selected_directory_or_file_parent() {
    let root = PathBuf::from("/r");
    let source = root.join("src");
    let mut app = ExplorerApp::hidden();
    app.add_plugins((vmux_ecs::UiIpcPlugin, ExplorerEntryPlugin));
    let tree = app.world_mut().spawn(ExplorerTree::from(root.clone())).id();
    let page = app.world_mut().spawn(UsesExplorerTree(tree)).id();
    app.world_mut().spawn((
        ChildOf(tree),
        TreeDirectory { path: root.clone() },
        ExplorerDirectoryEntries(vec![
            FileDirEntry {
                name: "src".into(),
                path: source.to_string_lossy().into_owned(),
                is_dir: true,
            },
            FileDirEntry {
                name: "lib.rs".into(),
                path: source.join("lib.rs").to_string_lossy().into_owned(),
                is_dir: false,
            },
        ]),
    ));
    app.finish();
    app.cleanup();
    app.world_mut().trigger(UiEvent {
        page,
        payload: ExplorerCreateFilePromptRequest {
            path: source.to_string_lossy().into_owned(),
        },
    });
    app.world_mut().flush();
    assert_eq!(
        app.world().get::<entry::PromptTarget>(page).unwrap().path,
        source
    );
    app.world_mut().trigger(UiEvent {
        page,
        payload: ExplorerCreateFilePromptRequest {
            path: source.join("lib.rs").to_string_lossy().into_owned(),
        },
    });
    app.world_mut().flush();
    assert_eq!(
        app.world().get::<entry::PromptTarget>(page).unwrap().path,
        source
    );
}

#[test]
fn a_new_entry_uses_the_root_without_a_live_selection() {
    let root = PathBuf::from("/r");
    let mut app = ExplorerApp::hidden();
    app.add_plugins((vmux_ecs::UiIpcPlugin, ExplorerEntryPlugin));
    let tree = app.world_mut().spawn(ExplorerTree::from(root.clone())).id();
    let page = app.world_mut().spawn(UsesExplorerTree(tree)).id();
    app.finish();
    app.cleanup();
    app.world_mut().trigger(UiEvent {
        page,
        payload: ExplorerCreateFilePromptRequest {
            path: String::new(),
        },
    });
    app.world_mut().flush();
    assert_eq!(
        app.world().get::<entry::PromptTarget>(page).unwrap().path,
        root
    );
    app.world_mut().trigger(UiEvent {
        page,
        payload: ExplorerCreateFilePromptRequest {
            path: "/r/dropped".into(),
        },
    });
    app.world_mut().flush();
    assert_eq!(
        app.world().get::<entry::PromptTarget>(page).unwrap().path,
        root
    );
}

#[test]
fn init_builds_root_listing_and_marks_dirty() {
    let tmp = ExplorerApp::git_repo();
    let file = tmp.path().join("src").join("lib.rs");
    let mut app = ExplorerApp::hidden();
    let e = app
        .world_mut()
        .spawn((
            ExplorerDocument { path: file },
            ExplorerFocusState::default(),
        ))
        .id();
    ExplorerApp::wait_for_children(&mut app, tmp.path(), tmp.path());
    let tree_of = app.world().get::<UsesExplorerTree>(e).unwrap();
    assert_eq!(
        app.world().get::<ExplorerTree>(tree_of.0).unwrap().root,
        tmp.path()
    );
    assert!(ExplorerApp::is_expanded(&app, tmp.path(), tmp.path()));
    assert!(
        ExplorerApp::entries(&app, tmp.path(), tmp.path())
            .unwrap()
            .iter()
            .any(|x| x.name == "src")
    );
    assert!(app.world().get::<Dirty<ExplorerTree>>(e).is_some());
}

#[test]
fn a_second_page_on_a_warm_root_reuses_the_loaded_tree() {
    let tmp = ExplorerApp::git_repo();
    let src = tmp.path().join("src");
    let mut app = ExplorerApp::hidden();
    let first = app
        .world_mut()
        .spawn((
            ExplorerDocument {
                path: tmp.path().join("README.md"),
            },
            ExplorerFocusState::default(),
        ))
        .id();
    ExplorerApp::wait_for_children(&mut app, tmp.path(), &src);
    app.world_mut()
        .entity_mut(first)
        .remove::<Dirty<ExplorerTree>>();
    let second = app
        .world_mut()
        .spawn((
            ExplorerDocument {
                path: src.join("lib.rs"),
            },
            ExplorerFocusState::default(),
        ))
        .id();
    app.update();
    let first_tree = app.world().get::<UsesExplorerTree>(first).unwrap().0;
    let second_tree = app.world().get::<UsesExplorerTree>(second).unwrap().0;
    assert_eq!(first_tree, second_tree);
    let users = app.world().get::<ExplorerTreeUsers>(first_tree).unwrap();
    assert!(users.0.contains(&first));
    assert!(users.0.contains(&second));
    assert!(
        app.world().get::<Dirty<ExplorerTree>>(second).is_some(),
        "a page joining a warm root must still be asked to draw its tree"
    );
    assert!(
        app.world().get::<Dirty<ExplorerTree>>(first).is_none(),
        "a page joining a warm root must not re-walk the directories others already hold"
    );
}

#[test]
fn expansion_outlives_the_page_that_made_it() {
    let tmp = ExplorerApp::git_repo();
    let src = tmp.path().join("src");
    let mut app = ExplorerApp::hidden();
    let first = app
        .world_mut()
        .spawn((
            ExplorerDocument {
                path: tmp.path().join("README.md"),
            },
            ExplorerFocusState::default(),
        ))
        .id();
    ExplorerApp::wait_for_children(&mut app, tmp.path(), tmp.path());
    ExplorerApp::toggle(&mut app, first, &src);
    ExplorerApp::wait_for_children(&mut app, tmp.path(), &src);
    app.world_mut().entity_mut(first).despawn();
    app.update();
    assert!(
        ExplorerApp::is_expanded(&app, tmp.path(), &src),
        "closing a page must not collapse the workspace tree the next one opens on"
    );
}

#[test]
fn pruning_drops_the_stalest_idle_trees_and_never_a_live_one() {
    let mut app = App::new();
    app.world_mut().spawn(ExplorerPanelDefaults {
        default_visible: false,
        width: 240,
        loaded: true,
    });
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TreePlugin,
    ));
    let roots: Vec<PathBuf> = (0..EXPLORER_TREE_IDLE_CAPACITY + 2)
        .map(|n| PathBuf::from(format!("/project{n}")))
        .collect();
    let mut tree_entities = Vec::new();
    for (index, root) in roots.iter().enumerate() {
        let mut tree = ExplorerTree::from(root.clone());
        tree.used -= Duration::from_secs((roots.len() - index) as u64);
        let entity = app.world_mut().spawn(tree).id();
        app.world_mut()
            .spawn((ChildOf(entity), TreeDirectory { path: root.clone() }));
        tree_entities.push(entity);
    }
    let live = app
        .world_mut()
        .spawn((
            ExplorerFocusState::default(),
            UsesExplorerTree(tree_entities[0]),
        ))
        .id();
    let closed = app.world_mut().spawn(ExplorerFocusState::default()).id();
    app.world_mut()
        .entity_mut(closed)
        .remove::<ExplorerFocusState>();

    app.update();

    assert!(
        app.world()
            .iter_entities()
            .filter_map(|entity| entity.get::<ExplorerTree>())
            .any(|tree| tree.root == roots[0]),
        "a root a page still shows must survive however stale it is"
    );
    assert!(
        !app.world()
            .iter_entities()
            .filter_map(|entity| entity.get::<ExplorerTree>())
            .any(|tree| tree.root == roots[1]),
        "the stalest idle root is the one that goes"
    );
    assert!(
        !app.world()
            .iter_entities()
            .filter_map(|entity| entity.get::<TreeDirectory>())
            .any(|dir| dir.path == roots[1]),
        "despawning an idle tree must remove its canonical child directories"
    );
    assert!(
        app.world()
            .iter_entities()
            .filter_map(|entity| entity.get::<ExplorerTree>())
            .any(|tree| tree.root == *roots.last().unwrap())
    );
    assert_eq!(
        app.world()
            .iter_entities()
            .filter_map(|entity| entity.get::<ExplorerTree>())
            .count(),
        EXPLORER_TREE_IDLE_CAPACITY + 1
    );
    assert!(app.world().get_entity(live).is_ok());
}

#[test]
fn refreshing_the_root_also_refreshes_expanded_subdirectories() {
    let tmp = ExplorerApp::git_repo();
    let src = tmp.path().join("src");
    let mut app = ExplorerApp::hidden();
    let view = app
        .world_mut()
        .spawn((
            ExplorerDocument {
                path: tmp.path().join("README.md"),
            },
            ExplorerFocusState::default(),
        ))
        .id();
    ExplorerApp::wait_for_children(&mut app, tmp.path(), tmp.path());
    ExplorerApp::toggle(&mut app, view, &src);
    ExplorerApp::wait_for_children(&mut app, tmp.path(), &src);
    fs::write(src.join("added.rs"), "pub fn added() {}\n").unwrap();
    app.world_mut().trigger(UiEvent {
        page: view,
        payload: ExplorerTreeRefresh {
            path: tmp.path().to_string_lossy().into_owned(),
        },
    });
    ExplorerApp::wait_for_children(&mut app, tmp.path(), &src);
    assert!(
        ExplorerApp::entries(&app, tmp.path(), &src)
            .unwrap()
            .iter()
            .any(|entry| entry.name == "added.rs")
    );
}

#[test]
fn expanding_warms_the_next_level_and_stops_there() {
    let tmp = ExplorerApp::git_repo();
    let deep = tmp.path().join("src").join("deep");
    fs::create_dir_all(&deep).unwrap();
    let mut app = ExplorerApp::hidden();
    app.world_mut().spawn((
        ExplorerDocument {
            path: tmp.path().join("README.md"),
        },
        ExplorerFocusState::default(),
    ));

    ExplorerApp::wait_for_children(&mut app, tmp.path(), tmp.path());
    ExplorerApp::wait_for_children(&mut app, tmp.path(), &tmp.path().join("src"));

    for _ in 0..200 {
        app.update();
        thread::yield_now();
    }
    assert!(
        !ExplorerApp::is_expanded(&app, tmp.path(), &tmp.path().join("src")),
        "warming must not expand anything on the user's behalf"
    );
    assert!(
        ExplorerApp::entries(&app, tmp.path(), &deep).is_none(),
        "a warmed directory must not warm its own children, or a deep tree loads itself"
    );
}
