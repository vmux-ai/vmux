use std::env;
use std::fs;
use std::num::NonZeroU8;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Wake, Waker};
use std::time::{Duration, Instant};

use vmux_ecs::OperationState;
use vmux_ecs::time::{Clock, ClockAdvanced, TimePlugin};

use super::*;
use crate::recording::ports::{
    CaptureHandle, Completion, Encoded, OpenCapture, OpenRequest, Opened, TestCaptureHandle,
    TestOpenBackend,
};

#[derive(Default)]
struct NativeFixture {
    pending: Mutex<Option<(OpenRequest, Completion)>>,
    opens: AtomicUsize,
}

impl OpenCapture for NativeFixture {
    fn open(&self, request: OpenRequest, completion: Completion) -> Result<(), String> {
        self.opens.fetch_add(1, Ordering::SeqCst);
        let mut pending = self.pending.lock().unwrap();
        assert!(
            pending.is_none(),
            "native open was submitted twice without a receipt"
        );
        *pending = Some((request, completion));
        Ok(())
    }
}

#[derive(Default)]
struct HandleFixture {
    finished: AtomicBool,
    finishes: AtomicUsize,
    pauses: AtomicUsize,
    resumes: AtomicUsize,
}

impl HandleFixture {
    fn control(self: &Arc<Self>) -> TestCaptureHandle {
        let pause = Arc::clone(self);
        let resume = Arc::clone(self);
        let finish = Arc::clone(self);
        TestCaptureHandle::new(
            move || {
                pause.pauses.fetch_add(1, Ordering::SeqCst);
            },
            move || {
                resume.resumes.fetch_add(1, Ordering::SeqCst);
            },
            move || {
                if !finish.finished.swap(true, Ordering::SeqCst) {
                    finish.finishes.fetch_add(1, Ordering::SeqCst);
                }
            },
        )
    }
}

struct Fixture {
    app: App,
    directory: tempfile::TempDir,
    output_dir: PathBuf,
    backend: Arc<NativeFixture>,
    native: Option<(OpenRequest, Completion, Arc<HandleFixture>)>,
    window: Entity,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let output_dir = directory.path().join("output");
        let mut app = App::new();
        app.add_plugins((TimePlugin, RecordingPlugin));
        let window = app.world_mut().spawn(Window::default()).id();
        app.update();
        let backend = Arc::new(NativeFixture::default());
        app.insert_resource(TestOpenBackend(backend.clone()));
        Self {
            app,
            directory,
            output_dir,
            backend,
            native: None,
            window,
        }
    }

    fn start_request(&self, request_id: [u8; 16], gif: bool) -> RecordingStartRequest {
        RecordingStartRequest {
            request_id,
            target: Target {
                window: self.window,
                size: Size::from((1280, 800)),
                scale: 1.0,
                crop: None,
            },
            output_dir: self.output_dir.clone(),
            temporary_root: self.directory.path().join("temp"),
            gif,
            max_secs: 30,
            show_cursor: true,
        }
    }

    fn start(&mut self, request_id: [u8; 16], gif: bool) {
        let request = self.start_request(request_id, gif);
        self.app.world_mut().write_message(request);
        self.app.update();
    }

    fn opened(&mut self) {
        let (request, completion) = self
            .backend
            .pending
            .lock()
            .unwrap()
            .take()
            .expect("an accepted native open");
        let handle = Arc::new(HandleFixture::default());
        let _ = CompletionDelivered::from((
            &completion,
            Opened {
                attempt: request.attempt,
                handle: Some(CaptureHandle::from(handle.control())),
                result: Ok(Instant::now()),
            },
        ));
        self.native = Some((request, completion, handle));
        self.app.update();
    }

    fn refused(&mut self, error: &str) {
        let (request, completion) = self
            .backend
            .pending
            .lock()
            .unwrap()
            .take()
            .expect("an accepted native open");
        let _ = CompletionDelivered::from((
            &completion,
            Opened {
                attempt: request.attempt,
                handle: None,
                result: Err(error.into()),
            },
        ));
        self.app.update();
    }

    fn stop(&mut self, request_id: [u8; 16], name: &str) {
        self.app.world_mut().write_message(RecordingStopRequest {
            request_id,
            dir: None,
            name: Some(name.into()),
        });
        self.app.update();
    }

    fn encoded(&mut self, result: Result<u64, &str>, gif_present: bool) {
        let (request, completion, _) = self.native.as_ref().unwrap();
        fs::write(&request.temp_mp4, b"independent MP4 fixture bytes").unwrap();
        if gif_present && let Some(path) = &request.temp_gif {
            fs::write(path, b"independent GIF fixture bytes").unwrap();
        }
        let _ = CompletionDelivered::from((
            completion,
            Encoded {
                attempt: request.attempt,
                result: result.map_err(str::to_string),
            },
        ));
        self.app.update();
    }

    fn stop_responses(&mut self) -> Vec<RecordingStopResponse> {
        self.app
            .world_mut()
            .resource_mut::<Messages<RecordingStopResponse>>()
            .drain()
            .collect()
    }

    fn start_responses(&mut self) -> Vec<RecordingStartResponse> {
        self.app
            .world_mut()
            .resource_mut::<Messages<RecordingStartResponse>>()
            .drain()
            .collect()
    }

    fn automatic(&mut self) {
        self.app.world_mut().write_message(RecordingFinishRequest);
        self.app.update();
        self.encoded(Ok(750), true);
    }
}

