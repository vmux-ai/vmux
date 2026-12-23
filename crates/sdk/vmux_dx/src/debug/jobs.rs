use std::fs::Metadata;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;

use bevy_ecs::prelude::{Component, Entity, Resource};
use vmux_ecs::channel::{AsyncChannel, ChannelSender};
use vmux_job::blocking::Lane;
use vmux_job::{CancelToken, Job};

use crate::execution::Failure;
use crate::platform::{DxPlatform, Host};
use crate::target_lock::TargetLock;
use crate::temporary::Temporary;

pub use super::fs_jobs::{
    CloneExecutable, CopyFile, CreateDirectory, CreateTemporary, HashFile, InspectPath, LinkPath,
    Pending, ReadDirectory, ReadFile, RemoveDirectory, RemoveFile, RenamePath, WriteFile,
};
pub use super::process_jobs::{
    AcquireTarget, AcquiredLock, CaptureOutput, HashInput, ProbeProcess, Process, RunProcess,
    SpawnProcess,
};

pub struct Task<J: Job> {
    pub job: J,
    pub guard: Arc<Guard>,
}

impl<J: Job> Task<J> {
    pub fn new(
        job: J,
        target: Option<Arc<TargetLock>>,
        temporary: Vec<Arc<Temporary>>,
        wake: Waker,
    ) -> (Self, Flight) {
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(target, temporary, complete, wake));
        (Self { job, guard }, flight)
    }
}

impl<J: Job> Clone for Task<J> {
    fn clone(&self) -> Self {
        Self {
            job: self.job.clone(),
            guard: self.guard.clone(),
        }
    }
}

impl<J: Job> Job for Task<J> {
    type Output = Report<J::Output>;

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        Report {
            result: self.job.run_with_cancel(cancel),
            _guard: self.guard,
        }
    }

    fn lane(&self) -> Lane {
        self.job.lane()
    }
}

pub struct Report<T> {
    pub result: T,
    _guard: Arc<Guard>,
}

impl<J: IoJob> Task<J> {
    pub fn tracked(
        mut job: J,
        target: Option<Arc<TargetLock>>,
        temporary: Vec<Arc<Temporary>>,
        wake: Waker,
        cleanup: CleanupRoute,
    ) -> (Self, Flight, CleanupFlight) {
        let cleanup_flight = cleanup.flight.clone();
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let mut guard = Guard::new(target, temporary, complete, wake);
        guard.cleanup = Some(cleanup);
        let guard = Arc::new(guard);
        job.retain(&guard);
        (Self { job, guard }, flight, cleanup_flight)
    }
}

pub struct Guard {
    pub(super) target: Option<Arc<TargetLock>>,
    pub(super) temporary: Vec<Arc<Temporary>>,
    pub(super) complete: Arc<AtomicBool>,
    wake: Waker,
    pub(super) cleanup: Option<CleanupRoute>,
}

