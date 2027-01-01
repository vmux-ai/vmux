use std::iter;
use std::thread;

use super::*;
use crate::emulator::{EmulatorMetrics, EmulatorResized};
use crate::viewport::{MouseWheelBytes, Snapshot};

#[test]
fn mouse_wheel_in_mouse_mode_forwards_sgr() {
    let mut fixture = ProcessFixture::new();
    let (id, _, captured) = fixture.spawn_capturing(12, 8);
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, FeedOutput(id), b"\x1b[?1000h".to_vec())).await })
        .unwrap();
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, id, true, 6, 4, 0)).await })
        .unwrap();
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, id, false, 0, 0, 0)).await })
        .unwrap();
    assert_eq!(
        *captured.lock().unwrap(),
        b"\x1b[<64;7;5M\x1b[<65;1;1M".to_vec()
    );
}

#[test]
fn mouse_wheel_in_alt_screen_sends_arrow_keys() {
    let mut fixture = ProcessFixture::new();
    let (id, _, captured) = fixture.spawn_capturing(12, 8);
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, FeedOutput(id), b"\x1b[?1049h".to_vec())).await })
        .unwrap();
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, id, true, 0, 0, 0)).await })
        .unwrap();
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, id, false, 0, 0, 0)).await })
        .unwrap();
    assert_eq!(*captured.lock().unwrap(), b"\x1b[A\x1b[B".to_vec());
}

#[test]
fn mouse_wheel_in_alt_screen_app_cursor_sends_ss3_arrows() {
    let mut fixture = ProcessFixture::new();
    let (id, _, captured) = fixture.spawn_capturing(12, 8);
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move {
            RuntimeCall::from((&runtime, FeedOutput(id), b"\x1b[?1049h\x1b[?1h".to_vec())).await
        })
        .unwrap();
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, id, true, 0, 0, 0)).await })
        .unwrap();
    assert_eq!(*captured.lock().unwrap(), b"\x1bOA".to_vec());
}

#[test]
fn mouse_wheel_in_alt_screen_without_alternate_scroll_is_inert() {
    let mut fixture = ProcessFixture::new();
    let (id, _, captured) = fixture.spawn_capturing(12, 8);
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move {
            RuntimeCall::from((&runtime, FeedOutput(id), b"\x1b[?1049h\x1b[?1007l".to_vec())).await
        })
        .unwrap();
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, id, true, 0, 0, 0)).await })
        .unwrap();
    assert!(captured.lock().unwrap().is_empty());
}

#[test]
fn scroll_window_serves_document_row_window() {
    let mut fixture = ProcessFixture::new();
    let (id, mut patches, captured) = fixture.spawn_capturing(12, 4);
    let mut feed = Vec::new();
    for i in 0..40 {
        feed.extend_from_slice(format!("line{i}\r\n").as_bytes());
    }
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, FeedOutput(id), feed)).await })
        .unwrap();
    while patches.try_recv().is_ok() {}

    let entity = fixture.entity(id).unwrap();
    let total = EmulatorMetrics::from(
        &*fixture
            .app
            .world_mut()
            .get_mut::<ProcessEmulator>(entity)
            .unwrap()
            .0
            .get(),
    )
    .total_rows;
    assert!(
        total >= 40,
        "expected scrollback to accumulate, got {total}"
    );

    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, id, 0, false)).await })
        .unwrap();

    let offset = EmulatorMetrics::from(
        &*fixture
            .app
            .world_mut()
            .get_mut::<ProcessEmulator>(entity)
            .unwrap()
            .0
            .get(),
    )
    .display_offset;
    assert_eq!(offset, 0);
    assert!(
        captured.lock().unwrap().is_empty(),
        "native scroll must not write to the pty"
    );

    let (changed_lines, first_row, total_rows) = iter::from_fn(|| patches.try_recv().ok())
        .find_map(|msg| match msg {
            ProcessUpdate::Viewport(patch) => {
                Some((patch.changed_lines, patch.first_row, patch.total_rows))
            }
            _ => None,
        })
        .expect("scroll must broadcast a viewport patch");
    assert_eq!(first_row, 0);
    assert_eq!(total_rows, total);
    assert!(changed_lines.iter().any(|(r, _)| *r == 0));
}