#[test]
fn output_paths_use_defaults_and_custom_values() {
    let default_directory = env::temp_dir().join("def");
    let paths = OutputPaths::try_from((
        None,
        None,
        false,
        "20260623-101010-001",
        default_directory.as_path(),
    ))
    .unwrap();
    assert_eq!(
        paths.mp4,
        default_directory.join("vmux-20260623-101010-001.mp4")
    );
    assert!(paths.gif.is_none());

    let custom_directory = env::temp_dir().join("out");
    let paths = OutputPaths::try_from((
        Some(custom_directory.as_path()),
        Some("feature-x"),
        true,
        "ts",
        default_directory.as_path(),
    ))
    .unwrap();
    assert_eq!(paths.mp4, custom_directory.join("feature-x.mp4"));
    assert_eq!(paths.gif, Some(custom_directory.join("feature-x.gif")));
    assert!(
        OutputPaths::try_from((
            None,
            Some("../../escape"),
            false,
            "ts",
            default_directory.as_path()
        ))
        .is_err()
    );
    assert!(
        OutputPaths::try_from((
            None,
            Some("/tmp/evil"),
            false,
            "ts",
            default_directory.as_path()
        ))
        .is_err()
    );
}

#[test]
fn a_previous_auto_result_cannot_replace_a_new_attempt_failure() {
    let mut fixture = Fixture::new();
    fixture.start([1; 16], false);
    fixture.opened();
    fixture.automatic();
    fixture.start([2; 16], false);
    fixture.refused("second capture refused");
    fixture.stop([3; 16], "second");
    let responses = fixture.stop_responses();
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].request_id, [3; 16]);
    assert_eq!(
        responses[0].result.as_ref().err().unwrap(),
        "second capture refused"
    );
}

#[test]
fn stop_after_auto_completion_returns_the_current_artifact_without_native_work() {
    let mut fixture = Fixture::new();
    fixture.start([4; 16], true);
    fixture.opened();
    fixture.automatic();
    fixture.stop([5; 16], "unused-destination");
    let responses = fixture.stop_responses();
    assert_eq!(responses.len(), 1);
    let result = responses[0].result.as_ref().unwrap();
    assert!(result.auto_stopped);
    assert_eq!(result.duration_ms, 750);
    assert_eq!(
        fs::read(&result.mp4_path).unwrap(),
        b"independent MP4 fixture bytes"
    );
    assert_eq!(
        fs::read(result.gif_path.as_ref().unwrap()).unwrap(),
        b"independent GIF fixture bytes"
    );
    assert_eq!(fixture.backend.opens.load(Ordering::SeqCst), 1);
    assert_eq!(
        fixture
            .native
            .as_ref()
            .unwrap()
            .2
            .finishes
            .load(Ordering::SeqCst),
        1
    );
    assert!(
        !fixture
            .directory
            .path()
            .join("output/unused-destination.mp4")
            .exists()
    );
}

