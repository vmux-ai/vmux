use bevy_ecs::prelude::*;
#[cfg(all(unix, not(target_os = "macos")))]
use std::ffi::OsString;
use std::fs;
#[cfg(all(unix, not(target_os = "macos")))]
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use vmux_ecs::time::TimePlugin;
use vmux_git::worktree;

use vmux_git::worktree::{CheckoutInfo, WorktreeInfo};

use super::super::*;
use super::fixture::{
    CapturedStartupDir, CheckoutFixture, ObservationInput, git, init_repo, observe, observe_edit,
};
use crate::tab::{Tab, TabWorkspace, TabWorktree};

fn emit_event(input: Res<ObservationInput>, mut observations: MessageWriter<TabDirectoryObserved>) {
    observations.write(TabDirectoryObserved {
        tab: input.tab,
        path: input.path.clone(),
        kind: TabDirectoryObservationKind::Read,
    });
}

fn capture_startup_dir(
    input: Res<ObservationInput>,
    tabs: Query<&Tab>,
    mut captured: ResMut<CapturedStartupDir>,
) {
    captured.0 = tabs.get(input.tab).unwrap().startup_dir.clone();
}

#[test]
fn observation_rebinds_managed_tab_to_same_repo_checkout() {
    let repo = init_repo();
    let managed_root = vmux_test::TempDir::new("vmux-layout-observe").unwrap();
    let managed = CheckoutFixture::new(repo.path(), managed_root.path())
        .create("managed")
        .unwrap();
    let touched = repo.path().join("seed.txt");
    let expected = repo
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn((
            Tab {
                name: "tab".into(),
                startup_dir: Some(managed.execution_dir.to_string_lossy().into_owned()),
            },
            TabWorkspace {
                project_dir: repo.path().to_string_lossy().into_owned(),
            },
            managed.metadata.clone(),
        ))
        .id();

    observe_edit(&mut app, tab, &touched);

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(expected.as_str())
    );
    assert!(app.world().get::<TabWorktree>(tab).is_none());
    assert!(
        Path::new(&managed.metadata.checkout_dir).is_dir(),
        "old checkout is preserved"
    );
}

#[test]
fn observation_rebinds_before_same_frame_consumers() {
    let repo = init_repo();
    let managed_root = vmux_test::TempDir::new("vmux-layout-observe").unwrap();
    let managed = CheckoutFixture::new(repo.path(), managed_root.path())
        .create("managed")
        .unwrap();
    let expected = repo
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ))
    .init_resource::<CapturedStartupDir>();
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "tab".into(),
            startup_dir: Some(managed.execution_dir.to_string_lossy().into_owned()),
        })
        .id();
    app.insert_resource(ObservationInput {
        tab,
        path: repo.path().join("seed.txt"),
    })
    .add_systems(Update, emit_event.before(TabDirectoryRebindSet))
    .add_systems(Update, capture_startup_dir.after(TabDirectoryRebindSet));

    app.update();

    assert_eq!(
        app.world().resource::<CapturedStartupDir>().0.as_deref(),
        Some(expected.as_str())
    );
}

#[test]
fn observation_rebinds_repeatedly_within_same_repo() {
    let repo = init_repo();
    let managed_root = vmux_test::TempDir::new("vmux-layout-observe").unwrap();
    let first = CheckoutFixture::new(repo.path(), managed_root.path())
        .create("first")
        .unwrap();
    let second_path = repo.path().join(".worktrees/second");
    let repo_checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&repo_checkout, second_path.as_path(), "vmux/second", "main")).unwrap();
    let second_file = second_path.join("seed.txt");
    let main_file = repo.path().join("seed.txt");
    let second_expected = second_path
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let main_expected = repo
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "tab".into(),
            startup_dir: Some(first.execution_dir.to_string_lossy().into_owned()),
        })
        .id();

    observe(&mut app, tab, &second_file);
    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(second_expected.as_str())
    );

    observe(&mut app, tab, &main_file);
    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(main_expected.as_str())
    );
}

#[test]
fn observation_keeps_same_checkout_directory() {
    let repo = init_repo();
    let original = repo
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "tab".into(),
            startup_dir: Some(original.clone()),
        })
        .id();

    observe(&mut app, tab, &repo.path().join("seed.txt"));

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(original.as_str())
    );
}

#[test]
fn observation_rebinds_from_main_checkout_to_nested_linked_worktree() {
    let repo = init_repo();
    let linked_path = repo.path().join(".worktrees/linked");
    let repo_checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&repo_checkout, linked_path.as_path(), "vmux/linked", "main")).unwrap();
    let expected = linked_path
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "tab".into(),
            startup_dir: Some(repo.path().to_string_lossy().into_owned()),
        })
        .id();

    observe(&mut app, tab, &linked_path.join("seed.txt"));

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(expected.as_str())
    );
}

