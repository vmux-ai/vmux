use std::path::Path;

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_ecs::UiEvent;

use crate::event::{
    BranchSelectRequest, PanelSelectRequest, RepositoryRequest, RepositorySnapshot,
};
use crate::host::state::{GitCatalogRevision, GitState};
use crate::state::{
    BranchCheckout, BranchCollection, OperationEligibility, PageControllerState, Panel,
};

use super::super::reconcile::ReconcilePlugin;
use super::super::selection::SelectionPlugin;
use super::super::{ControllerPlugin, LocationCursor};

#[test]
fn a_location_waits_for_the_catalog_and_applies_only_once() {
    let mut cursor = LocationCursor::default();
    let mut state = GitState::default();
    let mut controller = PageControllerState {
        focused_panel: Panel::Branches,
        selected_branch: "feature".to_string(),
        ..Default::default()
    };
    let url = format!(
        "repo://repository#{}",
        crate::DiffAnchor::from(b"late.rs".as_slice()).0
    );
    let _ =
        super::super::AppliedLocation::from((&mut cursor, url.as_str(), &state, &mut controller));
    assert!(controller.selected_branch_path_bytes.is_empty());
    state.snapshot.branch_files_reference = "feature".to_string();
    state.snapshot.branch_diff_paths = vec!["late.rs".to_string(), "manual.rs".to_string()];
    let _ =
        super::super::AppliedLocation::from((&mut cursor, url.as_str(), &state, &mut controller));
    assert_eq!(controller.selected_branch_path_bytes, b"late.rs");
    let _ = super::super::SelectedBranchFile::from((
        &mut controller,
        b"manual.rs".as_slice(),
        &[][..],
        state.snapshot.branch_diff_paths.as_slice(),
    ));
    let _ =
        super::super::AppliedLocation::from((&mut cursor, url.as_str(), &state, &mut controller));
    assert_eq!(controller.selected_branch_path_bytes, b"manual.rs");
    let _ = super::super::AppliedLocation::from((
        &mut cursor,
        "repo://repository",
        &state,
        &mut controller,
    ));
    let _ =
        super::super::AppliedLocation::from((&mut cursor, url.as_str(), &state, &mut controller));
    assert_eq!(controller.selected_branch_path_bytes, b"late.rs");
}

struct CommitSelectionFixture {
    app: App,
    page: Entity,
}

impl CommitSelectionFixture {
    fn new(panel: Panel, selected: Option<&str>) -> Self {
        let path = "/tmp/commit-selection";
        let request = RepositoryRequest::at(path);
        let mut app = App::new();
        app.add_plugins((vmux_ecs::UiIpcPlugin, ControllerPlugin));
        let page = app
            .world_mut()
            .spawn((
                GitState {
                    snapshot: crate::state::PageSnapshot {
                        workspace: path.to_string(),
                        repository: Some(RepositorySnapshot {
                            path: path.to_string(),
                            repo_root: path.to_string(),
                            branch: "main".to_string(),
                            ..RepositorySnapshot::loading(&request)
                        }),
                        loading: false,
                        ..Default::default()
                    },
                },
                PageControllerState {
                    focused_panel: panel,
                    selected_commit: selected.unwrap_or_default().to_string(),
                    ..Default::default()
                },
                vmux_ecs::PageMetadata {
                    url: crate::BuiltRoute::from((
                        crate::RouteCodec::default(),
                        Path::new(path),
                        panel,
                        selected,
                    ))
                    .0
                    .unwrap(),
                    ..Default::default()
                },
            ))
            .id();
        for _ in 0..3 {
            app.update();
        }
        Self { app, page }
    }

    fn catalog(&mut self, shas: &[&str], loaded: bool) {
        let mut commits = Vec::new();
        for sha in shas {
            commits.push(crate::event::CommitEntry {
                sha: sha.to_string(),
                short_sha: sha.chars().take(7).collect(),
                summary: "commit".to_string(),
                author: "author".to_string(),
                date: "2026-11-08".to_string(),
                body: String::new(),
                references: String::new(),
            });
        }
        let mut state = self.app.world_mut().get_mut::<GitState>(self.page).unwrap();
        let snapshot = &mut state.bypass_change_detection().snapshot;
        snapshot.repository.as_mut().unwrap().commits = commits;
        snapshot.commits.loaded = loaded;
        let mut revision = self
            .app
            .world_mut()
            .get_mut::<GitCatalogRevision>(self.page)
            .unwrap();
        revision.sequence = revision.sequence.wrapping_add(1).max(1);
        self.app.update();
    }

