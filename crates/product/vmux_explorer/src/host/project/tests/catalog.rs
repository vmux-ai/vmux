use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::os::unix::fs as unix_fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use bevy_tasks::IoTaskPool;
use vmux_contract::event::ExplorerDocument;
use vmux_ecs::UiPageReady;

use super::*;

#[test]
fn a_late_catalog_result_cannot_revert_committed_archive_state() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    fs::create_dir_all(root.path().join("repo/.git")).unwrap();
    let mut page = ProjectPage::registered_at(
        root.path(),
        crate::PROJECTS_ROOT,
        &[("vmux://projects/repo", "Repo", &root.path().join("repo"))],
    );
    page.wait_for_catalog();
    let stale = HashMap::from([(root.path().join("repo"), "before-archive".to_string())]);
    page.archive("vmux://projects/repo");
    let revision = page
        .app
        .world()
        .get::<ProjectPageRevision>(page.view)
        .unwrap()
        .value;
    let task = IoTaskPool::get().spawn(async move { stale });
    page.app
        .world_mut()
        .entity_mut(page.view)
        .insert(ProjectCatalogTask { revision, task });
    page.wait_for_catalog();
    let state = page
        .app
        .world()
        .get::<vmux_ecs::UiState<ProjectUiState>>(page.view)
        .and_then(|state| state.retained.as_ref())
        .unwrap();
    let ProjectView::Catalog(catalog) = &state.view else {
        panic!("expected project catalog");
    };
    assert!(
        catalog
            .entries
            .iter()
            .find(|entry| entry.url == "vmux://projects/repo")
            .unwrap()
            .archived
    );
}

#[test]
fn a_saved_project_cannot_retarget_a_page_that_moved_to_the_collection() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    let directory = root.path().join("repo");
    fs::create_dir_all(directory.join(".git")).unwrap();
    let mut page = ProjectPage::registered_at(
        root.path(),
        "vmux://projects/repo",
        &[("vmux://projects/repo", "Repo", &directory)],
    );
    page.wait_for_choices();
    page.app
        .world_mut()
        .get_mut::<vmux_ecs::PageMetadata>(page.view)
        .unwrap()
        .url = crate::PROJECTS_ROOT.into();
    page.app.world_mut().write_message(ProjectSaved {
        root: root.path().to_path_buf(),
        id: ProjectId("vmux://projects/repo".into()),
        directory,
        name: "Repo".into(),
        repository: None,
        revision: 1,
    });
    page.app.update();
    let state = page
        .app
        .world()
        .get::<vmux_ecs::UiState<ProjectUiState>>(page.view)
        .and_then(|state| state.retained.as_ref())
        .unwrap();
    assert!(!matches!(state.view, ProjectView::Detail(_)));
}

#[test]
fn the_project_catalog_runs_without_session_contributions() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    fs::create_dir_all(root.path().join("repo/.git")).unwrap();
    let mut page = ProjectPage::registered_at(
        root.path(),
        crate::PROJECTS_ROOT,
        &[("vmux://projects/repo", "Repo", &root.path().join("repo"))],
    );
    page.wait_for_catalog();
    let state = page
        .app
        .world()
        .get::<vmux_ecs::UiState<ProjectUiState>>(page.view)
        .and_then(|state| state.retained.as_ref())
        .unwrap();
    let ProjectView::Catalog(catalog) = &state.view else {
        panic!("expected project catalog");
    };
    assert_eq!(catalog.entries.len(), 1);
    assert_eq!(catalog.entries[0].ongoing_sessions, 0);
    assert_eq!(catalog.entries[0].stale_sessions, 0);
}

#[test]
fn project_detail_loads_switch_choices_without_replacing_its_target() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    fs::create_dir_all(root.path().join("one/.git")).unwrap();
    fs::create_dir_all(root.path().join("two/.git")).unwrap();
    let mut page = ProjectPage::registered_at(
        root.path(),
        "vmux://projects/one",
        &[
            ("vmux://projects/one", "One", &root.path().join("one")),
            ("vmux://projects/two", "Two", &root.path().join("two")),
        ],
    );
    page.wait_for_choices();
    let state = page
        .app
        .world()
        .get::<vmux_ecs::UiState<ProjectUiState>>(page.view)
        .and_then(|state| state.retained.as_ref())
        .unwrap();
    let ProjectView::Detail(detail) = &state.view else {
        panic!("catalog completion must retain the selected project");
    };
    assert_eq!(detail.id.0, "vmux://projects/one");
    assert_eq!(
        detail
            .choices
            .iter()
            .map(|entry| entry.url.as_str())
            .collect::<Vec<_>>(),
        ["vmux://projects/one", "vmux://projects/two"]
    );
}

