use super::*;
use crate::event::{DiffKind, DiffLine, DiffRevealRequest, GitDiffRow};
use crate::host::repository::test_repo;

fn line(kind: DiffKind, number: u32) -> DiffLine {
    DiffLine {
        kind,
        old_no: Some(number),
        new_no: Some(number),
        hunk: None,
        spans: Vec::new(),
    }
}

#[test]
fn diff_reveal_rejects_stale_or_non_gap_ranges() {
    let viewport = GitDiffViewport {
        generation: 3,
        revision: 5,
        first_line: 0,
        total_lines: 10,
        has_more: false,
        lines: vec![line(DiffKind::Context, 1); 10],
        markers: Vec::new(),
        error: String::new(),
    };
    let rows = [GitDiffRow::Gap {
        start: 2,
        end: 8,
        reveal_start: 2,
        reveal_end: 8,
    }];
    let revealed = GitDiffRevealRanges::default();

    assert!(
        GitDiffRevealRanges::try_from((
            &revealed,
            Some(&viewport),
            rows.as_slice(),
            &DiffRevealRequest {
                generation: 2,
                revision: 5,
                start: 2,
                end: 4,
            },
        ))
        .is_err()
    );
    assert!(
        GitDiffRevealRanges::try_from((
            &revealed,
            Some(&viewport),
            rows.as_slice(),
            &DiffRevealRequest {
                generation: 3,
                revision: 5,
                start: 0,
                end: 2,
            },
        ))
        .is_err()
    );
    assert!(revealed.0.is_empty());
}

#[test]
fn diff_reveal_merges_adjacent_ranges() {
    let viewport = GitDiffViewport {
        generation: 3,
        revision: 5,
        first_line: 0,
        total_lines: 10,
        has_more: false,
        lines: vec![line(DiffKind::Context, 1); 10],
        markers: Vec::new(),
        error: String::new(),
    };
    let rows = [GitDiffRow::Gap {
        start: 2,
        end: 8,
        reveal_start: 2,
        reveal_end: 8,
    }];
    let mut revealed = GitDiffRevealRanges::default();
    let request = |start, end| DiffRevealRequest {
        generation: 3,
        revision: 5,
        start,
        end,
    };

    revealed = GitDiffRevealRanges::try_from((
        &revealed,
        Some(&viewport),
        rows.as_slice(),
        &request(2, 4),
    ))
    .unwrap();
    revealed = GitDiffRevealRanges::try_from((
        &revealed,
        Some(&viewport),
        rows.as_slice(),
        &request(4, 6),
    ))
    .unwrap();
    assert!(
        GitDiffRevealRanges::try_from((
            &revealed,
            Some(&viewport),
            rows.as_slice(),
            &request(3, 5)
        ))
        .is_err()
    );
    assert_eq!(revealed.0, [(2, 6)]);
}

#[test]
fn repository_load_revision_is_not_reused_after_state_recreation() {
    let mut app = App::new();
    app.add_observer(repository_request);
    let page = app.world_mut().spawn(GitState::default()).id();
    let request = RepositoryRequest::from("/tmp/repository");

    app.world_mut().trigger(UiEvent {
        page,
        payload: request.clone(),
    });
    app.update();
    let first = app
        .world_mut()
        .query::<&RepositoryJob>()
        .iter(app.world())
        .next()
        .unwrap()
        .revision;

    app.world_mut().entity_mut(page).remove::<GitState>();
    app.world_mut().entity_mut(page).insert(GitState::default());
    app.world_mut().trigger(UiEvent {
        page,
        payload: request,
    });
    app.update();

    let revisions = app
        .world_mut()
        .query::<&RepositoryJob>()
        .iter(app.world())
        .map(|job| job.revision)
        .collect::<Vec<_>>();
    assert_eq!(revisions.len(), 1);
    assert!(revisions[0] > first);
}

