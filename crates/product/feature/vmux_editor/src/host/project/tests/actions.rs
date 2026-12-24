use std::collections::BTreeSet;
use vmux_ecs::UiEvent;

use super::*;

#[test]
fn registered_project_names_take_precedence_over_legacy_settings() {
    let root = vmux_test::TestTempDir::new("vmux-ed-st-project-tests-actions").unwrap();
    let directory = root.path().join("directory-name");
    std::fs::create_dir_all(directory.join(".git")).unwrap();
    let path = directory.canonicalize().unwrap();
    std::fs::create_dir_all(root.path().join("unregistered/.git")).unwrap();
    let id = "vmux://projects/identity";
    ProjectPage::seed(
        Snapshot {
            projects: std::collections::BTreeMap::from([(
                id.to_string(),
                vmux_project::Record {
                    name: "Saved name".to_string(),
                    directory: path.clone(),
                    repository: None,
                    revision: 0,
                },
            )]),
            ..Default::default()
        },
        root.path(),
    )
    .unwrap();
    let mut configured = vmux_space::SpaceProject::at(path.to_string_lossy().into_owned());
    configured.label = Some("Legacy name".to_string());
    let mut page = ProjectPage::at(root.path(), ProjectRoute::ROOT);
    page.app
        .world_mut()
        .resource_mut::<vmux_space::SpaceConfig>()
        .projects
        .push(configured);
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
        panic!("expected catalog");
    };
    assert_eq!(catalog.entries.len(), 1);
    assert_eq!(catalog.entries[0].name, "Saved name");
    assert_eq!(catalog.entries[0].identity, id);
}

#[test]
fn legacy_project_removal_keeps_files_and_refreshes_the_catalog() {
    let root = vmux_test::TestTempDir::new("vmux-ed-st-project-tests-actions").unwrap();
    let checkout = root.path().join("checkout");
    std::fs::create_dir_all(checkout.join(".git")).unwrap();
    let url = ProjectRoute::from_path(root.path(), &checkout).unwrap();
    ProjectPage::seed(
        Snapshot {
            projects: std::collections::BTreeMap::from([(
                url.clone(),
                vmux_project::Record {
                    name: "Project".to_string(),
                    directory: checkout.canonicalize().unwrap(),
                    repository: None,
                    revision: 1,
                },
            )]),
            ..Default::default()
        },
        root.path(),
    )
    .unwrap();
    let mut page = ProjectPage::at(root.path(), ProjectRoute::ROOT);
    page.wait_for_catalog();
    let operation = page.remove(&url);
    page.wait_for_operation(operation);
    assert!(checkout.exists());
    assert_eq!(
        page.app.world().get::<OperationState>(operation),
        Some(&OperationState::Succeeded)
    );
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
        panic!("expected catalog after deletion");
    };
    assert!(catalog.entries.is_empty());
    assert!(!catalog.operation_pending);
}