    fn select_panel(&mut self, panel: Panel) {
        self.app.world_mut().trigger(UiEvent {
            page: self.page,
            payload: PanelSelectRequest { panel },
        });
        self.app.update();
    }

    fn assert_commit(&self, selected: &str) {
        let controller = self
            .app
            .world()
            .get::<PageControllerState>(self.page)
            .unwrap();
        assert_eq!(controller.selected_commit, selected);
        let metadata = self
            .app
            .world()
            .get::<vmux_ecs::PageMetadata>(self.page)
            .unwrap();
        let parsed = url::Url::parse(&metadata.url).unwrap();
        assert_eq!(
            parsed
                .query_pairs()
                .find(|(key, _)| key == "commit")
                .map(|(_, value)| value.into_owned()),
            (!selected.is_empty()).then(|| selected.to_string())
        );
    }
}

#[test]
fn commit_catalog_arrival_selects_latest_and_updates_the_url() {
    let old = "a".repeat(40);
    let latest = "b".repeat(40);
    let mut fixture = CommitSelectionFixture::new(Panel::Commits, None);
    fixture.catalog(&[&old], false);
    fixture.assert_commit("");
    fixture.catalog(&[&latest, &old], true);
    fixture.assert_commit(&latest);
}

#[test]
fn switching_to_commits_selects_latest_from_an_existing_catalog() {
    let latest = "a".repeat(40);
    let old = "b".repeat(40);
    let mut fixture = CommitSelectionFixture::new(Panel::Files, None);
    fixture.catalog(&[&latest, &old], true);
    fixture.assert_commit("");
    fixture.select_panel(Panel::Commits);
    fixture.assert_commit(&latest);
}

#[test]
fn explicit_commit_outside_head_history_survives_catalog_completion() {
    let head = "a".repeat(40);
    let selected = "b".repeat(40);
    let mut fixture = CommitSelectionFixture::new(Panel::Commits, Some(&selected));
    fixture.catalog(&[&head], true);
    fixture.assert_commit(&selected);
    fixture
        .app
        .world_mut()
        .get_mut::<GitState>(fixture.page)
        .unwrap()
        .set_changed();
    fixture.app.update();
    fixture.assert_commit(&selected);
}

#[test]
fn url_commit_selects_a_commit_without_locking_other_panels() {
    let mut controller = PageControllerState::default();
    let commit = "a".repeat(40);

    let _ = super::super::AppliedUrlCommit::from((&mut controller, Some(commit.clone())));
    assert_eq!(controller.focused_panel, Panel::Commits);
    assert_eq!(controller.selected_commit, commit);

    controller.focused_panel = Panel::Files;
    controller.selected_commit.clear();
    let _ = super::super::AppliedUrlCommit::from((&mut controller, None));
    assert_eq!(controller.focused_panel, Panel::Files);
    assert!(controller.selected_commit.is_empty());
}

#[test]
fn automatic_commit_lookup_requires_a_complete_object_id() {
    let mut controller = PageControllerState::default();

    let _ = super::super::AppliedUrlCommit::from((&mut controller, Some("abc123".to_string())));
    assert!(controller.selected_commit.is_empty());

    let _ = super::super::AppliedUrlCommit::from((&mut controller, Some("a".repeat(40))));
    assert!(super::super::CommitObjectId::from(controller.selected_commit.as_str()).0);

    let _ = super::super::AppliedUrlCommit::from((&mut controller, Some("g".repeat(40))));
    assert!(!super::super::CommitObjectId::from(controller.selected_commit.as_str()).0);
}