fn app_with_change(line_count: u32, changed: usize) -> (App, Entity) {
    let mut lines = (1..=line_count)
        .map(|number| line(DiffKind::Context, number))
        .collect::<Vec<_>>();
    lines[changed].kind = DiffKind::Add;
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::UiStatePlugin::<RepositoryUiState>::default(),
    ))
    .add_systems(Update, project_diff);
    let entity = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: PageSnapshot {
                    diff_viewport: Some(GitDiffViewport {
                        generation: 1,
                        revision: 1,
                        first_line: 0,
                        total_lines: line_count,
                        has_more: false,
                        lines,
                        markers: Vec::new(),
                        error: String::new(),
                    }),
                    ..Default::default()
                },
            },
            GitDiffRevealRanges::default(),
        ))
        .id();
    app.update();
    (app, entity)
}

#[test]
fn diff_projection_collapses_context_outside_changed_hunks() {
    let (app, entity) = app_with_change(20, 9);
    let state = app.world().get::<GitState>(entity).unwrap();

    assert_eq!(
        state.snapshot.diff_rows.first(),
        Some(&GitDiffRow::Gap {
            start: 0,
            end: 6,
            reveal_start: 0,
            reveal_end: 6,
        })
    );
    assert!(state.snapshot.diff_rows.contains(&GitDiffRow::Line(9)));
}

#[test]
fn diff_projection_reveals_only_the_requested_chunk() {
    let (mut app, entity) = app_with_change(60, 49);
    app.world_mut()
        .get_mut::<GitDiffRevealRanges>(entity)
        .unwrap()
        .0
        .push((0, DiffRevealRequest::CHUNK as usize));
    app.update();
    let state = app.world().get::<GitState>(entity).unwrap();

    assert!(state.snapshot.diff_rows.contains(&GitDiffRow::Line(0)));
    assert!(state.snapshot.diff_rows.contains(&GitDiffRow::Gap {
        start: DiffRevealRequest::CHUNK,
        end: 46,
        reveal_start: DiffRevealRequest::CHUNK,
        reveal_end: DiffRevealRequest::CHUNK * 2,
    }));
}

#[test]
fn page_ready_preserves_repository_loading_state() {
    let mut app = App::new();
    app.add_observer(page_ready);
    let entity = app
        .world_mut()
        .spawn((
            vmux_ecs::PageMetadata {
                url: crate::DEFAULT_ROUTE_PREFIX.to_string(),
                ..Default::default()
            },
            GitState {
                snapshot: PageSnapshot {
                    workspace: "/workspace".to_string(),
                    loading: true,
                    ..Default::default()
                },
            },
        ))
        .id();

    app.world_mut()
        .trigger(vmux_ecs::UiPageReady { page: entity });
    app.update();

    let state = app.world().get::<GitState>(entity).unwrap();
    assert_eq!(state.snapshot.workspace, "/workspace");
    assert!(state.snapshot.loading);
}

#[test]
fn repository_switch_keeps_invalidated_diff_epochs() {
    let commit = "a".repeat(40);
    let mut app = App::new();
    app.add_observer(repository_request);
    let page = app
        .world_mut()
        .spawn((
            GitState::default(),
            GitDiffQuery::for_test(7),
            GitBranchFilesQuery::for_test(11),
        ))
        .id();

    app.world_mut().trigger(UiEvent {
        page,
        payload: RepositoryRequest {
            path: "/tmp/repository".into(),
            commit: commit.clone(),
            ..Default::default()
        },
    });
    app.update();

    let diff = app.world().get::<GitDiffQuery>(page).unwrap();
    let branch = app.world().get::<GitBranchFilesQuery>(page).unwrap();
    assert_ne!(diff.generation, 7);
    assert!(branch.generation != 11 || branch.reference != "main");
    let controller = app.world().get::<PageControllerState>(page).unwrap();
    assert_eq!(controller.selected_commit, commit);
    assert_eq!(controller.focused_panel, crate::state::Panel::Commits);
}