#[test]
fn catalog_completion_before_the_initial_detail_state_is_retained() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    fs::create_dir_all(root.path().join("one/.git")).unwrap();
    fs::create_dir_all(root.path().join("two/.git")).unwrap();
    let mut page = ProjectPage::registered_at(
        root.path(),
        "vmux://projects/one",
        &[
            ("vmux://projects/one", "One", &root.path().join("one")),
            ("vmux://projects/two", "Two", &root.path().join("two")),
        ],
    );
    page.app
        .world_mut()
        .get_mut::<vmux_ecs::UiIpcEpoch>(page.view)
        .unwrap()
        .0 = 0;
    page.app.update();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let task = page
            .app
            .world()
            .get::<ProjectCatalogTask>(page.view)
            .expect("catalog result must survive the initial state publication");
        if task.task.is_finished() {
            break;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(1));
    }
    page.app
        .world_mut()
        .get_mut::<vmux_ecs::UiIpcEpoch>(page.view)
        .unwrap()
        .0 = 1;
    page.app
        .world_mut()
        .trigger(UiPageReady { page: page.view });
    page.wait_for_choices();

    let state = page
        .app
        .world()
        .get::<vmux_ecs::UiState<ProjectUiState>>(page.view)
        .and_then(|state| state.retained.as_ref())
        .unwrap();
    let ProjectView::Detail(detail) = &state.view else {
        panic!("catalog completion must retain the selected project");
    };
    assert_eq!(detail.id.0, "vmux://projects/one");
    assert_eq!(
        detail
            .choices
            .iter()
            .map(|entry| entry.url.as_str())
            .collect::<Vec<_>>(),
        ["vmux://projects/one", "vmux://projects/two"]
    );
}

#[test]
fn project_detail_resolves_identity_without_opening_an_editor() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    let project = root.path().join("empty");
    fs::create_dir(&project).unwrap();
    let mut page = ProjectPage::at(root.path(), "vmux://projects/empty");
    page.app.update();
    let state = page
        .app
        .world()
        .get::<vmux_ecs::UiState<ProjectUiState>>(page.view)
        .and_then(|state| state.retained.as_ref())
        .expect("project detail must be published");
    let ProjectView::Detail(detail) = &state.view else {
        panic!("expected project detail");
    };
    assert_eq!(detail.id.0, "vmux://projects/empty");
    assert_eq!(detail.name, "empty");
    assert_eq!(
        detail.path,
        project.canonicalize().unwrap().display().to_string()
    );
    assert!(
        page.app
            .world()
            .get::<ExplorerDocument>(page.view)
            .is_none()
    );
}

#[test]
fn catalog_uses_registered_projects_instead_of_directory_names() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    let vmux = root.path().join("github.com/vmux-ai/vmux-cloud");
    let dashboard = root.path().join("github.com/mistralai/dashboard");
    fs::create_dir_all(vmux.join(".git")).unwrap();
    fs::create_dir_all(vmux.join("client/.git")).unwrap();
    fs::create_dir_all(dashboard.join(".git")).unwrap();
    fs::create_dir_all(root.path().join("unregistered/.git")).unwrap();
    ProjectPage::seed(
        Snapshot {
            projects: BTreeMap::from([
                (
                    "vmux://projects/cloud".to_string(),
                    vmux_project::Record {
                        name: "Cloud service".to_string(),
                        directory: vmux.canonicalize().unwrap(),
                        repository: None,
                        revision: 1,
                    },
                ),
                (
                    "vmux://projects/ui".to_string(),
                    vmux_project::Record {
                        name: "Product UI".to_string(),
                        directory: dashboard.canonicalize().unwrap(),
                        repository: None,
                        revision: 1,
                    },
                ),
            ]),
            ..Default::default()
        },
        root.path(),
    )
    .unwrap();
    let mut page = ProjectPage::at(root.path(), crate::PROJECTS_ROOT);
    page.wait_for_catalog();
    let state = (page
        .app
        .world()
        .get::<vmux_ecs::UiState<ProjectUiState>>(page.view)
        .unwrap())
    .retained
    .as_ref()
    .unwrap();

    let ProjectView::Catalog(catalog) = &state.view else {
        panic!("expected project catalog");
    };
    assert_eq!(
        catalog
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Cloud service", "Product UI"]
    );
    assert_eq!(catalog.entries[0].url, "vmux://projects/cloud");
    assert!(!catalog.operation_pending);
}