#[test]
fn repository_operations_are_disabled_during_revalidation() {
    let request = RepositoryRequest::at("/tmp/repository");
    let mut app = App::new();
    app.add_plugins(ReconcilePlugin);
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: crate::state::PageSnapshot {
                    repository: Some(RepositorySnapshot::loading(&request)),
                    loading: true,
                    ..Default::default()
                },
            },
            PageControllerState {
                operations: OperationEligibility {
                    stage_all: true,
                    push: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        ))
        .id();

    app.update();

    assert_eq!(
        app.world()
            .get::<PageControllerState>(page)
            .unwrap()
            .operations,
        OperationEligibility::default()
    );
}

#[test]
fn browsing_branch_collections_preserves_the_selected_reference() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::UiIpcPlugin, SelectionPlugin));
    let page = app
        .world_mut()
        .spawn(PageControllerState {
            selected_branch: "vmx-226-session-management".to_string(),
            selected_branch_path: "crates/feature/vmux_session/src/ui.rs".to_string(),
            selected_branch_path_bytes: b"crates/feature/vmux_session/src/ui.rs".to_vec(),
            ..Default::default()
        })
        .id();

    app.world_mut().trigger(UiEvent {
        page,
        payload: crate::event::BranchCollectionSelectRequest {
            collection: BranchCollection::Tags,
        },
    });
    app.update();

    let controller = app.world().get::<PageControllerState>(page).unwrap();
    assert_eq!(controller.branch_collection, BranchCollection::Tags);
    assert_eq!(
        controller.selected_branch_collection,
        BranchCollection::Local
    );
    assert_eq!(controller.selected_branch, "vmx-226-session-management");
    assert_eq!(
        controller.selected_branch_path,
        "crates/feature/vmux_session/src/ui.rs"
    );
}

#[test]
fn selecting_a_local_branch_only_changes_the_viewed_reference() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::UiIpcPlugin, SelectionPlugin));
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: crate::state::PageSnapshot {
                    repository: Some(RepositorySnapshot {
                        path: "/repo".to_string(),
                        repo_root: "/repo".to_string(),
                        repo_name: "repo".to_string(),
                        is_worktree: false,
                        branch: "main".to_string(),
                        base_ref: "main".to_string(),
                        upstream: String::new(),
                        ahead: 0,
                        behind: 0,
                        files: Vec::new(),
                        commits: Vec::new(),
                        branches: vec![crate::event::BranchEntry {
                            name: "feature".to_string(),
                            current: false,
                            upstream: String::new(),
                            checkout: String::new(),
                            short_sha: "abc123".to_string(),
                            ahead: 0,
                            behind: 0,
                            changed_files: 0,
                            insertions: 0,
                            deletions: 0,
                        }],
                        remote_branches: Vec::new(),
                        tags: Vec::new(),
                        stashes: Vec::new(),
                    }),
                    ..Default::default()
                },
            },
            PageControllerState::default(),
        ))
        .id();

    app.world_mut().trigger(UiEvent {
        page,
        payload: BranchSelectRequest {
            reference: "feature".to_string(),
        },
    });
    app.update();

    let controller = app.world().get::<PageControllerState>(page).unwrap();
    assert_eq!(controller.focused_panel, Panel::Branches);
    assert_eq!(controller.selected_branch, "feature");
    assert_eq!(
        controller.selected_branch_collection,
        BranchCollection::Local
    );
}

#[test]
fn repository_summary_preserves_url_commit_until_catalog_loads() {
    let mut app = App::new();
    app.add_plugins(ReconcilePlugin);
    let entity = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: crate::state::PageSnapshot {
                    repository: Some(RepositorySnapshot {
                        path: "/tmp/repository".to_string(),
                        repo_root: "/tmp/repository".to_string(),
                        repo_name: "repository".to_string(),
                        is_worktree: false,
                        branch: "main".to_string(),
                        base_ref: String::new(),
                        upstream: String::new(),
                        ahead: 0,
                        behind: 0,
                        files: Vec::new(),
                        commits: Vec::new(),
                        branches: Vec::new(),
                        remote_branches: Vec::new(),
                        tags: Vec::new(),
                        stashes: Vec::new(),
                    }),
                    ..Default::default()
                },
            },
            PageControllerState {
                selected_commit: "abc123".to_string(),
                focused_panel: Panel::Commits,
                ..Default::default()
            },
        ))
        .id();

    app.update();

    assert_eq!(
        app.world()
            .get::<PageControllerState>(entity)
            .unwrap()
            .selected_commit,
        "abc123"
    );
}

