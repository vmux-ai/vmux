use bevy_app::{App, Plugin, PreUpdate};
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::schedule::IntoScheduleConfigs;
use vmux_app::host::Product;
use vmux_ecs::channel::ChannelSet;
use vmux_remote::client::{
    AdmitSet, CancelScan, InvalidateSet, ScanCompleted, ScanOpened, ScanTicket,
};

use crate::qr::{
    QrPermissionResolved, QrRootInstalled, QrScannerCopy, QrScannerSupport, QrSessionClosed,
};

pub(crate) struct PlatformQrPlugin;

impl Plugin for PlatformQrPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (drain_ios_messages, complete_session)
                .chain()
                .after(ChannelSet::Drain)
                .before(AdmitSet),
        )
        .add_systems(PreUpdate, open_scan.after(AdmitSet).before(InvalidateSet));
    }
}

impl From<(bool, &QrScannerCopy)> for QrScannerSupport {
    fn from((permitted, copy): (bool, &QrScannerCopy)) -> Self {
        Self(Some(if permitted {
            copy.unsupported.clone()
        } else {
            copy.camera_unavailable.clone()
        }))
    }
}

fn drain_ios_messages(
    mut installed: MessageReader<QrRootInstalled>,
    mut resolved: MessageReader<QrPermissionResolved>,
) {
    for event in installed.read() {
        let _ = event.controller.0;
    }
    for event in resolved.read() {
        let _ = (
            event.ticket_id,
            event.root_generation,
            event.granted,
            &event.copy,
        );
    }
}

fn complete_session(
    mut closed: MessageReader<QrSessionClosed>,
    mut completed: MessageWriter<ScanCompleted>,
    mut canceled: MessageWriter<CancelScan>,
) {
    for event in closed.read() {
        let _ = (event.ticket_id, event.root_generation, event.dismiss);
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

fn open_scan(mut opened: MessageReader<ScanOpened>, mut completed: MessageWriter<ScanCompleted>) {
    let permitted = Product::camera();
    for event in opened.read() {
        let copy = QrScannerCopy::default();
        let message = if permitted {
            copy.unsupported
        } else {
            copy.camera_unavailable
        };
        completed.write(ScanCompleted {
            ticket: event.ticket,
            result: Err(message),
        });
    }
}
