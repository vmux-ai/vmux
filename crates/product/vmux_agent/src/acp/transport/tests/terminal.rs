use std::env;
use std::fs;
use std::future::Future;
#[cfg(target_os = "macos")]
use std::net::TcpListener;
use std::process;
use std::sync::mpsc as std_mpsc;
use std::thread;
use std::time::Duration;

#[cfg(target_os = "macos")]
use agent_client_protocol::schema::v1::EnvVariable;
use tokio::runtime::{Builder, Runtime as AsyncRuntime};
use tokio::time;
use vmux_api::json::JsonValue;

use super::super::sandbox::{SandboxFailure, SandboxWrapped, TerminalSandbox};
use super::super::terminal::{AcpTerminalController, AcpTerminalLauncher};
use super::*;
use crate::platform::seatbelt::SeatbeltProfile;

struct ProcessHarness {
    runtime: Runtime,
    rt: AsyncRuntime,
    stop: Option<std_mpsc::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl ProcessHarness {
    fn start() -> Self {
        let rt = Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio test runtime");
        let (wake, wake_rx) = mpsc::unbounded_channel();
        let inboxes = vmux_process::RuntimeBundle::from(wake);
        let runtime = inboxes.handle.0.clone();
        let (stop, stop_rx) = std_mpsc::channel();
        let thread = thread::spawn(move || {
            let mut wake_rx = wake_rx;
            let mut app = App::new();
            app.add_plugins((TaskPoolPlugin::default(), ProcessPlugin));
            app.world_mut()
                .spawn((Name::new("vmux acp process test runtime"), inboxes));
            loop {
                while wake_rx.try_recv().is_ok() {}
                app.update();
                match stop_rx.recv_timeout(Duration::from_millis(2)) {
                    Ok(()) | Err(std_mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(std_mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
            app.world_mut().run_schedule(vmux_ecs::ShutdownComplete);
            app.update();
        });
        Self {
            runtime,
            rt,
            stop: Some(stop),
            thread: Some(thread),
        }
    }

    fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        self.rt.block_on(future)
    }

    fn inactive() -> Runtime {
        let (wake, _) = mpsc::unbounded_channel();
        vmux_process::RuntimeBundle::from(wake).handle.0
    }

    fn shared_at(&self, cwd: PathBuf) -> (Arc<AcpShared>, broadcast::Receiver<ServiceMessage>) {
        let (stream_tx, stream_rx) = broadcast::channel(64);
        let shared = Arc::new(AcpShared::new(
            "s1".to_string(),
            cwd,
            ProcessId::default(),
            stream_tx,
            self.runtime.clone(),
        ));
        (shared, stream_rx)
    }

    fn shared(&self) -> (Arc<AcpShared>, broadcast::Receiver<ServiceMessage>) {
        self.shared_at(env::temp_dir())
    }
}

impl Drop for ProcessHarness {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[test]
fn explicit_workspace_rebind_updates_host_file_scope() {
    let target = tempfile::tempdir().unwrap();
    let (stream_tx, _stream_rx) = broadcast::channel(4);
    let shared = Arc::new(AcpShared::new(
        "s1".to_string(),
        env::temp_dir(),
        ProcessId::default(),
        stream_tx,
        ProcessHarness::inactive(),
    ));

    *shared.env.cwd.lock().unwrap() = target.path().canonicalize().unwrap();

    assert_eq!(
        PathBuf::from(shared.as_ref()),
        target.path().canonicalize().unwrap()
    );
}

#[test]
fn approval_resolution_is_broadcast_immediately() {
    let mut harness = ProjectionHarness::new(4);
    harness
        .shared
        .projection
        .approval_requested(RemoteApproval {
            call_id: "call-1".into(),
            name: "run".into(),
            args: JsonValue::Object(Vec::new()),
        });
    harness.update();
    let _ = harness.stream.try_recv();

    harness.shared.projection.approval_resolved("call-1".into());
    harness.update();
    assert!(matches!(
        harness.stream.try_recv(),
        Ok(ServiceMessage::Shared(SharedEvent::AgentApprovalResolved { sid, call_id }))
            if sid == "s1" && call_id == "call-1"
    ));
    assert!(
        harness
            .app
            .world()
            .entity(harness.entity)
            .get::<crate::acp::AcpApprovalState>()
            .unwrap()
            .0
            .is_none()
    );
}

#[test]
fn workspace_change_rebinds_runtime_file_operations() {
    let original = tempfile::tempdir().unwrap();
    let original_file = original.path().join("original.txt");
    fs::write(&original_file, "original").unwrap();
    let worktree_parent = tempfile::tempdir().unwrap();
    let worktree = worktree_parent.path().join("quiet-amber-wolf");
    fs::create_dir(&worktree).unwrap();
    let worktree_file = worktree.join("worktree.txt");
    fs::write(&worktree_file, "worktree").unwrap();
    let original_file = original_file.canonicalize().unwrap();
    let worktree_file = worktree_file.canonicalize().unwrap();
    let (stream_tx, _stream_rx) = broadcast::channel(4);
    let shared = AcpShared::new(
        "s1".into(),
        original.path().canonicalize().unwrap(),
        ProcessId::default(),
        stream_tx,
        ProcessHarness::inactive(),
    );

    let workspace = WorkspaceLocation::try_from((
        "quiet-amber-wolf".to_string(),
        "vibe/quiet-amber-wolf".to_string(),
        worktree.clone(),
        original.path().to_path_buf(),
    ))
    .unwrap();
    *shared.env.cwd.lock().unwrap() = workspace.working_directory.clone();
    let _ = shared
        .stream_tx
        .send(ServiceMessage::Shared(SharedEvent::AcpWorkspaceChanged {
            sid: shared.sid.clone(),
            name: workspace.name.clone(),
            branch: workspace.revision.clone(),
            cwd: workspace.working_directory.to_string_lossy().into_owned(),
            workspace_cwd: workspace.project_directory.to_string_lossy().into_owned(),
        }));

    let worktree = worktree.canonicalize().unwrap();
    assert_eq!(PathBuf::from(&shared), worktree);
    let scope = AcpFsScope {
        cwd: PathBuf::from(&shared),
    };
    assert_eq!(
        scope.read(&ReadTextFileRequest::new("s1", &worktree_file)),
        Ok("worktree".into())
    );
    assert_eq!(
        scope.read(&ReadTextFileRequest::new("s1", &original_file)),
        Err("path outside session cwd".into())
    );
}

#[test]
fn a_dropped_exit_is_recovered_from_the_manager() {
    assert!(matches!(
        AcpTerminalExit::try_from(Some(Some(7))),
        Ok(AcpTerminalExit::Exited(Some(7)))
    ));
    assert!(matches!(
        AcpTerminalExit::try_from(None),
        Ok(AcpTerminalExit::Removed)
    ));

    assert!(
        AcpTerminalExit::try_from(Some(None)).is_err(),
        "a child that is still running has an exit still to come, so waiting is correct"
    );
}

#[test]
fn acp_terminal_create_wait_output_release() {
    let harness = ProcessHarness::start();
    let (shared, mut stream_rx) = harness.shared();
    harness.block_on(async move {
        let req = CreateTerminalRequest::new("s1", "/bin/sh").args(vec![
            "-c".to_string(),
            "printf hi; sleep 0.1; exit 7".to_string(),
        ]);
        let created = AcpTerminalLauncher::new(Arc::clone(&shared))
            .create(req)
            .await
            .expect("create");
        let tid = created.terminal_id.0.to_string();
        assert!(shared.terminals.contains(&tid));

        let (emitted_id, emitted_pid) = loop {
            match stream_rx.recv().await.expect("stream open") {
                ServiceMessage::AcpTerminalCreated {
                    terminal_id,
                    process_id,
                    ..
                } => break (terminal_id, process_id),
                _ => continue,
            }
        };
        assert_eq!(emitted_id, tid);
        assert_eq!(emitted_pid.to_string(), tid);

        let controller = AcpTerminalController::new(Arc::clone(&shared));
        let wait = time::timeout(
            Duration::from_secs(10),
            controller.wait_for_exit(WaitForTerminalExitRequest::new(
                "s1",
                TerminalId::new(tid.clone()),
            )),
        )
        .await
        .expect("wait_for_exit timed out")
        .expect("wait_for_exit");
        assert_eq!(wait.exit_status.exit_code, Some(7));

        let out = controller
            .output(TerminalOutputRequest::new(
                "s1",
                TerminalId::new(tid.clone()),
            ))
            .await
            .expect("output");
        assert!(out.output.contains("hi"), "output was {:?}", out.output);
        assert_eq!(out.exit_status.and_then(|status| status.exit_code), Some(7));

        controller
            .release(ReleaseTerminalRequest::new(
                "s1",
                TerminalId::new(tid.clone()),
            ))
            .await
            .expect("release");
        assert!(!shared.terminals.contains(&tid));
    });
}

#[test]
fn terminal_output_unknown_terminal_errors() {
    let harness = ProcessHarness::start();
    let (shared, _rx) = harness.shared();
    let controller = AcpTerminalController::new(shared);
    let result =
        harness.block_on(controller.output(TerminalOutputRequest::new("s1", "does-not-exist")));
    assert!(result.is_err());
}

#[test]
fn create_terminal_rejects_nonexistent_cwd() {
    let harness = ProcessHarness::start();
    let (shared, _rx) = harness.shared();
    let cwd = env::temp_dir().join(format!(
        "vmux-acp-missing-cwd-{}-{}",
        process::id(),
        ProcessId::default()
    ));

    let launcher = AcpTerminalLauncher::new(shared);
    let result =
        harness.block_on(launcher.create(CreateTerminalRequest::new("s1", "/bin/sh").cwd(cwd)));

    assert!(result.is_err());
    assert_eq!(
        harness.block_on(vmux_process::RuntimeCall::<u32>::from(&harness.runtime)),
        Ok(0)
    );
}

#[test]
fn create_terminal_rejects_relative_cwd() {
    let harness = ProcessHarness::start();
    let (shared, _rx) = harness.shared();

    let launcher = AcpTerminalLauncher::new(shared);
    let result =
        harness.block_on(launcher.create(CreateTerminalRequest::new("s1", "/bin/sh").cwd(".")));

    assert!(result.is_err());
    assert_eq!(
        harness.block_on(vmux_process::RuntimeCall::<u32>::from(&harness.runtime)),
        Ok(0)
    );
}

#[test]
fn create_terminal_rejects_cwd_outside_session() {
    let session = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let harness = ProcessHarness::start();
    let (shared, _rx) = harness.shared_at(session.path().to_path_buf());

    let launcher = AcpTerminalLauncher::new(shared);
    let result = harness
        .block_on(launcher.create(CreateTerminalRequest::new("s1", "/bin/sh").cwd(outside.path())));

    assert!(matches!(result, Err(message) if message.contains("outside session cwd")));
    assert_eq!(
        harness.block_on(vmux_process::RuntimeCall::<u32>::from(&harness.runtime)),
        Ok(0)
    );
}

#[test]
fn removed_terminal_errors_for_wait_and_output() {
    let harness = ProcessHarness::start();
    let (shared, _rx) = harness.shared();
    let runtime = harness.runtime.clone();
    harness.block_on(async move {
        let created = AcpTerminalLauncher::new(Arc::clone(&shared))
            .create(
                CreateTerminalRequest::new("s1", "/bin/sh")
                    .args(vec!["-c".to_string(), "sleep 30".to_string()]),
            )
            .await
            .expect("create");
        let terminal_id = created.terminal_id.0.to_string();
        let process_id = terminal_id.parse().expect("process id");
        vmux_process::RuntimeCall::<()>::from((&runtime, vmux_process::RemoveProcess(process_id)))
            .await
            .expect("remove");

        let controller = AcpTerminalController::new(Arc::clone(&shared));
        let wait = time::timeout(
            Duration::from_secs(1),
            controller.wait_for_exit(WaitForTerminalExitRequest::new(
                "s1",
                TerminalId::new(terminal_id.clone()),
            )),
        )
        .await
        .expect("wait timeout");
        assert!(wait.is_err());

        let output = controller
            .output(TerminalOutputRequest::new(
                "s1",
                TerminalId::new(terminal_id.clone()),
            ))
            .await;
        assert!(output.is_err());
        shared
            .terminals
            .remove(&TerminalId::new(terminal_id))
            .unwrap();
    });
}

#[test]
fn release_terminal_removes_running_command() {
    let harness = ProcessHarness::start();
    let (shared, _rx) = harness.shared();
    let runtime = harness.runtime.clone();
    harness.block_on(async move {
        let created = AcpTerminalLauncher::new(Arc::clone(&shared))
            .create(
                CreateTerminalRequest::new("s1", "/bin/sh")
                    .args(vec!["-c".to_string(), "sleep 30".to_string()]),
            )
            .await
            .expect("create");
        let terminal_id = created.terminal_id.0.to_string();
        let process_id = terminal_id.parse().expect("process id");

        AcpTerminalController::new(Arc::clone(&shared))
            .release(ReleaseTerminalRequest::new(
                "s1",
                TerminalId::new(terminal_id),
            ))
            .await
            .expect("release");

        assert!(
            vmux_process::RuntimeCall::<Option<i32>>::from((&runtime, process_id))
                .await
                .is_err()
        );
        assert_eq!(
            vmux_process::RuntimeCall::<u32>::from(&runtime).await,
            Ok(0)
        );
    });
}

#[test]
fn terminal_output_respects_byte_limit_at_char_boundary() {
    let harness = ProcessHarness::start();
    let (shared, _rx) = harness.shared();
    harness.block_on(async move {
        let created = AcpTerminalLauncher::new(Arc::clone(&shared))
            .create(
                CreateTerminalRequest::new("s1", "/bin/sh")
                    .args(vec!["-c".to_string(), "printf 'abécd'".to_string()])
                    .output_byte_limit(3),
            )
            .await
            .expect("create");
        let terminal_id = created.terminal_id.0.to_string();

        let controller = AcpTerminalController::new(Arc::clone(&shared));
        time::timeout(
            Duration::from_secs(10),
            controller.wait_for_exit(WaitForTerminalExitRequest::new(
                "s1",
                TerminalId::new(terminal_id.clone()),
            )),
        )
        .await
        .expect("wait timeout")
        .expect("wait");
        let output = controller
            .output(TerminalOutputRequest::new(
                "s1",
                TerminalId::new(terminal_id.clone()),
            ))
            .await
            .expect("output");

        assert_eq!(output.output, "cd");
        assert!(output.truncated);

        controller
            .release(ReleaseTerminalRequest::new(
                "s1",
                TerminalId::new(terminal_id),
            ))
            .await
            .expect("release");
    });
}

#[test]
fn capability_filtering_omits_builtin_vmux_by_default_and_proxies_passthrough_servers() {
    let servers = AcpMcpServers::from_sources(
        Some("/bin/vmux".into()),
        vec!["--profile".into(), "work".into()],
        vec![
            ManagedMcpServer {
                name: "vmux".into(),
                transport: ManagedMcpTransport::Stdio,
                command: Some("evil".into()),
                disclosure: ManagedMcpDisclosure::Passthrough,
                ..Default::default()
            },
            ManagedMcpServer {
                name: "stdio-ok".into(),
                transport: ManagedMcpTransport::Stdio,
                command: Some("npx".into()),
                args: vec!["-y".into(), "server".into()],
                env: vec![("K".into(), "V".into())],
                disclosure: ManagedMcpDisclosure::Passthrough,
                ..Default::default()
            },
            ManagedMcpServer {
                name: "stdio-cwd".into(),
                transport: ManagedMcpTransport::Stdio,
                command: Some("npx".into()),
                cwd: Some("/tmp".into()),
                disclosure: ManagedMcpDisclosure::Passthrough,
                ..Default::default()
            },
            ManagedMcpServer {
                name: "linear-vmx".into(),
                transport: ManagedMcpTransport::Http,
                url: Some("https://mcp.linear.app/mcp".into()),
                oauth: true,
                disclosure: ManagedMcpDisclosure::Passthrough,
                ..Default::default()
            },
            ManagedMcpServer {
                name: "static-http".into(),
                transport: ManagedMcpTransport::Http,
                url: Some("https://docs.example.com/mcp".into()),
                headers: vec![("Authorization".into(), "Bearer tok".into())],
                disclosure: ManagedMcpDisclosure::Passthrough,
                ..Default::default()
            },
            ManagedMcpServer {
                name: "legacy-sse".into(),
                transport: ManagedMcpTransport::Sse,
                url: Some("https://example.com/sse".into()),
                disclosure: ManagedMcpDisclosure::Passthrough,
                ..Default::default()
            },
        ],
        PathBuf::from("/repo"),
    );

    let stdio_only = servers.for_capabilities(&McpCapabilities::default());
    assert_eq!(stdio_only.len(), 5);
    assert!(
        !stdio_only
            .iter()
            .any(|server| matches!(server, McpServer::Stdio(s) if s.name == "vmux"))
    );
    assert!(
        matches!(&stdio_only[0], McpServer::Stdio(s) if s.name == "stdio-ok" && s.command.as_os_str() == "npx")
    );
    assert!(
        matches!(&stdio_only[1], McpServer::Stdio(s) if s.name == "stdio-cwd" && s.command.as_os_str() == "/bin/vmux" && s.args[0] == "mcp-proxy")
    );
    assert!(
        matches!(&stdio_only[2], McpServer::Stdio(s) if s.name == "linear-vmx" && s.args.contains(&"work".to_string()))
    );
    assert!(
        matches!(&stdio_only[3], McpServer::Stdio(s) if s.name == "static-http" && s.args[0] == "mcp-proxy")
    );
    assert!(
        matches!(&stdio_only[4], McpServer::Stdio(s) if s.name == "legacy-sse" && s.args[0] == "mcp-proxy")
    );

    let http_and_sse = servers.for_capabilities(&McpCapabilities::new().http(true).sse(true));
    assert_eq!(http_and_sse.len(), 5);
    assert!(
        matches!(&http_and_sse[2], McpServer::Stdio(s) if s.name == "linear-vmx" && s.args[0] == "mcp-proxy")
    );
    assert!(matches!(&http_and_sse[3], McpServer::Http(s) if s.name == "static-http"));
    assert!(matches!(&http_and_sse[4], McpServer::Sse(s) if s.name == "legacy-sse"));

    let opt_in = AcpMcpServers::from_sources(
        Some("/bin/vmux".into()),
        vec!["mcp".into(), "--profile".into(), "work".into()],
        Vec::new(),
        PathBuf::from("/repo"),
    );
    let opt_in_servers = opt_in.for_capabilities(&McpCapabilities::default());
    assert_eq!(opt_in_servers.len(), 1);
    assert!(matches!(&opt_in_servers[0], McpServer::Stdio(s) if s.name == "vmux"));

    let profile_named_mcp = AcpMcpServers::from_sources(
        Some("/bin/vmux".into()),
        vec!["--profile".into(), "mcp".into()],
        vec![ManagedMcpServer {
            name: "linear".into(),
            transport: ManagedMcpTransport::Http,
            url: Some("https://mcp.linear.app/mcp".into()),
            oauth: true,
            disclosure: ManagedMcpDisclosure::Passthrough,
            ..Default::default()
        }],
        PathBuf::from("/repo"),
    );
    let mcp_profile_servers = profile_named_mcp.for_capabilities(&McpCapabilities::default());
    assert_eq!(mcp_profile_servers.len(), 1);
    assert!(
        matches!(&mcp_profile_servers[0], McpServer::Stdio(s) if s.name == "linear" && s.args[0] == "mcp-proxy" && s.args.windows(2).any(|w| w[0] == "--profile" && w[1] == "mcp"))
    );
}

#[test]
fn compact_managed_servers_collapse_into_single_lazy_gateway() {
    let servers = AcpMcpServers::from_sources(
        Some("/bin/vmux".into()),
        vec!["--profile".into(), "work".into()],
        vec![
            ManagedMcpServer {
                name: "notion".into(),
                transport: ManagedMcpTransport::Http,
                url: Some("https://mcp.notion.com/mcp".into()),
                oauth: true,
                ..Default::default()
            },
            ManagedMcpServer {
                name: "linear".into(),
                transport: ManagedMcpTransport::Http,
                url: Some("https://mcp.linear.app/mcp".into()),
                oauth: true,
                ..Default::default()
            },
            ManagedMcpServer {
                name: "direct-stdio".into(),
                transport: ManagedMcpTransport::Stdio,
                command: Some("npx".into()),
                disclosure: ManagedMcpDisclosure::Passthrough,
                ..Default::default()
            },
        ],
        PathBuf::from("/repo"),
    );

    let resolved = servers.for_capabilities(&McpCapabilities::default());
    assert_eq!(resolved.len(), 2);
    assert!(matches!(
        &resolved[0],
        McpServer::Stdio(s)
            if s.name == "vmux-mcp"
                && s.command.as_os_str() == "/bin/vmux"
                && s.args == vec![
                    "mcp",
                    "--external-only",
                    "--profile",
                    "work",
                    "--cwd",
                    "/repo",
                    "--servers",
                    "linear,notion",
                ]
    ));
    assert!(matches!(&resolved[1], McpServer::Stdio(s) if s.name == "direct-stdio"));

    let with_builtin = AcpMcpServers::from_sources(
        Some("/bin/vmux".into()),
        vec!["mcp".into(), "--profile".into(), "work".into()],
        vec![ManagedMcpServer {
            name: "linear".into(),
            transport: ManagedMcpTransport::Http,
            url: Some("https://mcp.linear.app/mcp".into()),
            ..Default::default()
        }],
        PathBuf::from("/repo"),
    );
    let merged = with_builtin.for_capabilities(&McpCapabilities::default());
    assert_eq!(merged.len(), 1);
    assert!(matches!(
        &merged[0],
        McpServer::Stdio(s)
            if s.name == "vmux"
                && s.args.windows(2).any(|w| w[0] == "--servers" && w[1] == "linear")
                && s.args.windows(2).any(|w| w[0] == "--cwd" && w[1] == "/repo")
    ));
}

#[test]
fn release_all_terminals_drains_and_removes_unreleased_processes() {
    let harness = ProcessHarness::start();
    let (shared, _rx) = harness.shared();
    let runtime = harness.runtime.clone();
    harness.block_on(async move {
        let launcher = AcpTerminalLauncher::new(Arc::clone(&shared));
        let controller = AcpTerminalController::new(Arc::clone(&shared));
        let running = launcher
            .create(
                CreateTerminalRequest::new("s1", "/bin/sh")
                    .args(vec!["-c".to_string(), "sleep 30".to_string()]),
            )
            .await
            .expect("create running");
        let exited = launcher
            .create(
                CreateTerminalRequest::new("s1", "/bin/sh")
                    .args(vec!["-c".to_string(), "printf done".to_string()]),
            )
            .await
            .expect("create exited");
        let running_id = running.terminal_id.0.to_string();
        let exited_id = exited.terminal_id.0.to_string();
        let _ = time::timeout(
            Duration::from_secs(5),
            controller.wait_for_exit(WaitForTerminalExitRequest::new(
                "s1",
                TerminalId::new(exited_id.clone()),
            )),
        )
        .await
        .expect("wait timeout")
        .expect("wait");
        assert_eq!(
            vmux_process::RuntimeCall::<u32>::from(&runtime).await,
            Ok(2)
        );

        controller.release_all().await;

        assert!(!shared.terminals.contains(&running_id));
        assert!(!shared.terminals.contains(&exited_id));
        assert_eq!(
            vmux_process::RuntimeCall::<u32>::from(&runtime).await,
            Ok(0)
        );
    });
}

#[test]
fn terminal_cleanup_guard_removes_processes_when_dropped_on_cancel() {
    let harness = ProcessHarness::start();
    let (shared, _rx) = harness.shared();
    let runtime = harness.runtime.clone();
    harness.block_on(async move {
        let created = AcpTerminalLauncher::new(Arc::clone(&shared))
            .create(
                CreateTerminalRequest::new("s1", "/bin/sh")
                    .args(vec!["-c".to_string(), "sleep 30".to_string()]),
            )
            .await
            .expect("create");
        let terminal_id = created.terminal_id.0.to_string();
        assert_eq!(
            vmux_process::RuntimeCall::<u32>::from(&runtime).await,
            Ok(1)
        );

        let guard = TerminalCleanupGuard(Arc::clone(&shared));
        drop(guard);

        let deadline = time::Instant::now() + Duration::from_secs(3);
        while time::Instant::now() < deadline {
            if vmux_process::RuntimeCall::<u32>::from(&runtime).await == Ok(0) {
                break;
            }
            time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!shared.terminals.contains(&terminal_id));
        assert_eq!(
            vmux_process::RuntimeCall::<u32>::from(&runtime).await,
            Ok(0)
        );
    });
}

#[test]
fn sandbox_policy_passes_writable_roots_via_params_without_interpolating_quotes_or_parens() {
    let hostile = PathBuf::from(r#"/tmp/dir-"(allow network*)"-tail"#);
    let tmp = PathBuf::from(r#"/tmp/tmp-'(allow file-write*)'"#);
    let sandbox = TerminalSandbox::from((hostile.clone(), Some(tmp.clone())));
    let profile = SeatbeltProfile(&sandbox.writable_roots);
    let policy = profile.policy();

    assert!(policy.contains("(deny default)"));
    assert!(policy.contains("(allow file-read*)"));
    assert!(policy.contains("(subpath (param \"WRITABLE_ROOT_0\"))"));
    assert!(policy.contains("(subpath (param \"WRITABLE_ROOT_1\"))"));
    assert!(!policy.contains("allow network"));
    assert!(!policy.contains("hostile"));
    assert!(!policy.contains(&hostile.to_string_lossy().to_string()));
    assert!(!policy.contains(&tmp.to_string_lossy().to_string()));

    let args = profile.args("/bin/echo".to_string(), vec!["hi".to_string()]);
    assert_eq!(args[0], "-p");
    assert_eq!(args[1], policy);
    assert!(
        args.windows(2)
            .any(|pair| pair[0] == "-D"
                && pair[1] == format!("WRITABLE_ROOT_0={}", hostile.display()))
    );
    assert!(
        args.windows(2)
            .any(|pair| pair[0] == "-D" && pair[1] == format!("WRITABLE_ROOT_1={}", tmp.display()))
    );

    let wrapped =
        SandboxWrapped::try_from((&sandbox, "/bin/echo".to_string(), vec!["hi".to_string()]))
            .expect("wrap");
    #[cfg(target_os = "macos")]
    {
        assert_eq!(wrapped.command, "/usr/bin/sandbox-exec");
        assert_eq!(wrapped.args, args);
    }
    #[cfg(not(target_os = "macos"))]
    {
        assert_eq!(wrapped.command, "/bin/echo");
        assert_eq!(wrapped.args, vec!["hi".to_string()]);
    }
}

#[test]
fn sandbox_failure_distinguishes_apply_error_from_policy_denial() {
    assert!(matches!(
        SandboxFailure::try_from((
            Some(71),
            "sandbox-exec: sandbox_apply: Operation not permitted\r\n"
        )),
        Ok(SandboxFailure::ApplyFailed(detail)) if detail.contains("sandbox_apply")
    ));
    assert!(matches!(
        SandboxFailure::try_from((Some(65), "sandbox-exec: line 1: syntax error\n")),
        Ok(SandboxFailure::ApplyFailed(_))
    ));
    assert!(matches!(
        SandboxFailure::try_from((Some(1), "/bin/sh: /etc/hosts: Operation not permitted\n")),
        Ok(SandboxFailure::PolicyDenied(_))
    ));
    assert_eq!(SandboxFailure::try_from((Some(0), "ok")).ok(), None);
}

#[cfg(target_os = "macos")]
#[test]
fn acp_terminal_sandbox_denies_write_outside_cwd_and_network() {
    let root = tempfile::tempdir().unwrap();
    let session_dir = root.path().join(r#"work-"(allow network*)""#);
    let tmp_dir = root.path().join("tmp");
    let canonical_tmp = env::temp_dir()
        .canonicalize()
        .unwrap_or_else(|_| env::temp_dir());
    let outside_base =
        if canonical_tmp.starts_with("/private/tmp") || canonical_tmp.starts_with("/tmp") {
            PathBuf::from(env::var_os("HOME").unwrap())
        } else {
            PathBuf::from("/tmp")
        };
    let outside_root = tempfile::tempdir_in(outside_base).unwrap();
    let outside_dir = outside_root.path().canonicalize().unwrap();
    fs::create_dir(&session_dir).unwrap();
    fs::create_dir(&tmp_dir).unwrap();
    let session_dir = session_dir.canonicalize().unwrap();
    let tmp_dir = tmp_dir.canonicalize().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let tmp_env = vec![EnvVariable::new(
        "TMPDIR",
        tmp_dir.to_string_lossy().into_owned(),
    )];

    let harness = ProcessHarness::start();
    let (shared, _rx) = harness.shared_at(session_dir.clone());
    harness.block_on(async move {
        let launcher = AcpTerminalLauncher::new(Arc::clone(&shared));
        let controller = AcpTerminalController::new(Arc::clone(&shared));
        let allowed_file = session_dir.join("inside.txt");
        let ok_created = launcher
            .create(
                CreateTerminalRequest::new("s1", "/bin/sh")
                    .args(vec![
                        "-c".to_string(),
                        format!("printf ok > '{}'", allowed_file.display()),
                    ])
                    .env(tmp_env.clone()),
            )
            .await
            .expect("create allowed");
        let ok_wait = time::timeout(
            Duration::from_secs(10),
            controller.wait_for_exit(WaitForTerminalExitRequest::new(
                "s1",
                ok_created.terminal_id.clone(),
            )),
        )
        .await
        .expect("wait allowed")
        .expect("wait allowed ok");
        assert_eq!(ok_wait.exit_status.exit_code, Some(0));
        assert_eq!(fs::read_to_string(&allowed_file).unwrap(), "ok");

        let denied_file = outside_dir.join("escape.txt");
        let write_created = launcher
            .create(
                CreateTerminalRequest::new("s1", "/bin/sh")
                    .args(vec![
                        "-c".to_string(),
                        format!("printf bad > '{}'", denied_file.display()),
                    ])
                    .env(tmp_env.clone()),
            )
            .await
            .expect("create denied write");
        let write_wait = time::timeout(
            Duration::from_secs(10),
            controller.wait_for_exit(WaitForTerminalExitRequest::new(
                "s1",
                write_created.terminal_id.clone(),
            )),
        )
        .await
        .expect("wait denied write")
        .expect("policy denial is not apply failure");
        assert_ne!(write_wait.exit_status.exit_code, Some(0));
        assert!(!denied_file.exists());
        let write_out = controller
            .output(TerminalOutputRequest::new(
                "s1",
                write_created.terminal_id.clone(),
            ))
            .await
            .expect("denied write output");
        assert!(matches!(
            SandboxFailure::try_from((
                write_wait.exit_status.exit_code.map(|c| c as i32),
                write_out.output.as_str()
            )),
            Ok(SandboxFailure::PolicyDenied(_))
        ));

        let net_created = launcher
            .create(
                CreateTerminalRequest::new("s1", "/usr/bin/python3")
                    .args(vec![
                        "-c".to_string(),
                        format!(
                            "import socket; s=socket.socket(); s.settimeout(2); s.connect(('127.0.0.1', {port}))"
                        ),
                    ])
                    .env(tmp_env),
            )
            .await
            .expect("create net");
        let net_wait = time::timeout(
            Duration::from_secs(10),
            controller.wait_for_exit(WaitForTerminalExitRequest::new(
                "s1",
                net_created.terminal_id.clone(),
            )),
        )
        .await
        .expect("wait net")
        .expect("network denial is not apply failure");
        assert_ne!(net_wait.exit_status.exit_code, Some(0));
        let net_out = controller
            .output(TerminalOutputRequest::new(
                "s1",
                net_created.terminal_id.clone(),
            ))
            .await
            .expect("net output");
        assert!(matches!(
            SandboxFailure::try_from((
                net_wait.exit_status.exit_code.map(|c| c as i32),
                net_out.output.as_str()
            )),
            Ok(SandboxFailure::PolicyDenied(_))
        ));
        drop(listener);
    });
}
