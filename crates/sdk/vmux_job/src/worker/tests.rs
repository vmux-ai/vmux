use std::task::Wake;
use std::thread;
use std::time::{Duration, Instant};

use super::*;

#[test]
fn cancel_token_reflects_task_cancellation() {
    let pool = WorkerPool::from(("test-cancel-token", 1, 1));
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let (seen_tx, seen_rx) = mpsc::sync_channel(1);
    let mut task = WorkerTask::try_from((
        &pool,
        None,
        move |cancel: CancelToken| {
            assert!(!bool::from(&cancel));
            started_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            seen_tx.send(bool::from(&cancel)).unwrap();
        },
        true,
    ))
    .unwrap();
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let () = (&mut task).into();
    release_tx.send(()).unwrap();
    assert!(seen_rx.recv_timeout(Duration::from_secs(2)).unwrap());
}

struct PublicationWake {
    task: Mutex<Option<WorkerTask<u32>>>,
    observed: mpsc::SyncSender<(bool, Option<u32>)>,
}

impl Wake for PublicationWake {
    fn wake(self: Arc<Self>) {
        let mut task = self.task.lock().unwrap();
        let task = task.as_mut().unwrap();
        let finished = bool::from(&*task);
        let result = task.next().map(Result::unwrap);
        self.observed.send((finished, result)).unwrap();
    }
}

#[test]
fn completion_publishes_the_result_before_invoking_the_host_waker() {
    let pool = WorkerPool::from(("test-publication", 1, 1));
    let (observed_tx, observed_rx) = mpsc::sync_channel(1);
    let wake = Arc::new(PublicationWake {
        task: Mutex::new(None),
        observed: observed_tx,
    });
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let task = WorkerTask::try_from((&pool, Some(Arc::clone(&wake).into()), move || {
        release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        17
    }))
    .unwrap();
    *wake.task.lock().unwrap() = Some(task);
    release_tx.send(()).unwrap();
    assert_eq!(
        observed_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
        (true, Some(17))
    );
}