#[test]
fn catalog_marks_archived_projects_without_removing_their_files() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    let project = root.path().join("github.com/vmux-ai/vmux");
    fs::create_dir_all(project.join(".git")).unwrap();
    let url = "vmux://projects/github.com/vmux-ai/vmux";
    let mut snapshot = Snapshot {
        projects: BTreeMap::from([(
            url.to_string(),
            vmux_project::Record {
                name: "Project".to_string(),
                directory: project.canonicalize().unwrap(),
                repository: None,
                revision: 1,
            },
        )]),
        ..Default::default()
    };
    snapshot.archived.insert(url.to_string());

    let state = ProjectUiState::from(ProjectPageCatalog::from((&snapshot, &HashMap::new())));

    let ProjectView::Catalog(catalog) = state.view else {
        panic!("expected project catalog");
    };
    assert_eq!(catalog.entries.len(), 1);
    assert!(catalog.entries[0].archived);
    assert!(project.exists());
}

#[test]
fn project_identity_survives_directory_changes() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    let local = root.path().join("local/vmux");
    fs::create_dir_all(local.join(".git")).unwrap();

    let mut snapshot = Snapshot {
        projects: BTreeMap::from([(
            "vmux://projects/stable".to_string(),
            vmux_project::Record {
                name: "Project".to_string(),
                directory: local.canonicalize().unwrap(),
                repository: None,
                revision: 1,
            },
        )]),
        ..Default::default()
    };
    let initial = ProjectUiState::from(ProjectPageCatalog::from((&snapshot, &HashMap::new())));
    let ProjectView::Catalog(initial) = initial.view else {
        panic!("expected project catalog");
    };
    assert_eq!(initial.entries[0].id.0, initial.entries[0].url);

    let linked = root.path().join("github.com/vmux-ai/vmux");
    fs::create_dir_all(linked.parent().unwrap()).unwrap();
    fs::rename(local, &linked).unwrap();

    let id = initial.entries[0].id.0.clone();
    snapshot.projects.get_mut(&id).unwrap().directory = linked.canonicalize().unwrap();
    let moved = ProjectUiState::from(ProjectPageCatalog::from((&snapshot, &HashMap::new())));
    let ProjectView::Catalog(moved) = moved.view else {
        panic!("expected project catalog");
    };
    assert_eq!(moved.entries[0].id.0, moved.entries[0].url);
    assert_eq!(moved.entries[0].url, id);
    assert_eq!(
        moved.entries[0].path,
        linked.canonicalize().unwrap().display().to_string()
    );
}

#[test]
fn catalog_counts_current_and_stale_sessions_separately() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    let project = root.path().join("github.com/vmux-ai/vmux");
    fs::create_dir_all(&project).unwrap();
    let catalog = ProjectPageCatalog {
        entries: vec![ProjectEntry {
            path: project.display().to_string(),
            ..Default::default()
        }],
        operation_pending: false,
    };
    let sessions = [
        ProjectSessionActivity {
            session_id: "active".into(),
            cwd: project.clone(),
            ongoing: true,
            stale: false,
        },
        ProjectSessionActivity {
            session_id: "stale".into(),
            cwd: project.clone(),
            ongoing: false,
            stale: true,
        },
        ProjectSessionActivity {
            session_id: "done".into(),
            cwd: project,
            ongoing: false,
            stale: false,
        },
    ];

    let ProjectView::Catalog(view) =
        ProjectUiState::from(ProjectPageCatalog::from((catalog, &sessions))).view
    else {
        panic!("expected project catalog");
    };
    assert_eq!(view.entries[0].ongoing_sessions, 1);
    assert_eq!(view.entries[0].stale_sessions, 1);
}

#[test]
fn catalog_opens_an_imported_repository_without_moving_it() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    let external = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    fs::create_dir(external.path().join(".git")).unwrap();
    let imports = root.path().join("imported");
    fs::create_dir(&imports).unwrap();
    unix_fs::symlink(external.path(), imports.join("external")).unwrap();

    let id = "vmux://projects/imported-identity";
    ProjectPage::seed(
        Snapshot {
            projects: BTreeMap::from([(
                id.to_string(),
                vmux_project::Record {
                    name: "External project".to_string(),
                    directory: external.path().canonicalize().unwrap(),
                    repository: None,
                    revision: 1,
                },
            )]),
            ..Default::default()
        },
        root.path(),
    )
    .unwrap();
    let mut page = ProjectPage::at(root.path(), id);
    page.wait_for_choices();
    let state = (page
        .app
        .world()
        .get::<vmux_ecs::UiState<ProjectUiState>>(page.view)
        .unwrap())
    .retained
    .as_ref()
    .unwrap();
    let ProjectView::Detail(detail) = &state.view else {
        panic!("expected project detail");
    };
    assert_eq!(detail.id.0, id);
    assert_eq!(detail.name, "External project");
    assert_eq!(
        detail.path,
        external
            .path()
            .canonicalize()
            .unwrap()
            .display()
            .to_string()
    );
}

