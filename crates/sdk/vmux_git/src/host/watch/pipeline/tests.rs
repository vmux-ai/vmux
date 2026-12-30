use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use vmux_ecs::PagePresented;

use crate::host::job::RepositoryJob;
use crate::host::job_runner::{GitJob, JobPlugin};
use crate::host::repository::test_repo;
use crate::host::state::GitState;
use crate::host::status::FileGit;

use super::super::targets::GitWatchSubscription;
use super::super::{GitSubscriptionKind, GitWatch, SubscribedRepoRoot};
use super::sync_page_subscriptions;

#[test]
fn page_watch_subscription_exists_only_while_the_page_is_active() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    let mut app = App::new();
    app.add_plugins((vmux_job::JobsPlugin, JobPlugin))
        .add_systems(Update, sync_page_subscriptions);
    app.insert_non_send(GitWatch::test());
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: crate::state::PageSnapshot {
                    workspace: file.to_string_lossy().into_owned(),
                    ..Default::default()
                },
            },
            PagePresented,
        ))
        .id();

    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        app.update();
        if app
            .world()
            .non_send::<GitWatch>()
            .subscriptions
            .contains_key(&page)
        {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        app.world()
            .non_send::<GitWatch>()
            .subscriptions
            .contains_key(&page)
    );
    app.world_mut().entity_mut(page).remove::<PagePresented>();
    app.update();
    assert!(app.world().non_send::<GitWatch>().subscriptions.is_empty());
}

#[test]
fn activating_an_already_subscribed_page_does_not_reload_repository() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    let mut app = App::new();
    app.add_systems(Update, sync_page_subscriptions);
    app.insert_non_send(GitWatch::test());
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: crate::state::PageSnapshot {
                    workspace: file.to_string_lossy().into_owned(),
                    ..Default::default()
                },
            },
            PagePresented,
        ))
        .id();
    let prepared = GitWatchSubscription::try_from(repo.path()).unwrap();
    let _ = SubscribedRepoRoot::from((
        &mut *app.world_mut().non_send_mut::<GitWatch>(),
        page,
        file.as_path(),
        GitSubscriptionKind::Page,
        prepared,
    ));

    app.update();

    let mut jobs = app.world_mut().query::<&RepositoryJob>();
    assert_eq!(jobs.iter(app.world()).count(), 0);
}

#[test]
fn presenting_a_page_with_a_pending_repository_load_does_not_queue_another() {
    let repo = test_repo::init();
    let mut app = App::new();
    app.add_systems(Update, sync_page_subscriptions);
    app.insert_non_send(GitWatch::test());
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: crate::state::PageSnapshot {
                    workspace: repo.path().to_string_lossy().into_owned(),
                    ..Default::default()
                },
            },
            PagePresented,
        ))
        .id();
    app.world_mut().spawn((
        GitJob { webview: page },
        RepositoryJob {
            path: repo.path().to_path_buf(),
            refresh_catalogs: true,
            revision: 1,
        },
    ));

    app.update();

    let mut jobs = app.world_mut().query::<&RepositoryJob>();
    assert_eq!(jobs.iter(app.world()).count(), 1);
}

#[test]
fn page_cleanup_preserves_editor_file_subscriptions() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    let mut app = App::new();
    app.add_systems(Update, sync_page_subscriptions);
    app.insert_non_send(GitWatch::test());
    let editor = app.world_mut().spawn(FileGit::from((&file, 1))).id();
    app.world_mut()
        .non_send_mut::<GitWatch>()
        .subscribe_file_now(editor, &file)
        .unwrap();

    let mut watch = app.world_mut().non_send_mut::<GitWatch>();
    assert!(
        super::super::TakenPageSubscription::from((&mut *watch, editor))
            .0
            .is_none()
    );

    app.update();

    assert!(app.world().non_send::<GitWatch>().has_subscription(editor));
}

#[test]
fn file_cleanup_releases_editor_subscription() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    let mut app = App::new();
    app.add_systems(Update, sync_page_subscriptions);
    app.insert_non_send(GitWatch::test());
    let editor = app.world_mut().spawn(FileGit::from((&file, 1))).id();
    app.world_mut()
        .non_send_mut::<GitWatch>()
        .subscribe_file_now(editor, &file)
        .unwrap();

    app.update();
    app.world_mut().entity_mut(editor).remove::<FileGit>();
    app.update();

    assert!(!app.world().non_send::<GitWatch>().has_subscription(editor));
}

#[test]
fn file_replacement_keeps_editor_subscription() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    let mut app = App::new();
    app.add_systems(Update, sync_page_subscriptions);
    app.insert_non_send(GitWatch::test());
    let editor = app.world_mut().spawn(FileGit::from((&file, 1))).id();
    app.world_mut()
        .non_send_mut::<GitWatch>()
        .subscribe_file_now(editor, &file)
        .unwrap();

    app.update();
    app.world_mut()
        .entity_mut(editor)
        .remove::<FileGit>()
        .insert(FileGit::from((&file, 2)));
    app.update();

    assert!(app.world().non_send::<GitWatch>().has_subscription(editor));
}
