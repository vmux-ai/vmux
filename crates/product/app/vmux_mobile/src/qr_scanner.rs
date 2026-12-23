use std::sync::Arc;

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{NonSendMut, Res};
#[cfg(target_os = "ios")]
use dioxus::mobile::tao::platform::ios::WindowExtIOS;
use vmux_ecs::channel::{AsyncChannelPlugin, ChannelSet, MessageSender};
use vmux_remote::client::{
    AdmitSet, CancelScan, InvalidateSet, RuntimeHandle, ScanCanceled, ScanCompleted, ScanOpened,
    ScanTicket,
};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

#[cfg(target_os = "ios")]
use crate::qr::RawRootController;
use crate::qr::{
    QrClosedCallback, QrPermissionCallback, QrPermissionResolved, QrRootInstalled, QrScannerCopy,
    QrScannerHost, QrScannerSupport, QrSessionClosed,
};

pub(crate) struct MobileQrPlugin;

impl BevyPlugin for MobileQrPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<QrScannerHost>()
            .add_message::<QrRootInstalled>()
            .add_plugins((
                AsyncChannelPlugin::message::<QrPermissionResolved>(),
                AsyncChannelPlugin::message::<QrSessionClosed>(),
            ))
            .add_systems(
                PreUpdate,
                (install_root, resolve_permission, complete_session)
                    .chain()
                    .after(ChannelSet::Drain)
                    .before(AdmitSet),
            )
            .add_systems(PreUpdate, open_scan.after(AdmitSet).before(InvalidateSet))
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
        let raw = window.window.ui_view_controller().cast();
        self.runtime.send(QrRootInstalled {
            controller: RawRootController(raw),
        });
    }

    #[cfg(not(target_os = "ios"))]
    pub(crate) fn install(self, _: &dioxus::mobile::DesktopContext) {}

    fn permission_callback(sender: &MessageSender<QrPermissionResolved>) -> QrPermissionCallback {
        Arc::new(sender.callback(|resolved| resolved))
    }

    fn closed_callback(sender: &MessageSender<QrSessionClosed>) -> QrClosedCallback {
        Arc::new(sender.callback(|closed| closed))
    }
}

fn install_root(
    mut host: NonSendMut<QrScannerHost>,
    mut installed: MessageReader<QrRootInstalled>,
) {
    for event in installed.read() {
        unsafe {
            host.install_root(event.controller.0);
        }
    }
}

fn resolve_permission(
    mut host: NonSendMut<QrScannerHost>,
    mut resolved: MessageReader<QrPermissionResolved>,
    closed_sender: Res<MessageSender<QrSessionClosed>>,
    mut completed: MessageWriter<ScanCompleted>,
) {
    for event in resolved.read() {
        let ticket = ScanTicket::unpack(event.ticket_id);
        let on_closed = MobileQrHost::closed_callback(&closed_sender);
        if let Err(message) = host.resolve_permission(event.clone(), on_closed) {
            completed.write(ScanCompleted {
                ticket,
                result: Err(message),
            });
        }
    }
}

fn complete_session(
    mut host: NonSendMut<QrScannerHost>,
    mut closed: MessageReader<QrSessionClosed>,
    mut completed: MessageWriter<ScanCompleted>,
    mut canceled: MessageWriter<CancelScan>,
) {
    for event in closed.read() {
        if !host.finish_session(event.ticket_id, event.root_generation, event.dismiss) {
            continue;
        }
        let ticket = ScanTicket::unpack(event.result.ticket_id);
        match Option::<Result<String, String>>::from(event.result.clone()) {
            Some(outcome) => {
                completed.write(ScanCompleted {
                    ticket,
                    result: outcome,
                });
            }
            None => {
                canceled.write(CancelScan);
            }
        }
    }
}

fn open_scan(
    mut host: NonSendMut<QrScannerHost>,
    mut opened: MessageReader<ScanOpened>,
    permission_sender: Res<MessageSender<QrPermissionResolved>>,
    closed_sender: Res<MessageSender<QrSessionClosed>>,
    mut completed: MessageWriter<ScanCompleted>,
) {
    let permitted = vmux_app::host::Product::camera();
    for event in opened.read() {
        let copy = MobileQrCopy::localized().0;
        let on_permission = MobileQrHost::permission_callback(&permission_sender);
        let on_closed = MobileQrHost::closed_callback(&closed_sender);
        if let Err(message) = host.start_scan(
            event.ticket.pack(),
            permitted,
            copy,
            on_permission,
            on_closed,
        ) {
            completed.write(ScanCompleted {
                ticket: event.ticket,
                result: Err(message),
            });
        }
    }
}

fn cancel_scan(mut host: NonSendMut<QrScannerHost>, mut cancels: MessageReader<ScanCanceled>) {
    if cancels.read().count() > 0 {
        host.cancel_active();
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
        let runtime = RuntimeHandle::from_app(app);
        runtime.report_lifecycle(AppLifecycle::Running);

        let ticket = ScanTicket {
            source_epoch: 2,
            scan_generation: 5,
        };
        runtime.send(QrSessionClosed {
            ticket_id: ticket.pack(),
            root_generation: 0,
            dismiss: false,
            result: QrScanResult::canceled(ticket.pack()),
        });
        runtime.update();

        assert_eq!(*cancels.0.lock().unwrap(), 1);
        assert!(completed.0.lock().unwrap().is_empty());

        runtime.send(QrSessionClosed {
            ticket_id: ticket.pack(),
            root_generation: 0,
            dismiss: false,
            result: QrScanResult::payload(ticket.pack(), "vmux://pair?token=ok"),
        });
        runtime.send(QrSessionClosed {
            ticket_id: ticket.pack(),
            root_generation: 0,
            dismiss: false,
            result: QrScanResult::error(ticket.pack(), "denied"),
        });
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