#[test]
fn a_full_queue_rejects_work_and_canceled_queued_work_never_runs() {
    let pool = WorkerPool::from(("test-queue", 1, 1));
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let mut running = WorkerTask::try_from((
        &pool,
        None,
        move |_| {
            started_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        },
        false,
    ))
    .unwrap();
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let (executed_tx, executed_rx) = mpsc::sync_channel(1);
    let canceled =
        WorkerTask::try_from((&pool, None, move |_| executed_tx.send(()).unwrap(), false)).unwrap();
    assert!(matches!(
        WorkerTask::try_from((&pool, None, || ())),
        Err(SpawnError::Full)
    ));
    drop(canceled);
    release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while running.next().is_none() {
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    let mut following = loop {
        if let Ok(task) = WorkerTask::try_from((&pool, None, |_| 7, false)) {
            break task;
        }
        assert!(Instant::now() < deadline);
        thread::yield_now();
    };
    loop {
        if let Some(result) = following.next() {
            assert_eq!(result.unwrap(), 7);
            break;
        }
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    assert!(matches!(
        executed_rx.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
}

#[test]
fn a_panicking_job_returns_failure_and_the_worker_accepts_the_next_job() {
    let pool = WorkerPool::from(("test-panic", 1, 1));
    let mut failed =
        WorkerTask::try_from((&pool, None, |_| panic!("worker failure"), false)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(result) = failed.next() {
            assert!(result.is_err());
            break;
        }
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    let mut following = WorkerTask::try_from((&pool, None, |_| 9, false)).unwrap();
    loop {
        if let Some(result) = following.next() {
            assert_eq!(result.unwrap(), 9);
            break;
        }
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
}

struct PanicWake;

impl Wake for PanicWake {
    fn wake(self: Arc<Self>) {
        panic!("host wake failure");
    }
}

#[test]
fn a_panicking_host_waker_does_not_discard_queued_work() {
    let pool = WorkerPool::from(("test-wake-panic", 1, 1));
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let mut first = WorkerTask::try_from((&pool, Some(Arc::new(PanicWake).into()), move || {
        started_tx.send(()).unwrap();
        release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        7
    }))
    .unwrap();
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let mut following = WorkerTask::try_from((&pool, None, || 9)).unwrap();
    release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(result) = following.next() {
            assert_eq!(result.unwrap(), 9);
            break;
        }
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    assert_eq!(first.next().unwrap().unwrap(), 7);
}

#[test]
fn unusable_pools_report_unavailable_instead_of_queue_backpressure() {
    for (workers, capacity) in [(0, 1), (1, 0), (0, 0)] {
        let pool = WorkerPool::from(("test-unavailable", workers, capacity));
        assert!(matches!(
            WorkerTask::try_from((&pool, None, || panic!("unavailable work must not run"))),
            Err(SpawnError::Unavailable)
        ));
    }
}

struct CapacityNotification(mpsc::Sender<()>);

impl Wake for CapacityNotification {
    fn wake(self: Arc<Self>) {
        self.0.send(()).unwrap();
    }
}

#[test]
fn capacity_notifications_wake_sdk_retries_without_changing_native_completion_wakes() {
    for retry_wake in [true, false] {
        let pool = WorkerPool::from(("test-capacity-wake", 1, 1));
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        let _running = WorkerTask::try_from((
            &pool,
            None,
            move |_| {
                started_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            },
            false,
        ))
        .unwrap();
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let (queued_started_tx, queued_started_rx) = mpsc::sync_channel(1);
        let (queued_release_tx, queued_release_rx) = mpsc::sync_channel(1);
        let _queued = WorkerTask::try_from((
            &pool,
            None,
            move |_| {
                queued_started_tx.send(()).unwrap();
                queued_release_rx
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap();
            },
            false,
        ))
        .unwrap();
        let (wake_tx, wake_rx) = mpsc::channel();
        let wake = Arc::new(CapacityNotification(wake_tx));
        for _ in 0..4 {
            if retry_wake {
                assert!(matches!(
                    WorkerTask::try_from((&pool, Some(Arc::clone(&wake).into()), || 11)),
                    Err(SpawnError::Full)
                ));
            } else {
                assert!(
                    WorkerTask::try_from((&pool, Some(Arc::clone(&wake).into()), |_| 11, false))
                        .is_err()
                );
            }
        }
        release_tx.send(()).unwrap();
        queued_started_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        if retry_wake {
            wake_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        }
        assert!(matches!(wake_rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
        let mut accepted = WorkerTask::try_from((&pool, None, || 9)).unwrap();
        queued_release_tx.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(result) = accepted.next() {
                assert_eq!(result.unwrap(), 9);
                break;
            }
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
    }
}

#[test]
fn cancellation_completion_waits_for_discarded_output_cleanup() {
    let pool = WorkerPool::from(("completion-drain", 1, 2));
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let (cleaned_tx, cleaned_rx) = mpsc::sync_channel::<()>(1);
    let mut task = WorkerTask::try_from((
        &pool,
        None,
        move |_| {
            started_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
            cleaned_tx
        },
        false,
    ))
    .unwrap();
    started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let () = (&mut task).into();
    assert!(!bool::from(&task));
    release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !bool::from(&task) {
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    assert!(matches!(
        cleaned_rx.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
    assert!(task.next().is_none());
}

#[test]
fn canceled_queued_work_releases_captured_resources_before_completion() {
    let pool = WorkerPool::from(("queued-drain", 1, 2));
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let first = WorkerTask::try_from((
        &pool,
        None,
        move |_| {
            started_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        },
        false,
    ))
    .unwrap();
    started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let (cleaned_tx, cleaned_rx) = mpsc::sync_channel::<()>(1);
    let capture = cleaned_tx;
    let (executed_tx, executed_rx) = mpsc::sync_channel(1);
    let mut queued = WorkerTask::try_from((
        &pool,
        None,
        move |_| {
            executed_tx.send(()).unwrap();
            drop(capture);
        },
        false,
    ))
    .unwrap();
    let () = (&mut queued).into();
    assert!(!bool::from(&queued));
    release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !bool::from(&queued) {
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    assert!(matches!(
        cleaned_rx.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
    assert!(matches!(
        executed_rx.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
    drop(first);
}

#[test]
fn cancel_discards_an_unpolled_result_after_the_worker_finishes() {
    let pool = WorkerPool::from(("test-finished-cancel", 1, 2));
    let mut canceled = WorkerTask::try_from((&pool, None, |_| 7, false)).unwrap();
    let mut following = WorkerTask::try_from((&pool, None, |_| (), false)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while following.next().is_none() {
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    let () = (&mut canceled).into();
    assert!(canceled.next().is_none());
}