#[test]
fn stop_during_preparation_keeps_its_request_and_output_selection() {
    let mut fixture = Fixture::new();
    fixture.start([6; 16], false);
    fixture.stop([7; 16], "prepared-stop");
    assert!(fixture.stop_responses().is_empty());
    fixture.opened();
    assert_eq!(
        fixture
            .native
            .as_ref()
            .unwrap()
            .2
            .finishes
            .load(Ordering::SeqCst),
        1
    );
    fixture.encoded(Ok(30), false);
    let responses = fixture.stop_responses();
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].request_id, [7; 16]);
    let result = responses[0].result.as_ref().unwrap();
    assert!(!result.auto_stopped);
    assert_eq!(
        result.mp4_path,
        fixture.directory.path().join("output/prepared-stop.mp4")
    );
}

#[test]
fn same_frame_stop_receipts_share_the_first_accepted_destination() {
    let mut fixture = Fixture::new();
    fixture.start([8; 16], false);
    fixture.opened();
    for (request_id, name) in [([9; 16], "first"), ([10; 16], "second")] {
        fixture.app.world_mut().write_message(RecordingStopRequest {
            request_id,
            dir: None,
            name: Some(name.into()),
        });
    }
    fixture.app.update();
    fixture.encoded(Ok(50), false);
    let responses = fixture.stop_responses();
    assert_eq!(responses.len(), 2);
    for response in responses {
        assert_eq!(
            response.result.unwrap().mp4_path,
            fixture.directory.path().join("output/first.mp4")
        );
    }
    assert!(!fixture.directory.path().join("output/second.mp4").exists());
    assert_eq!(
        fixture
            .native
            .as_ref()
            .unwrap()
            .2
            .finishes
            .load(Ordering::SeqCst),
        1
    );
}

#[test]
fn a_late_native_start_after_timeout_drains_without_publication() {
    let mut fixture = Fixture::new();
    fixture.start([11; 16], false);
    fixture.stop([12; 16], "timed-out");
    let entity = fixture
        .backend
        .pending
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .0
        .attempt;
    fixture
        .app
        .world_mut()
        .entity_mut(entity)
        .insert(Deadline::<CaptureTimeout>::from(
            Instant::now() - Duration::from_secs(1),
        ));
    fixture.app.update();
    assert!(
        fixture
            .start_responses()
            .iter()
            .any(|response| response.request_id == [11; 16] && response.result.is_err())
    );
    assert!(fixture.stop_responses().is_empty());
    fixture.opened();
    assert_eq!(
        fixture
            .native
            .as_ref()
            .unwrap()
            .2
            .finishes
            .load(Ordering::SeqCst),
        1
    );
    fixture.encoded(Ok(100), false);
    let responses = fixture.stop_responses();
    assert_eq!(responses.len(), 1);
    assert_eq!(
        responses[0].result.as_ref().err().unwrap(),
        "timed out preparing capture"
    );
    assert!(
        !fixture
            .directory
            .path()
            .join("output/timed-out.mp4")
            .exists()
    );
    assert!(!fixture.native.as_ref().unwrap().0.temp_mp4.exists());
}

#[test]
fn a_retired_window_drains_the_original_capture_and_refuses_its_stop() {
    let mut fixture = Fixture::new();
    fixture.start([13; 16], false);
    fixture.opened();
    fixture.stop([14; 16], "retired");
    fixture.app.world_mut().despawn(fixture.window);
    fixture.app.update();
    fixture.encoded(Ok(100), false);
    let responses = fixture.stop_responses();
    assert_eq!(responses.len(), 1);
    assert_eq!(
        responses[0].result.as_ref().err().unwrap(),
        "recording source was retired"
    );
    assert!(!fixture.directory.path().join("output/retired.mp4").exists());
    assert!(!fixture.native.as_ref().unwrap().0.temp_mp4.exists());
}

