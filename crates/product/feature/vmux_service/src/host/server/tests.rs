use super::*;

use vmux_api::protocol::{ClientMessage, ProcessId, ServiceMessage};
use vmux_process::ProcessService;
use vmux_transport::service::{ServiceCodec, ServiceProtocolDriver};

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_local_peer_is_materialized_before_dispatch_without_disabling_legacy_protocols() {
    for trusted in [true, false] {
        let directory = tempfile::tempdir().unwrap();
        let socket = directory.path().join("service.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let binary = if trusted {
            std::env::current_exe().unwrap()
        } else {
            std::path::PathBuf::from("/bin/ls")
        };
        let (wake, _wakes) = mpsc::unbounded_channel();
        let (exit, mut exited) = mpsc::channel(1);
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            (
                vmux_feature::FeaturePlugin,
                vmux_feature::clock::ClockPlugin,
            ),
            ServiceDaemonPlugin,
        ));
        app.world_mut().spawn((
            Daemon,
            SocketListener(Some(listener)),
            ExitSignal(exit),
            Executor(tokio::runtime::Handle::current()),
            Wake(wake),
            TrustedDesktop::for_binary(&binary).unwrap(),
        ));
        app.update();
        let (release, held) = tokio::sync::oneshot::channel();
        let path = socket.clone();
        let client = tokio::spawn(async move {
            let stream = tokio::net::UnixStream::connect(path).await.unwrap();
            let (mut reader, mut writer) = stream.into_split();
            ServiceCodec::write_client(&mut writer, &ClientMessage::Status)
                .await
                .unwrap();
            let response = ServiceCodec::read_service(&mut reader)
                .await
                .unwrap()
                .unwrap();
            let _ = held.await;
            response
        });
        let until = Instant::now() + std::time::Duration::from_secs(5);
        loop {
            app.update();
            let world = app.world_mut();
            if let Ok((peer, admitted)) = world
                .query::<(&ClientPeer, Has<DesktopPeer>)>()
                .single(world)
            {
                assert_eq!(peer.0.uid(), unsafe { libc::geteuid() });
                assert_eq!(peer.0.pid(), Some(std::process::id()));
                assert_eq!(peer.0.verified_code(), trusted);
                assert_eq!(admitted, trusted);
                break;
            }
            assert!(
                Instant::now() < until,
                "native peer facts were not materialized"
            );
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        release.send(()).unwrap();
        while !client.is_finished() {
            app.update();
            assert!(Instant::now() < until, "legacy Status did not complete");
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        assert!(matches!(
            client.await.unwrap(),
            ServiceMessage::StatusResponse {
                process_count: 0,
                ..
            }
        ));
        let shutdown = tokio::spawn(async move {
            let stream = tokio::net::UnixStream::connect(socket).await.unwrap();
            let (mut reader, mut writer) = stream.into_split();
            ServiceCodec::write_client(&mut writer, &ClientMessage::Shutdown)
                .await
                .unwrap();
            ServiceCodec::read_service(&mut reader).await.unwrap()
        });
        let until = Instant::now() + std::time::Duration::from_secs(5);
        loop {
            app.update();
            if exited.try_recv().is_ok() && shutdown.is_finished() {
                break;
            }
            if shutdown.is_finished()
                && app
                    .world_mut()
                    .query_filtered::<&TokioTask, With<Daemon>>()
                    .iter(app.world())
                    .all(|task| vmux_ecs::TokioTaskOps(task).is_finished())
            {
                break;
            }
            assert!(
                Instant::now() < until,
                "owned local peer fixture did not shut down"
            );
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        assert!(
            matches!(shutdown.await.unwrap(), Some(ServiceMessage::ProcessList { processes }) if processes.is_empty())
        );
    }
}

struct ProcessAppThread {
    stop: Option<std::sync::mpsc::Sender<()>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

#[cfg(test)]
impl ProcessAppThread {
    fn start(wake: mpsc::UnboundedSender<()>) -> (Self, ProcessRuntime) {
        let (processes, runtime) = ProcessRuntime::new(wake);
        let (stop, stopped) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                vmux_process::ProcessPlugin,
            ));
            app.world_mut()
                .spawn((Name::new("vmux process runtime"), runtime));
            loop {
                app.update();
                match stopped.recv_timeout(std::time::Duration::from_millis(1)) {
                    Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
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
    let process: Arc<dyn ServiceProtocolDriver> = Arc::new(ProcessService::new(processes.clone()));
    let runtime = ConnectionRuntime::new(processes, vec![process], shutdown, Instant::now());
    let listener =
        tokio::spawn(ListenerDriver::new(listener, connections, wake, shutdown_inbox, exit).run());
    let mut clients = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            Some(stream) = connection_inbox.recv() => {
                clients.spawn(Connection::new(stream, runtime.clone()).run());
            }
            _ = exit_inbox.recv() => break,
        }
    }
    clients.abort_all();
    let _ = listener.await;
}

#[tokio::test]
async fn shutdown_message_breaks_run_server() {
    let dir = std::env::temp_dir().join(format!("vmux-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("test.sock");
    let _ = std::fs::remove_file(&sock);
    let listener = tokio::net::UnixListener::bind(&sock).unwrap();

    let (wake_tx, _wake_rx) = mpsc::unbounded_channel();
    let server = tokio::spawn(run_test_server(listener, wake_tx));

    let stream = tokio::net::UnixStream::connect(&sock).await.unwrap();
    let (_r, mut w) = stream.into_split();
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&ClientMessage::Shutdown).expect("serialize");
    ServiceCodec::write_raw(&mut w, &bytes)
        .await
        .expect("write shutdown");

    let res = tokio::time::timeout(std::time::Duration::from_secs(3), server).await;
    assert!(res.is_ok(), "run_server did not exit after Shutdown");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
fn process_alive(pid: u32, identity: &Option<String>) -> bool {
    if unsafe { libc::kill(pid as i32, 0) } != 0 {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        if linux_proc_state(pid) == Some('Z') {
            return false;
        }
        if linux_proc_starttime(pid) != *identity {
            return false;
        }
    }
    true
}

fn proc_identity(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        linux_proc_starttime(pid)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        None
    }
}

#[cfg(target_os = "linux")]
fn linux_proc_state(pid: u32) -> Option<char> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.trim_start().chars().next()
}

#[cfg(target_os = "linux")]
fn linux_proc_starttime(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)
        .map(str::to_string)
}