#[test]
fn remote_checkout_eligibility_reuses_tracking_branch_or_creates_missing_branch() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::UiIpcPlugin, ControllerPlugin));
    let repository = RepositorySnapshot {
        path: "/tmp/repo".to_string(),
        repo_root: "/tmp/repo".to_string(),
        repo_name: "repo".to_string(),
        is_worktree: false,
        branch: "main".to_string(),
        base_ref: "main".to_string(),
        upstream: "origin/main".to_string(),
        ahead: 0,
        behind: 0,
        files: Vec::new(),
        commits: Vec::new(),
        branches: vec![
            crate::event::BranchEntry {
                name: "main".to_string(),
                current: true,
                upstream: "origin/main".to_string(),
                checkout: "/tmp/repo".to_string(),
                short_sha: String::new(),
                ahead: 0,
                behind: 0,
                changed_files: 0,
                insertions: 0,
                deletions: 0,
            },
            crate::event::BranchEntry {
                name: "feature".to_string(),
                current: false,
                upstream: "origin/feature".to_string(),
                checkout: String::new(),
                short_sha: String::new(),
                ahead: 0,
                behind: 0,
                changed_files: 0,
                insertions: 0,
                deletions: 0,
            },
        ],
        remote_branches: vec![
            crate::event::BranchEntry {
                name: "origin/main".to_string(),
                current: false,
                upstream: String::new(),
                checkout: String::new(),
                short_sha: String::new(),
                ahead: 0,
                behind: 0,
                changed_files: 0,
                insertions: 0,
                deletions: 0,
            },
            crate::event::BranchEntry {
                name: "origin/feature".to_string(),
                current: false,
                upstream: String::new(),
                checkout: String::new(),
                short_sha: String::new(),
                ahead: 0,
                behind: 0,
                changed_files: 0,
                insertions: 0,
                deletions: 0,
            },
            crate::event::BranchEntry {
                name: "upstream/topic/nested".to_string(),
                current: false,
                upstream: String::new(),
                checkout: String::new(),
                short_sha: String::new(),
                ahead: 0,
                behind: 0,
                changed_files: 0,
                insertions: 0,
                deletions: 0,
            },
        ],
        tags: Vec::new(),
        stashes: Vec::new(),
    };
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: crate::state::PageSnapshot {
                    workspace: "/tmp/repo".to_string(),
                    repository: Some(repository),
                    loading: false,
                    local_branches: crate::state::CatalogProgress {
                        loaded: true,
                        ..Default::default()
                    },
                    remote_branches: crate::state::CatalogProgress {
                        loaded: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            },
            PageControllerState {
                focused_panel: Panel::Branches,
                branch_collection: BranchCollection::Remote,
                selected_branch_collection: BranchCollection::Remote,
                selected_branch: "origin/feature".to_string(),
                ..Default::default()
            },
        ))
        .id();

    app.update();
    let ops = &app
        .world()
        .get::<PageControllerState>(page)
        .unwrap()
        .operations;
    assert!(ops.checkout_branch);
    assert_eq!(
        ops.branch_checkout,
        Some(BranchCheckout {
            branch: "feature".to_string(),
            checkout: String::new(),
            start_point: String::new(),
        })
    );

    app.world_mut()
        .get_mut::<PageControllerState>(page)
        .unwrap()
        .selected_branch = "origin/main".to_string();
    app.update();
    let ops = &app
        .world()
        .get::<PageControllerState>(page)
        .unwrap()
        .operations;
    assert!(!ops.checkout_branch);
    assert_eq!(ops.branch_checkout, None);

    app.world_mut()
        .get_mut::<PageControllerState>(page)
        .unwrap()
        .selected_branch = "upstream/topic/nested".to_string();
    app.update();
    let ops = &app
        .world()
        .get::<PageControllerState>(page)
        .unwrap()
        .operations;
    assert!(ops.checkout_branch);
    assert_eq!(
        ops.branch_checkout,
        Some(BranchCheckout {
            branch: "topic/nested".to_string(),
            checkout: String::new(),
            start_point: "upstream/topic/nested".to_string(),
        })
    );
}