impl Guard {
    pub fn new(
        target: Option<Arc<TargetLock>>,
        temporary: Vec<Arc<Temporary>>,
        complete: Arc<AtomicBool>,
        wake: Waker,
    ) -> Self {
        Self {
            target,
            temporary,
            complete,
            wake,
            cleanup: None,
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.temporary.clear();
        self.target.take();
        self.complete.store(true, Ordering::Release);
        self.wake.wake_by_ref();
    }
}

pub(crate) trait PendingFlight {
    fn pending(&self) -> bool;
}

#[derive(Component, Clone)]
pub struct Flight(pub(super) Arc<AtomicBool>);

impl PendingFlight for Flight {
    fn pending(&self) -> bool {
        !self.0.load(Ordering::Acquire)
    }
}

#[derive(Component, Clone)]
pub struct CleanupFlight(pub(super) Arc<AtomicBool>);

impl PendingFlight for CleanupFlight {
    fn pending(&self) -> bool {
        !self.0.load(Ordering::Acquire)
    }
}

#[derive(Resource)]
pub struct CleanupQueue {
    pub(super) sender: ChannelSender<(Entity, CleanupData)>,
    pub(super) receiver: AsyncChannel<(Entity, CleanupData)>,
}

impl Default for CleanupQueue {
    fn default() -> Self {
        let (sender, receiver) = ChannelSender::unbounded();
        Self { sender, receiver }
    }
}

impl Drop for CleanupQueue {
    fn drop(&mut self) {
        while let Some((_entity, data)) = self.receiver.try_recv() {
            drop(data);
        }
    }
}

#[derive(Clone)]
pub struct CleanupRoute {
    pub(super) entity: Entity,
    pub(super) root: Entity,
    pub(super) sender: ChannelSender<(Entity, CleanupData)>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(super) flight: CleanupFlight,
    pub(super) wake: Waker,
}

impl CleanupRoute {
    pub(super) fn from_queue(
        queue: &CleanupQueue,
        entity: Entity,
        root: Entity,
        wake: Waker,
    ) -> Self {
        Self {
            entity,
            root,
            sender: queue.sender.clone(),
            flight: CleanupFlight(Arc::new(AtomicBool::new(true))),
            wake,
        }
    }
}

#[derive(Clone)]
pub(super) struct Retained {
    pub(super) target: Option<Arc<TargetLock>>,
    pub(super) temporary: Vec<Arc<Temporary>>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(super) io: Flight,
    pub(super) route: CleanupRoute,
}

pub struct CleanupData {
    pub(super) child: Option<std::process::Child>,
    pub(super) retained: Retained,
}

impl Drop for CleanupData {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            Host::terminate_signal_group(child.id());
            let _ = child.wait();
        }
        self.retained.temporary.clear();
        self.retained.target.take();
        self.retained.route.flight.0.store(true, Ordering::Release);
        self.retained.route.wake.wake_by_ref();
    }
}

#[derive(Component)]
pub struct ReapRequest {
    pub(super) data: Arc<Mutex<Option<CleanupData>>>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    flight: CleanupFlight,
}

impl ReapRequest {
    pub fn new(data: CleanupData) -> Self {
        Self {
            flight: data.retained.route.flight.clone(),
            data: Arc::new(Mutex::new(Some(data))),
        }
    }
}

impl Drop for ReapRequest {
    fn drop(&mut self) {
        let data = self.data.lock().unwrap().take();
        drop(data);
        while self.flight.pending() {
            std::thread::park_timeout(std::time::Duration::from_millis(10));
        }
    }
}

pub trait IoJob: Job<Output = Result<Self::Data, Failure>> + Component {
    type Data: IoValue;

    fn retain(&mut self, _guard: &Arc<Guard>) {}
}

