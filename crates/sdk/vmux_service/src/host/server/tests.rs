#[cfg(target_os = "macos")]
use std::env;
use std::fs;
use std::path::Path;
#[cfg(target_os = "macos")]
use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::process;
use std::sync::mpsc as std_mpsc;
use std::thread;
use std::time::Duration;

use rkyv::rancor;
use tokio::io::AsyncWriteExt;
#[cfg(target_os = "macos")]
use tokio::runtime::Handle;
#[cfg(target_os = "macos")]
use tokio::sync::oneshot;
use tokio::task::JoinSet;
use tokio::time;
use vmux_api::protocol::{ClientMessage, ProcessId, ServiceMessage};
use vmux_flag::SystemClock;
use vmux_process::Service;
use vmux_test::TempDir;
use vmux_transport::framing::LengthPrefixedWrite;
use vmux_transport::service::{
    ServiceClientWrite, ServiceCodec, ServiceMessageRead, ServiceProtocolHandle,
};

use super::*;
use crate::platform::{
    ProcessKilled, TestProcessAlive, TestProcessIdentity, TestProcessStateLabel,
};

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_local_peer_is_materialized_before_dispatch_without_disabling_legacy_protocols() {
    for trusted in [true, false] {
        let directory = TempDir::new("vmux-svc-peer").unwrap();
        let socket = directory.join("service.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let binary = if trusted {
            env::current_exe().unwrap()
        } else {
            PathBuf::from("/bin/ls")
        };
        let (wake, _wakes) = mpsc::unbounded_channel();
        let (exit, mut exited) = mpsc::channel(1);
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_flag::RuntimePlugin,
            ServiceDaemonPlugin,
        ));
        app.world_mut()
            .spawn((Name::new("Flag system clock"), SystemClock));
        app.world_mut().spawn((
            Daemon,
            SocketListener(Some(listener)),
            ExitSignal(exit),
            Executor(Handle::current()),
            Wake(wake),
            TrustedDesktop::try_from(binary.as_path()).unwrap(),
        ));
        app.update();
        let (release, held) = oneshot::channel();
        let path = socket.clone();
        let client = tokio::spawn(async move {
            let stream = UnixStream::connect(path).await.unwrap();
            let (mut reader, mut writer) = stream.into_split();
            ServiceClientWrite {
                codec: ServiceCodec::default(),
                writer: &mut writer,
                message: &ClientMessage::Status,
            }
            .await
            .unwrap();
            let response = ServiceMessageRead {
                codec: ServiceCodec::default(),
                reader: &mut reader,
            }
            .await
            .unwrap()
            .unwrap();
            let _ = held.await;
            response
        });
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            let world = app.world_mut();
            if let Ok((peer, admitted)) = world
                .query::<(&ClientPeer, Has<DesktopPeer>)>()
                .single(world)
            {
                assert_eq!(peer.0.uid, EffectiveUid::from(()).0);
                assert_eq!(peer.0.pid, Some(process::id()));
                assert_eq!(peer.0.verified_code, trusted);
                assert_eq!(admitted, trusted);
                break;
            }
            assert!(
                Instant::now() < until,
                "native peer facts were not materialized"
            );
            time::sleep(Duration::from_millis(1)).await;
        }
        release.send(()).unwrap();
        while !client.is_finished() {
            app.update();
            assert!(Instant::now() < until, "legacy Status did not complete");
            time::sleep(Duration::from_millis(1)).await;
        }
        assert!(matches!(
            client.await.unwrap(),
            ServiceMessage::StatusResponse {
                process_count: 0,
                ..
            }
        ));
        let shutdown = tokio::spawn(async move {
            let stream = UnixStream::connect(socket).await.unwrap();
            let (mut reader, mut writer) = stream.into_split();
            ServiceClientWrite {
                codec: ServiceCodec::default(),
                writer: &mut writer,
                message: &ClientMessage::Shutdown,
            }
            .await
            .unwrap();
            ServiceMessageRead {
                codec: ServiceCodec::default(),
                reader: &mut reader,
            }
            .await
            .unwrap()
        });
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            if exited.try_recv().is_ok() && shutdown.is_finished() {
                break;
            }
            if shutdown.is_finished()
                && app
                    .world_mut()
                    .query_filtered::<&AsyncTaskHandle, With<Daemon>>()
                    .iter(app.world())
                    .all(|task| task.0.as_ref().is_none_or(|handle| handle.is_finished()))
            {
                break;
            }
            assert!(
                Instant::now() < until,
                "owned local peer fixture did not shut down"
            );
            time::sleep(Duration::from_millis(1)).await;
        }
        assert!(
            matches!(shutdown.await.unwrap(), Some(ServiceMessage::ProcessList { processes }) if processes.is_empty())
        );
    }
}