#[test]
fn project_metadata_opens_even_when_its_local_directory_is_missing() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    let directory = root.path().join("not-attached");
    let id = "vmux://projects/planning";
    ProjectPage::seed(
        Snapshot {
            projects: BTreeMap::from([(
                id.to_string(),
                vmux_project::Record {
                    name: "Planning project".to_string(),
                    directory: directory.clone(),
                    repository: Some("https://github.com/example/project.git".to_string()),
                    revision: 1,
                },
            )]),
            ..Default::default()
        },
        root.path(),
    )
    .unwrap();
    let mut page = ProjectPage::at(root.path(), id);
    page.wait_for_choices();
    let state = (page
        .app
        .world()
        .get::<vmux_ecs::UiState<ProjectUiState>>(page.view)
        .unwrap())
    .retained
    .as_ref()
    .unwrap();
    let ProjectView::Detail(detail) = &state.view else {
        panic!("expected project metadata");
    };
    assert_eq!(detail.id.0, id);
    assert_eq!(detail.name, "Planning project");
    assert_eq!(
        detail.repository.as_deref(),
        Some("https://github.com/example/project.git")
    );
    assert!(!directory.exists());
}

#[test]
fn catalog_excludes_unmanaged_external_symlinks() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    let external = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    fs::create_dir(external.path().join(".git")).unwrap();
    unix_fs::symlink(external.path(), root.path().join("external")).unwrap();

    let state = ProjectUiState::from(ProjectPageCatalog::from((
        &Snapshot::try_from(FileStore(root.path())).unwrap(),
        &HashMap::new(),
    )));
    let ProjectView::Catalog(catalog) = state.view else {
        panic!("expected project catalog");
    };

    assert!(catalog.entries.is_empty());
}

#[test]
fn deleting_imported_project_removes_only_the_managed_link() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    let external = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    fs::create_dir(external.path().join(".git")).unwrap();
    let imports = root.path().join("imported");
    fs::create_dir(&imports).unwrap();
    let link = imports.join("external");
    unix_fs::symlink(external.path(), &link).unwrap();

    let deletion =
        ProjectDeletion::try_from((root.path(), "vmux://projects/imported/external")).unwrap();
    assert!(deletion.imported);
    crate::storage::ExplorerRemoveFn::from(crate::storage::ExplorerStorage(&deletion.path))(false)
        .unwrap();

    assert!(fs::symlink_metadata(link).is_err());
    assert!(external.path().is_dir());
}

#[test]
fn deleting_managed_project_removes_its_directory() {
    let root = vmux_test::TempDir::new("vmux-exp-project-tests-catalog").unwrap();
    let project = root.path().join("github.com/vmux-ai/vmux");
    fs::create_dir_all(project.join(".git")).unwrap();

    let deletion =
        ProjectDeletion::try_from((root.path(), "vmux://projects/github.com/vmux-ai/vmux"))
            .unwrap();
    assert!(!deletion.imported);
    crate::storage::ExplorerRemoveFn::from(crate::storage::ExplorerStorage(&deletion.path))(true)
        .unwrap();

    assert!(!project.exists());
}

#[test]
fn github_repository_accepts_shorthand_and_builds_the_managed_path() {
    let repository = GitHubRepository::try_from("vmux-ai/vmux").unwrap();
    let root = Path::new("/projects");

    assert_eq!(repository.owner, "vmux-ai");
    assert_eq!(repository.name, "vmux");
    assert_eq!(repository.remote, "https://github.com/vmux-ai/vmux.git");
    assert_eq!(
        root.join("github.com")
            .join(&repository.owner)
            .join(&repository.name),
        Path::new("/projects/github.com/vmux-ai/vmux")
    );
}

#[test]
fn github_repository_normalizes_supported_urls_to_https() {
    for input in [
        "https://github.com/vmux-ai/vmux.git",
        "git@github.com:vmux-ai/vmux.git",
    ] {
        let repository = GitHubRepository::try_from(input).unwrap();
        assert_eq!(repository.remote, "https://github.com/vmux-ai/vmux.git");
    }
}

#[test]
fn github_repository_rejects_insecure_http() {
    assert!(GitHubRepository::try_from("http://github.com/vmux-ai/vmux.git").is_err());
}
