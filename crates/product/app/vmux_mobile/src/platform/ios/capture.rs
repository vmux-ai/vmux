use std::sync::Arc;

use bevy_ecs::event::Event;
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::observer::On;
use bevy_ecs::system::{Commands, NonSendMut, Res};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureDevice, AVCaptureDeviceInput, AVCaptureMetadataOutput,
    AVCaptureSession, AVCaptureVideoPreviewLayer, AVLayerVideoGravityResizeAspectFill,
    AVMediaTypeVideo, AVMetadataObjectTypeQRCode,
};
use objc2_foundation::NSArray;
use objc2_ui_kit::UIModalPresentationStyle;
use vmux_app::host::Product;
use vmux_ecs::channel::MessageSender;
use vmux_remote::client::{ScanCompleted, ScanOpened, ScanTicket};

use super::QrScannerHost;
use super::controller::{Capture, ScannerController, ScannerControllerSpec};
use crate::qr::{QrPermissionResolved, QrScannerCopy, QrSessionClosed};

#[derive(Event)]
pub(super) struct PresentScanner {
    ticket_id: u64,
    root_generation: u64,
    copy: QrScannerCopy,
}

#[derive(Event)]
pub(super) struct PresentDeniedScanner {
    ticket_id: u64,
    root_generation: u64,
    copy: QrScannerCopy,
}

pub(super) fn open_scan(
    mut host: NonSendMut<QrScannerHost>,
    mut opened: MessageReader<ScanOpened>,
    permission_sender: Res<MessageSender<QrPermissionResolved>>,
    mut completed: MessageWriter<ScanCompleted>,
    mut commands: Commands,
) {
    let permitted = Product::camera();
    for event in opened.read() {
        let ticket_id = event.ticket.pack();
        let copy = QrScannerCopy::default();
        if !permitted {
            completed.write(ScanCompleted {
                ticket: event.ticket,
                result: Err(copy.camera_unavailable),
            });
            continue;
        }
        if host.active.is_some() || host.requesting.is_some() {
            completed.write(ScanCompleted {
                ticket: event.ticket,
                result: Err(copy.unavailable),
            });
            continue;
        }
        if MainThreadMarker::new().is_none() {
            completed.write(ScanCompleted {
                ticket: event.ticket,
                result: Err("QR scanner must be opened from the main thread.".to_string()),
            });
            continue;
        }
        let Some(media_type) = (unsafe { AVMediaTypeVideo }) else {
            completed.write(ScanCompleted {
                ticket: event.ticket,
                result: Err(copy.camera_unavailable),
            });
            continue;
        };
        let root_generation = host.root_generation;
        match unsafe { AVCaptureDevice::authorizationStatusForMediaType(media_type) } {
            AVAuthorizationStatus::Authorized => {
                commands.trigger(PresentScanner {
                    ticket_id,
                    root_generation,
                    copy,
                });
            }
            AVAuthorizationStatus::Denied | AVAuthorizationStatus::Restricted => {
                commands.trigger(PresentDeniedScanner {
                    ticket_id,
                    root_generation,
                    copy,
                });
            }
            _ => {
                host.requesting = Some(ticket_id);
                let sender = permission_sender.0.clone();
                let handler = RcBlock::new(move |granted: Bool| {
                    let copy = copy.clone();
                    let sender = sender.clone();
                    DispatchQueue::main().exec_async(move || {
                        let _ = sender.send(QrPermissionResolved {
                            ticket_id,
                            root_generation,
                            granted: granted.as_bool(),
                            copy,
                        });
                    });
                });
                unsafe {
                    AVCaptureDevice::requestAccessForMediaType_completionHandler(
                        media_type, &handler,
                    );
                }
            }
        }
    }
}

pub(super) fn resolve_permission(
    mut host: NonSendMut<QrScannerHost>,
    mut resolved: MessageReader<QrPermissionResolved>,
    mut commands: Commands,
) {
    for event in resolved.read() {
        if host.requesting != Some(event.ticket_id) || host.root_generation != event.root_generation
        {
            continue;
        }
        host.requesting = None;
        if MainThreadMarker::new().is_none() {
            continue;
        }
        if event.granted {
            commands.trigger(PresentScanner {
                ticket_id: event.ticket_id,
                root_generation: event.root_generation,
                copy: event.copy.clone(),
            });
        } else {
            commands.trigger(PresentDeniedScanner {
                ticket_id: event.ticket_id,
                root_generation: event.root_generation,
                copy: event.copy.clone(),
            });
        }
    }
}

