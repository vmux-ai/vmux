use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use vmux_ecs::UiEvent;

use super::*;
use crate::host::editor::FileView;

#[test]
fn toggle_expands_then_collapses_subdir() {
    let tmp = ExplorerApp::git_repo();
    let file = tmp.path().join("README.md");
    let mut app = ExplorerApp::hidden();
    let e = app
        .world_mut()
        .spawn((FileView { path: file }, ExplorerState::default()))
        .id();
    ExplorerApp::wait_for_children(&mut app, tmp.path(), tmp.path());
    let src = tmp.path().join("src");
    ExplorerApp::toggle(&mut app, e, &src);
    ExplorerApp::wait_for_children(&mut app, tmp.path(), &src);
    assert!(ExplorerApp::is_expanded(&app, tmp.path(), &src));
    assert!(
        ExplorerApp::entries(&app, tmp.path(), &src)
            .unwrap()
            .iter()
            .any(|x| x.name == "lib.rs")
    );
    ExplorerApp::toggle(&mut app, e, &src);
    app.update();
    assert!(!ExplorerApp::is_expanded(&app, tmp.path(), &src));
}

#[test]
fn reveal_current_expands_ancestors_and_focuses_file() {
    let tmp = ExplorerApp::git_repo();
    let file = tmp.path().join("src").join("lib.rs");
    let mut app = ExplorerApp::hidden();
    let e = app
        .world_mut()
        .spawn((FileView { path: file.clone() }, ExplorerState::default()))
        .id();
    ExplorerApp::wait_for_children(&mut app, tmp.path(), tmp.path());
    app.world_mut().trigger(UiEvent {
        page: e,
        payload: ExplorerRevealCurrent,
    });
    let src = tmp.path().join("src");
    ExplorerApp::wait_for_children(&mut app, tmp.path(), &src);
    assert!(ExplorerApp::is_expanded(&app, tmp.path(), tmp.path()));
    assert!(ExplorerApp::is_expanded(&app, tmp.path(), &src));
    assert_eq!(
        app.world()
            .get::<ExplorerState>(e)
            .unwrap()
            .focus_path
            .as_deref(),
        Some(file.as_path())
    );
}

#[test]
fn repeated_reveal_skips_unchanged_tree_rebuild() {
    let tmp = ExplorerApp::git_repo();
    let file = tmp.path().join("src").join("lib.rs");
    let mut app = ExplorerApp::hidden();
    let e = app
        .world_mut()
        .spawn((FileView { path: file }, ExplorerState::default()))
        .id();
    ExplorerApp::wait_for_children(&mut app, tmp.path(), tmp.path());
    app.world_mut().trigger(UiEvent {
        page: e,
        payload: ExplorerRevealCurrent,
    });
    ExplorerApp::wait_for_children(&mut app, tmp.path(), &tmp.path().join("src"));
    app.world_mut().entity_mut(e).remove::<ExplorerTreeDirty>();
    app.world_mut()
        .get_mut::<ExplorerState>(e)
        .unwrap()
        .focus_path = None;
    app.world_mut().trigger(UiEvent {
        page: e,
        payload: ExplorerRevealCurrent,
    });
    assert!(app.world().get::<ExplorerTreeDirty>(e).is_none());
    assert!(
        app.world()
            .get::<ExplorerState>(e)
            .unwrap()
            .focus_path
            .is_none()
    );
}

#[test]
fn opening_a_file_reveals_it_without_an_explicit_request() {
    let tmp = ExplorerApp::git_repo();
    let src = tmp.path().join("src");
    let file = src.join("lib.rs");
    let mut app = ExplorerApp::visible();
    let e = app
        .world_mut()
        .spawn((
            FileView {
                path: tmp.path().join("README.md"),
            },
            ExplorerState::default(),
        ))
        .id();
    ExplorerApp::wait_for_children(&mut app, tmp.path(), tmp.path());
    assert!(!ExplorerApp::is_expanded(&app, tmp.path(), &src));
    app.world_mut().get_mut::<FileView>(e).unwrap().path = file.clone();
    ExplorerApp::wait_for_children(&mut app, tmp.path(), &src);
    assert!(ExplorerApp::is_expanded(&app, tmp.path(), &src));
    assert_eq!(
        app.world()
            .get::<ExplorerState>(e)
            .unwrap()
            .focus_path
            .as_deref(),
        Some(file.as_path())
    );
}

