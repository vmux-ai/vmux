use bevy_ecs::prelude::Resource;
use vmux_job::worker::WorkerPool;

pub use vmux_job::worker::WorkerTask as GitTask;

#[derive(Resource)]
pub struct Runtime {
    pub interactive: WorkerPool,
    pub background: WorkerPool,
    pub operations: WorkerPool,
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            interactive: WorkerPool::from((
                "vmux-git",
                Self::INTERACTIVE_WORKER_COUNT,
                Self::INTERACTIVE_QUEUE_CAPACITY,
            )),
            background: WorkerPool::from((
                "vmux-git-background",
                Self::BACKGROUND_WORKER_COUNT,
                Self::BACKGROUND_QUEUE_CAPACITY,
            )),
            operations: WorkerPool::from((
                "vmux-git-operation",
                Self::OPERATION_WORKER_COUNT,
                Self::OPERATION_QUEUE_CAPACITY,
            )),
        }
    }
}

impl Runtime {
    const INTERACTIVE_WORKER_COUNT: usize = 4;
    const INTERACTIVE_QUEUE_CAPACITY: usize = 64;
    const BACKGROUND_WORKER_COUNT: usize = 2;
    const BACKGROUND_QUEUE_CAPACITY: usize = 256;
    const OPERATION_WORKER_COUNT: usize = 1;
    const OPERATION_QUEUE_CAPACITY: usize = 8;
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::thread;
    use std::time::{Duration, Instant};

    use crate::core::command::CommandText;

    use super::*;

    #[test]
    fn runtime_bounds_concurrent_work() {
        let runtime = Runtime::default();
        let active = Arc::new(AtomicUsize::new(0));
        let maximum = Arc::new(AtomicUsize::new(0));
        let mut tasks = Vec::new();
        for _ in 0..16 {
            let active = Arc::clone(&active);
            let maximum = Arc::clone(&maximum);
            let task = loop {
                let active = Arc::clone(&active);
                let maximum = Arc::clone(&maximum);
                if let Ok(task) = GitTask::try_from((&runtime.interactive, None, move || {
                    let current = active.fetch_add(1, Ordering::SeqCst) + 1;
                    maximum.fetch_max(current, Ordering::SeqCst);
                    thread::sleep(Duration::from_millis(5));
                    active.fetch_sub(1, Ordering::SeqCst);
                })) {
                    break task;
                }
                thread::yield_now();
            };
            tasks.push(Some(task));
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while tasks.iter().any(Option::is_some) {
            for task in &mut tasks {
                if task.as_mut().is_some_and(|task| task.next().is_some()) {
                    *task = None;
                }
            }
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
        assert_eq!(
            maximum.load(Ordering::SeqCst),
            Runtime::INTERACTIVE_WORKER_COUNT
        );
    }

    #[test]
    fn dropping_a_task_terminates_its_git_process() {
        let runtime = Runtime::default();
        let directory = tempfile::tempdir().unwrap();
        let marker = directory.path().join("started");
        let alias = format!("alias.vmux-wait=!touch {}; sleep 10", marker.display());
        let root = directory.path().to_path_buf();
        let (done_tx, done_rx) = mpsc::sync_channel(1);
        let task = GitTask::try_from((
            &runtime.interactive,
            None,
            move |cancel| {
                let started = Instant::now();
                let result = CommandText::try_from((
                    root.as_path(),
                    ["-c", alias.as_str(), "vmux-wait"].as_slice(),
                    &cancel,
                ))
                .map(|text| text.0);
                done_tx.send((started.elapsed(), result)).unwrap();
            },
            true,
        ))
        .ok()
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !marker.exists() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        drop(task);
        let (elapsed, result) = done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(elapsed < Duration::from_secs(2));
        assert_eq!(result.unwrap_err().0, "git command canceled");
    }

    #[test]
    fn operations_do_not_block_interactive_work() {
        let runtime = Runtime::default();
        let (release_tx, release_rx) = mpsc::sync_channel(0);
        let (started_tx, started_rx) = mpsc::sync_channel(0);
        let operation = GitTask::try_from((&runtime.operations, None, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        }))
        .ok()
        .unwrap();
        started_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        let mut interactive = GitTask::try_from((&runtime.interactive, None, || 7))
            .ok()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(1);
        let value = loop {
            if let Some(value) = interactive.next() {
                break value.unwrap();
            }
            assert!(Instant::now() < deadline);
            thread::yield_now();
        };
        assert_eq!(value, 7);
        release_tx.send(()).unwrap();
        drop(operation);
    }

    #[test]
    fn background_work_does_not_block_interactive_work() {
        let runtime = Runtime::default();
        let (release_tx, release_rx) = mpsc::sync_channel(0);
        let (started_tx, started_rx) = mpsc::sync_channel(0);
        let background = GitTask::try_from((&runtime.background, None, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        }))
        .ok()
        .unwrap();
        started_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        let mut interactive = GitTask::try_from((&runtime.interactive, None, || 7))
            .ok()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(1);
        let value = loop {
            if let Some(value) = interactive.next() {
                break value.unwrap();
            }
            assert!(Instant::now() < deadline);
            thread::yield_now();
        };
        assert_eq!(value, 7);
        release_tx.send(()).unwrap();
        drop(background);
    }
}
