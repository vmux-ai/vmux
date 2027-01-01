use std::env;
use std::ffi::CString;
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::Command;
use std::sync::{Mutex, mpsc};
use std::task::{Wake, Waker};
use std::thread;
use std::time::{Duration, Instant};

use vmux_job::CancelToken;
use vmux_job::worker::WorkerPool;

use super::*;
use crate::debug::fs_jobs::BoundedCopy;
use crate::environment::Environment;
use crate::target_lock::TryTargetLock;

fn dummy_guard() -> Arc<Guard> {
    Arc::new(Guard::from((
        None,
        Vec::new(),
        Arc::new(AtomicBool::new(false)),
        Waker::noop().clone(),
        None,
    )))
}

#[test]
fn executable_copy_enforces_the_limit_while_reading_instead_of_trusting_metadata() {
    for (size, allowed) in [
        (0, true),
        (64 * 1024 * 1024, true),
        (64 * 1024 * 1024 + 1, false),
    ] {
        let mut source = io::repeat(0).take(size);
        let mut destination = io::sink();
        assert_eq!(
            BoundedCopy::try_from((
                &mut source,
                &mut destination,
                &CancelToken::default(),
                64 * 1024 * 1024,
            ))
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
    let held = TargetLock::try_from((&root, &target)).unwrap();
    assert!(
        TryTargetLock::try_from((root.as_path(), target.as_path()))
            .unwrap()
            .0
            .is_none()
    );
    let pool = WorkerPool::from(("lock-cancellation", 1, 1));
    let complete = Arc::new(AtomicBool::new(false));
    let flight = Flight(complete.clone());
    let guard = Arc::new(Guard::from((
        None,
        Vec::new(),
        complete,
        Waker::noop().clone(),
        None,
    )));
    let job = AcquireTarget {
        root: root.clone(),
        target: target.clone(),
    };
    let (started, ready) = mpsc::channel();
    let running = vmux_job::WorkerTask::try_from((
        &pool,
        None,
        move |cancel| {
            started.send(()).unwrap();
            let result = Payload::<Arc<TargetLock>>::try_from((job, cancel, guard.clone()))
                .map(|value| value.0);
            (result, guard)
        },
        true,
    ))
    .unwrap();
    ready
        .recv_timeout(Duration::from_secs(1))
        .expect("lock worker did not start");
    drop(running);
    let (completed, drained) = mpsc::channel();
    let sentinel =
        vmux_job::WorkerTask::try_from((&pool, None, move || completed.send(()).unwrap())).unwrap();
    drained
        .recv_timeout(Duration::from_secs(1))
        .expect("canceled lock worker still blocks its lane");
    assert!(!FlightPending::from(&flight).0);
    assert!(
        TryTargetLock::try_from((root.as_path(), target.as_path()))
            .unwrap()
            .0
            .is_none()
    );
    drop(held);
    assert!(
        TryTargetLock::try_from((root.as_path(), target.as_path()))
            .unwrap()
            .0
            .is_some()
    );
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
            Payload::<Arc<Pending>>::try_from((
                WriteFile(path.to_owned(), b"replacement".to_vec()),
                CancelToken::default(),
                dummy_guard(),
            ))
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
    let name = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let (sender, receiver) = mpsc::channel();
    let thread = thread::spawn(move || {
        sender
            .send(
                Payload::<Arc<Pending>>::try_from((
                    WriteFile(path, b"replacement".to_vec()),
                    CancelToken::default(),
                    dummy_guard(),
                ))
                .is_err(),
            )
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
    if let Some(path) = env::var_os("VMUX_STAGING_QUOTA_FIXTURE") {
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
            Payload::<Arc<Pending>>::try_from((
                WriteFile(path.clone(), b"more than one byte".to_vec()),
                CancelToken::default(),
                dummy_guard(),
            ))
            .is_err()
        );
        assert!(!path.exists());
        let source = path.with_extension("source");
        assert!(
            Payload::<()>::try_from((
                CloneExecutable(source.clone(), path.clone()),
                CancelToken::default(),
                dummy_guard(),
            ))
            .is_err()
        );
        assert!(!path.exists());
        assert_eq!(fs::read(&source).unwrap(), b"original executable");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("staging.source");
    fs::write(&source, b"original executable").unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o755)).unwrap();
    let output = Command::new(env::current_exe().unwrap())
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
                !self.path.exists()
                    && !FlightPending::from(self.flight.lock().unwrap().as_ref().unwrap()).0,
            )
            .unwrap();
    }
}

#[test]
fn discarded_process_result_keeps_its_loan_until_worker_cleanup_finishes() {
    let directory = tempfile::tempdir().unwrap();
    let temporary = Arc::new(Temporary::try_from((directory.path(), "loan")).unwrap());
    let path = temporary.path.to_owned();
    let queue = CleanupQueue::default();
    let wake = Waker::noop().clone();
    let route = CleanupRoute::from((
        &queue,
        Entity::PLACEHOLDER,
        Entity::PLACEHOLDER,
        wake.clone(),
    ));
    let environment = Environment::default();
    let process = SpawnProcess::from((
        &environment,
        directory.path(),
        "/bin/sleep".into(),
        vec!["60".into()],
    ));
    let cleanup = CleanupFlight(route.flight.clone());
    let complete = Arc::new(AtomicBool::new(false));
    let io = Flight(complete.clone());
    let guard = Arc::new(Guard::from((
        None,
        vec![temporary.clone()],
        complete,
        wake,
        Some(route),
    )));
    drop(temporary);
    let report = (
        Payload::<Arc<Process>>::try_from((process, CancelToken::default(), guard.clone())),
        guard,
    );
    assert!(report.0.is_ok());
    drop(report);
    assert!(!FlightPending::from(&io).0);
    assert!(FlightPending::from(&cleanup).0);
    assert!(path.exists());
    let (_entity, data) = queue
        .receiver
        .try_recv()
        .expect("discarded process must request cleanup");
    let request = PendingReap::from(data);
    let pool = WorkerPool::from(("cleanup-fixture", 1, 1));
    let state = Arc::clone(&request.data);
    let mut running = vmux_job::WorkerTask::try_from((&pool, None, move || {
        drop(state.try_recv());
    }))
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(result) = running.next() {
            assert!(result.is_ok());
            break;
        }
        assert!(Instant::now() < deadline, "process cleanup did not finish");
        thread::park_timeout(Duration::from_millis(5));
    }
    assert!(!FlightPending::from(&cleanup).0);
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
    let guard = Arc::new(Guard::from((
        None,
        Vec::new(),
        complete,
        wake.clone().into(),
        None,
    )));
    *wake.flight.lock().unwrap() = Some(flight.clone());
    let report = (
        Payload::<Arc<Pending>>::try_from((
            WriteFile(path.clone(), b"temporary result".to_vec()),
            CancelToken::default(),
            guard.clone(),
        )),
        guard,
    );
    assert!(report.0.is_ok());
    assert_eq!(fs::read(&path).unwrap(), b"temporary result");
    assert!(FlightPending::from(&flight).0);
    drop(report);
    assert!(receiver.recv_timeout(Duration::from_secs(1)).unwrap());
    assert!(!FlightPending::from(&flight).0);
}