#[test]
fn registered_removal_preserves_checkout_and_records_write_outcome() {
    for (fail_write, close_page, imported) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (true, true, false),
        (false, false, true),
        (false, true, true),
    ] {
        let root = vmux_test::TestTempDir::new("vmux-ed-st-project-tests-actions").unwrap();
        let outside = vmux_test::TestTempDir::new("vmux-ed-st-project-tests-actions").unwrap();
        let checkout_root = if imported {
            outside.path()
        } else {
            root.path()
        };
        let checkout = checkout_root.join("checkout");
        std::fs::create_dir_all(checkout.join(".git")).unwrap();
        let checkout = checkout.canonicalize().unwrap();
        if imported {
            std::fs::create_dir(root.path().join("imported")).unwrap();
            std::os::unix::fs::symlink(&checkout, root.path().join("imported/checkout")).unwrap();
            let relative = PathBuf::from("../..")
                .join(outside.path().file_name().unwrap())
                .join("checkout");
            std::os::unix::fs::symlink(relative, root.path().join("imported/duplicate")).unwrap();
            let unrelated = outside.path().join("unrelated");
            std::fs::create_dir_all(unrelated.join(".git")).unwrap();
            std::os::unix::fs::symlink(&unrelated, root.path().join("imported/unrelated")).unwrap();
        }
        let url = "vmux://projects/registered";
        let mut snapshot = Snapshot::default();
        snapshot.projects.insert(
            url.to_string(),
            vmux_project::Record {
                name: "Registered".into(),
                directory: checkout.clone(),
                repository: None,
                revision: 1,
            },
        );
        let path = root.path().join(".projects.ron");
        std::fs::write(&path, ron::ser::to_string(&snapshot).unwrap()).unwrap();
        let mut page = ProjectPage::at(root.path(), ProjectRoute::ROOT);
        page.wait_for_catalog();
        if fail_write {
            std::fs::remove_file(&path).unwrap();
            std::fs::create_dir(&path).unwrap();
        }
        let operation = page.remove(url);
        if close_page {
            page.app.world_mut().despawn(page.view);
        }
        page.wait_for_operation(operation);
        assert!(checkout.join(".git").is_dir());
        if fail_write {
            assert_eq!(
                page.app.world().get::<OperationState>(operation),
                Some(&OperationState::Failed)
            );
            assert!(
                page.app
                    .world()
                    .get::<vmux_ecs::OperationError>(operation)
                    .is_some()
            );
            let mut registrations =
                bevy_ecs::system::SystemState::<vmux_project::Registrations>::new(
                    page.app.world_mut(),
                );
            let current = registrations.get(page.app.world()).unwrap();
            assert!(
                ProjectRegistrations(&current)
                    .get(root.path(), url)
                    .is_some()
            );
        } else {
            assert_eq!(
                page.app.world().get::<OperationState>(operation),
                Some(&OperationState::Succeeded)
            );
            let persisted: Snapshot =
                ron::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            assert!(persisted.projects.is_empty());
            let expected_hidden = if imported {
                BTreeSet::from([
                    url.to_string(),
                    "vmux://projects/imported/checkout".to_string(),
                    "vmux://projects/imported/duplicate".to_string(),
                ])
            } else {
                BTreeSet::from([url.to_string(), "vmux://projects/checkout".to_string()])
            };
            assert_eq!(persisted.hidden, expected_hidden);
            if close_page {
                continue;
            }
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
                panic!("expected catalog after removal");
            };
            let urls: Vec<_> = catalog
                .entries
                .iter()
                .map(|entry| entry.url.as_str())
                .collect();
            assert!(urls.is_empty());
            if imported {
                assert!(outside.path().join("unrelated/.git").is_dir());
            }
        }
    }
}

#[test]
fn project_failure_retains_the_operation_result_and_ignores_late_completion() {
    let root = vmux_test::TestTempDir::new("vmux-ed-st-project-tests-actions").unwrap();
    let mut page = ProjectPage::at(root.path(), ProjectRoute::ROOT);
    page.wait_for_catalog();
    page.app.world_mut().trigger(UiEvent {
        page: page.view,
        payload: ProjectCreateRequest {
            name: "example".into(),
        },
    });
    page.app.update();
    let request = page
        .app
        .world_mut()
        .resource_mut::<Messages<RepositoryProvisionRequest>>()
        .drain()
        .next()
        .unwrap();
    assert_eq!(
        page.app.world().get::<OperationState>(request.requester),
        Some(&OperationState::Running)
    );
    page.app
        .world_mut()
        .write_message(RepositoryProvisionCompleted {
            requester: request.requester,
            result: Err("creation failed".into()),
        });
    page.app.update();
    assert_eq!(
        page.app.world().get::<OperationState>(request.requester),
        Some(&OperationState::Failed)
    );
    assert_eq!(
        (page
            .app
            .world()
            .get::<vmux_ecs::OperationError>(request.requester)
            .unwrap())
        .0
        .as_str(),
        "creation failed"
    );
    assert!(
        page.app
            .world()
            .get::<PendingProjectOperation>(request.requester)
            .is_none()
    );
    let previous = (page
        .app
        .world()
        .get::<vmux_ecs::UiState<ProjectUiState>>(page.view)
        .unwrap())
    .retained
    .as_ref()
    .cloned()
    .unwrap();
    page.app
        .world_mut()
        .write_message(RepositoryProvisionCompleted {
            requester: request.requester,
            result: Ok(()),
        });
    page.app.update();
    let current = (page
        .app
        .world()
        .get::<vmux_ecs::UiState<ProjectUiState>>(page.view)
        .unwrap())
    .retained
    .as_ref()
    .cloned()
    .unwrap();
    assert_eq!(current, previous);
    assert_eq!(
        page.app.world().get::<OperationState>(request.requester),
        Some(&OperationState::Failed)
    );
}