#[test]
fn a_stale_encoded_receipt_cannot_clear_a_new_recording() {
    let mut fixture = Fixture::new();
    fixture.start([15; 16], false);
    fixture.opened();
    fixture.automatic();
    let (old_attempt, old_completion) = {
        let (request, completion, _) = fixture.native.as_ref().unwrap();
        (request.attempt, completion.clone())
    };
    fixture.start([16; 16], false);
    fixture.opened();
    let _ = CompletionDelivered::from((
        &old_completion,
        Encoded {
            attempt: old_attempt,
            result: Err("duplicate old error".into()),
        },
    ));
    fixture.app.update();
    let mut statuses = fixture.app.world_mut().query::<&RecordingStatus>();
    assert_eq!(
        *statuses.single(fixture.app.world()).unwrap(),
        RecordingStatus::Recording
    );
    fixture.stop([17; 16], "new");
    fixture.encoded(Ok(150), false);
    assert!(fixture.stop_responses()[0].result.is_ok());
}

#[test]
fn missing_temporary_gif_completes_with_mp4_and_no_gif_path() {
    let mut fixture = Fixture::new();
    fixture.start([18; 16], true);
    fixture.opened();
    fixture.stop([19; 16], "mp4-only");
    fixture.encoded(Ok(250), false);
    let responses = fixture.stop_responses();
    let result = responses[0].result.as_ref().unwrap();
    assert_eq!(
        fs::read(&result.mp4_path).unwrap(),
        b"independent MP4 fixture bytes"
    );
    assert!(result.gif_path.is_none());
    assert!(
        !fixture
            .directory
            .path()
            .join("output/mp4-only.gif")
            .exists()
    );
    assert!(
        !fixture
            .native
            .as_ref()
            .unwrap()
            .0
            .temp_mp4
            .parent()
            .unwrap()
            .exists()
    );
}

#[test]
fn gif_publication_failure_rolls_back_published_mp4_and_reports_failure() {
    let mut fixture = Fixture::new();
    let blocked_gif = fixture.directory.path().join("output/partial.gif");
    fs::create_dir_all(&blocked_gif).unwrap();
    fs::write(blocked_gif.join("blocker"), b"keep").unwrap();
    fixture.start([37; 16], true);
    fixture.opened();
    fixture.stop([38; 16], "partial");
    fixture.encoded(Ok(250), true);
    assert!(fixture.stop_responses()[0].result.is_err());
    assert!(!fixture.directory.path().join("output/partial.mp4").exists());
    assert!(
        !fixture
            .native
            .as_ref()
            .unwrap()
            .0
            .temp_mp4
            .parent()
            .unwrap()
            .exists()
    );
}

#[test]
fn two_same_frame_starts_submit_only_one_native_capture() {
    let mut fixture = Fixture::new();
    for request_id in [[20; 16], [21; 16]] {
        let request = fixture.start_request(request_id, false);
        fixture.app.world_mut().write_message(request);
    }
    fixture.app.update();
    assert_eq!(fixture.backend.opens.load(Ordering::SeqCst), 1);
    let responses = fixture.start_responses();
    assert!(
        responses
            .iter()
            .any(|response| response.request_id == [21; 16] && response.result.is_err())
    );
    fixture.opened();
    assert!(
        fixture
            .start_responses()
            .iter()
            .any(|response| response.request_id == [20; 16] && response.result.is_ok())
    );
    fixture.stop([22; 16], "one");
    fixture.encoded(Ok(10), false);
    assert!(fixture.stop_responses()[0].result.is_ok());
}

#[test]
fn pause_keeps_the_deadline_and_expiry_finishes_the_current_attempt() {
    let mut fixture = Fixture::new();
    fixture.start([23; 16], false);
    fixture.opened();
    fixture.app.world_mut().write_message(RecordingPauseRequest);
    fixture.app.update();
    let entity = fixture.native.as_ref().unwrap().0.attempt;
    fixture
        .app
        .world_mut()
        .entity_mut(entity)
        .insert(Deadline::<CaptureTimeout>::from(
            Instant::now() - Duration::from_secs(1),
        ));
    fixture.app.update();
    assert_eq!(
        fixture
            .native
            .as_ref()
            .unwrap()
            .2
            .pauses
            .load(Ordering::SeqCst),
        1
    );
    assert_eq!(
        fixture
            .native
            .as_ref()
            .unwrap()
            .2
            .finishes
            .load(Ordering::SeqCst),
        1
    );
    fixture.encoded(Ok(300), false);
    fixture.stop([24; 16], "expired");
    assert!(
        fixture.stop_responses()[0]
            .result
            .as_ref()
            .unwrap()
            .auto_stopped
    );
}