#[test]
fn following_patch_contains_only_visible_rows() {
    let mut fixture = ProcessFixture::new();
    let (id, mut patches, _) = fixture.spawn_capturing(12, 4);
    let mut feed = Vec::new();
    for i in 0..40 {
        feed.extend_from_slice(format!("line{i}\r\n").as_bytes());
    }
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, FeedOutput(id), feed)).await })
        .unwrap();

    let changed_lines = iter::from_fn(|| patches.try_recv().ok())
        .find_map(|message| match message {
            ProcessUpdate::Viewport(patch) => Some(patch.changed_lines),
            _ => None,
        })
        .expect("output must broadcast a viewport patch");
    assert!(changed_lines.len() <= 4);
}

#[test]
fn terminal_mode_broadcasts_alt_screen_toggle() {
    let mut fixture = ProcessFixture::new();
    let id = ProcessId::default();
    let mut rx = fixture
        .spawn(Launch {
            id,
            command: "/bin/sh".into(),
            args: Vec::new(),
            cwd: String::new(),
            env: Vec::new(),
            cols: 12,
            rows: 8,
            keep_after_exit: false,
            history_limit: None,
        })
        .expect("process should spawn")
        .updates;

    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, FeedOutput(id), b"\x1b[?1049h".to_vec())).await })
        .unwrap();
    let mut alt_on = None;
    while let Ok(msg) = rx.try_recv() {
        if let ProcessUpdate::Mode(mode) = msg {
            alt_on = Some(mode.alt_screen);
        }
    }
    assert_eq!(alt_on, Some(true));

    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, FeedOutput(id), b"\x1b[?1049l".to_vec())).await })
        .unwrap();
    let mut alt_off = None;
    while let Ok(msg) = rx.try_recv() {
        if let ProcessUpdate::Mode(mode) = msg {
            alt_off = Some(mode.alt_screen);
        }
    }
    assert_eq!(alt_off, Some(false));
}

#[test]
fn create_process_returns_real_pid() {
    let mut fixture = ProcessFixture::new();
    let id = ProcessId::default();
    let created = fixture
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
        .expect("spawn");
    assert!(created.pid > 0, "expected real pid, got {}", created.pid);
    assert!(fixture.entity(created.id).is_some());
}

#[test]
fn proxy_broadcasts_process_title_on_term_title_event() {
    let (tx, mut rx) = broadcast::channel::<ProcessUpdate>(8);
    let writer = PtyInputWriter::from(Box::new(io::sink()) as Box<dyn Write + Send>);
    let mut emu = TerminalEmulator::new(40, 4, writer, tx);

    emu.advance_term_only(b"\x1b]2;hello-osc\x07");

    match rx.try_recv().expect("ProcessTitle should be broadcast") {
        ProcessUpdate::Title(title) => assert_eq!(title, "hello-osc"),
        other => panic!("expected ProcessTitle, got {other:?}"),
    }
}

#[test]
fn proxy_broadcasts_bell_on_term_bell_event() {
    let (tx, mut rx) = broadcast::channel::<ProcessUpdate>(8);
    let writer = PtyInputWriter::from(Box::new(io::sink()) as Box<dyn Write + Send>);
    let mut emu = TerminalEmulator::new(40, 4, writer, tx);

    emu.advance_term_only(b"\x07");

    match rx.try_recv().expect("Bell should be broadcast") {
        ProcessUpdate::Bell => {}
        other => panic!("expected Bell, got {other:?}"),
    }
}

#[test]
fn keep_after_exit_retains_process_and_exit_code() {
    let mut fixture = ProcessFixture::new();
    let id = ProcessId::default();
    let mut rx = fixture
        .spawn(Launch {
            id,
            command: "/bin/sh".into(),
            args: vec!["-c".into(), "exit 5".into()],
            cwd: String::new(),
            env: Vec::new(),
            cols: 80,
            rows: 24,
            keep_after_exit: true,
            history_limit: None,
        })
        .expect("spawn")
        .updates;

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut saw_exited = false;
    while Instant::now() < deadline {
        fixture.app.update();
        let entity = fixture.entity(id).expect("kept after exit");
        if fixture.app.world().get::<Exited>(entity).is_some() {
            saw_exited = true;
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(saw_exited, "process should have exited");

    let runtime = fixture.runtime.clone();
    assert_eq!(
        fixture.run(async move { RuntimeCall::<Option<i32>>::from((&runtime, id)).await }),
        Ok(Some(5))
    );
    fixture.app.update();
    assert!(fixture.entity(id).is_some());

    let mut exits = 0;
    while let Ok(msg) = rx.try_recv() {
        if matches!(msg, ProcessUpdate::Exited { .. }) {
            exits += 1;
        }
    }
    assert_eq!(exits, 1);

    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, RemoveProcess(id))).await })
        .unwrap();
    assert!(fixture.entity(id).is_none());
}

