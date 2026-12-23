use std::time::{Duration, Instant};

use super::*;

#[test]
fn cancel_token_reflects_task_cancellation() {
    let pool = BlockingPool::new("test-cancel-token", 1, 1);
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let (seen_tx, seen_rx) = mpsc::sync_channel(1);
    let mut task = pool
        .try_spawn_with_cancel(None, move |cancel| {
            assert!(!cancel.is_canceled());
            started_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            seen_tx.send(cancel.is_canceled()).unwrap();
        })
        .unwrap();
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    task.cancel();
    release_tx.send(()).unwrap();
    assert!(seen_rx.recv_timeout(Duration::from_secs(2)).unwrap());
}

struct PublicationWake {
    task: Mutex<Option<BlockingTask<u32>>>,
    observed: mpsc::SyncSender<(bool, Option<u32>)>,
}

impl std::task::Wake for PublicationWake {
    fn wake(self: Arc<Self>) {
        let mut task = self.task.lock().unwrap();
        let task = task.as_mut().unwrap();
        let finished = task.is_finished();
        let result = task.poll().map(Result::unwrap);
        self.observed.send((finished, result)).unwrap();
    }
}

#[test]
fn completion_publishes_the_result_before_invoking_the_host_waker() {
    let pool = BlockingPool::new("test-publication", 1, 1);
    let (observed_tx, observed_rx) = mpsc::sync_channel(1);
    let wake = Arc::new(PublicationWake {
        task: Mutex::new(None),
        observed: observed_tx,
    });
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let task = pool
        .try_spawn(Some(Arc::clone(&wake).into()), move || {
            release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            17
        })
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
    let pool = BlockingPool::new("test-queue", 1, 1);
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let mut running = pool
        .spawn(None, move || {
            started_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        })
        .unwrap();
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let (executed_tx, executed_rx) = mpsc::sync_channel(1);
    let canceled = pool
        .spawn(None, move || executed_tx.send(()).unwrap())
        .unwrap();
    assert!(matches!(pool.try_spawn(None, || ()), Err(SpawnError::Full)));
    drop(canceled);
    release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while running.poll().is_none() {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    let mut following = loop {
        if let Some(task) = pool.spawn(None, || 7) {
            break task;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    };
    loop {
        if let Some(result) = following.poll() {
            assert_eq!(result.unwrap(), 7);
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(matches!(
        executed_rx.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
}

#[test]
fn a_panicking_job_returns_failure_and_the_worker_accepts_the_next_job() {
    let pool = BlockingPool::new("test-panic", 1, 1);
    let mut failed = pool.spawn(None, || panic!("worker failure")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(result) = failed.poll() {
            assert!(result.is_err());
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    let mut following = pool.spawn(None, || 9).unwrap();
    loop {
        if let Some(result) = following.poll() {
            assert_eq!(result.unwrap(), 9);
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}

struct PanicWake;

impl std::task::Wake for PanicWake {
    fn wake(self: Arc<Self>) {
        panic!("host wake failure");
    }
}

#[test]
fn a_panicking_host_waker_does_not_discard_queued_work() {
    let pool = BlockingPool::new("test-wake-panic", 1, 1);
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let mut first = pool
        .try_spawn(Some(Arc::new(PanicWake).into()), move || {
            started_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            7
        })
        .unwrap();
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let mut following = pool.try_spawn(None, || 9).unwrap();
    release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(result) = following.poll() {
            assert_eq!(result.unwrap(), 9);
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(first.poll().unwrap().unwrap(), 7);
}

#[test]
fn unusable_pools_report_unavailable_instead_of_queue_backpressure() {
    for (workers, capacity) in [(0, 1), (1, 0), (0, 0)] {
        let pool = BlockingPool::new("test-unavailable", workers, capacity);
        assert!(matches!(
            pool.try_spawn(None, || panic!("unavailable work must not run")),
            Err(SpawnError::Unavailable)
        ));
    }
}

struct CapacityNotification(mpsc::Sender<()>);

impl std::task::Wake for CapacityNotification {
    fn wake(self: Arc<Self>) {
        self.0.send(()).unwrap();
    }
}

#[test]
fn capacity_notifications_wake_sdk_retries_without_changing_native_completion_wakes() {
    for retry_wake in [true, false] {
        let pool = BlockingPool::new("test-capacity-wake", 1, 1);
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        let _running = pool
            .spawn(None, move || {
                started_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            })
            .unwrap();
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let (queued_started_tx, queued_started_rx) = mpsc::sync_channel(1);
        let (queued_release_tx, queued_release_rx) = mpsc::sync_channel(1);
        let _queued = pool
            .spawn(None, move || {
                queued_started_tx.send(()).unwrap();
                queued_release_rx
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap();
            })
            .unwrap();
        let (wake_tx, wake_rx) = mpsc::channel();
        let wake = Arc::new(CapacityNotification(wake_tx));
        for _ in 0..4 {
            if retry_wake {
                assert!(matches!(
                    pool.try_spawn(Some(Arc::clone(&wake).into()), || 11),
                    Err(SpawnError::Full)
                ));
            } else {
                assert!(pool.spawn(Some(Arc::clone(&wake).into()), || 11).is_none());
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
        let mut accepted = pool.try_spawn(None, || 9).unwrap();
        queued_release_tx.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(result) = accepted.poll() {
                assert_eq!(result.unwrap(), 9);
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
    }
}

#[test]
fn cancellation_completion_waits_for_discarded_output_cleanup() {
    let pool = BlockingPool::new("completion-drain", 1, 2);
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let (cleaned_tx, cleaned_rx) = mpsc::sync_channel::<()>(1);
    let mut task = pool
        .spawn(None, move || {
            started_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
            cleaned_tx
        })
        .unwrap();
    started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    task.cancel();
    assert!(!task.is_finished());
    release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !task.is_finished() {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(matches!(
        cleaned_rx.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
    assert!(task.poll().is_none());
}

#[test]
fn canceled_queued_work_releases_captured_resources_before_completion() {
    let pool = BlockingPool::new("queued-drain", 1, 2);
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let first = pool
        .spawn(None, move || {
            started_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        })
        .unwrap();
    started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let (cleaned_tx, cleaned_rx) = mpsc::sync_channel::<()>(1);
    let capture = cleaned_tx;
    let (executed_tx, executed_rx) = mpsc::sync_channel(1);
    let mut queued = pool
        .spawn(None, move || {
            executed_tx.send(()).unwrap();
            drop(capture);
        })
        .unwrap();
    queued.cancel();
    assert!(!queued.is_finished());
    release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !queued.is_finished() {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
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
    let pool = BlockingPool::new("test-finished-cancel", 1, 2);
    let mut canceled = pool.spawn(None, || 7).unwrap();
    let mut following = pool.spawn(None, || ()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while following.poll().is_none() {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    canceled.cancel();
    assert!(canceled.poll().is_none());
}
