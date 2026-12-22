use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureDevice, AVCaptureDeviceInput, AVCaptureMetadataOutput,
    AVCaptureSession, AVCaptureVideoPreviewLayer, AVLayerVideoGravityResizeAspectFill, AVMediaType,
    AVMediaTypeVideo, AVMetadataObjectTypeQRCode,
};
use objc2_foundation::NSArray;
use objc2_ui_kit::{UIModalPresentationStyle, UIViewController};

use super::QrScannerHost;
use super::controller::{Capture, ScannerController};
use crate::qr::{QrClosedCallback, QrPermissionCallback, QrPermissionResolved, QrScannerCopy};

pub(super) struct PermissionFlow(pub(super) CaptureFlow);

impl PermissionFlow {
    pub(super) fn begin(
        self,
        host: &mut QrScannerHost,
        permitted: bool,
        on_permission: QrPermissionCallback,
        on_closed: QrClosedCallback,
    ) -> Result<(), String> {
        if !permitted {
            return Err(self.0.copy.camera_unavailable);
        }
        if host.active.is_some() || host.requesting.is_some() {
            return Err(self.0.copy.unavailable);
        }
        let marker = MainThreadMarker::new()
            .ok_or_else(|| "QR scanner must be opened from the main thread.".to_string())?;
        let media_type =
            unsafe { AVMediaTypeVideo }.ok_or_else(|| self.0.copy.camera_unavailable.clone())?;
        match unsafe { AVCaptureDevice::authorizationStatusForMediaType(media_type) } {
            AVAuthorizationStatus::Authorized => self.0.present(host, marker, on_closed),
            AVAuthorizationStatus::Denied | AVAuthorizationStatus::Restricted => {
                self.0.present_denied(host, marker, on_closed)
            }
            _ => self.request(host, media_type, on_permission),
        }
    }

    fn request(
        self,
        host: &mut QrScannerHost,
        media_type: &'static AVMediaType,
        on_permission: QrPermissionCallback,
    ) -> Result<(), String> {
        let CaptureFlow {
            ticket_id,
            root_generation,
            copy,
        } = self.0;
        host.requesting = Some(ticket_id);
        let handler = RcBlock::new(move |granted: Bool| {
            let copy = copy.clone();
            let on_permission = on_permission.clone();
            DispatchQueue::main().exec_async(move || {
                on_permission(QrPermissionResolved {
                    ticket_id,
                    root_generation,
                    granted: granted.as_bool(),
                    copy,
                });
            });
        });
        unsafe {
            AVCaptureDevice::requestAccessForMediaType_completionHandler(media_type, &handler);
        }
        Ok(())
    }

    pub(super) fn resolve(
        host: &mut QrScannerHost,
        resolved: QrPermissionResolved,
        on_closed: QrClosedCallback,
    ) -> Result<(), String> {
        if host.requesting != Some(resolved.ticket_id)
            || host.root_generation != resolved.root_generation
        {
            return Ok(());
        }
        host.requesting = None;
        let Some(marker) = MainThreadMarker::new() else {
            return Ok(());
        };
        let flow = CaptureFlow {
            ticket_id: resolved.ticket_id,
            root_generation: resolved.root_generation,
            copy: resolved.copy,
        };
        if resolved.granted {
            flow.present(host, marker, on_closed)
        } else {
            flow.present_denied(host, marker, on_closed)
        }
    }
}

pub(super) struct CaptureFlow {
    pub(super) ticket_id: u64,
    pub(super) root_generation: u64,
    pub(super) copy: QrScannerCopy,
}

impl CaptureFlow {
    fn root(&self, host: &QrScannerHost) -> Result<Retained<UIViewController>, String> {
        let root = (host.root_generation == self.root_generation)
            .then(|| host.root_controller.as_ref()?.load())
            .flatten()
            .ok_or_else(|| self.copy.unavailable.clone())?;
        if root.presentedViewController().is_some() {
            return Err(self.copy.unavailable.clone());
        }
        Ok(root)
    }

    pub(super) fn present_denied(
        self,
        host: &mut QrScannerHost,
        marker: MainThreadMarker,
        on_closed: QrClosedCallback,
    ) -> Result<(), String> {
        let root = self.root(host)?;
        let message = self.copy.denied_message();
        let controller = ScannerController::new(
            marker,
            self.ticket_id,
            self.root_generation,
            None,
            &message,
            &self.copy,
            on_closed,
        );
        controller.setModalPresentationStyle(UIModalPresentationStyle::FullScreen);
        host.active = Some(self.ticket_id);
        host.controller = Some(controller.clone());
        root.presentViewController_animated_completion(&controller, true, None);
        Ok(())
    }

    pub(super) fn present(
        self,
        host: &mut QrScannerHost,
        marker: MainThreadMarker,
        on_closed: QrClosedCallback,
    ) -> Result<(), String> {
        let root = self.root(host)?;
        let media_type =
            unsafe { AVMediaTypeVideo }.ok_or_else(|| self.copy.camera_unavailable.clone())?;
        let device = unsafe { AVCaptureDevice::defaultDeviceWithMediaType(media_type) }
            .ok_or_else(|| self.copy.camera_unavailable.clone())?;
        let input = unsafe { AVCaptureDeviceInput::deviceInputWithDevice_error(&device) }
            .map_err(|error| self.copy.format_camera_failed(&error.to_string()))?;
        let session = unsafe { AVCaptureSession::new() };
        if !unsafe { session.canAddInput(&input) } {
            return Err(self.copy.camera_input_unavailable);
        }
        unsafe { session.addInput(&input) };
        let output = unsafe { AVCaptureMetadataOutput::new() };
        if !unsafe { session.canAddOutput(&output) } {
            return Err(self.copy.unsupported_device);
        }
        unsafe { session.addOutput(&output) };
        let supports_qr = unsafe {
            output
                .availableMetadataObjectTypes()
                .containsObject(AVMetadataObjectTypeQRCode)
        };
        if !supports_qr {
            return Err(self.copy.unsupported_device);
        }
        let preview = unsafe { AVCaptureVideoPreviewLayer::layerWithSession(&session) };
        if let Some(gravity) = unsafe { AVLayerVideoGravityResizeAspectFill } {
            unsafe { preview.setVideoGravity(gravity) };
        }
        let controller = ScannerController::new(
            marker,
            self.ticket_id,
            self.root_generation,
            Some(Capture {
                session: session.clone(),
                preview,
            }),
            &self.copy.title,
            &self.copy,
            on_closed,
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
        host.active = Some(self.ticket_id);
        host.controller = Some(controller.clone());
        root.presentViewController_animated_completion(&controller, true, None);
        Ok(())
    }
}