#[test]
fn process_exit_drains_all_queued_pty_output() {
    let mut fixture = ProcessFixture::new();
    let id = ProcessId::default();
    fixture
        .spawn(Launch {
            id,
            command: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "awk 'BEGIN { for (i = 0; i < 70000; i++) print \"abcdefgh\"; print \"TAIL-SENTINEL\" }'"
                    .into(),
            ],
            cwd: String::new(),
            env: Vec::new(),
            cols: 80,
            rows: 24,
            keep_after_exit: true,
            history_limit: None,
        })
        .expect("spawn");
    thread::sleep(Duration::from_millis(500));

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_exited = false;
    while Instant::now() < deadline {
        fixture.app.update();
        let entity = fixture.entity(id).expect("process retained");
        if fixture.app.world().get::<Exited>(entity).is_some() {
            saw_exited = true;
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(saw_exited, "process should exit");

    let runtime = fixture.runtime.clone();
    let text = fixture
        .run(async move { RuntimeCall::from((&runtime, TranscriptText(id))).await })
        .unwrap();
    assert!(
        text.contains("TAIL-SENTINEL"),
        "exit must not discard queued PTY output"
    );
}

#[test]
fn process_exit_is_reported_after_queued_pty_output_is_drained() {
    let mut fixture = ProcessFixture::new();
    let id = ProcessId::default();
    let mut rx = fixture
        .spawn(Launch {
            id,
            command: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "awk 'BEGIN { for (i = 0; i < 70000; i++) print \"abcdefgh\"; print \"TAIL-SENTINEL\" }'"
                    .into(),
            ],
            cwd: String::new(),
            env: Vec::new(),
            cols: 80,
            rows: 24,
            keep_after_exit: true,
            history_limit: None,
        })
        .expect("spawn")
        .updates;
    thread::sleep(Duration::from_millis(500));

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut reported = false;
    while Instant::now() < deadline {
        fixture.app.update();
        while let Ok(message) = rx.try_recv() {
            if matches!(message, ProcessUpdate::Exited { .. }) {
                reported = true;
            }
        }
        if reported {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(reported, "process exit should be reported");

    let runtime = fixture.runtime.clone();
    let text = fixture
        .run(async move { RuntimeCall::from((&runtime, TranscriptText(id))).await })
        .unwrap();
    assert!(
        text.contains("TAIL-SENTINEL"),
        "exit must not be reported while queued PTY output remains"
    );
}

#[test]
fn process_exit_waits_for_pty_reader_catch_up() {
    let mut fixture = ProcessFixture::with_reader_delay(Duration::from_millis(100));
    let id = ProcessId::default();
    let mut rx = fixture
        .spawn(Launch {
            id,
            command: "/bin/sh".into(),
            args: vec!["-c".into(), "printf READER-TAIL".into()],
            cwd: String::new(),
            env: Vec::new(),
            cols: 80,
            rows: 24,
            keep_after_exit: true,
            history_limit: None,
        })
        .expect("spawn")
        .updates;

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut reported = false;
    while Instant::now() < deadline {
        fixture.app.update();
        while let Ok(message) = rx.try_recv() {
            if matches!(message, ProcessUpdate::Exited { .. }) {
                reported = true;
            }
        }
        if reported {
            break;
        }
        thread::yield_now();
    }
    assert!(reported, "process exit should be reported");

    let runtime = fixture.runtime.clone();
    let text = fixture
        .run(async move { RuntimeCall::from((&runtime, TranscriptText(id))).await })
        .unwrap();
    assert!(
        text.contains("READER-TAIL"),
        "exit raced with the PTY reader"
    );
}

#[test]
fn process_exit_is_reported_before_background_descendant_closes_pty() {
    let mut fixture = ProcessFixture::new();
    let id = ProcessId::default();
    let mut rx = fixture
        .spawn(Launch {
            id,
            command: "/bin/sh".into(),
            args: vec!["-c".into(), "read dummy; exit 0".into()],
            cwd: String::new(),
            env: Vec::new(),
            cols: 80,
            rows: 24,
            keep_after_exit: true,
            history_limit: None,
        })
        .expect("spawn")
        .updates;
    let (pty_tx, pty_rx) = mpsc::unbounded_channel();
    let entity = fixture.entity(id).expect("process");
    fixture
        .app
        .world_mut()
        .get_mut::<ProcessPty>(entity)
        .unwrap()
        .0
        .get()
        .pty_rx = pty_rx;
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, id, b"\n".to_vec())).await })
        .expect("signal child exit");

    let exit_deadline = Instant::now() + Duration::from_millis(500);
    while fixture
        .app
        .world()
        .get::<ProcessExit>(entity)
        .unwrap()
        .code
        .is_none()
        && Instant::now() < exit_deadline
    {
        fixture.app.update();
        assert!(
            !matches!(rx.try_recv(), Ok(ProcessUpdate::Exited { .. })),
            "child exit must wait for a quiet PTY interval"
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert!(
        fixture
            .app
            .world()
            .get::<ProcessExit>(entity)
            .unwrap()
            .code
            .is_some(),
        "child should exit"
    );

    let deadline = Instant::now() + Duration::from_millis(500);
    let mut reported = false;
    while Instant::now() < deadline {
        fixture.app.update();
        assert!(
            fixture.app.world().get::<Exited>(entity).is_none(),
            "process must remain until PTY output is drained"
        );
        while let Ok(message) = rx.try_recv() {
            if matches!(message, ProcessUpdate::Exited { .. }) {
                reported = true;
            }
        }
        if reported {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }

    drop(pty_tx);
    assert!(reported, "child exit must not wait for PTY closure");
}

#[test]
fn zero_dimension_create_and_resize_clamp_to_minimum_one() {
    let mut fixture = ProcessFixture::new();
    for (req_cols, req_rows, exp_cols, exp_rows) in [(0, 24, 1, 24), (80, 0, 80, 1), (0, 0, 1, 1)] {
        let (id, _, _) = fixture.spawn_capturing(req_cols, req_rows);
        let runtime = fixture.runtime.clone();
        let snap = fixture
            .run(async move { RuntimeCall::<Snapshot>::from((&runtime, id)).await })
            .expect("snapshot after zero-dim create");
        assert_eq!((snap.cols, snap.rows), (exp_cols, exp_rows));
        assert_eq!(snap.lines.len(), usize::from(exp_rows));

        let runtime = fixture.runtime.clone();
        fixture
            .run(async move { RuntimeCall::from((&runtime, FeedOutput(id), b"hi".to_vec())).await })
            .unwrap();
        let runtime = fixture.runtime.clone();
        let _ = fixture
            .run(async move { RuntimeCall::from((&runtime, OutputText(id))).await })
            .expect("output after zero-dim create");
    }

    let (id, _, _) = fixture.spawn_capturing(80, 24);
    for (req_cols, req_rows, exp_cols, exp_rows) in [(0, 24, 1, 24), (80, 0, 80, 1), (0, 0, 1, 1)] {
        let runtime = fixture.runtime.clone();
        fixture
            .run(async move {
                RuntimeCall::from((
                    &runtime,
                    ResizeProcess {
                        process_id: id,
                        cols: req_cols,
                        rows: req_rows,
                    },
                ))
                .await
            })
            .expect("zero-dim resize");
        let runtime = fixture.runtime.clone();
        let snap = fixture
            .run(async move { RuntimeCall::<Snapshot>::from((&runtime, id)).await })
            .expect("snapshot after zero-dim resize");
        assert_eq!((snap.cols, snap.rows), (exp_cols, exp_rows));
        assert_eq!(snap.lines.len(), usize::from(exp_rows));
    }

    let (tx, _) = broadcast::channel(8);
    let writer = PtyInputWriter::from(Box::new(io::sink()) as Box<dyn Write + Send>);
    for (req_cols, req_rows, exp_cols, exp_rows) in [(0, 24, 1, 24), (80, 0, 80, 1), (0, 0, 1, 1)] {
        let mut emu = TerminalEmulator::new(req_cols, req_rows, writer.clone(), tx.clone());
        let metrics = EmulatorMetrics::from(&emu);
        assert_eq!(
            (metrics.cols, metrics.rows),
            (usize::from(exp_cols), usize::from(exp_rows))
        );
        let _ = metrics.cursor;
        let snap = Snapshot::from(&emu);
        assert_eq!((snap.cols, snap.rows), (exp_cols, exp_rows));
        let _ = EmulatorResized::from((&mut emu, 0, 0));
        let resized = EmulatorMetrics::from(&emu);
        assert_eq!(resized.cols, 1);
        assert_eq!(resized.rows, 1);
        let snap = Snapshot::from(&emu);
        assert_eq!((snap.cols, snap.rows), (1, 1));
    }
}

#[test]
fn copy_mode_mouse_wheel_clamps_cursor_and_updates_visual_selection() {
    let mut fixture = ProcessFixture::new();
    let (id, mut updates, _) = fixture.spawn_capturing(12, 4);
    let mut feed = Vec::new();
    for index in 0..20 {
        feed.extend_from_slice(format!("line{index:02}\r\n").as_bytes());
    }
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, FeedOutput(id), feed)).await })
        .unwrap();

    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, EnterCopyMode(id))).await })
        .unwrap();
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, id, CopyModeKey::StartSelection)).await })
        .unwrap();
    while updates.try_recv().is_ok() {}

    let entity = fixture.entity(id).unwrap();
    let before_cursor = fixture
        .app
        .world()
        .get::<ProcessCopyMode>(entity)
        .unwrap()
        .state
        .as_ref()
        .map(|state| state.cursor)
        .unwrap();
    assert_eq!(before_cursor.1, 3);

    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, id, true, 0, 0, 0)).await })
        .unwrap();

    let after_cursor = fixture
        .app
        .world()
        .get::<ProcessCopyMode>(entity)
        .unwrap()
        .state
        .as_ref()
        .map(|state| state.cursor)
        .unwrap();
    assert!(
        after_cursor.1 < 4,
        "copy-mode cursor row must stay within viewport rows, got {}",
        after_cursor.1
    );
    assert_eq!(after_cursor.1, 3);

    let selection = fixture
        .app
        .world()
        .get::<ProcessSelection>(entity)
        .unwrap()
        .0
        .expect("visual selection must remain active");
    assert_eq!(selection.start_row, 4);
    assert_eq!(selection.end_row, 3);

    let patch = iter::from_fn(|| updates.try_recv().ok())
        .find_map(|message| match message {
            ProcessUpdate::Viewport(patch) => Some(patch),
            _ => None,
        })
        .expect("copy-mode scroll must broadcast viewport patch");
    assert_eq!(patch.cursor.row, 3);
    assert_eq!(patch.selection, Some(selection));
}

