use std::env;
use std::fs;
use std::process;
use std::sync::atomic::Ordering;
use std::thread;
use vmux_api::protocol::AgentCommandExit;

use bevy_ecs::schedule::{LogLevel, ScheduleBuildSettings};

use super::*;
use crate::pty::PtyBytesWritten;

#[test]
fn process_plugin_update_schedule_has_no_ambiguities() {
    let mut fixture = ProcessFixture::new();
    fixture.app.edit_schedule(Update, |schedule| {
        schedule.set_build_settings(ScheduleBuildSettings {
            ambiguity_detection: LogLevel::Error,
            ..Default::default()
        });
    });
    fixture.app.update();
}

#[test]
fn missing_process_query_is_answered_by_ecs() {
    let mut fixture = ProcessFixture::new();
    let process_id = ProcessId::default();
    let runtime = fixture.runtime.clone();
    let result =
        fixture.run(async move { RuntimeCall::from((&runtime, OutputText(process_id))).await });
    assert_eq!(result, Err(ProcessRuntimeError::NotFound(process_id)));
}

#[test]
fn terminal_directory_changes_use_the_shell_and_preserve_unsubmitted_input() {
    let mut dir = DirectoryFixture::start();
    let root = dir.root.clone();
    let target = dir.target.clone();
    dir.ready(&root);

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let runtime = dir.fixture.runtime.clone();
        let id = dir.id;
        let cwd = root.to_string_lossy().into_owned();
        let next = target.to_string_lossy().into_owned();
        match dir
            .fixture
            .run(async move { RuntimeCall::from((&runtime, id, cwd, next)).await })
        {
            Ok(()) => break,
            Err(error) => {
                assert_eq!(error, ProcessRuntimeError::NotAtEmptyShellPrompt);
                assert!(
                    Instant::now() < deadline,
                    "shell directory change was never admitted"
                );
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
    dir.ready(&target);

    let runtime = dir.fixture.runtime.clone();
    let id = dir.id;
    dir.fixture
        .run(async move { RuntimeCall::from((&runtime, id, b"draft stays here".to_vec())).await })
        .unwrap();
    let runtime = dir.fixture.runtime.clone();
    let cwd = target.to_string_lossy().into_owned();
    let next = root.to_string_lossy().into_owned();
    assert!(
        dir.fixture
            .run(async move { RuntimeCall::from((&runtime, id, cwd, next)).await })
            .is_err()
    );
    let entity = dir.fixture.entity(id).unwrap();
    assert_eq!(
        dir.fixture
            .app
            .world()
            .get::<ProcessDirectory>(entity)
            .unwrap()
            .0,
        target.to_string_lossy()
    );
    let text = dir.fixture.wait_for_snapshot_text(id, "draft stays here");
    assert!(text.contains("draft stays here"));
}

#[test]
fn heavy_output_waits_for_frame_interval_but_sparse_and_final_output_do_not() {
    let start = Instant::now();
    let mut heavy = ViewportPace::from((ViewportPace::default(), start, 50, 50));

    assert!(
        ViewportPace::try_from((
            &mut heavy,
            start + ViewportPace::HEAVY_OUTPUT_FRAME_INTERVAL - Duration::from_millis(1),
            false,
            false,
        ))
        .is_err()
    );
    assert!(
        ViewportPace::try_from((
            &mut heavy,
            start + ViewportPace::HEAVY_OUTPUT_FRAME_INTERVAL,
            false,
            false,
        ))
        .is_ok()
    );
    assert!(ViewportPace::try_from((&mut heavy, start, true, false)).is_ok());

    let mut sparse = ViewportPace::from((ViewportPace::default(), start, 1, 50));
    assert!(ViewportPace::try_from((&mut sparse, start, false, false)).is_ok());
}

#[test]
fn a_keystroke_against_a_screen_that_just_repainted_does_not_wait() {
    let start = Instant::now();
    let mut pace = ViewportPace::from((ViewportPace::default(), start, 50, 50));
    let now = start + Duration::from_millis(10);

    assert!(ViewportPace::try_from((&mut pace, now, false, false)).is_err());
    assert!(ViewportPace::try_from((&mut pace, now, false, true)).is_ok());
}

#[test]
fn holding_a_key_is_paced_by_the_frame_interval() {
    let start = Instant::now();
    let repeat = Duration::from_millis(33);
    let mut pace = ViewportPace::default();

    let mut sent = 0;
    for beat in 0..30 {
        let now = start + repeat * beat;
        if ViewportPace::try_from((&mut pace, now, false, true)).is_ok() {
            sent += 1;
            pace = ViewportPace::from((pace, now, 50, 50));
        }
    }

    assert!(
        sent <= 10,
        "a second of 30Hz key repeat sent {sent} viewports; the frame interval caps it near 10"
    );
}

#[test]
fn input_priority_waits_for_fresh_pty_output() {
    let writer = PtyInputWriter::from(Box::new(io::sink()) as Box<dyn Write + Send>);
    writer.mark_input_pending();

    let got_data = false;
    assert!(!(got_data && writer.input_pending.swap(false, Ordering::AcqRel)));
    assert!(writer.is_input_pending());
    let got_data = true;
    assert!(got_data && writer.input_pending.swap(false, Ordering::AcqRel));
    assert!(!writer.is_input_pending());
}

#[test]
fn write_input_to_writer_does_not_need_process_lock() {
    let captured = Arc::new(Mutex::new(Vec::new()));
    let mut writer = PtyInputWriter::from(
        Box::new(CapturingWriter(Arc::clone(&captured))) as Box<dyn Write + Send>
    );

    let _ = PtyBytesWritten::from((&mut writer, b"abc".as_slice()));

    assert_eq!(*captured.lock().unwrap(), b"abc".to_vec());
    assert!(writer.is_input_pending());
}

#[test]
fn pty_reader_notifies_when_output_arrives() {
    let mut fixture = ProcessFixture::new();
    let id = ProcessId::default();
    fixture
        .spawn(Launch {
            id,
            command: "sh".into(),
            args: Vec::new(),
            cwd: String::new(),
            env: Vec::new(),
            cols: 80,
            rows: 24,
            keep_after_exit: false,
            history_limit: None,
        })
        .expect("process should spawn");
    while fixture.wake_rx.try_recv().is_ok() {}
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, id, b"printf vmux-wake-test\r".to_vec())).await })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if fixture.wake_rx.try_recv().is_ok() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for PTY wake notification"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn process_starts_in_requested_cwd_without_typing_cd() {
    let temp = env::temp_dir().join(format!("vmux-process-cwd-{}", process::id()));
    fs::create_dir_all(&temp).unwrap();
    let cwd = temp.to_string_lossy().into_owned();
    let home = temp.join("home-marker").to_string_lossy().into_owned();
    let mut fixture = ProcessFixture::new();
    let id = ProcessId::default();
    fixture
        .spawn(Launch {
            id,
            command: "/bin/sh".into(),
            args: Vec::new(),
            cwd: cwd.clone(),
            env: vec![("HOME".into(), home.clone())],
            cols: 120,
            rows: 24,
            keep_after_exit: false,
            history_limit: None,
        })
        .expect("process should spawn");

    fixture.drain_output(Duration::from_millis(300));
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move {
            RuntimeCall::from((
                &runtime,
                id,
                b"printf 'HOME=%s\\n' \"$HOME\"; pwd\r".to_vec(),
            ))
            .await
        })
        .unwrap();
    let text = fixture.wait_for_snapshot_text(id, &cwd);
    fixture.shutdown();
    let _ = fs::remove_dir_all(&temp);

    assert!(text.contains(&cwd));
    assert!(text.contains(&format!("HOME={home}")));
    assert!(!text.contains(&format!("cd {cwd}")));
}