struct ProcessAppThread {
    stop: Option<std_mpsc::Sender<()>>,
    handle: Option<thread::JoinHandle<()>>,
}

#[cfg(test)]
impl ProcessAppThread {
    fn start(wake: mpsc::UnboundedSender<()>) -> (Self, vmux_process::Runtime) {
        let runtime = vmux_process::RuntimeBundle::from(wake);
        let processes = runtime.handle.0.clone();
        let (stop, stopped) = std_mpsc::channel();
        let handle = thread::spawn(move || {
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                vmux_process::ProcessPlugin,
            ));
            app.world_mut()
                .spawn((Name::new("vmux process runtime"), runtime));
            loop {
                app.update();
                match stopped.recv_timeout(Duration::from_millis(1)) {
                    Ok(()) | Err(std_mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(std_mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        });
        (
            Self {
                stop: Some(stop),
                handle: Some(handle),
            },
            processes,
        )
    }
}

impl Drop for ProcessAppThread {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

async fn run_test_server(listener: UnixListener, wake: mpsc::UnboundedSender<()>) {
    let (_process_app, processes) = ProcessAppThread::start(wake.clone());
    let (connections, mut connection_inbox) = mpsc::unbounded_channel();
    let (shutdown, shutdown_inbox) = mpsc::channel(1);
    let (exit, mut exit_inbox) = mpsc::channel(1);
    let process = ServiceProtocolHandle::from(Service::from(processes.clone()));
    let runtime = ConnectionRuntime {
        processes,
        protocols: vec![process],
        shutdown,
        started_at: Instant::now(),
        observations: None,
        admitted: false,
    };
    let listener = tokio::spawn(
        ListenerDriver {
            listener,
            connections,
            wake,
            shutdown: shutdown_inbox,
            exit,
        }
        .into_future(),
    );
    let mut clients = JoinSet::new();
    loop {
        tokio::select! {
            Some(stream) = connection_inbox.recv() => {
                clients.spawn(Connection { stream, runtime: runtime.clone() }.into_future());
            }
            _ = exit_inbox.recv() => break,
        }
    }
    clients.abort_all();
    let _ = listener.await;
}

#[tokio::test]
async fn shutdown_message_breaks_run_server() {
    let dir = TempDir::new("vmux-svc-shutdown").unwrap();
    let sock = dir.join("test.sock");
    let listener = UnixListener::bind(&sock).unwrap();

    let (wake_tx, _wake_rx) = mpsc::unbounded_channel();
    let server = tokio::spawn(run_test_server(listener, wake_tx));

    let stream = UnixStream::connect(&sock).await.unwrap();
    let (_r, mut w) = stream.into_split();
    let bytes = rkyv::to_bytes::<rancor::Error>(&ClientMessage::Shutdown).expect("serialize");
    LengthPrefixedWrite {
        codec: ServiceCodec::default().framing,
        writer: &mut w,
        body: &bytes,
    }
    .await
    .expect("write shutdown");

    let res = time::timeout(Duration::from_secs(3), server).await;
    assert!(res.is_ok(), "run_server did not exit after Shutdown");
}

fn process_alive(pid: u32, identity: &Option<String>) -> bool {
    TestProcessAlive::from((pid, identity)).0
}

fn proc_identity(pid: u32) -> Option<String> {
    TestProcessIdentity::from(pid).0
}

fn proc_state_label(pid: u32) -> String {
    TestProcessStateLabel::from(pid).0
}

async fn await_child_pid(pidfile: &Path) -> Option<u32> {
    for _ in 0..200 {
        if let Ok(s) = fs::read_to_string(pidfile)
            && let Ok(pid) = s.trim().parse::<u32>()
            && pid > 0
        {
            return Some(pid);
        }
        time::sleep(Duration::from_millis(25)).await;
    }
    None
}

#[tokio::test]
async fn client_disconnect_reaps_created_processes() {
    let dir = TempDir::new("vmux-svc-reap").unwrap();
    let sock = dir.join("reap.sock");
    let pidfile = dir.join("child.pid");
    let listener = UnixListener::bind(&sock).unwrap();

    let (wake_tx, _wake_rx) = mpsc::unbounded_channel();
    let server = tokio::spawn(run_test_server(listener, wake_tx));

    let stream = UnixStream::connect(&sock).await.unwrap();
    let (r, mut w) = stream.into_split();

    let create = ClientMessage::CreateProcess {
        process_id: ProcessId::default(),
        command: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            format!("echo $$ > {}; exec sleep 30", pidfile.display()),
        ],
        cwd: dir.display().to_string(),
        env: vec![],
        cols: 80,
        rows: 24,
        persistent: false,
        history_limit: None,
    };
    let bytes = rkyv::to_bytes::<rancor::Error>(&create).expect("serialize");
    LengthPrefixedWrite {
        codec: ServiceCodec::default().framing,
        writer: &mut w,
        body: &bytes,
    }
    .await
    .expect("write create");

    let pid = await_child_pid(&pidfile)
        .await
        .expect("child process should report its pid");
    let identity = proc_identity(pid);
    assert!(
        process_alive(pid, &identity),
        "child should be alive after CreateProcess"
    );

    drop(w);
    drop(r);

    let reaped = time::timeout(Duration::from_secs(5), async {
        while process_alive(pid, &identity) {
            time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;

    let _ = ProcessKilled::try_from(pid as i32);
    server.abort();

    if reaped.is_err() {
        let state = proc_state_label(pid);
        panic!(
            "child pid {pid} still alive after client disconnect — service did not reap it (state: {state})"
        );
    }
}

#[tokio::test]
async fn a_client_that_dies_mid_frame_still_has_its_processes_reaped() {
    let dir = TempDir::new("vmux-svc-torn").unwrap();
    let sock = dir.join("torn.sock");
    let pidfile = dir.join("child.pid");
    let listener = UnixListener::bind(&sock).unwrap();

    let (wake_tx, _wake_rx) = mpsc::unbounded_channel();
    let server = tokio::spawn(run_test_server(listener, wake_tx));

    let stream = UnixStream::connect(&sock).await.unwrap();
    let (r, mut w) = stream.into_split();

    let create = ClientMessage::CreateProcess {
        process_id: ProcessId::default(),
        command: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            format!("echo $$ > {}; exec sleep 30", pidfile.display()),
        ],
        cwd: dir.display().to_string(),
        env: vec![],
        cols: 80,
        rows: 24,
        persistent: false,
        history_limit: None,
    };
    let bytes = rkyv::to_bytes::<rancor::Error>(&create).expect("serialize");
    LengthPrefixedWrite {
        codec: ServiceCodec::default().framing,
        writer: &mut w,
        body: &bytes,
    }
    .await
    .expect("write create");

    let pid = await_child_pid(&pidfile)
        .await
        .expect("child process should report its pid");
    let identity = proc_identity(pid);

    w.write_all(&1024u32.to_le_bytes())
        .await
        .expect("write prefix");
    w.write_all(b"only a few bytes")
        .await
        .expect("write partial body");
    drop(w);
    drop(r);

    let reaped = time::timeout(Duration::from_secs(5), async {
        while process_alive(pid, &identity) {
            time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;

    let _ = ProcessKilled::try_from(pid as i32);
    server.abort();

    assert!(
        reaped.is_ok(),
        "child pid {pid} survived a torn frame — the read loop propagated instead of reaping (state: {})",
        proc_state_label(pid)
    );
}

#[test]
fn daemon_plugin_initializes_update_schedule_with_reap_after_control() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        vmux_flag::RuntimePlugin,
        ServiceDaemonPlugin,
    ));
    app.world_mut()
        .spawn((Name::new("Flag system clock"), SystemClock));
    app.update();
}

#[tokio::test]
async fn persistent_process_survives_client_disconnect_and_dies_on_explicit_kill() {
    let dir = TempDir::new("vmux-svc-persist").unwrap();
    let sock = dir.join("persist.sock");
    let pidfile = dir.join("child.pid");
    let listener = UnixListener::bind(&sock).unwrap();

    let (wake_tx, _wake_rx) = mpsc::unbounded_channel();
    let server = tokio::spawn(run_test_server(listener, wake_tx));

    let process_id = ProcessId::default();
    {
        let stream = UnixStream::connect(&sock).await.unwrap();
        let (mut r, mut w) = stream.into_split();
        let create = ClientMessage::CreateProcess {
            process_id,
            command: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                format!("echo $$ > {}; exec sleep 30", pidfile.display()),
            ],
            cwd: dir.display().to_string(),
            env: vec![],
            cols: 80,
            rows: 24,
            persistent: true,
            history_limit: None,
        };
        ServiceClientWrite {
            codec: ServiceCodec::default(),
            writer: &mut w,
            message: &create,
        }
        .await
        .expect("write create");
        let _ = ServiceMessageRead {
            codec: ServiceCodec::default(),
            reader: &mut r,
        }
        .await
        .expect("created");
        ServiceClientWrite {
            codec: ServiceCodec::default(),
            writer: &mut w,
            message: &ClientMessage::DetachProcess { process_id },
        }
        .await
        .expect("write detach");
    }

    let pid = await_child_pid(&pidfile)
        .await
        .expect("child process should report its pid");
    let identity = proc_identity(pid);

    time::sleep(Duration::from_millis(200)).await;
    assert!(
        process_alive(pid, &identity),
        "persistent child pid {pid} must survive client disconnect"
    );

    let stream = UnixStream::connect(&sock).await.unwrap();
    let (mut r, mut w) = stream.into_split();
    ServiceClientWrite {
        codec: ServiceCodec::default(),
        writer: &mut w,
        message: &ClientMessage::ListProcesses,
    }
    .await
    .expect("write list");
    let list = ServiceMessageRead {
        codec: ServiceCodec::default(),
        reader: &mut r,
    }
    .await
    .expect("read list")
    .expect("list response");
    match list {
        ServiceMessage::ProcessList { processes } => {
            assert!(
                processes.iter().any(|info| info.id == process_id),
                "detached persistent process must appear in ProcessList"
            );
        }
        other => panic!("expected ProcessList, got {other:?}"),
    }

    ServiceClientWrite {
        codec: ServiceCodec::default(),
        writer: &mut w,
        message: &ClientMessage::KillProcess { process_id },
    }
    .await
    .expect("write kill");
    let reaped = time::timeout(Duration::from_secs(5), async {
        while process_alive(pid, &identity) {
            time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;

    let _ = ProcessKilled::try_from(pid as i32);
    server.abort();

    assert!(
        reaped.is_ok(),
        "explicit KillProcess must terminate persistent child pid {pid}"
    );
}