#[test]
fn sgr_mouse_wheel_bytes_saturates_max_coordinates() {
    assert_eq!(
        MouseWheelBytes::from((true, u16::MAX, u16::MAX, 0)).0,
        b"\x1b[<64;65535;65535M".to_vec()
    );
    assert_eq!(
        MouseWheelBytes::from((false, u16::MAX, 0, 0)).0,
        b"\x1b[<65;65535;1M".to_vec()
    );
}

#[test]
fn viewport_patch_respects_dectcem_cursor_visibility() {
    let mut fixture = ProcessFixture::new();
    let (id, mut patches, _) = fixture.spawn_capturing(20, 6);
    let runtime = fixture.runtime.clone();
    fixture
        .run(async move {
            RuntimeCall::from((&runtime, FeedOutput(id), b"hello\x1b[?25l".to_vec())).await
        })
        .unwrap();
    let hidden = iter::from_fn(|| patches.try_recv().ok())
        .filter_map(|msg| match msg {
            ProcessUpdate::Viewport(patch) => Some(patch.cursor.visible),
            _ => None,
        })
        .last()
        .expect("hide cursor must broadcast a viewport patch");
    assert!(!hidden, "DECTCEM ?25l must hide cursor in viewport patch");

    let runtime = fixture.runtime.clone();
    fixture
        .run(async move { RuntimeCall::from((&runtime, FeedOutput(id), b"\x1b[?25h".to_vec())).await })
        .unwrap();
    let shown = iter::from_fn(|| patches.try_recv().ok())
        .filter_map(|msg| match msg {
            ProcessUpdate::Viewport(patch) => Some(patch.cursor.visible),
            _ => None,
        })
        .last()
        .expect("show cursor without movement must still broadcast a viewport patch");
    assert!(shown, "DECTCEM ?25h must restore cursor visibility");
}