#[test]
fn process_rejects_invalid_cwd_at_spawn() {
    let mut fixture = ProcessFixture::new();
    let cwd = env::temp_dir().join(format!(
        "vmux-process-missing-cwd-{}-{}",
        process::id(),
        ProcessId::default()
    ));
    let result = fixture.spawn(Launch {
        id: ProcessId::default(),
        command: "/bin/sh".into(),
        args: vec!["-c".into(), "exit 0".into()],
        cwd: cwd.to_string_lossy().into_owned(),
        env: Vec::new(),
        cols: 80,
        rows: 24,
        keep_after_exit: false,
        history_limit: None,
    });
    assert!(result.is_err());
    let runtime = fixture.runtime.clone();
    assert_eq!(
        fixture.run(async move { RuntimeCall::<u32>::from(&runtime).await }),
        Ok(0)
    );

    let file = env::temp_dir().join(format!(
        "vmux-process-file-cwd-{}-{}",
        process::id(),
        ProcessId::default()
    ));
    fs::write(&file, b"not a directory").expect("write cwd file");
    let result = fixture.spawn(Launch {
        id: ProcessId::default(),
        command: "/bin/sh".into(),
        args: vec!["-c".into(), "exit 0".into()],
        cwd: file.to_string_lossy().into_owned(),
        env: Vec::new(),
        cols: 80,
        rows: 24,
        keep_after_exit: false,
        history_limit: None,
    });
    let _ = fs::remove_file(file);
    assert!(result.is_err());
    let runtime = fixture.runtime.clone();
    assert_eq!(
        fixture.run(async move { RuntimeCall::<u32>::from(&runtime).await }),
        Ok(0)
    );
}