fn proc_state_label(pid: u32) -> String {
    #[cfg(target_os = "linux")]
    {
        linux_proc_state(pid)
            .map(|c| c.to_string())
            .unwrap_or_else(|| "gone".to_string())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        "n/a".to_string()
    }
}

async fn await_child_pid(pidfile: &std::path::Path) -> Option<u32> {
    for _ in 0..200 {
        if let Ok(s) = std::fs::read_to_string(pidfile)
            && let Ok(pid) = s.trim().parse::<u32>()
            && pid > 0
        {
            return Some(pid);
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    None
}

#[tokio::test]
async fn client_disconnect_reaps_created_processes() {
    let dir = std::env::temp_dir().join(format!("vmux-reap-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("reap.sock");
    let pidfile = dir.join("child.pid");
    let _ = std::fs::remove_file(&sock);
    let _ = std::fs::remove_file(&pidfile);
    let listener = tokio::net::UnixListener::bind(&sock).unwrap();

    let (wake_tx, _wake_rx) = mpsc::unbounded_channel();
    let server = tokio::spawn(run_test_server(listener, wake_tx));

    let stream = tokio::net::UnixStream::connect(&sock).await.unwrap();
    let (r, mut w) = stream.into_split();

    let create = ClientMessage::CreateProcess {
        process_id: ProcessId::new(),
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
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&create).expect("serialize");
    ServiceCodec::write_raw(&mut w, &bytes)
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

    let reaped = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while process_alive(pid, &identity) {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await;

    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
    server.abort();
    let _ = std::fs::remove_dir_all(&dir);

    if reaped.is_err() {
        let state = proc_state_label(pid);
        panic!(
            "child pid {pid} still alive after client disconnect — service did not reap it (state: {state})"
        );
    }
}

#[tokio::test]
async fn a_client_that_dies_mid_frame_still_has_its_processes_reaped() {
    let dir = std::env::temp_dir().join(format!("vmux-torn-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("torn.sock");
    let pidfile = dir.join("child.pid");
    let _ = std::fs::remove_file(&sock);
    let _ = std::fs::remove_file(&pidfile);
    let listener = tokio::net::UnixListener::bind(&sock).unwrap();

    let (wake_tx, _wake_rx) = mpsc::unbounded_channel();
    let server = tokio::spawn(run_test_server(listener, wake_tx));

    let stream = tokio::net::UnixStream::connect(&sock).await.unwrap();
    let (r, mut w) = stream.into_split();

    let create = ClientMessage::CreateProcess {
        process_id: ProcessId::new(),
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
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&create).expect("serialize");
    ServiceCodec::write_raw(&mut w, &bytes)
        .await
        .expect("write create");

    let pid = await_child_pid(&pidfile)
        .await
        .expect("child process should report its pid");
    let identity = proc_identity(pid);

    tokio::io::AsyncWriteExt::write_all(&mut w, &1024u32.to_le_bytes())
        .await
        .expect("write prefix");
    tokio::io::AsyncWriteExt::write_all(&mut w, b"only a few bytes")
        .await
        .expect("write partial body");
    drop(w);
    drop(r);

    let reaped = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while process_alive(pid, &identity) {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await;

    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
    server.abort();
    let _ = std::fs::remove_dir_all(&dir);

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
        vmux_feature::FeaturePlugin,
        vmux_feature::clock::ClockPlugin,
        ServiceDaemonPlugin,
    ));
    app.update();
}

#[tokio::test]
async fn persistent_process_survives_client_disconnect_and_dies_on_explicit_kill() {
    let dir = std::env::temp_dir().join(format!("vmux-persist-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("persist.sock");
    let pidfile = dir.join("child.pid");
    let _ = std::fs::remove_file(&sock);
    let _ = std::fs::remove_file(&pidfile);
    let listener = tokio::net::UnixListener::bind(&sock).unwrap();

    let (wake_tx, _wake_rx) = mpsc::unbounded_channel();
    let server = tokio::spawn(run_test_server(listener, wake_tx));

    let process_id = ProcessId::new();
    {
        let stream = tokio::net::UnixStream::connect(&sock).await.unwrap();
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
        ServiceCodec::write_client(&mut w, &create)
            .await
            .expect("write create");
        let _ = ServiceCodec::read_service(&mut r).await.expect("created");
        ServiceCodec::write_client(&mut w, &ClientMessage::DetachProcess { process_id })
            .await
            .expect("write detach");
    }

    let pid = await_child_pid(&pidfile)
        .await
        .expect("child process should report its pid");
    let identity = proc_identity(pid);

    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(
        process_alive(pid, &identity),
        "persistent child pid {pid} must survive client disconnect"
    );

    let stream = tokio::net::UnixStream::connect(&sock).await.unwrap();
    let (mut r, mut w) = stream.into_split();
    ServiceCodec::write_client(&mut w, &ClientMessage::ListProcesses)
        .await
        .expect("write list");
    let list = ServiceCodec::read_service(&mut r)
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

    ServiceCodec::write_client(&mut w, &ClientMessage::KillProcess { process_id })
        .await
        .expect("write kill");
    let reaped = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while process_alive(pid, &identity) {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await;

    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
    server.abort();
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        reaped.is_ok(),
        "explicit KillProcess must terminate persistent child pid {pid}"
    );
}