pub trait IoValue: Component + Clone {
    fn validate(&self, _optional: bool) -> Result<(), Failure> {
        Ok(())
    }
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct ToolOutput(pub std::process::Output);

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct FileBytes(pub Vec<u8>);

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct FileDigest(pub String);

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct PathMetadata(pub Option<Metadata>);

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct DirectoryEntries(pub Vec<(PathBuf, Metadata)>);

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct TemporaryValue(pub Arc<Temporary>);

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct ProcessValue {
    pub(super) _lease: Arc<Process>,
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct PendingValue {
    pub(super) _lease: Arc<Pending>,
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct Done;

impl IoValue for ToolOutput {
    fn validate(&self, optional: bool) -> Result<(), Failure> {
        if !self.0.status.success() && !optional {
            let mut failure = Failure::status(self.0.status);
            let diagnostic = String::from_utf8_lossy(&self.0.stderr);
            if !diagnostic.trim().is_empty() {
                failure = failure.context(diagnostic.trim());
            }
            return Err(failure);
        }
        std::str::from_utf8(&self.0.stdout).map_err(|error| Failure::message(error.to_string()))?;
        Ok(())
    }
}

impl IoValue for FileBytes {
    fn validate(&self, _optional: bool) -> Result<(), Failure> {
        std::str::from_utf8(&self.0).map_err(|error| Failure::message(error.to_string()))?;
        Ok(())
    }
}

impl IoValue for FileDigest {}

impl IoValue for PathMetadata {}

impl IoValue for DirectoryEntries {}

impl IoValue for TemporaryValue {}

impl IoValue for ProcessValue {}

impl IoValue for PendingValue {}

impl IoValue for Done {}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct ProbeOutput(pub Result<std::process::Output, Failure>);

impl IoValue for ProbeOutput {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Read;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::sync::mpsc;
    use std::task::Wake;
    use std::time::Duration;

    use crate::debug::fs_jobs::BoundedCopy;
    use crate::environment::Environment;

    #[test]
    fn executable_copy_enforces_the_limit_while_reading_instead_of_trusting_metadata() {
        for (size, allowed) in [
            (0, true),
            (64 * 1024 * 1024, true),
            (64 * 1024 * 1024 + 1, false),
        ] {
            let mut source = std::io::repeat(0).take(size);
            let mut destination = std::io::sink();
            assert_eq!(
                BoundedCopy {
                    limit: 64 * 1024 * 1024,
                }
                .copy(&mut source, &mut destination, &CancelToken::none())
                .is_ok(),
                allowed
            );
        }
    }

    #[test]
    fn canceling_a_running_lock_job_drains_while_the_native_holder_remains_locked() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let target = root.join("target");
        let held = TargetLock::acquire(&root, &target).unwrap();
        assert!(TargetLock::try_acquire(&root, &target).unwrap().is_none());
        let pool = vmux_job::blocking::BlockingPool::new("lock-cancellation", 1, 1);
        let (job, flight) = Task::new(
            AcquireTarget {
                root: root.clone(),
                target: target.clone(),
            },
            None,
            Vec::new(),
            std::task::Waker::noop().clone(),
        );
        let (started, ready) = mpsc::channel();
        let running = pool
            .try_spawn_with_cancel(None, move |cancel| {
                started.send(()).unwrap();
                job.run_with_cancel(&cancel)
            })
            .unwrap();
        ready
            .recv_timeout(Duration::from_secs(1))
            .expect("lock worker did not start");
        drop(running);
        let (completed, drained) = mpsc::channel();
        let sentinel = pool
            .try_spawn(None, move || completed.send(()).unwrap())
            .unwrap();
        drained
            .recv_timeout(Duration::from_secs(1))
            .expect("canceled lock worker still blocks its lane");
        assert!(!flight.pending());
        assert!(TargetLock::try_acquire(&root, &target).unwrap().is_none());
        drop(held);
        assert!(TargetLock::try_acquire(&root, &target).unwrap().is_some());
        drop(sentinel);
    }

    #[test]
    fn staging_rejects_existing_files_and_links_without_changing_them() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source");
        fs::write(&source, b"original").unwrap();
        let symbolic = directory.path().join("symbolic");
        symlink(&source, &symbolic).unwrap();
        let hard = directory.path().join("hard");
        fs::hard_link(&source, &hard).unwrap();
        for path in [&source, &symbolic, &hard] {
            assert!(
                WriteFile(path.to_owned(), b"replacement".to_vec())
                    .run()
                    .is_err()
            );
            assert_eq!(fs::read(&source).unwrap(), b"original");
            assert!(fs::symlink_metadata(path).is_ok());
        }
    }

    #[test]
    fn staging_refuses_a_fifo_without_waiting_for_a_reader() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("staging");
        let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let (sender, receiver) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            sender
                .send(WriteFile(path, b"replacement".to_vec()).run().is_err())
                .unwrap();
        });
        assert!(
            receiver
                .recv_timeout(Duration::from_secs(1))
                .expect("FIFO open blocked")
        );
        thread.join().unwrap();
        assert!(fs::symlink_metadata(directory.path().join("staging")).is_ok());
    }

    #[test]
    fn failed_partial_staging_write_removes_the_owned_file() {
        if let Some(path) = std::env::var_os("VMUX_STAGING_QUOTA_FIXTURE") {
            let limit = libc::rlimit {
                rlim_cur: 1,
                rlim_max: 1,
            };
            unsafe {
                libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
                assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &limit), 0);
            }
            let path = PathBuf::from(path);
            assert!(
                WriteFile(path.clone(), b"more than one byte".to_vec())
                    .run()
                    .is_err()
            );
            assert!(!path.exists());
            let source = path.with_extension("source");
            assert!(CloneExecutable(source.clone(), path.clone()).run().is_err());
            assert!(!path.exists());
            assert_eq!(fs::read(&source).unwrap(), b"original executable");
            assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
            return;
        }
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("staging.source");
        fs::write(&source, b"original executable").unwrap();
        fs::set_permissions(&source, fs::Permissions::from_mode(0o755)).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "debug::jobs::tests::failed_partial_staging_write_removes_the_owned_file",
                "--nocapture",
            ])
            .env(
                "VMUX_STAGING_QUOTA_FIXTURE",
                directory.path().join("staging"),
            )
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    struct Released {
        path: PathBuf,
        result: mpsc::Sender<bool>,
        flight: Mutex<Option<Flight>>,
    }

    impl Wake for Released {
        fn wake(self: Arc<Self>) {
            self.result
                .send(
                    !self.path.exists() && !self.flight.lock().unwrap().as_ref().unwrap().pending(),
                )
                .unwrap();
        }
    }

    #[test]
    fn discarded_process_result_keeps_its_loan_until_worker_cleanup_finishes() {
        let directory = tempfile::tempdir().unwrap();
        let temporary = Arc::new(Temporary::create(directory.path(), "loan").unwrap());
        let path = temporary.path().to_owned();
        let queue = CleanupQueue::default();
        let wake = std::task::Waker::noop().clone();
        let route = CleanupRoute::from_queue(
            &queue,
            Entity::PLACEHOLDER,
            Entity::PLACEHOLDER,
            wake.clone(),
        );
        let environment = Environment::current();
        let process = SpawnProcess::new(
            &environment,
            directory.path(),
            "/bin/sleep".into(),
            vec!["60".into()],
        );
        let (task, io, cleanup) =
            Task::tracked(process, None, vec![temporary.clone()], wake, route);
        drop(temporary);
        let report = task.run();
        assert!(report.result.is_ok());
        drop(report);
        assert!(!io.pending());
        assert!(cleanup.pending());
        assert!(path.exists());
        let (_entity, data) = queue
            .receiver
            .try_recv()
            .expect("discarded process must request cleanup");
        let request = ReapRequest::new(data);
        let pool = vmux_job::blocking::BlockingPool::new("cleanup-fixture", 1, 1);
        let state = request.data.clone();
        let mut running = pool
            .try_spawn(None, move || {
                let data = state.lock().unwrap().take();
                drop(data);
            })
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(result) = running.poll() {
                assert!(result.is_ok());
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "process cleanup did not finish"
            );
            std::thread::park_timeout(Duration::from_millis(5));
        }
        assert!(!cleanup.pending());
        assert!(!path.exists());
    }

    #[test]
    fn native_result_cleanup_finishes_before_the_completion_notification() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("pending-file");
        let (sender, receiver) = mpsc::channel();
        let wake = Arc::new(Released {
            path: path.clone(),
            result: sender,
            flight: Mutex::new(None),
        });
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(None, Vec::new(), complete, wake.clone().into()));
        *wake.flight.lock().unwrap() = Some(flight.clone());
        let report = Task {
            job: WriteFile(path.clone(), b"temporary result".to_vec()),
            guard,
        }
        .run();
        assert!(report.result.is_ok());
        assert_eq!(fs::read(&path).unwrap(), b"temporary result");
        assert!(flight.pending());
        drop(report);
        assert!(receiver.recv_timeout(Duration::from_secs(1)).unwrap());
        assert!(!flight.pending());
    }
}
