#[cfg(target_os = "ios")]
use std::sync::Arc;

#[cfg(any(target_os = "ios", test))]
use crate::qr::QrScanResult;
use crate::qr::{QrScannerCopy, QrScannerHost, QrScannerSupport};
use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::NonSendMarker;
#[cfg(target_os = "ios")]
use dioxus::mobile::tao::platform::ios::WindowExtIOS;
use vmux_remote::client::{
    AdmitSet, InvalidateSet, RuntimeHandle, ScanCanceled, ScanCompleted, ScanOpened,
};
#[cfg(any(target_os = "ios", test))]
use vmux_remote::client::{CancelScan, ScanTicket};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

pub(crate) struct MobileQrPlugin;

impl BevyPlugin for MobileQrPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, open_scan.after(AdmitSet).before(InvalidateSet))
            .add_systems(PreUpdate, cancel_scan.after(InvalidateSet));
    }
}

pub(crate) struct MobileQrCopy(QrScannerCopy);

impl MobileQrCopy {
    pub(crate) fn unavailable() -> Option<String> {
        let copy = Self::localized();
        QrScannerSupport::detect_with_copy(vmux_app::host::Product::camera(), &copy.0).0
    }

    fn localized() -> Self {
        Self(QrScannerCopy {
            title: translate("mobile-qr-title"),
            cancel: translate("mobile-qr-cancel"),
            denied_title: String::new(),
            denied_body: translate("mobile-qr-denied"),
            open_settings: translate("mobile-qr-open-settings"),
            camera_unavailable: translate("mobile-qr-camera-unavailable"),
            unsupported: translate("mobile-qr-unsupported-platform"),
            unavailable: translate("mobile-qr-unavailable"),
            camera_input_unavailable: translate("mobile-qr-camera-input-unavailable"),
            unsupported_device: translate("mobile-qr-unsupported-device"),
            session_error: translate("mobile-qr-session-error"),
            camera_failed: translate_with(
                "mobile-qr-camera-failed",
                &[("error", TranslationValue::String("{error}"))],
            ),
        })
    }
}

pub(crate) struct MobileQrHost {
    _runtime: RuntimeHandle,
}

impl MobileQrHost {
    pub(crate) fn new(runtime: RuntimeHandle) -> Self {
        Self { _runtime: runtime }
    }

    #[cfg(any(target_os = "ios", test))]
    fn dispatch_result(runtime: &RuntimeHandle, result: QrScanResult) {
        let ticket = ScanTicket::unpack(result.ticket_id);
        match result.into_result() {
            Some(outcome) => runtime.send(ScanCompleted {
                ticket,
                result: outcome,
            }),
            None => runtime.send(CancelScan),
        }
    }

    #[cfg(target_os = "ios")]
    pub(crate) fn install(self, window: &dioxus::mobile::DesktopContext) {
        let raw = window.window.ui_view_controller().cast();
        let on_result = Arc::new(move |result: QrScanResult| {
            Self::dispatch_result(&RuntimeHandle::ui(), result);
        });
        unsafe {
            QrScannerHost::install_root_controller(raw, on_result);
        }
    }

    #[cfg(not(target_os = "ios"))]
    pub(crate) fn install(self, _: &dioxus::mobile::DesktopContext) {}
}

fn open_scan(
    _main_thread: NonSendMarker,
    mut opened: MessageReader<ScanOpened>,
    mut completed: MessageWriter<ScanCompleted>,
) {
    let permitted = vmux_app::host::Product::camera();
    for event in opened.read() {
        let copy = MobileQrCopy::localized().0;
        if let Err(message) = QrScannerHost::start_scan(event.ticket.pack(), permitted, copy) {
            completed.write(ScanCompleted {
                ticket: event.ticket,
                result: Err(message),
            });
        }
    }
}

fn cancel_scan(_main_thread: NonSendMarker, mut cancels: MessageReader<ScanCanceled>) {
    if cancels.read().count() > 0 {
        QrScannerHost::cancel_active();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use bevy_app::Update;
    use bevy_ecs::resource::Resource;
    use bevy_ecs::system::Res;
    use bevy_window::AppLifecycle;
    use vmux_remote::client::RuntimePlugin;

    use super::*;

    #[derive(Resource, Clone, Default)]
    struct RecordedCompleted(Arc<Mutex<Vec<(ScanTicket, Result<String, String>)>>>);

    #[derive(Resource, Clone, Default)]
    struct RecordedCancels(Arc<Mutex<usize>>);

    fn record_completed(
        mut reader: MessageReader<ScanCompleted>,
        recorded: Res<RecordedCompleted>,
    ) {
        let mut slot = recorded.0.lock().unwrap();
        for event in reader.read() {
            slot.push((event.ticket, event.result.clone()));
        }
    }

    fn record_cancels(mut reader: MessageReader<CancelScan>, recorded: Res<RecordedCancels>) {
        let count = reader.read().count();
        if count > 0 {
            *recorded.0.lock().unwrap() += count;
        }
    }

    #[test]
    fn canceled_qr_result_forwards_cancel_scan_to_runtime() {
        let completed = RecordedCompleted::default();
        let cancels = RecordedCancels::default();
        let mut app = App::new();
        app.add_plugins(RuntimePlugin)
            .add_message::<ScanCompleted>()
            .add_message::<CancelScan>()
            .insert_resource(completed.clone())
            .insert_resource(cancels.clone())
            .add_systems(Update, (record_completed, record_cancels));
        let runtime = RuntimeHandle::from_app(app);
        runtime.report_lifecycle(AppLifecycle::Running);

        let ticket = ScanTicket {
            source_epoch: 2,
            scan_generation: 5,
        };
        MobileQrHost::dispatch_result(&runtime, QrScanResult::canceled(ticket.pack()));
        runtime.update();

        assert_eq!(*cancels.0.lock().unwrap(), 1);
        assert!(completed.0.lock().unwrap().is_empty());

        MobileQrHost::dispatch_result(
            &runtime,
            QrScanResult::payload(ticket.pack(), "vmux://pair?token=ok"),
        );
        MobileQrHost::dispatch_result(&runtime, QrScanResult::error(ticket.pack(), "denied"));
        runtime.update();

        assert_eq!(*cancels.0.lock().unwrap(), 1);
        assert_eq!(
            *completed.0.lock().unwrap(),
            vec![
                (ticket, Ok("vmux://pair?token=ok".to_string())),
                (ticket, Err("denied".to_string())),
            ]
        );
    }
}
