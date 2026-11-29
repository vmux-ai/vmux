use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use vmux_setting::AppSettings;

use super::*;
use crate::driver::recording::{
    CaptureControl, CaptureHandle, Completion, Encoded, OpenCapture, OpenRequest, Opened,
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

impl CaptureControl for HandleFixture {
    fn pause(&self) {
        self.pauses.fetch_add(1, Ordering::SeqCst);
    }

    fn resume(&self) {
        self.resumes.fetch_add(1, Ordering::SeqCst);
    }

    fn finish(self: Arc<Self>) {
        if !self.finished.swap(true, Ordering::SeqCst) {
            self.finishes.fetch_add(1, Ordering::SeqCst);
        }
    }
}

struct Fixture {
    app: App,
    directory: tempfile::TempDir,
    backend: Arc<NativeFixture>,
    native: Option<(OpenRequest, Completion, Arc<HandleFixture>)>,
    window: Entity,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let mut settings = AppSettings::default();
        settings.recording.output_dir = Some(
            directory
                .path()
                .join("output")
                .to_string_lossy()
                .into_owned(),
        );
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, RecordingPlugin))
            .insert_resource(settings);
        let window = app
            .world_mut()
            .spawn((Window::default(), vmux_ecs::Active))
            .id();
        let identity = vmux_profile::Profile::named("personal");
        app.world_mut().spawn((
            ActiveProfile(identity.clone()),
            ProfileDirectories(vmux_profile::ProfilePaths::at(
                identity,
                directory.path().to_path_buf(),
            )),
            Name::new("Fixture profile"),
        ));
        app.update();
        let backend = Arc::new(NativeFixture::default());
        let mut ports = app.world_mut().query::<&mut CapturePorts>();
        ports
            .single_mut(app.world_mut())
            .unwrap()
            .replace_backend(backend.clone());
        Self {
            app,
            directory,
            backend,
            native: None,
            window,
        }
    }

    fn start(&mut self, request_id: [u8; 16], gif: bool) {
        self.app.world_mut().write_message(RecordStartRequest {
            request_id,
            gif,
            max_secs: 30,
            pane: None,
        });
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
        completion.opened(Opened {
            attempt: request.attempt,
            handle: Some(CaptureHandle::new(handle.clone())),
            result: Ok(Instant::now()),
        });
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
        completion.opened(Opened {
            attempt: request.attempt,
            handle: None,
            result: Err(error.into()),
        });
        self.app.update();
    }

    fn stop(&mut self, request_id: [u8; 16], name: &str) {
        self.app.world_mut().write_message(RecordStopRequest {
            request_id,
            dir: None,
            name: Some(name.into()),
        });
        self.app.update();
    }

    fn encoded(&mut self, result: Result<u64, &str>, gif_present: bool) {
        let (request, completion, _) = self.native.as_ref().unwrap();
        std::fs::write(&request.temp_mp4, b"independent MP4 fixture bytes").unwrap();
        if gif_present && let Some(path) = &request.temp_gif {
            std::fs::write(path, b"independent GIF fixture bytes").unwrap();
        }
        completion.encoded(Encoded {
            attempt: request.attempt,
            result: result.map_err(str::to_string),
        });
        self.app.update();
    }

    fn stop_responses(&mut self) -> Vec<RecordStopResponse> {
        self.app
            .world_mut()
            .resource_mut::<Messages<RecordStopResponse>>()
            .drain()
            .collect()
    }

    fn start_responses(&mut self) -> Vec<RecordStartResponse> {
        self.app
            .world_mut()
            .resource_mut::<Messages<RecordStartResponse>>()
            .drain()
            .collect()
    }

    fn automatic(&mut self) {
        self.app.world_mut().write_message(FinishRecording);
        self.app.update();
        self.encoded(Ok(750), true);
    }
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
        std::fs::read(&result.mp4_path).unwrap(),
        b"independent MP4 fixture bytes"
    );
    assert_eq!(
        std::fs::read(result.gif_path.as_ref().unwrap()).unwrap(),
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
        PathBuf::from(&result.mp4_path),
        fixture.directory.path().join("output/prepared-stop.mp4")
    );
}

#[test]
fn same_frame_stop_receipts_share_the_first_accepted_destination() {
    let mut fixture = Fixture::new();
    fixture.start([8; 16], false);
    fixture.opened();
    for (request_id, name) in [([9; 16], "first"), ([10; 16], "second")] {
        fixture.app.world_mut().write_message(RecordStopRequest {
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
            PathBuf::from(response.result.unwrap().mp4_path),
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
        .insert(Deadline::<CaptureTimeout>::at(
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
    old_completion.encoded(Encoded {
        attempt: old_attempt,
        result: Err("duplicate old error".into()),
    });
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
fn gif_publication_failure_preserves_published_mp4_and_reports_failure() {
    let mut fixture = Fixture::new();
    fixture.start([18; 16], true);
    fixture.opened();
    fixture.stop([19; 16], "partial");
    fixture.encoded(Ok(250), false);
    assert!(fixture.stop_responses()[0].result.is_err());
    assert_eq!(
        std::fs::read(fixture.directory.path().join("output/partial.mp4")).unwrap(),
        b"independent MP4 fixture bytes"
    );
    assert!(!fixture.directory.path().join("output/partial.gif").exists());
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
        fixture.app.world_mut().write_message(RecordStartRequest {
            request_id,
            gif: false,
            max_secs: 30,
            pane: None,
        });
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
    fixture.app.world_mut().write_message(PauseRecording);
    fixture.app.update();
    let entity = fixture.native.as_ref().unwrap().0.attempt;
    fixture
        .app
        .world_mut()
        .entity_mut(entity)
        .insert(Deadline::<CaptureTimeout>::at(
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
fn default_output_uses_the_accepted_profile_directory() {
    let mut fixture = Fixture::new();
    fixture
        .app
        .world_mut()
        .resource_mut::<AppSettings>()
        .recording
        .output_dir = None;
    fixture.start([26; 16], false);
    fixture.opened();
    fixture.stop([27; 16], "profile-local");
    fixture.encoded(Ok(450), false);
    let responses = fixture.stop_responses();
    let result = responses[0].result.as_ref().unwrap();
    assert!(PathBuf::from(&result.mp4_path).starts_with(fixture.directory.path()));
    assert_eq!(
        std::fs::read(&result.mp4_path).unwrap(),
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
    std::fs::write(&other_content, b"other content").unwrap();
    fixture.stop([29; 16], "saved");
    fixture.encoded(Ok(500), false);
    assert!(fixture.stop_responses()[0].result.is_ok());
    assert_eq!(std::fs::read(&other_content).unwrap(), b"other content");
    assert!(
        fixture
            .app
            .world()
            .get::<ReservedTemporaryDirectory>(attempt)
            .is_some()
    );
    assert!(fixture.app.world().get::<CleanupFailure>(attempt).is_some());
    std::fs::remove_file(other_content).unwrap();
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
        .insert(vmux_ecs::OperationState::Canceled);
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
    let requested = AppExit::Error(std::num::NonZeroU8::new(7).unwrap());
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
