use bevy_app::{App, Plugin, PreUpdate};
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::NonSendMut;
use objc2::rc::{Retained, Weak};
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeVideo};
use objc2_ui_kit::UIViewController;
use vmux_ecs::channel::ChannelSet;
use vmux_remote::client::{
    AdmitSet, CancelScan, InvalidateSet, ScanCanceled, ScanCompleted, ScanTicket,
};

use crate::qr::{QrRootInstalled, QrScannerCopy, QrScannerSupport, QrSessionClosed};
use controller::{CaptureStopped, ScannerController};

mod capture;
mod controller;

pub(crate) struct PlatformQrPlugin;

impl Plugin for PlatformQrPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<QrScannerHost>()
            .add_observer(capture::present_scanner)
            .add_observer(capture::present_denied_scanner)
            .add_systems(
                PreUpdate,
                (install_root, capture::resolve_permission, complete_session)
                    .chain()
                    .after(ChannelSet::Drain)
                    .before(AdmitSet),
            )
            .add_systems(
                PreUpdate,
                capture::open_scan.after(AdmitSet).before(InvalidateSet),
            )
            .add_systems(PreUpdate, cancel_scan.after(InvalidateSet));
    }
}

#[derive(Default)]
pub(super) struct QrScannerHost {
    pub(super) root_controller: Option<Weak<UIViewController>>,
    pub(super) root_generation: u64,
    pub(super) active: Option<u64>,
    pub(super) controller: Option<Retained<ScannerController>>,
    pub(super) requesting: Option<u64>,
}

impl From<(bool, &QrScannerCopy)> for QrScannerSupport {
    fn from((permitted, copy): (bool, &QrScannerCopy)) -> Self {
        if !permitted {
            return Self(Some(copy.camera_unavailable.clone()));
        }
        let Some(media_type) = (unsafe { AVMediaTypeVideo }) else {
            return Self(Some(copy.camera_unavailable.clone()));
        };
        let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(media_type) };
        if matches!(
            status,
            AVAuthorizationStatus::Denied | AVAuthorizationStatus::Restricted
        ) {
            return Self(None);
        }
        match unsafe { AVCaptureDevice::defaultDeviceWithMediaType(media_type) } {
            Some(_) => Self(None),
            None => Self(Some(copy.camera_unavailable.clone())),
        }
    }
}

fn install_root(
    mut host: NonSendMut<QrScannerHost>,
    mut installed: MessageReader<QrRootInstalled>,
) {
    for event in installed.read() {
        let controller: *mut UIViewController = event.controller.0.cast();
        let root_controller =
            unsafe { Retained::retain(controller) }.map(|retained| Weak::from_retained(&retained));
        host.root_generation = host.root_generation.wrapping_add(1).max(1);
        host.root_controller = root_controller;
        host.active = None;
        host.requesting = None;
        if let Some(previous) = host.controller.take() {
            let _ = CaptureStopped::from(&*previous);
            previous.dismissViewControllerAnimated_completion(false, None);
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
        if host.active != Some(event.ticket_id) {
            continue;
        }
        host.active = None;
        if let Some(controller) = host.controller.take()
            && event.dismiss
        {
            let _ = CaptureStopped::from(&*controller);
            controller.dismissViewControllerAnimated_completion(true, None);
        }
        if host.root_generation != event.root_generation {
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

fn cancel_scan(mut host: NonSendMut<QrScannerHost>, mut cancels: MessageReader<ScanCanceled>) {
    if cancels.read().count() > 0 {
        host.active = None;
        host.requesting = None;
        if let Some(previous) = host.controller.take() {
            let _ = CaptureStopped::from(&*previous);
            previous.dismissViewControllerAnimated_completion(true, None);
        }
    }
}