#[test]
fn process_with_cwd_rejects_missing_executable_at_spawn() {
    let mut fixture = ProcessFixture::new();
    let cwd = env::temp_dir().join(format!(
        "vmux-process-command-cwd-{}-{}",
        process::id(),
        ProcessId::default()
    ));
    fs::create_dir_all(&cwd).expect("create cwd");

    let result = fixture.spawn(Launch {
        id: ProcessId::default(),
        command: "/definitely/missing/vmux-command".into(),
        args: Vec::new(),
        cwd: cwd.to_string_lossy().into_owned(),
        env: Vec::new(),
        cols: 80,
        rows: 24,
        keep_after_exit: false,
        history_limit: None,
    });
    assert!(result.is_err());
    let runtime = fixture.runtime.clone();
    assert_eq!(
        fixture.run(async move { RuntimeCall::<u32>::from(&runtime).await }),
        Ok(0)
    );

    let command = cwd.join("not-executable");
    fs::write(&command, b"#!/bin/sh\nexit 0\n").expect("write command");
    let result = fixture.spawn(Launch {
        id: ProcessId::default(),
        command: command.to_string_lossy().into_owned(),
        args: Vec::new(),
        cwd: cwd.to_string_lossy().into_owned(),
        env: Vec::new(),
        cols: 80,
        rows: 24,
        keep_after_exit: false,
        history_limit: None,
    });
    let _ = fs::remove_dir_all(cwd);
    assert!(result.is_err());
    let runtime = fixture.runtime.clone();
    assert_eq!(
        fixture.run(async move { RuntimeCall::<u32>::from(&runtime).await }),
        Ok(0)
    );
}

#[test]
fn full_text_includes_scrolled_off_history() {
    let mut fixture = ProcessFixture::new();
    let id = ProcessId::default();
    fixture
        .spawn(Launch {
            id,
            command: "/bin/sh".into(),
            args: Vec::new(),
            cwd: String::new(),
            env: Vec::new(),
            cols: 80,
            rows: 24,
            keep_after_exit: false,
            history_limit: None,
        })
        .expect("process should spawn");

    fixture.drain_output(Duration::from_millis(300));
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move {
            RuntimeCall::from((
                &runtime,
                id,
                b"echo FIRSTLINE; for i in $(seq 1 60); do echo pad_$i; done; echo LASTLINE\r"
                    .to_vec(),
            ))
            .await
        })
        .unwrap();
    let _ = fixture.wait_for_snapshot_text(id, "LASTLINE");
    fixture.drain_output(Duration::from_millis(200));

    let runtime = fixture.runtime.clone();
    let visible = ProcessFixture::snapshot_text(
        fixture
            .run(async move { RuntimeCall::<Snapshot>::from((&runtime, id)).await })
            .unwrap(),
    );
    let runtime = fixture.runtime.clone();
    let full = fixture
        .run(async move { RuntimeCall::from((&runtime, TranscriptText(id))).await })
        .unwrap();

    assert!(
        full.contains("LASTLINE"),
        "full_text should include last line"
    );
    assert!(
        full.contains("FIRSTLINE"),
        "full_text should include scrolled-off first line; full=\n{full}"
    );
    assert!(
        !visible.contains("FIRSTLINE"),
        "visible snapshot should not include scrolled-off line; visible=\n{visible}"
    );
}

#[test]
fn poll_broadcasts_command_lifecycle_from_osc133() {
    let mut fixture = ProcessFixture::new();
    let id = ProcessId::default();
    let mut rx = fixture
        .spawn(Launch {
            id,
            command: "/bin/sh".into(),
            args: vec!["-c".into(), "printf '\\033]133;D;0\\007'".into()],
            cwd: String::new(),
            env: Vec::new(),
            cols: 80,
            rows: 24,
            keep_after_exit: true,
            history_limit: None,
        })
        .expect("spawn")
        .updates;

    fixture.drain_output(Duration::from_secs(2));

    let mut saw_end = false;
    while let Ok(msg) = rx.try_recv() {
        if let ProcessUpdate::CommandLifecycle(CommandLifecycle::Ended { exit_code }) = msg {
            assert_eq!(exit_code, Some(0));
            saw_end = true;
        }
    }
    assert!(
        saw_end,
        "expected a CommandLifecycle Ended broadcast from OSC 133;D;0"
    );
    let runtime = fixture.runtime.clone();
    let status = fixture
        .run(async move { RuntimeCall::<AgentCommandExit>::from((&runtime, id)).await })
        .unwrap();
    assert_eq!((status.sequence, status.exit), (1, Some(0)));
}

