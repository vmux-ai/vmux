use bevy_app::{App, Plugin};
use dioxus::mobile::DesktopContext;
#[cfg(target_os = "ios")]
use dioxus::mobile::tao::platform::ios::WindowExtIOS;
use vmux_ecs::channel::AsyncChannelPlugin;
use vmux_mobile::client::RuntimeHandle;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

use crate::platform::PlatformQrPlugin;
#[cfg(target_os = "ios")]
use crate::qr::RawRootController;
use crate::qr::{QrPermissionResolved, QrRootInstalled, QrScannerCopy, QrSessionClosed};

pub(crate) struct MobileQrPlugin;

impl Plugin for MobileQrPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<QrRootInstalled>().add_plugins((
            AsyncChannelPlugin::message::<QrPermissionResolved>(),
            AsyncChannelPlugin::message::<QrSessionClosed>(),
            PlatformQrPlugin,
        ));
    }
}

impl Default for QrScannerCopy {
    fn default() -> Self {
        Self {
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
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct MobileQrInstall;

#[cfg(target_os = "ios")]
impl From<(&RuntimeHandle, &DesktopContext)> for MobileQrInstall {
    fn from((runtime, window): (&RuntimeHandle, &DesktopContext)) -> Self {
        let raw = window.window.ui_view_controller().cast();
        let _ = RuntimeHandle::from((
            runtime,
            QrRootInstalled {
                controller: RawRootController(raw),
            },
        ));
        Self
    }
}

#[cfg(not(target_os = "ios"))]
impl From<(&RuntimeHandle, &DesktopContext)> for MobileQrInstall {
    fn from(_: (&RuntimeHandle, &DesktopContext)) -> Self {
        Self
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use bevy_app::Update;
    use bevy_ecs::message::MessageReader;
    use bevy_ecs::resource::Resource;
    use bevy_ecs::system::Res;
    use bevy_window::AppLifecycle;
    use vmux_mobile::client::{
        CancelScan, RuntimePlugin, ScanCanceled, ScanCompleted, ScanOpened, ScanTicket,
    };

    use super::*;
    use crate::qr::QrScanResult;

    type CompletedEntry = (ScanTicket, Result<String, String>);

    #[derive(Resource, Clone, Default)]
    struct RecordedCompleted(Arc<Mutex<Vec<CompletedEntry>>>);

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
        app.add_plugins((RuntimePlugin, MobileQrPlugin))
            .add_message::<ScanOpened>()
            .add_message::<ScanCanceled>()
            .add_message::<ScanCompleted>()
            .add_message::<CancelScan>()
            .insert_resource(completed.clone())
            .insert_resource(cancels.clone())
            .add_systems(Update, (record_completed, record_cancels));
        let runtime = RuntimeHandle::from(app);
        let _ = RuntimeHandle::from((AppLifecycle::Running, &runtime));

        let ticket = ScanTicket {
            source_epoch: 2,
            scan_generation: 5,
        };
        let _ = RuntimeHandle::from((
            &runtime,
            QrSessionClosed {
                ticket_id: u64::from(ticket),
                root_generation: 0,
                dismiss: false,
                result: QrScanResult {
                    ticket_id: u64::from(ticket),
                    ..Default::default()
                },
            },
        ));
        let () = (&runtime).into();

        assert_eq!(*cancels.0.lock().unwrap(), 1);
        assert!(completed.0.lock().unwrap().is_empty());

        let _ = RuntimeHandle::from((
            &runtime,
            QrSessionClosed {
                ticket_id: u64::from(ticket),
                root_generation: 0,
                dismiss: false,
                result: QrScanResult {
                    ticket_id: u64::from(ticket),
                    payload: Some("vmux://pair?token=ok".to_string()),
                    error: None,
                },
            },
        ));
        let _ = RuntimeHandle::from((
            &runtime,
            QrSessionClosed {
                ticket_id: u64::from(ticket),
                root_generation: 0,
                dismiss: false,
                result: QrScanResult {
                    ticket_id: u64::from(ticket),
                    payload: None,
                    error: Some("denied".to_string()),
                },
            },
        ));
        let () = (&runtime).into();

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
