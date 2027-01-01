#![cfg(feature = "host")]

use std::future::Future;
use std::sync::mpsc as std_mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::prelude::Name;
use tokio::runtime;
use tokio::sync::{broadcast, mpsc};
use vmux_api::protocol::{CopyModeKey, ProcessId};
use vmux_api::terminal::{TermCursor, TermSelectionRange};
use vmux_process::{
    Created, EnterCopyMode, ExitCopyMode, ExtendSelection, FeedOutput, Launch, ProcessPlugin,
    Runtime, RuntimeBundle, RuntimeCall, SelectWord, SelectionText, Update,
};

struct ProcessHarness {
    id: ProcessId,
    runtime: Runtime,
    rt: runtime::Runtime,
    stop: Option<std_mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl ProcessHarness {
    fn start(cols: u16, rows: u16) -> (Self, broadcast::Receiver<Update>) {
        let rt = runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio test runtime");
        let (wake_tx, wake_rx) = mpsc::unbounded_channel();
        let inboxes = RuntimeBundle::from(wake_tx);
        let runtime = inboxes.handle.0.clone();
        let (stop_tx, stop_rx) = std_mpsc::channel();
        let thread = thread::spawn(move || {
            let mut wake_rx = wake_rx;
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                ProcessPlugin,
            ));
            app.world_mut()
                .spawn((Name::new("vmux process runtime"), inboxes));
            loop {
                while wake_rx.try_recv().is_ok() {}
                app.update();
                match stop_rx.recv_timeout(Duration::from_millis(1)) {
                    Ok(()) | Err(std_mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(std_mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
            app.world_mut().run_schedule(vmux_ecs::ShutdownComplete);
            app.update();
        });
        let id = ProcessId::default();
        let created = rt
            .block_on(RuntimeCall::<Created>::from((
                &runtime,
                Launch {
                    id,
                    command: "/bin/sh".into(),
                    args: vec!["-c".into(), "exec sleep 60".into()],
                    cwd: String::new(),
                    env: vec![("LC_ALL".into(), "C".into())],
                    cols,
                    rows,
                    keep_after_exit: false,
                    history_limit: None,
                },
            )))
            .expect("spawn process");
        (
            Self {
                id: created.id,
                runtime,
                rt,
                stop: Some(stop_tx),
                thread: Some(thread),
            },
            created.updates,
        )
    }

    fn start_default() -> (Self, broadcast::Receiver<Update>) {
        Self::start(80, 24)
    }

    fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        self.rt.block_on(future)
    }

    fn write_and_drain(&self, bytes: &[u8]) {
        self.block_on(RuntimeCall::<()>::from((
            &self.runtime,
            self.id,
            bytes.to_vec(),
        )))
        .expect("write input");
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn feed_output(&self, bytes: &[u8]) {
        self.block_on(RuntimeCall::<()>::from((
            &self.runtime,
            FeedOutput(self.id),
            bytes.to_vec(),
        )))
        .unwrap();
    }

    fn set_selection(&self, range: Option<TermSelectionRange>) {
        self.block_on(RuntimeCall::<()>::from((&self.runtime, self.id, range)))
            .unwrap();
    }

    fn extend_selection(&self, col: u16, row: u16) {
        self.block_on(RuntimeCall::<()>::from((
            &self.runtime,
            ExtendSelection {
                process_id: self.id,
                col,
                row,
            },
        )))
        .unwrap();
    }

    fn select_line(&self, row: u16) {
        self.block_on(RuntimeCall::<()>::from((&self.runtime, self.id, row)))
            .unwrap();
    }

    fn select_word(&self, col: u16, row: u16) {
        self.block_on(RuntimeCall::<()>::from((
            &self.runtime,
            SelectWord {
                process_id: self.id,
                col,
                row,
            },
        )))
        .unwrap();
    }

    fn enter_copy_mode(&self) {
        self.block_on(RuntimeCall::<()>::from((
            &self.runtime,
            EnterCopyMode(self.id),
        )))
        .unwrap();
    }

    fn exit_copy_mode(&self) {
        self.block_on(RuntimeCall::<()>::from((
            &self.runtime,
            ExitCopyMode(self.id),
        )))
        .unwrap();
    }

    fn copy_mode_key(&self, key: CopyModeKey) -> Option<String> {
        self.block_on(RuntimeCall::<Option<String>>::from((
            &self.runtime,
            self.id,
            key,
        )))
        .unwrap()
    }

    fn selection_text(&self) -> Option<String> {
        let text = self
            .block_on(RuntimeCall::<String>::from((
                &self.runtime,
                SelectionText(self.id),
            )))
            .expect("selection_text");
        if text.is_empty() { None } else { Some(text) }
    }

    fn is_copy_mode(&self) -> bool {
        self.block_on(RuntimeCall::<bool>::from((&self.runtime, self.id)))
            .expect("is_copy_mode")
    }

    fn latest_viewport_patch(rx: &mut broadcast::Receiver<Update>) -> Option<(TermCursor, bool)> {
        let mut latest = None;
        while let Ok(msg) = rx.try_recv() {
            if let Update::Viewport(patch) = msg {
                latest = Some((patch.cursor, patch.copy_mode));
            }
        }
        latest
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
fn set_and_clear_selection() {
    let (process, _) = ProcessHarness::start_default();
    process.feed_output(b"\x1b[2J\x1b[Hhello");
    process.set_selection(Some(TermSelectionRange {
        start_col: 0,
        start_row: 0,
        end_col: 4,
        end_row: 0,
        is_block: false,
    }));
    assert_eq!(process.selection_text().as_deref(), Some("hello"));
    process.set_selection(None);
    assert!(process.selection_text().is_none());
}

#[test]
fn extend_from_empty_anchors_a_single_cell() {
    let (process, _) = ProcessHarness::start_default();
    process.extend_selection(3, 1);
    let text = process.selection_text().unwrap_or_default();
    assert!(text.chars().count() <= 1, "got {text:?}");
}

#[test]
fn select_line_strips_trailing_blanks() {
    let (process, _) = ProcessHarness::start_default();
    process.write_and_drain(b"hello world\n");
    let mut found = false;
    for row in 0..24u16 {
        process.select_line(row);
        if let Some(text) = process.selection_text()
            && text.contains("hello world")
        {
            assert!(!text.ends_with(' '), "got {text:?}");
            found = true;
            break;
        }
    }
    assert!(found, "did not find 'hello world' in any row");
}

#[test]
fn select_word_walks_word_chars() {
    let (process, _) = ProcessHarness::start_default();
    process.write_and_drain(b"foo_bar baz\n");
    for row in 0..24u16 {
        for col in 0..15u16 {
            process.select_word(col, row);
            if let Some(text) = process.selection_text()
                && text == "foo_bar"
            {
                return;
            }
        }
    }
    panic!("did not find foo_bar word selection");
}

#[test]
fn entering_copy_mode_starts_without_selection() {
    let (process, _) = ProcessHarness::start_default();
    process.enter_copy_mode();
    assert!(process.is_copy_mode());
    assert!(process.selection_text().is_none());
}

#[test]
fn copy_mode_movement_without_visual_keeps_selection_empty() {
    let (process, _) = ProcessHarness::start_default();
    process.enter_copy_mode();
    process.copy_mode_key(CopyModeKey::Right);
    process.copy_mode_key(CopyModeKey::Right);
    let copied = process.copy_mode_key(CopyModeKey::Copy);
    assert!(copied.is_none());
    assert!(!process.is_copy_mode());
    assert!(process.selection_text().is_none());
}

#[test]
fn visual_mode_movement_extends_selection_then_copy_clears() {
    let (process, _) = ProcessHarness::start_default();
    process.feed_output(b"\x1b[2J\x1b[Habcdef");
    process.enter_copy_mode();
    process.copy_mode_key(CopyModeKey::LineStart);
    process.copy_mode_key(CopyModeKey::StartSelection);
    process.copy_mode_key(CopyModeKey::Right);
    process.copy_mode_key(CopyModeKey::Right);
    assert!(process.selection_text().is_some());
    let copied = process.copy_mode_key(CopyModeKey::Copy);
    assert!(copied.is_some());
    assert!(!process.is_copy_mode());
    assert!(process.selection_text().is_none());
}

#[test]
fn visual_g_ends_selection_at_last_non_blank() {
    let (process, mut rx) = ProcessHarness::start_default();
    process.feed_output(b"\x1b[2J\x1b[Halpha beta   ");
    while rx.try_recv().is_ok() {}

    process.enter_copy_mode();
    process.copy_mode_key(CopyModeKey::LineStart);
    process.copy_mode_key(CopyModeKey::StartSelection);
    process.copy_mode_key(CopyModeKey::LastNonBlank);

    let (cursor, _) = ProcessHarness::latest_viewport_patch(&mut rx).expect("copy cursor move");
    assert_eq!(cursor.col, 9);
    assert_eq!(process.selection_text().as_deref(), Some("alpha beta"));
}

#[test]
fn visual_word_motions_follow_vi_word_boundaries() {
    let (process, mut rx) = ProcessHarness::start_default();
    process.feed_output(b"\x1b[2J\x1b[Hone: two_three four");
    while rx.try_recv().is_ok() {}

    process.enter_copy_mode();
    process.copy_mode_key(CopyModeKey::LineStart);
    process.copy_mode_key(CopyModeKey::WordForward);
    let (first, _) = ProcessHarness::latest_viewport_patch(&mut rx).expect("word forward");
    assert_eq!(first.col, 3);

    process.copy_mode_key(CopyModeKey::WordForward);
    let (second, _) = ProcessHarness::latest_viewport_patch(&mut rx).expect("second word forward");
    assert_eq!(second.col, 5);

    process.copy_mode_key(CopyModeKey::WordEndForward);
    let (end, _) = ProcessHarness::latest_viewport_patch(&mut rx).expect("word end");
    assert_eq!(end.col, 13);

    process.copy_mode_key(CopyModeKey::WordBackward);
    let (backward, _) = ProcessHarness::latest_viewport_patch(&mut rx).expect("word backward");
    assert_eq!(backward.col, 5);
}

#[test]
fn visual_big_word_motion_uses_whitespace_boundaries() {
    let (process, mut rx) = ProcessHarness::start_default();
    process.feed_output(b"\x1b[2J\x1b[Hone: two_three four");
    while rx.try_recv().is_ok() {}

    process.enter_copy_mode();
    process.copy_mode_key(CopyModeKey::LineStart);
    process.copy_mode_key(CopyModeKey::BigWordForward);
    let (moved, _) = ProcessHarness::latest_viewport_patch(&mut rx).expect("big word forward");
    assert_eq!(moved.col, 5);

    process.copy_mode_key(CopyModeKey::BigWordEndForward);
    let (end, _) = ProcessHarness::latest_viewport_patch(&mut rx).expect("big word end");
    assert_eq!(end.col, 13);
}

#[test]
fn visual_find_and_till_motions_track_single_line_targets() {
    let (process, mut rx) = ProcessHarness::start_default();
    process.feed_output(b"\x1b[2J\x1b[Habc def def");
    while rx.try_recv().is_ok() {}

    process.enter_copy_mode();
    process.copy_mode_key(CopyModeKey::LineStart);
    process.copy_mode_key(CopyModeKey::FindForward('d'));
    let (found, _) = ProcessHarness::latest_viewport_patch(&mut rx).expect("find forward");
    assert_eq!(found.col, 4);

    process.copy_mode_key(CopyModeKey::RepeatFind);
    let (repeated, _) = ProcessHarness::latest_viewport_patch(&mut rx).expect("repeat find");
    assert_eq!(repeated.col, 8);

    process.copy_mode_key(CopyModeKey::TillBackward('c'));
    let (till, _) = ProcessHarness::latest_viewport_patch(&mut rx).expect("till backward");
    assert_eq!(till.col, 3);
}

#[test]
fn line_visual_mode_selects_current_line_then_copy_clears() {
    let (process, _) = ProcessHarness::start_default();
    process.feed_output(b"\x1b[2J\x1b[Hhello world");
    process.enter_copy_mode();
    process.copy_mode_key(CopyModeKey::StartLineSelection);
    assert_eq!(process.selection_text().as_deref(), Some("hello world"));
    let copied = process.copy_mode_key(CopyModeKey::Copy);
    assert_eq!(copied.as_deref(), Some("hello world"));
    assert!(!process.is_copy_mode());
    assert!(process.selection_text().is_none());
}

#[test]
fn line_visual_mode_scrolls_up_past_viewport_top() {
    let (process, _) = ProcessHarness::start(12, 3);
    process.feed_output(b"\x1b[2J\x1b[Hone\r\ntwo\r\nthree\r\nfour\r\nfive");

    process.enter_copy_mode();
    process.copy_mode_key(CopyModeKey::StartLineSelection);
    for _ in 0..3 {
        process.copy_mode_key(CopyModeKey::Up);
    }

    assert_eq!(
        process.selection_text().as_deref(),
        Some("two\nthree\nfour\nfive")
    );
}

#[test]
fn copy_mode_selection_survives_screen_redraw() {
    let (process, _) = ProcessHarness::start(12, 3);
    process.feed_output(b"\x1b[2J\x1b[Hone\r\ntwo\r\nthree");

    process.enter_copy_mode();
    process.copy_mode_key(CopyModeKey::StartLineSelection);
    process.copy_mode_key(CopyModeKey::Up);
    process.feed_output(b"\x1b[Htwo\r\nthree\r\nfour");

    assert!(process.selection_text().is_some());
}

#[test]
fn copy_mode_viewport_patch_uses_copy_cursor() {
    let (process, mut rx) = ProcessHarness::start_default();
    process.feed_output(b"\x1b[2J\x1b[Hhello world");
    while rx.try_recv().is_ok() {}

    process.enter_copy_mode();
    let (first_cursor, first_copy_mode) =
        ProcessHarness::latest_viewport_patch(&mut rx).expect("enter copy mode patch");
    assert!(first_copy_mode);
    assert!(first_cursor.visible);
    let start_col = first_cursor.col;

    process.copy_mode_key(CopyModeKey::Left);
    let (moved_cursor, moved_copy_mode) =
        ProcessHarness::latest_viewport_patch(&mut rx).expect("copy cursor move patch");
    assert!(moved_copy_mode);
    assert_eq!(moved_cursor.col, start_col.saturating_sub(1));
}

#[test]
fn copy_mode_exit_clears_state() {
    let (process, _) = ProcessHarness::start_default();
    process.enter_copy_mode();
    process.copy_mode_key(CopyModeKey::Exit);
    assert!(!process.is_copy_mode());
    assert!(process.selection_text().is_none());
}

#[test]
fn direct_copy_mode_exit_keeps_selection_for_mouse_release() {
    let (process, _) = ProcessHarness::start_default();
    process.feed_output(b"\x1b[2J\x1b[Hab");
    process.enter_copy_mode();
    process.set_selection(Some(TermSelectionRange {
        start_col: 0,
        start_row: 0,
        end_col: 1,
        end_row: 0,
        is_block: false,
    }));
    assert!(process.selection_text().is_some());
    process.exit_copy_mode();
    assert!(!process.is_copy_mode());
    assert!(process.selection_text().is_some());
}

#[test]
fn buffer_mutation_clears_selection() {
    let (process, _) = ProcessHarness::start_default();
    process.feed_output(b"\x1b[2J\x1b[Hhello world");
    process.select_line(0);
    assert!(process.selection_text().is_some());
    process.feed_output(b"\x1b[Hgoodbye");
    assert!(
        process.selection_text().is_none(),
        "selection should clear after buffer mutation, got: {:?}",
        process.selection_text()
    );
}