#[test]
fn observation_ignores_unrelated_repo_nested_inside_checkout() {
    let repo = init_repo();
    let nested = repo.path().join("vendor/nested");
    fs::create_dir_all(&nested).unwrap();
    git(&nested, &["init", "-q", "-b", "main"]);
    git(&nested, &["config", "user.email", "t@example.com"]);
    git(&nested, &["config", "user.name", "Test"]);
    git(&nested, &["config", "commit.gpgsign", "false"]);
    fs::write(nested.join("nested.txt"), "nested\n").unwrap();
    git(&nested, &["add", "nested.txt"]);
    git(&nested, &["commit", "-qm", "init"]);
    let original = repo.path().to_string_lossy().into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "tab".into(),
            startup_dir: Some(original.clone()),
        })
        .id();

    observe(&mut app, tab, &nested.join("nested.txt"));

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(original.as_str())
    );
}

#[test]
fn checkout_observation_revalidates_the_canonical_startup_directory() {
    let first = init_repo();
    let second = init_repo();
    let linked = second.path().join(".worktrees/next");
    git(
        second.path(),
        &["worktree", "add", "-qb", "next", linked.to_str().unwrap()],
    );
    let first_dir = first
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let second_dir = second
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "tab".into(),
            startup_dir: Some(first_dir.clone()),
        })
        .id();

    observe(&mut app, tab, &second.path().join("seed.txt"));
    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(first_dir.as_str())
    );
    app.world_mut().get_mut::<Tab>(tab).unwrap().startup_dir = Some(second_dir.clone());
    observe(&mut app, tab, &first.path().join("seed.txt"));
    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(second_dir.as_str())
    );
    observe(&mut app, tab, &linked.join("seed.txt"));
    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        linked.canonicalize().unwrap().to_str()
    );
}

#[test]
fn checkout_observation_revalidates_changed_git_common_directory() {
    let first = init_repo();
    let second = init_repo();
    let linked = first.path().join(".worktrees/linked");
    git(
        first.path(),
        &["worktree", "add", "-qb", "linked", linked.to_str().unwrap()],
    );
    let linked_dir = linked
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "tab".into(),
            startup_dir: Some(linked_dir.clone()),
        })
        .id();

    observe(&mut app, tab, &second.path().join("seed.txt"));
    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(linked_dir.as_str())
    );
    let marker = fs::read_to_string(linked.join(".git")).unwrap();
    let admin = PathBuf::from(marker.trim().strip_prefix("gitdir: ").unwrap());
    fs::write(
        admin.join("commondir"),
        second
            .path()
            .join(".git")
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .as_bytes(),
    )
    .unwrap();
    observe(&mut app, tab, &second.path().join("seed.txt"));
    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        second.path().canonicalize().unwrap().to_str()
    );
}

#[test]
fn removing_a_tab_retires_its_checkout_observation_before_reuse() {
    for same_frame in [false, true] {
        let first = init_repo();
        let second = init_repo();
        let first_dir = first
            .path()
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            vmux_ecs::OperationPlugin,
            worktree::JobsPlugin,
            WorktreePlugin,
        ));
        let tab = app
            .world_mut()
            .spawn(Tab {
                name: "old".into(),
                startup_dir: Some(first_dir.clone()),
            })
            .id();

        observe_edit(&mut app, tab, &second.path().join("seed.txt"));
        assert_eq!(
            app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
            second.path().canonicalize().unwrap().to_str()
        );
        assert!(
            app.world()
                .get::<CheckoutObservation>(tab)
                .unwrap()
                .0
                .is_some()
        );
        app.world_mut().entity_mut(tab).remove::<Tab>();
        if !same_frame {
            app.update();
            assert!(app.world().get::<CheckoutObservation>(tab).is_none());
        }
        app.world_mut().entity_mut(tab).insert(Tab {
            name: "new".into(),
            startup_dir: Some(first_dir.clone()),
        });
        app.update();
        assert!(
            app.world()
                .get::<CheckoutObservation>(tab)
                .unwrap()
                .0
                .is_none(),
            "same-frame replacement: {same_frame}"
        );
        observe(&mut app, tab, &second.path().join("seed.txt"));
        assert_eq!(
            app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
            Some(first_dir.as_str())
        );
    }
}

