use bevy_ecs::entity::Entity;
use block2::RcBlock;
use dioxus::mobile::tao::platform::ios::WindowExtIOS;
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
use objc2_ui_kit::{UIModalPresentationStyle, UIViewController};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

use super::controller::{Capture, ScannerHost, new_controller, report, stop_capture};
use crate::connection::{ScanRequest, ScanTicket};
use crate::runtime::RuntimeHandle;

pub struct ScannerSupport(Option<String>);

impl ScannerSupport {
    pub fn detect(request: &ScanRequest) -> Self {
        if !request.permitted() {
            return Self(Some(translate("mobile-qr-camera-unavailable")));
        }
        let Some(media_type) = (unsafe { AVMediaTypeVideo }) else {
            return Self(Some(translate("mobile-qr-camera-unavailable")));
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
            None => Self(Some(translate("mobile-qr-camera-unavailable"))),
        }
    }

    pub fn unavailable(self) -> Option<String> {
        self.0
    }
}

impl ScanRequest {
    pub(crate) fn install_host(window: &dioxus::mobile::DesktopContext, runtime: RuntimeHandle) {
        let generation = ScannerHost::next_root_generation();
        let controller: *mut UIViewController = window.window.ui_view_controller().cast();
        let displaced = ScannerHost::with_mut(|host| {
            host.root_controller = controller;
            host.root_generation = generation;
            host.active = None;
            host.requesting = None;
            host.runtime = Some(runtime);
            host.controller.take()
        });
        if let Some(previous) = displaced {
            stop_capture(&previous);
            previous.dismissViewControllerAnimated_completion(false, None);
        }
    }

    pub(crate) fn open_with_ticket(
        &self,
        source: Entity,
        ticket: ScanTicket,
    ) -> Result<(), String> {
        if !self.permitted() {
            return Err(translate("mobile-qr-camera-unavailable"));
        }
        let (busy, root_generation) = ScannerHost::with(|host| {
            (
                host.active.is_some() || host.requesting.is_some(),
                host.root_generation,
            )
        });
        if busy {
            return Ok(());
        }
        let marker = MainThreadMarker::new()
            .ok_or_else(|| "QR scanner must be opened from the main thread.".to_string())?;
        let media_type =
            unsafe { AVMediaTypeVideo }.ok_or_else(|| translate("mobile-qr-camera-unavailable"))?;

        match unsafe { AVCaptureDevice::authorizationStatusForMediaType(media_type) } {
            AVAuthorizationStatus::Authorized => present(marker, source, ticket, root_generation),
            AVAuthorizationStatus::Denied | AVAuthorizationStatus::Restricted => {
                present_denied(marker, source, ticket, root_generation)
            }
            _ => request_permission(media_type, source, ticket, root_generation),
        }
    }
}

fn request_permission(
    media_type: &'static objc2_av_foundation::AVMediaType,
    source: Entity,
    ticket: ScanTicket,
    root_generation: u64,
) -> Result<(), String> {
    ScannerHost::with_mut(|host| host.requesting = Some(ticket));
    let handler = RcBlock::new(move |granted: Bool| {
        DispatchQueue::main().exec_async(move || {
            let current = ScannerHost::with_mut(|host| {
                if host.requesting != Some(ticket) || host.root_generation != root_generation {
                    return false;
                }
                host.requesting = None;
                true
            });
            if !current {
                return;
            }
            let Some(marker) = MainThreadMarker::new() else {
                return;
            };
            let outcome = if granted.as_bool() {
                present(marker, source, ticket, root_generation)
            } else {
                present_denied(marker, source, ticket, root_generation)
            };
            if let Err(message) = outcome {
                report(ticket, Err(message));
            }
        });
    });
    unsafe {
        AVCaptureDevice::requestAccessForMediaType_completionHandler(media_type, &handler);
    }
    Ok(())
}

fn present_denied(
    marker: MainThreadMarker,
    source: Entity,
    ticket: ScanTicket,
    root_generation: u64,
) -> Result<(), String> {
    let root = current_root(root_generation)?;
    let controller = new_controller(
        marker,
        source,
        ticket,
        root_generation,
        None,
        &translate("mobile-qr-denied"),
    );
    controller.setModalPresentationStyle(UIModalPresentationStyle::FullScreen);
    ScannerHost::with_mut(|host| {
        host.active = Some(ticket);
        host.controller = Some(controller.clone());
    });
    root.presentViewController_animated_completion(&controller, true, None);
    Ok(())
}

fn present(
    marker: MainThreadMarker,
    source: Entity,
    ticket: ScanTicket,
    root_generation: u64,
) -> Result<(), String> {
    let root = current_root(root_generation)?;
    let media_type =
        unsafe { AVMediaTypeVideo }.ok_or_else(|| translate("mobile-qr-camera-unavailable"))?;
    let device = unsafe { AVCaptureDevice::defaultDeviceWithMediaType(media_type) }
        .ok_or_else(|| translate("mobile-qr-camera-unavailable"))?;
    let input =
        unsafe { AVCaptureDeviceInput::deviceInputWithDevice_error(&device) }.map_err(|error| {
            translate_with(
                "mobile-qr-camera-failed",
                &[("error", TranslationValue::String(&error.to_string()))],
            )
        })?;
    let session = unsafe { AVCaptureSession::new() };
    if !unsafe { session.canAddInput(&input) } {
        return Err(translate("mobile-qr-camera-input-unavailable"));
    }
    unsafe { session.addInput(&input) };
    let output = unsafe { AVCaptureMetadataOutput::new() };
    if !unsafe { session.canAddOutput(&output) } {
        return Err(translate("mobile-qr-unsupported-device"));
    }
    unsafe { session.addOutput(&output) };
    let preview = unsafe { AVCaptureVideoPreviewLayer::layerWithSession(&session) };
    if let Some(gravity) = unsafe { AVLayerVideoGravityResizeAspectFill } {
        unsafe { preview.setVideoGravity(gravity) };
    }
    let controller = new_controller(
        marker,
        source,
        ticket,
        root_generation,
        Some(Capture {
            session: session.clone(),
            preview,
        }),
        &translate("mobile-qr-title"),
    );
    unsafe {
        output.setMetadataObjectsDelegate_queue(
            Some(ProtocolObject::from_ref(&*controller)),
            Some(DispatchQueue::main()),
        );
        let types = NSArray::from_slice(&[AVMetadataObjectTypeQRCode]);
        output.setMetadataObjectTypes(Some(&types));
        session.startRunning();
    }
    controller.setModalPresentationStyle(UIModalPresentationStyle::FullScreen);
    ScannerHost::with_mut(|host| {
        host.active = Some(ticket);
        host.controller = Some(controller.clone());
    });
    root.presentViewController_animated_completion(&controller, true, None);
    Ok(())
}

fn current_root(root_generation: u64) -> Result<Retained<UIViewController>, String> {
    ScannerHost::with(|host| {
        if host.root_generation != root_generation {
            return None;
        }
        unsafe { Retained::retain(host.root_controller) }
    })
    .ok_or_else(|| translate("mobile-qr-unavailable"))
}
