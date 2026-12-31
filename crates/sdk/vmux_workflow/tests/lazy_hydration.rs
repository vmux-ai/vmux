#![cfg(feature = "host")]

use std::marker::PhantomData;

use bevy_app::App;
use vmux_ecs::{PageHydration, PageHydrationRequest, PageHydrationState};
use vmux_test::TempDir;
use vmux_workflow::{RefreshRequest, Session, Snapshot, WorkflowPlugin};

fn write_workflow_fixture(prefix: &str) -> TempDir {
    let dir = TempDir::new(prefix).unwrap();
    dir.write_file(
        ".vmux/workflows/ci.yml",
        "name: CI\njobs:\n  build:\n    steps: [{ name: Build, run: echo ok }]\n",
    )
    .unwrap();
    dir
}

#[test]
fn dormant_workflow_session_skips_filesystem_scan_until_hydrated() {
    let dir = write_workflow_fixture("vmux-wf-lazy-open");
    let mut app = App::new();
    app.add_plugins(WorkflowPlugin);

    let mut session = Session::default();
    session.root = dir.path().to_path_buf();
    let entity = app
        .world_mut()
        .spawn((session, PageHydrationState::Dormant))
        .id();
    for _ in 0..5 {
        app.update();
    }

    assert_eq!(
        app.world_mut()
            .query::<&PageHydration<WorkflowPlugin>>()
            .single(app.world())
            .unwrap()
            .state,
        PageHydrationState::Dormant
    );
    assert_eq!(
        *app.world().get::<PageHydrationState>(entity).unwrap(),
        PageHydrationState::Dormant
    );
    let dormant_snapshot = app.world().get::<Snapshot>(entity).unwrap();
    assert!(dormant_snapshot.workflows.is_empty());
    assert!(dormant_snapshot.jobs.is_empty());

    app.world_mut()
        .write_message(PageHydrationRequest::<WorkflowPlugin> {
            page: Some(entity),
            marker: PhantomData,
        });
    app.update();

    assert_eq!(
        app.world_mut()
            .query::<&PageHydration<WorkflowPlugin>>()
            .single(app.world())
            .unwrap()
            .state,
        PageHydrationState::Active
    );
    assert_eq!(
        *app.world().get::<PageHydrationState>(entity).unwrap(),
        PageHydrationState::Active
    );
    let hydrated = app.world().get::<Snapshot>(entity).unwrap();
    assert_eq!(hydrated.workflows.len(), 1);
    assert_eq!(hydrated.workflows[0].id, "ci");
    assert_eq!(hydrated.jobs.len(), 1);
}

#[test]
fn explicit_refresh_request_hydrates_dormant_workflow_session() {
    let dir = write_workflow_fixture("vmux-wf-lazy-cmd");
    let mut app = App::new();
    app.add_plugins(WorkflowPlugin);

    let mut session = Session::default();
    session.root = dir.path().to_path_buf();
    let entity = app
        .world_mut()
        .spawn((session, PageHydrationState::Dormant))
        .id();
    app.update();
    assert!(
        app.world()
            .get::<Snapshot>(entity)
            .unwrap()
            .workflows
            .is_empty()
    );

    app.world_mut()
        .trigger(RefreshRequest { entity, root: None });
    app.update();

    assert_eq!(
        *app.world().get::<PageHydrationState>(entity).unwrap(),
        PageHydrationState::Active
    );
    assert_eq!(
        app.world().get::<Snapshot>(entity).unwrap().workflows.len(),
        1
    );
}