#[test]
fn copy_mode_up_at_alt_screen_top_uses_mouse_wheel_scroll() {
    let mut fixture = ProcessFixture::new();
    let (id, _, captured) = fixture.spawn_capturing(12, 8);

    let runtime = fixture.runtime.clone();
    fixture
        .run(async move {
            RuntimeCall::from((
                &runtime,
                FeedOutput(id),
                b"\x1b[?1049h\x1b[Hone\r\ntwo\r\nthree\x1b[H".to_vec(),
            ))
            .await
        })
        .unwrap();
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, EnterCopyMode(id))).await })
        .unwrap();
    let runtime = fixture.runtime.clone();
    fixture
        .run(
            async move { RuntimeCall::from((&runtime, id, CopyModeKey::StartLineSelection)).await },
        )
        .unwrap();
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, id, CopyModeKey::Up)).await })
        .unwrap();

    let entity = fixture.entity(id).unwrap();

    assert_eq!(
        fixture
            .app
            .world()
            .get::<ProcessCopyMode>(entity)
            .unwrap()
            .state
            .as_ref()
            .map(|state| state.cursor),
        Some((0, 1))
    );
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, id, CopyModeKey::Up)).await })
        .unwrap();

    assert_eq!(*captured.lock().unwrap(), b"\x1b[<64;7;5M".to_vec());
}

#[cfg(unix)]
#[test]
fn pty_eof_before_process_exit_schedules_retry_wake_and_reaps() {
    let mut fixture = ProcessFixture::new();
    let id = ProcessId::default();
    fixture
        .spawn(Launch {
            id,
            command: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "exec 0>&- 1>&- 2>&-; sleep 0.08; exit 7".into(),
            ],
            cwd: env::temp_dir().to_string_lossy().into_owned(),
            env: Vec::new(),
            cols: 80,
            rows: 24,
            keep_after_exit: false,
            history_limit: None,
        })
        .expect("process should spawn");
    let mut updates =
        fixture
            .run({
                let runtime = fixture.runtime.clone();
                async move {
                    RuntimeCall::<broadcast::Receiver<ProcessUpdate>>::from((&runtime, id)).await
                }
            })
            .expect("subscribe");

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut observed_exit = None;
    while Instant::now() < deadline {
        fixture.app.update();
        while let Ok(update) = updates.try_recv() {
            if let ProcessUpdate::Exited { exit_code } = update {
                observed_exit = Some(exit_code);
            }
        }
        if observed_exit.is_some() && fixture.entity(id).is_none() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    fixture.shutdown();

    assert_eq!(observed_exit, Some(Some(7)));
}

#[test]
fn subscribe_replays_current_terminal_mode_immediately() {
    let mut fixture = ProcessFixture::new();
    let id = ProcessId::default();
    fixture
        .spawn(Launch {
            id,
            command: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "printf '\\033[?1049h\\033[?1000h\\033[?1004h'; sleep 5".into(),
            ],
            cwd: env::temp_dir().to_string_lossy().into_owned(),
            env: Vec::new(),
            cols: 80,
            rows: 24,
            keep_after_exit: false,
            history_limit: None,
        })
        .expect("process should spawn");
    let mut initial =
        fixture
            .run({
                let runtime = fixture.runtime.clone();
                async move {
                    RuntimeCall::<broadcast::Receiver<ProcessUpdate>>::from((&runtime, id)).await
                }
            })
            .expect("initial subscribe");

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut active_mode = None;
    while Instant::now() < deadline {
        fixture.app.update();
        while let Ok(update) = initial.try_recv() {
            if let ProcessUpdate::Mode(mode) = update
                && mode.mouse_capture
                && mode.alt_screen
                && mode.focus_reporting
            {
                active_mode = Some(mode);
            }
        }
        if active_mode.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        active_mode.is_some(),
        "process should enter alt/mouse/focus mode"
    );

    fixture
        .run({
            let runtime = fixture.runtime.clone();
            async move { RuntimeCall::from((&runtime, EnterCopyMode(id))).await }
        })
        .expect("enter copy mode");

    let mut reattached =
        fixture
            .run({
                let runtime = fixture.runtime.clone();
                async move {
                    RuntimeCall::<broadcast::Receiver<ProcessUpdate>>::from((&runtime, id)).await
                }
            })
            .expect("reattach subscribe");

    let mut replayed = None;
    while let Ok(update) = reattached.try_recv() {
        if let ProcessUpdate::Mode(mode) = update {
            replayed = Some(mode);
        }
    }
    fixture.shutdown();

    let mode = replayed.expect("subscribe must immediately replay ProcessUpdate::Mode");
    assert!(mode.mouse_capture);
    assert!(mode.copy_mode);
    assert!(mode.alt_screen);
    assert!(mode.focus_reporting);
}
