use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::{Message, MessageReader, MessageWriter};
use bevy_ecs::resource::Resource;
use bevy_ecs::schedule::{IntoScheduleConfigs, SystemSet};
use bevy_ecs::system::{NonSendMarker, Res, ResMut};

pub use driver::QrScannerHost;

mod driver;

pub type QrResultCallback = Arc<dyn Fn(QrScanResult) + Send + Sync>;

pub struct QrScannerPlugin;

impl Plugin for QrScannerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<QrScannerInbox>()
            .init_resource::<QrScannerSupport>()
            .add_message::<QrScanRequest>()
            .add_message::<QrScanCancel>()
            .add_message::<QrScanCompleted>()
            .add_systems(
                Update,
                (
                    drain_completed.in_set(QrScannerSet::Drain),
                    admit_requests.in_set(QrScannerSet::Dispatch),
                    admit_cancels.in_set(QrScannerSet::Cancel),
                )
                    .chain(),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QrScannerSet {
    Drain,
    Dispatch,
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrScannerCopy {
    pub title: String,
    pub cancel: String,
    pub denied_title: String,
    pub denied_body: String,
    pub open_settings: String,
    pub camera_unavailable: String,
    pub unsupported: String,
    pub unavailable: String,
    pub camera_input_unavailable: String,
    pub unsupported_device: String,
    pub session_error: String,
    pub camera_failed: String,
}

impl Default for QrScannerCopy {
    fn default() -> Self {
        Self {
            title: "Scan QR code".to_string(),
            cancel: "Cancel".to_string(),
            denied_title: "Camera access denied".to_string(),
            denied_body: "Enable camera access in Settings to scan QR codes.".to_string(),
            open_settings: "Open Settings".to_string(),
            camera_unavailable: "Camera unavailable.".to_string(),
            unsupported: "QR scanning is not supported on this platform.".to_string(),
            unavailable: "QR scanner is unavailable.".to_string(),
            camera_input_unavailable: "Camera input is unavailable.".to_string(),
            unsupported_device: "QR scanning is not supported on this device.".to_string(),
            session_error: "Camera session stopped unexpectedly.".to_string(),
            camera_failed: "Could not open camera: {error}".to_string(),
        }
    }
}

impl QrScannerCopy {
    pub fn denied_message(&self) -> String {
        match (self.denied_title.is_empty(), self.denied_body.is_empty()) {
            (true, _) => self.denied_body.clone(),
            (false, true) => self.denied_title.clone(),
            (false, false) => format!("{}\n{}", self.denied_title, self.denied_body),
        }
    }

    pub fn format_camera_failed(&self, error: &str) -> String {
        if self.camera_failed.contains("{error}") {
            self.camera_failed.replace("{error}", error)
        } else {
            format!("{}: {error}", self.camera_failed)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QrScanResult {
    pub ticket_id: u64,
    pub payload: Option<String>,
    pub error: Option<String>,
}

impl QrScanResult {
    pub fn payload(ticket_id: u64, value: impl Into<String>) -> Self {
        Self {
            ticket_id,
            payload: Some(value.into()),
            error: None,
        }
    }

    pub fn error(ticket_id: u64, message: impl Into<String>) -> Self {
        Self {
            ticket_id,
            payload: None,
            error: Some(message.into()),
        }
    }

    pub fn canceled(ticket_id: u64) -> Self {
        Self {
            ticket_id,
            payload: None,
            error: None,
        }
    }

    pub fn into_result(self) -> Option<Result<String, String>> {
        if let Some(payload) = self.payload {
            return Some(Ok(payload));
        }
        self.error.map(Err)
    }
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct QrScannerSupport(pub Option<String>);

impl QrScannerSupport {
    pub fn detect(permitted: bool, camera_unavailable: &str, unsupported: &str) -> Self {
        Self(QrScannerHost::detect_unavailable(
            permitted,
            camera_unavailable,
            unsupported,
        ))
    }

    pub fn detect_with_copy(permitted: bool, copy: &QrScannerCopy) -> Self {
        Self::detect(permitted, &copy.camera_unavailable, &copy.unsupported)
    }
}

#[derive(Resource)]
pub struct QrScannerInbox {
    pub sender: Sender<QrScanResult>,
    receiver: Mutex<Receiver<QrScanResult>>,
}

impl Default for QrScannerInbox {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            sender,
            receiver: Mutex::new(receiver),
        }
    }
}

impl From<&QrScannerInbox> for QrResultCallback {
    fn from(inbox: &QrScannerInbox) -> Self {
        let sender = inbox.sender.clone();
        Arc::new(move |result| {
            let _ = sender.send(result);
        })
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct QrScanRequest {
    pub ticket_id: u64,
    pub permitted: bool,
    pub copy: QrScannerCopy,
}

impl QrScanRequest {
    pub fn new(ticket_id: u64, permitted: bool, copy: QrScannerCopy) -> Self {
        Self {
            ticket_id,
            permitted,
            copy,
        }
    }
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QrScanCancel {
    pub ticket_id: Option<u64>,
}

impl QrScanCancel {
    pub fn for_ticket(ticket_id: u64) -> Self {
        Self {
            ticket_id: Some(ticket_id),
        }
    }

    pub fn active() -> Self {
        Self { ticket_id: None }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct QrScanCompleted {
    pub result: QrScanResult,
}

fn drain_completed(inbox: Res<QrScannerInbox>, mut completed: MessageWriter<QrScanCompleted>) {
    let Ok(receiver) = inbox.receiver.lock() else {
        return;
    };
    while let Ok(result) = receiver.try_recv() {
        completed.write(QrScanCompleted { result });
    }
}

fn admit_requests(
    _main_thread: NonSendMarker,
    mut requests: MessageReader<QrScanRequest>,
    mut support: ResMut<QrScannerSupport>,
    mut completed: MessageWriter<QrScanCompleted>,
) {
    for request in requests.read() {
        support.0 = QrScannerHost::detect_unavailable(
            request.permitted,
            &request.copy.camera_unavailable,
            &request.copy.unsupported,
        );
        if let Err(message) =
            QrScannerHost::start_scan(request.ticket_id, request.permitted, request.copy.clone())
        {
            completed.write(QrScanCompleted {
                result: QrScanResult::error(request.ticket_id, message),
            });
        }
    }
}

fn admit_cancels(_main_thread: NonSendMarker, mut cancels: MessageReader<QrScanCancel>) {
    for cancel in cancels.read() {
        match cancel.ticket_id {
            Some(ticket_id) => QrScannerHost::cancel_scan(ticket_id),
            None => QrScannerHost::cancel_active(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;

    #[derive(Resource, Default)]
    struct RecordedResults(Vec<QrScanResult>);

    fn record_results(
        mut reader: MessageReader<QrScanCompleted>,
        mut recorded: ResMut<RecordedResults>,
    ) {
        for event in reader.read() {
            recorded.0.push(event.result.clone());
        }
    }

    #[test]
    fn copy_formats_denied_and_camera_errors() {
        let mut copy = QrScannerCopy {
            denied_title: String::new(),
            denied_body: "Enable camera in Settings.".to_string(),
            camera_failed: "Failed: {error}".to_string(),
            ..QrScannerCopy::default()
        };
        assert_eq!(copy.denied_message(), "Enable camera in Settings.");
        assert_eq!(copy.format_camera_failed("busy"), "Failed: busy");

        copy.denied_title = "Camera denied".to_string();
        copy.camera_failed = "Failed".to_string();
        assert_eq!(
            copy.denied_message(),
            "Camera denied\nEnable camera in Settings."
        );
        assert_eq!(copy.format_camera_failed("busy"), "Failed: busy");
    }

    #[test]
    fn scan_result_converts_to_outcome() {
        assert_eq!(
            QrScanResult::payload(7, "vmux://pair").into_result(),
            Some(Ok("vmux://pair".to_string()))
        );
        assert_eq!(
            QrScanResult::error(8, "denied").into_result(),
            Some(Err("denied".to_string()))
        );
        let canceled = QrScanResult::canceled(9);
        assert_eq!(canceled.ticket_id, 9);
        assert_eq!(canceled.into_result(), None);
        assert_eq!(QrScanResult::default().into_result(), None);
    }

    #[test]
    fn canceled_scan_result_drains_through_plugin_preserving_ticket() {
        let mut app = App::new();
        app.add_plugins(QrScannerPlugin)
            .init_resource::<RecordedResults>()
            .add_systems(Update, record_results.after(QrScannerSet::Drain));

        let callback = QrResultCallback::from(app.world().resource::<QrScannerInbox>());
        callback(QrScanResult::canceled(42));

        app.update();

        let results = &app.world().resource::<RecordedResults>().0;
        assert_eq!(results, &vec![QrScanResult::canceled(42)]);
        assert_eq!(results[0].clone().into_result(), None);
    }

    #[cfg(not(target_os = "ios"))]
    #[test]
    fn non_ios_support_and_plugin_report_unavailable_and_drain_callbacks() {
        let copy = QrScannerCopy {
            camera_unavailable: "no camera".to_string(),
            unsupported: "not supported".to_string(),
            ..QrScannerCopy::default()
        };
        assert_eq!(
            QrScannerSupport::detect_with_copy(false, &copy).0,
            Some("no camera".to_string())
        );
        assert_eq!(
            QrScannerSupport::detect_with_copy(true, &copy).0,
            Some("not supported".to_string())
        );

        let mut app = App::new();
        app.add_plugins(QrScannerPlugin)
            .init_resource::<RecordedResults>()
            .add_systems(Update, record_results.after(QrScannerSet::Cancel));

        let callback = QrResultCallback::from(app.world().resource::<QrScannerInbox>());
        callback(QrScanResult::payload(11, "vmux://pair?token=abc"));
        app.world_mut()
            .resource_mut::<Messages<QrScanRequest>>()
            .write(QrScanRequest::new(12, true, copy.clone()));
        app.world_mut()
            .resource_mut::<Messages<QrScanCancel>>()
            .write(QrScanCancel::for_ticket(12));

        app.update();

        let results = &app.world().resource::<RecordedResults>().0;
        assert_eq!(
            results,
            &vec![
                QrScanResult::payload(11, "vmux://pair?token=abc"),
                QrScanResult::error(12, "not supported"),
            ]
        );
        assert_eq!(
            app.world().resource::<QrScannerSupport>().0.as_deref(),
            Some("not supported")
        );
    }
}