#[test]
fn repository_switch_cancels_read_and_mutation_jobs() {
    let mut app = App::new();
    app.add_observer(repository_request);
    let page = app.world_mut().spawn(GitState::default()).id();
    app.world_mut().spawn((
        GitJob { webview: page },
        super::super::super::job::StageJob {
            path: PathBuf::from("file.rs"),
        },
    ));
    app.world_mut().spawn((
        GitJob { webview: page },
        RepositoryJob {
            path: PathBuf::from("/tmp/old-repository"),
            refresh_catalogs: true,
            revision: 0,
        },
    ));

    app.world_mut().trigger(UiEvent {
        page,
        payload: RepositoryRequest::from("/tmp/repository"),
    });
    app.update();

    let mut mutations = app
        .world_mut()
        .query::<&super::super::super::job::StageJob>();
    assert_eq!(mutations.iter(app.world()).count(), 0);
    let mut loads = app.world_mut().query::<&RepositoryJob>();
    assert_eq!(loads.iter(app.world()).count(), 1);
}

#[test]
fn duplicate_repository_request_queues_one_load() {
    let mut app = App::new();
    app.add_observer(repository_request);
    let page = app.world_mut().spawn(GitState::default()).id();
    let request = RepositoryRequest {
        request_id: 7,
        ..RepositoryRequest::from("/tmp/repository")
    };

    app.world_mut().trigger(UiEvent {
        page,
        payload: request.clone(),
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: request,
    });
    app.update();

    let mut jobs = app.world_mut().query::<&RepositoryJob>();
    assert_eq!(jobs.iter(app.world()).count(), 1);
}

#[test]
fn stale_repository_request_is_rejected() {
    let mut app = App::new();
    app.add_observer(repository_request);
    let mut state = GitState::default();
    state.snapshot.repository_request_id = 7;
    state.snapshot.workspace = "/tmp/current".to_string();
    let page = app.world_mut().spawn(state).id();

    app.world_mut().trigger(UiEvent {
        page,
        payload: RepositoryRequest {
            request_id: 6,
            ..RepositoryRequest::from("/tmp/stale")
        },
    });
    app.update();

    let state = app.world().get::<GitState>(page).unwrap();
    assert_eq!(state.snapshot.repository_request_id, 7);
    assert_eq!(state.snapshot.workspace, "/tmp/current");
    let mut jobs = app.world_mut().query::<&RepositoryJob>();
    assert_eq!(jobs.iter(app.world()).count(), 0);
}

#[test]
fn project_detail_page_owns_git_state() {
    let mut app = App::new();
    app.add_observer(page_ready)
        .add_systems(Update, cleanup_inactive_views);
    app.world_mut().spawn(crate::RouteCodec {
        attached_prefixes: &["projects://"],
        ..crate::RouteCodec::default()
    });
    let entity = app
        .world_mut()
        .spawn(vmux_ecs::PageMetadata {
            url: "projects://github.com/vmux-ai/vmux".into(),
            ..Default::default()
        })
        .id();

    app.world_mut()
        .trigger(vmux_ecs::UiPageReady { page: entity });
    app.update();

    assert!(app.world().entity(entity).contains::<GitState>());
    app.world_mut()
        .entity_mut(entity)
        .get_mut::<vmux_ecs::PageMetadata>()
        .unwrap()
        .title = "vmux".into();
    app.update();
    assert!(app.world().entity(entity).contains::<GitState>());
}

#[test]
fn inactive_git_page_queues_repository_work_until_activation() {
    let repo = test_repo::init();
    let mut app = App::new();
    app.add_observer(repository_request);
    app.insert_non_send(GitWatch::test());
    let page = app
        .world_mut()
        .spawn((vmux_ecs::PageMetadata::default(), GitState::default()))
        .id();

    app.world_mut().trigger(UiEvent {
        page,
        payload: RepositoryRequest::from(repo.path().to_string_lossy().into_owned()),
    });
    app.update();

    let state = app.world().get::<GitState>(page).unwrap();
    assert_eq!(state.snapshot.workspace, repo.path().to_string_lossy());
    assert!(state.snapshot.loading);
    assert!(!app.world().non_send::<GitWatch>().has_subscription(page));
    let mut jobs = app.world_mut().query::<&RepositoryJob>();
    assert_eq!(jobs.iter(app.world()).count(), 1);
}