#[test]
fn stop_without_an_attempt_replies_in_the_input_frame() {
    let mut fixture = Fixture::new();
    fixture.stop([25; 16], "missing");
    let responses = fixture.stop_responses();
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].request_id, [25; 16]);
    assert!(responses[0].result.is_err());
    assert_eq!(fixture.backend.opens.load(Ordering::SeqCst), 0);
}

#[test]
fn default_output_uses_the_accepted_output_directory() {
    let mut fixture = Fixture::new();
    fixture.output_dir = fixture.directory.path().join("profile-recordings");
    fixture.start([26; 16], false);
    fixture.opened();
    fixture.stop([27; 16], "profile-local");
    fixture.encoded(Ok(450), false);
    let responses = fixture.stop_responses();
    let result = responses[0].result.as_ref().unwrap();
    assert!(result.mp4_path.starts_with(&fixture.output_dir));
    assert_eq!(
        fs::read(&result.mp4_path).unwrap(),
        b"independent MP4 fixture bytes"
    );
}

#[test]
fn failed_temporary_cleanup_retains_custody_and_explicit_stop_retries_it() {
    let mut fixture = Fixture::new();
    fixture.start([28; 16], false);
    fixture.opened();
    let (attempt, directory) = {
        let (request, _, _) = fixture.native.as_ref().unwrap();
        (
            request.attempt,
            request.temp_mp4.parent().unwrap().to_path_buf(),
        )
    };
    let other_content = directory.join("preserve.txt");
    fs::write(&other_content, b"other content").unwrap();
    fixture.stop([29; 16], "saved");
    fixture.encoded(Ok(500), false);
    assert!(fixture.stop_responses()[0].result.is_ok());
    assert_eq!(fs::read(&other_content).unwrap(), b"other content");
    assert!(
        fixture
            .app
            .world()
            .get::<ReservedTemporaryDirectory>(attempt)
            .is_some()
    );
    assert!(fixture.app.world().get::<CleanupFailure>(attempt).is_some());
    fs::remove_file(other_content).unwrap();
    fixture.stop([30; 16], "ignored");
    assert!(fixture.stop_responses()[0].result.is_ok());
    assert!(!directory.exists());
    assert!(
        fixture
            .app
            .world()
            .get::<ReservedTemporaryDirectory>(attempt)
            .is_none()
    );
    assert!(fixture.directory.path().join("output/saved.mp4").exists());
}

#[test]
fn canceled_operation_drains_without_publishing_its_output() {
    let mut fixture = Fixture::new();
    fixture.start([31; 16], false);
    fixture.opened();
    fixture.stop([32; 16], "canceled");
    let attempt = fixture.native.as_ref().unwrap().0.attempt;
    fixture
        .app
        .world_mut()
        .entity_mut(attempt)
        .insert(OperationState::Canceled);
    fixture.app.update();
    fixture.encoded(Ok(600), false);
    let responses = fixture.stop_responses();
    assert_eq!(
        responses[0].result.as_ref().err().unwrap(),
        "recording operation was canceled"
    );
    assert_eq!(
        fixture
            .native
            .as_ref()
            .unwrap()
            .2
            .finishes
            .load(Ordering::SeqCst),
        1
    );
    assert!(
        !fixture
            .directory
            .path()
            .join("output/canceled.mp4")
            .exists()
    );
    assert!(!fixture.native.as_ref().unwrap().0.temp_mp4.exists());
}