pub(super) fn present_denied_scanner(
    trigger: On<PresentDeniedScanner>,
    mut host: NonSendMut<QrScannerHost>,
    closed_sender: Res<MessageSender<QrSessionClosed>>,
    mut completed: MessageWriter<ScanCompleted>,
) {
    let event = trigger.event();
    let Some(marker) = MainThreadMarker::new() else {
        return;
    };
    let root = (host.root_generation == event.root_generation)
        .then(|| host.root_controller.as_ref()?.load())
        .flatten();
    let Some(root) = root.filter(|root| root.presentedViewController().is_none()) else {
        completed.write(ScanCompleted {
            ticket: ScanTicket::unpack(event.ticket_id),
            result: Err(event.copy.unavailable.clone()),
        });
        return;
    };
    let message = match (
        event.copy.denied_title.is_empty(),
        event.copy.denied_body.is_empty(),
    ) {
        (true, _) => event.copy.denied_body.clone(),
        (false, true) => event.copy.denied_title.clone(),
        (false, false) => format!("{}\n{}", event.copy.denied_title, event.copy.denied_body),
    };
    let on_closed = Arc::new(closed_sender.callback(|closed| closed));
    let controller = Retained::<ScannerController>::from(ScannerControllerSpec {
        marker,
        ticket_id: event.ticket_id,
        root_generation: event.root_generation,
        capture: None,
        message: &message,
        copy: &event.copy,
        on_closed,
    });
    controller.setModalPresentationStyle(UIModalPresentationStyle::FullScreen);
    host.active = Some(event.ticket_id);
    host.controller = Some(controller.clone());
    root.presentViewController_animated_completion(&controller, true, None);
}

struct CaptureSetup {
    session: Retained<AVCaptureSession>,
    output: Retained<AVCaptureMetadataOutput>,
    preview: Retained<AVCaptureVideoPreviewLayer>,
}

impl TryFrom<&QrScannerCopy> for CaptureSetup {
    type Error = String;

    fn try_from(copy: &QrScannerCopy) -> Result<Self, Self::Error> {
        let media_type =
            unsafe { AVMediaTypeVideo }.ok_or_else(|| copy.camera_unavailable.clone())?;
        let device = unsafe { AVCaptureDevice::defaultDeviceWithMediaType(media_type) }
            .ok_or_else(|| copy.camera_unavailable.clone())?;
        let input = unsafe { AVCaptureDeviceInput::deviceInputWithDevice_error(&device) }.map_err(
            |error| {
                let err_text = error.to_string();
                if copy.camera_failed.contains("{error}") {
                    copy.camera_failed.replace("{error}", &err_text)
                } else {
                    format!("{}: {err_text}", copy.camera_failed)
                }
            },
        )?;
        let session = unsafe { AVCaptureSession::new() };
        if !unsafe { session.canAddInput(&input) } {
            return Err(copy.camera_input_unavailable.clone());
        }
        unsafe { session.addInput(&input) };
        let output = unsafe { AVCaptureMetadataOutput::new() };
        if !unsafe { session.canAddOutput(&output) } {
            return Err(copy.unsupported_device.clone());
        }
        unsafe { session.addOutput(&output) };
        let supports_qr = unsafe {
            output
                .availableMetadataObjectTypes()
                .containsObject(AVMetadataObjectTypeQRCode)
        };
        if !supports_qr {
            return Err(copy.unsupported_device.clone());
        }
        let preview = unsafe { AVCaptureVideoPreviewLayer::layerWithSession(&session) };
        if let Some(gravity) = unsafe { AVLayerVideoGravityResizeAspectFill } {
            unsafe { preview.setVideoGravity(gravity) };
        }
        Ok(Self {
            session,
            output,
            preview,
        })
    }
}

pub(super) fn present_scanner(
    trigger: On<PresentScanner>,
    mut host: NonSendMut<QrScannerHost>,
    closed_sender: Res<MessageSender<QrSessionClosed>>,
    mut completed: MessageWriter<ScanCompleted>,
) {
    let event = trigger.event();
    let ticket = ScanTicket::unpack(event.ticket_id);
    let Some(marker) = MainThreadMarker::new() else {
        return;
    };
    let root = (host.root_generation == event.root_generation)
        .then(|| host.root_controller.as_ref()?.load())
        .flatten();
    let Some(root) = root.filter(|root| root.presentedViewController().is_none()) else {
        completed.write(ScanCompleted {
            ticket,
            result: Err(event.copy.unavailable.clone()),
        });
        return;
    };
    let setup = match CaptureSetup::try_from(&event.copy) {
        Ok(setup) => setup,
        Err(message) => {
            completed.write(ScanCompleted {
                ticket,
                result: Err(message),
            });
            return;
        }
    };
    let on_closed = Arc::new(closed_sender.callback(|closed| closed));
    let controller = Retained::<ScannerController>::from(ScannerControllerSpec {
        marker,
        ticket_id: event.ticket_id,
        root_generation: event.root_generation,
        capture: Some(Capture {
            session: setup.session.clone(),
            preview: setup.preview,
        }),
        message: &event.copy.title,
        copy: &event.copy,
        on_closed,
    });
    unsafe {
        setup.output.setMetadataObjectsDelegate_queue(
            Some(ProtocolObject::from_ref(&*controller)),
            Some(DispatchQueue::main()),
        );
        let types = NSArray::from_slice(&[AVMetadataObjectTypeQRCode]);
        setup.output.setMetadataObjectTypes(Some(&types));
        setup.session.startRunning();
    }
    controller.setModalPresentationStyle(UIModalPresentationStyle::FullScreen);
    host.active = Some(event.ticket_id);
    host.controller = Some(controller.clone());
    root.presentViewController_animated_completion(&controller, true, None);
}