#[test]
fn opening_a_file_leaves_a_hidden_explorer_collapsed() {
    let tmp = ExplorerApp::git_repo();
    let src = tmp.path().join("src");
    let mut app = ExplorerApp::hidden();
    let e = app
        .world_mut()
        .spawn((
            FileView {
                path: tmp.path().join("README.md"),
            },
            ExplorerState::default(),
        ))
        .id();
    ExplorerApp::wait_for_children(&mut app, tmp.path(), tmp.path());
    app.world_mut().get_mut::<FileView>(e).unwrap().path = src.join("lib.rs");
    for _ in 0..200 {
        app.update();
        std::thread::yield_now();
    }
    assert!(!ExplorerApp::is_expanded(&app, tmp.path(), &src));
    assert!(
        app.world()
            .get::<ExplorerState>(e)
            .unwrap()
            .focus_path
            .is_none()
    );
}

#[test]
fn only_an_asked_for_reveal_may_take_focus_from_the_editor() {
    let tmp = ExplorerApp::git_repo();
    let src = tmp.path().join("src");
    let mut app = ExplorerApp::visible();
    let e = app
        .world_mut()
        .spawn((
            FileView {
                path: tmp.path().join("README.md"),
            },
            ExplorerState::default(),
        ))
        .id();
    SentReveals::watch(&mut app, e);
    ExplorerApp::wait_for_children(&mut app, tmp.path(), tmp.path());
    let _ = SentReveals::drain(&mut app);
    app.world_mut().get_mut::<FileView>(e).unwrap().path = src.join("lib.rs");
    ExplorerApp::wait_for_children(&mut app, tmp.path(), &src);
    assert_eq!(
        SentReveals::drain(&mut app),
        vec![ExplorerReveal::Followed],
        "opening a file must not pull the caret out of the editor"
    );
    app.world_mut().trigger(UiEvent {
        page: e,
        payload: ExplorerRevealCurrent,
    });
    app.update();
    assert_eq!(
        SentReveals::drain(&mut app),
        vec![ExplorerReveal::Requested]
    );
}

#[test]
fn collapse_all_leaves_the_root_expanded_and_nothing_else() {
    let tmp = ExplorerApp::git_repo();
    let src = tmp.path().join("src");
    let mut app = ExplorerApp::visible();
    let e = app
        .world_mut()
        .spawn((
            FileView {
                path: src.join("lib.rs"),
            },
            ExplorerState::default(),
        ))
        .id();
    ExplorerApp::wait_for_children(&mut app, tmp.path(), &src);
    assert!(ExplorerApp::expanded_paths(&app, tmp.path()).len() > 1);
    app.world_mut().entity_mut(e).remove::<ExplorerTreeDirty>();
    app.world_mut().trigger(UiEvent {
        page: e,
        payload: ExplorerCollapseAll,
    });
    app.update();
    assert_eq!(
        ExplorerApp::expanded_paths(&app, tmp.path()),
        HashSet::from([tmp.path().to_path_buf()]),
        "dropping the root makes the next reveal look like a tree change and re-scroll"
    );
    assert!(app.world().get::<ExplorerTreeDirty>(e).is_some());
}

#[test]
fn showing_the_panel_reveals_without_taking_the_caret() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TreePlugin,
        PanelPlugin,
    ));
    let stack = app
        .world_mut()
        .spawn(StackExplorerVisibility { visible: false })
        .id();
    let view = app
        .world_mut()
        .spawn((
            FileView {
                path: PathBuf::from("/a.rs"),
            },
            ExplorerState::default(),
            ChildOf(stack),
        ))
        .id();
    SentReveals::watch(&mut app, view);
    app.update();

    app.world_mut().trigger(UiEvent {
        page: view,
        payload: ExplorerPanelSetVisible { visible: true },
    });
    app.update();

    assert_eq!(
        SentReveals::drain(&mut app),
        vec![ExplorerReveal::Followed],
        "opening the panel shows where you are; it does not move the keyboard there"
    );
}