#[test]
fn cancel_request_drains_without_publishing_its_output() {
    let mut fixture = Fixture::new();
    fixture.start([35; 16], false);
    fixture.opened();
    fixture.stop([36; 16], "cancel-req");
    fixture
        .app
        .world_mut()
        .write_message(RecordingCancelRequest {
            reason: Some("profile retired".into()),
        });
    fixture.app.update();
    fixture.encoded(Ok(600), false);
    let responses = fixture.stop_responses();
    assert_eq!(
        responses[0].result.as_ref().err().unwrap(),
        "profile retired"
    );
    assert!(
        !fixture
            .directory
            .path()
            .join("output/cancel-req.mp4")
            .exists()
    );
    assert!(!fixture.native.as_ref().unwrap().0.temp_mp4.exists());
}

#[test]
fn graceful_exit_waits_for_capture_drain_and_temporary_cleanup() {
    let mut fixture = Fixture::new();
    fixture.start([33; 16], false);
    fixture.opened();
    fixture.app.world_mut().write_message(AppExit::Success);
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<AppExit>>()
            .is_empty()
    );
    fixture.app.update();
    assert_eq!(
        fixture
            .native
            .as_ref()
            .unwrap()
            .2
            .finishes
            .load(Ordering::SeqCst),
        1
    );
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<AppExit>>()
            .is_empty()
    );
    fixture.encoded(Ok(800), false);
    let exits = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<AppExit>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(exits, vec![AppExit::Success]);
    assert!(
        !fixture
            .native
            .as_ref()
            .unwrap()
            .0
            .temp_mp4
            .parent()
            .unwrap()
            .exists()
    );
    assert!(!fixture.directory.path().join("output").exists());
}

#[test]
fn graceful_exit_retains_late_open_and_preserves_the_original_error() {
    let mut fixture = Fixture::new();
    fixture.start([34; 16], false);
    let requested = AppExit::Error(NonZeroU8::new(7).unwrap());
    fixture.app.world_mut().write_message(requested.clone());
    fixture.app.update();
    fixture.app.world_mut().write_message(AppExit::Success);
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<AppExit>>()
            .is_empty()
    );
    fixture.opened();
    assert_eq!(
        fixture
            .native
            .as_ref()
            .unwrap()
            .2
            .finishes
            .load(Ordering::SeqCst),
        1
    );
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<AppExit>>()
            .is_empty()
    );
    fixture.encoded(Ok(900), false);
    let exits = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<AppExit>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(exits, vec![requested]);
    assert!(!fixture.native.as_ref().unwrap().0.temp_mp4.exists());
    assert!(!fixture.directory.path().join("output").exists());
}

#[test]
fn idle_recording_exit_preserves_app_exit_without_draining() {
    let mut fixture = Fixture::new();
    fixture.app.world_mut().write_message(AppExit::Success);
    fixture.app.update();
    assert_eq!(fixture.app.should_exit(), Some(AppExit::Success));
}

#[test]
fn opened_capture_timeout_follows_fake_clock_and_sync_wake_updates_active_and_retained_attempts() {
    struct CountWake(AtomicUsize);

    impl Wake for CountWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let mut fixture = Fixture::new();
    let clock = Clock::from(1_000);
    fixture.app.insert_resource(clock.clone());
    fixture.start([41; 16], false);

    let first_wake = Arc::new(CountWake(AtomicUsize::new(0)));
    fixture
        .app
        .insert_resource(TimeWake(Waker::from(Arc::clone(&first_wake))));
    fixture.app.update();
    fixture.opened();
    assert!(first_wake.0.load(Ordering::SeqCst) > 0);

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(30)));
    fixture.app.update();
    assert_eq!(
        fixture
            .native
            .as_ref()
            .unwrap()
            .2
            .finishes
            .load(Ordering::SeqCst),
        1
    );
    fixture.encoded(Ok(100), false);

    let second_wake = Arc::new(CountWake(AtomicUsize::new(0)));
    fixture
        .app
        .insert_resource(TimeWake(Waker::from(Arc::clone(&second_wake))));
    fixture.app.update();
    fixture.start([42; 16], false);
    fixture.opened();
    assert!(second_wake.0.load(Ordering::SeqCst) > 0);
}