#[test]
fn closing_the_requesting_project_page_releases_its_operation_entity() {
    let root = vmux_test::TestTempDir::new("vmux-ed-st-project-tests-actions").unwrap();
    let mut page = ProjectPage::at(root.path(), ProjectRoute::ROOT);
    page.wait_for_catalog();
    page.app.world_mut().trigger(UiEvent {
        page: page.view,
        payload: ProjectCreateRequest {
            name: "example".into(),
        },
    });
    page.app.update();
    let request = page
        .app
        .world_mut()
        .resource_mut::<Messages<RepositoryProvisionRequest>>()
        .drain()
        .next()
        .unwrap();
    page.app.world_mut().entity_mut(page.view).despawn();
    assert!(page.app.world().get_entity(request.requester).is_err());
    page.app
        .world_mut()
        .write_message(RepositoryProvisionCompleted {
            requester: request.requester,
            result: Ok(()),
        });
    page.app.update();
    assert!(page.app.world().get_entity(request.requester).is_err());
}

#[test]
fn contextual_project_open_uses_the_owning_repository_and_preserves_new_stack_policy() {
    let root = vmux_test::TestTempDir::new("vmux-ed-st-project-tests-actions").unwrap();
    let project = root.path().join("repo");
    let cwd = project.join(".worktrees/task/src");
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir(project.join(".git")).unwrap();
    std::fs::write(
        project.join(".worktrees/task/.git"),
        "gitdir: ../../../.git/worktrees/task\n",
    )
    .unwrap();
    let mut page = ProjectPage::registered_at(
        root.path(),
        ProjectRoute::ROOT,
        &[("vmux://projects/repo", "Repo", project.as_path())],
    );
    page.app.world_mut().spawn((
        vmux_layout::tab::Tab {
            name: "Repo".to_string(),
            startup_dir: Some(cwd.to_string_lossy().into_owned()),
        },
        vmux_ecs::Active,
    ));

    page.app
        .world_mut()
        .trigger(vmux_ecs::workspace::ProjectContextOpenRequest {
            force_new: true,
            open: None,
        });

    let requests = page
        .app
        .world_mut()
        .resource_mut::<Messages<vmux_layout::stack::OpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url.as_deref(), Some("vmux://projects/repo"));
    assert_eq!(requests[0].policy, vmux_layout::stack::OpenPolicy::NewStack);
}

#[test]
fn contextual_project_open_requires_registered_identity() {
    for registered in [false, true] {
        let root = vmux_test::TestTempDir::new("vmux-ed-st-project-tests-actions").unwrap();
        let outside = vmux_test::TestTempDir::new("vmux-ed-st-project-tests-actions").unwrap();
        let cwd = outside.path().join("src");
        std::fs::create_dir(&cwd).unwrap();
        std::fs::create_dir(outside.path().join(".git")).unwrap();
        std::fs::create_dir(root.path().join("imported")).unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("imported/external")).unwrap();
        let id = "vmux://projects/created-project";
        let mut page = if registered {
            ProjectPage::registered_at(
                root.path(),
                ProjectRoute::ROOT,
                &[(id, "Created project", outside.path())],
            )
        } else {
            ProjectPage::at(root.path(), ProjectRoute::ROOT)
        };
        page.app.world_mut().spawn((
            vmux_layout::tab::Tab {
                name: "Context".into(),
                startup_dir: Some(cwd.to_string_lossy().into_owned()),
            },
            vmux_ecs::Active,
        ));
        page.app
            .world_mut()
            .trigger(vmux_ecs::workspace::ProjectContextOpenRequest {
                force_new: true,
                open: None,
            });
        let requests = page
            .app
            .world_mut()
            .resource_mut::<Messages<vmux_layout::stack::OpenRequest>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].url.as_deref(),
            Some(if registered { id } else { ProjectRoute::ROOT }),
            "registered={registered}",
        );
        assert_eq!(requests[0].policy, vmux_layout::stack::OpenPolicy::NewStack);
    }
}
