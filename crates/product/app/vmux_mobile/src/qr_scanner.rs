#[cfg(target_os = "ios")]
use std::sync::Arc;

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::NonSendMarker;
#[cfg(target_os = "ios")]
use dioxus::mobile::tao::platform::ios::WindowExtIOS;
#[cfg(target_os = "ios")]
use vmux_qr::QrScanResult;
use vmux_qr::{QrScannerCopy, QrScannerHost, QrScannerSupport};
#[cfg(target_os = "ios")]
use vmux_remote::client::ScanTicket;
use vmux_remote::client::{
    AdmitSet, InvalidateSet, RuntimeHandle, ScanCanceled, ScanCompleted, ScanOpened,
};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

pub(crate) struct MobileQrPlugin;

impl BevyPlugin for MobileQrPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, open_scan.after(AdmitSet))
            .add_systems(PreUpdate, cancel_scan.after(InvalidateSet));
    }
}

pub(crate) struct MobileQrCopy(QrScannerCopy);

impl MobileQrCopy {
    pub(crate) fn unavailable() -> Option<String> {
        let copy = Self::localized();
        QrScannerSupport::detect_with_copy(vmux_app::host::Product::camera(), &copy.0)
            .into_unavailable()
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
    #[cfg(target_os = "ios")]
    runtime: RuntimeHandle,
    #[cfg(not(target_os = "ios"))]
    _runtime: RuntimeHandle,
}

impl MobileQrHost {
    pub(crate) fn new(runtime: RuntimeHandle) -> Self {
        Self {
            #[cfg(target_os = "ios")]
            runtime,
            #[cfg(not(target_os = "ios"))]
            _runtime: runtime,
        }
    }

    #[cfg(target_os = "ios")]
    pub(crate) fn install(self, window: &dioxus::mobile::DesktopContext) {
        let runtime = self.runtime;
        let raw = window.window.ui_view_controller().cast();
        let on_result = Arc::new(move |result: QrScanResult| {
            let ticket = ScanTicket::unpack(result.ticket_id);
            if let Some(outcome) = result.into_result() {
                runtime.send(ScanCompleted {
                    ticket,
                    result: outcome,
                });
            }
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