#[test]
fn panel_visibility_is_shared_only_within_stack() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TreePlugin,
        PanelPlugin,
    ));
    let first_stack = app
        .world_mut()
        .spawn(StackExplorerVisibility { visible: true })
        .id();
    let second_stack = app
        .world_mut()
        .spawn(StackExplorerVisibility { visible: true })
        .id();
    let first = app
        .world_mut()
        .spawn((
            FileView {
                path: PathBuf::from("/a.rs"),
            },
            ExplorerState::default(),
            ExplorerPanelSent,
            ChildOf(first_stack),
        ))
        .id();
    let peer = app
        .world_mut()
        .spawn((
            FileView {
                path: PathBuf::from("/b.rs"),
            },
            ExplorerState::default(),
            ExplorerPanelSent,
            ChildOf(first_stack),
        ))
        .id();
    let other = app
        .world_mut()
        .spawn((
            FileView {
                path: PathBuf::from("/c.rs"),
            },
            ExplorerState::default(),
            ExplorerPanelSent,
            ChildOf(second_stack),
        ))
        .id();
    app.update();
    for entity in [first, peer, other] {
        app.world_mut().entity_mut(entity).insert(ExplorerPanelSent);
    }
    app.world_mut().trigger(UiEvent {
        page: first,
        payload: ExplorerPanelSetVisible { visible: false },
    });
    app.update();
    assert!(
        !app.world()
            .get::<StackExplorerVisibility>(first_stack)
            .unwrap()
            .visible
    );
    assert!(
        app.world()
            .get::<StackExplorerVisibility>(second_stack)
            .unwrap()
            .visible
    );
    assert!(app.world().get::<ExplorerPanelSent>(first).is_none());
    assert!(app.world().get::<ExplorerPanelSent>(peer).is_none());
    assert!(app.world().get::<ExplorerPanelSent>(other).is_some());
}

#[test]
fn panel_open_reveals_current_file() {
    let tmp = ExplorerApp::git_repo();
    let file = tmp.path().join("src").join("lib.rs");
    let mut app = ExplorerApp::hidden();
    app.add_plugins(PanelPlugin);
    let stack = app
        .world_mut()
        .spawn(StackExplorerVisibility { visible: false })
        .id();
    let e = app
        .world_mut()
        .spawn((
            FileView { path: file.clone() },
            ExplorerState::default(),
            ChildOf(stack),
        ))
        .id();
    ExplorerApp::wait_for_children(&mut app, tmp.path(), tmp.path());
    app.world_mut().trigger(UiEvent {
        page: e,
        payload: ExplorerPanelSetVisible { visible: true },
    });
    ExplorerApp::wait_for_children(&mut app, tmp.path(), &tmp.path().join("src"));
    assert!(
        app.world()
            .get::<StackExplorerVisibility>(stack)
            .unwrap()
            .visible
    );
    let st = app.world().get::<ExplorerState>(e).unwrap();
    assert_eq!(st.focus_path.as_deref(), Some(file.as_path()));
}

#[test]
fn panel_width_clamps() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        PanelPlugin,
    ));
    app.update();
    let e = app
        .world_mut()
        .spawn(FileView {
            path: PathBuf::from("/x"),
        })
        .id();
    app.world_mut().trigger(UiEvent {
        page: e,
        payload: ExplorerPanelWidth { px: 9000 },
    });
    let mut defaults = app.world_mut().query::<&ExplorerPanelDefaults>();
    assert_eq!(defaults.single(app.world()).unwrap().width, 600);
}

#[test]
fn open_editors_track_on_navigate_and_close() {
    let tmp = vmux_test::TestTempDir::new("vmux-ed-ost-explorer-tests-panel").unwrap();
    let dir = tmp.path().join("src");
    fs::create_dir(&dir).unwrap();
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TabsPlugin,
    ));

    let a = PathBuf::from("/proj/a.rs");
    let b = PathBuf::from("/proj/b.rs");
    let e = app
        .world_mut()
        .spawn((FileView { path: a.clone() }, ExplorerState::default()))
        .id();
    app.update();
    app.world_mut().get_mut::<FileView>(e).unwrap().path = b.clone();
    app.update();
    let st = app.world().get::<ExplorerState>(e).unwrap();
    assert_eq!(st.open_editors, vec![a.clone(), b.clone()]);
    app.world_mut().trigger(UiEvent {
        page: e,
        payload: ExplorerCloseEditor {
            path: a.to_string_lossy().to_string(),
        },
    });
    let st = app.world().get::<ExplorerState>(e).unwrap();
    assert_eq!(st.open_editors, vec![b.clone()]);
    app.world_mut().get_mut::<FileView>(e).unwrap().path = dir.clone();
    app.update();
    let st = app.world().get::<ExplorerState>(e).unwrap();
    assert_eq!(
        st.open_editors,
        vec![b.clone(), dir],
        "a directory the reader navigated to needs a tab of its own, or the only way out \
         of the navigator is to open another file"
    );
    let c = PathBuf::from("/proj/c.rs");
    app.world_mut().get_mut::<FileView>(e).unwrap().path = c.clone();
    app.update();
    let st = app.world().get::<ExplorerState>(e).unwrap();
    assert_eq!(
        st.open_editors,
        vec![b, c],
        "opening a file from the directory navigator replaces that navigator tab"
    );
}
