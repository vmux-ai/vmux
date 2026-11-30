use bevy_ecs::entity::Entity;
use vmux_ui::i18n::translate;

use crate::connection::{CancelScan, ScanRequest, ScanTicket};
use crate::runtime::RuntimeHandle;

pub struct UnsupportedScanner(Option<String>);

impl UnsupportedScanner {
    pub fn detect(request: &ScanRequest) -> Self {
        if !request.permitted() {
            return Self(Some(translate("mobile-qr-camera-unavailable")));
        }
        Self(Some(translate("mobile-qr-unsupported-platform")))
    }

    pub fn unavailable(self) -> Option<String> {
        self.0
    }
}

impl CancelScan {
    pub(crate) fn cancel_native() {}
}

impl ScanRequest {
    pub(crate) fn install_host(_: &dioxus::mobile::DesktopContext, _: RuntimeHandle) {}

    pub(crate) fn open_with_ticket(
        &self,
        _source: Entity,
        _ticket: ScanTicket,
    ) -> Result<(), String> {
        if !self.permitted() {
            return Err(translate("mobile-qr-camera-unavailable"));
        }
        Err(translate("mobile-qr-unsupported-platform"))
    }
}
