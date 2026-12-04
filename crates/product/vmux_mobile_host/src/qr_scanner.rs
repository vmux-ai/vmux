use std::ffi::c_void;
#[cfg(target_os = "ios")]
use std::sync::Arc;

use bevy_ecs::entity::Entity;
#[cfg(target_os = "ios")]
use vmux_qr::QrScanResult;
use vmux_qr::{QrScannerCopy, QrScannerHost, QrScannerSupport};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

#[cfg(target_os = "ios")]
use crate::connection::ScanCompleted;
use crate::connection::{CancelScan, ScanRequest, ScanTicket};
use crate::runtime::RuntimeHandle;

impl ScanTicket {
    fn pack(self) -> u64 {
        (self.source_epoch << 32) | (self.scan_generation & 0xffff_ffff)
    }

    #[cfg(target_os = "ios")]
    fn unpack(ticket_id: u64) -> Self {
        Self {
            source_epoch: ticket_id >> 32,
            scan_generation: ticket_id & 0xffff_ffff,
        }
    }
}

impl CancelScan {
    pub(crate) fn cancel_native() {
        QrScannerHost::cancel_active();
    }
}

impl ScanRequest {
    pub fn unavailable() -> Option<String> {
        let copy = Self::copy();
        QrScannerSupport::detect(
            Self.permitted(),
            &copy.camera_unavailable,
            &copy.unsupported,
        )
        .into_unavailable()
    }

    #[cfg(target_os = "ios")]
    #[allow(clippy::missing_safety_doc)]
    pub unsafe fn install_root_controller(
        raw_ui_view_controller: *mut c_void,
        runtime: RuntimeHandle,
    ) {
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
            QrScannerHost::install_root_controller(raw_ui_view_controller, on_result);
        }
    }

    #[cfg(not(target_os = "ios"))]
    pub fn install_root_controller(_: *mut c_void, _: RuntimeHandle) {}

    pub(crate) fn open_with_ticket(
        &self,
        _source: Entity,
        ticket: ScanTicket,
    ) -> Result<(), String> {
        QrScannerHost::start_scan(ticket.pack(), self.permitted(), Self::copy())
    }

    fn copy() -> QrScannerCopy {
        QrScannerCopy {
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