#[test]
fn repeated_directory_observations_keep_each_tabs_latest_checkout() {
    let first = init_repo();
    let second = init_repo();
    let third = init_repo();
    let linked = third.path().join(".worktrees/next");
    git(
        third.path(),
        &["worktree", "add", "-qb", "next", linked.to_str().unwrap()],
    );
    let first_dir = first
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "changing".into(),
            startup_dir: Some(first_dir.clone()),
        })
        .id();
    let untouched = app
        .world_mut()
        .spawn(Tab {
            name: "untouched".into(),
            startup_dir: Some(first_dir.clone()),
        })
        .id();
    app.update();
    for repository in [&second, &third] {
        app.world_mut()
            .resource_mut::<Messages<TabDirectoryObserved>>()
            .write(TabDirectoryObserved {
                tab,
                path: repository.path().join("seed.txt"),
                kind: TabDirectoryObservationKind::Edit,
            });
    }
    app.update();
    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        third.path().canonicalize().unwrap().to_str()
    );
    assert_eq!(
        app.world().get::<TabWorkspace>(tab).unwrap().project_dir,
        third.path().canonicalize().unwrap().to_string_lossy()
    );
    observe(&mut app, tab, &second.path().join("seed.txt"));
    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        third.path().canonicalize().unwrap().to_str()
    );
    observe(&mut app, tab, &linked.join("seed.txt"));
    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        linked.canonicalize().unwrap().to_str()
    );
    assert_eq!(
        app.world()
            .get::<Tab>(untouched)
            .unwrap()
            .startup_dir
            .as_deref(),
        Some(first_dir.as_str())
    );
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn observation_ignores_non_utf8_checkout_root() {
    let current = init_repo();
    let observed_parent = vmux_test::TempDir::new("vmux-layout-observe").unwrap();
    let observed = observed_parent
        .path()
        .join(OsString::from_vec(b"repo-\xff".to_vec()));
    fs::create_dir(&observed).unwrap();
    git(&observed, &["init", "-q", "-b", "main"]);
    git(&observed, &["config", "user.email", "t@example.com"]);
    git(&observed, &["config", "user.name", "Test"]);
    git(&observed, &["config", "commit.gpgsign", "false"]);
    fs::write(observed.join("seed.txt"), "seed\n").unwrap();
    git(&observed, &["add", "seed.txt"]);
    git(&observed, &["commit", "-qm", "init"]);
    let original = current.path().to_string_lossy().into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "tab".into(),
            startup_dir: Some(original.clone()),
        })
        .id();

    observe_edit(&mut app, tab, &observed.join("seed.txt"));

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(original.as_str())
    );
}

#[test]
fn observation_ignores_unrelated_and_invalid_paths() {
    let repo = init_repo();
    let other = init_repo();
    let non_git = vmux_test::TempDir::new("vmux-layout-observe").unwrap();
    let non_git_file = non_git.path().join("file.txt");
    fs::write(&non_git_file, "x").unwrap();
    let missing = repo.path().join("missing.txt");
    let original = repo.path().to_string_lossy().into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "tab".into(),
            startup_dir: Some(original.clone()),
        })
        .id();

    observe(&mut app, tab, &other.path().join("seed.txt"));
    observe(&mut app, tab, &non_git_file);
    observe(&mut app, tab, &missing);

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(original.as_str())
    );
}

#[test]
fn observation_rebinds_to_different_repo_on_edit() {
    let current = init_repo();
    let observed = init_repo();
    let expected = observed
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "tab".into(),
            startup_dir: Some(current.path().to_string_lossy().into_owned()),
        })
        .id();

    observe_edit(&mut app, tab, &observed.path().join("seed.txt"));

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(expected.as_str())
    );
}

#[test]
fn observation_rebinds_from_non_git_directory_on_edit() {
    let current = vmux_test::TempDir::new("vmux-layout-observe").unwrap();
    let observed = init_repo();
    let expected = observed
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "tab".into(),
            startup_dir: Some(current.path().to_string_lossy().into_owned()),
        })
        .id();

    observe_edit(&mut app, tab, &observed.path().join("seed.txt"));

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(expected.as_str())
    );
}

#[test]
fn observation_keeps_non_git_directory_on_read() {
    let current = vmux_test::TempDir::new("vmux-layout-observe").unwrap();
    let observed = init_repo();
    let original = current
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "tab".into(),
            startup_dir: Some(original.clone()),
        })
        .id();

    observe(&mut app, tab, &observed.path().join("seed.txt"));

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(original.as_str())
    );
}

#[test]
fn relative_observation_is_ignored() {
    let current = vmux_test::TempDir::new("vmux-layout-observe").unwrap();
    let original = current.path().to_string_lossy().into_owned();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "tab".into(),
            startup_dir: Some(original.clone()),
        })
        .id();

    observe(&mut app, tab, Path::new("."));

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(original.as_str())
    );
}

#[test]
fn observation_keeps_missing_current_directory_on_edit() {
    let current = vmux_test::TempDir::new("vmux-layout-observe").unwrap();
    let original = current.path().to_string_lossy().into_owned();
    drop(current);
    let observed = init_repo();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "tab".into(),
            startup_dir: Some(original.clone()),
        })
        .id();

    observe_edit(&mut app, tab, &observed.path().join("seed.txt"));

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(original.as_str())
    );
}
