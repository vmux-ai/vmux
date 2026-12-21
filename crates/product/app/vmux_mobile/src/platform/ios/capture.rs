use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2::runtime::{Bool, ProtocolObject};
use objc2_av_foundation::{
    AVCaptureDevice, AVCaptureDeviceInput, AVCaptureMetadataOutput, AVCaptureSession,
    AVCaptureVideoPreviewLayer, AVLayerVideoGravityResizeAspectFill, AVMediaType, AVMediaTypeVideo,
    AVMetadataObjectTypeQRCode,
};
use objc2_foundation::NSArray;
use objc2_ui_kit::UIModalPresentationStyle;

use super::controller::{Capture, ScannerController, ScannerHost};
use crate::qr::{QrScanResult, QrScannerCopy};

pub(super) struct PermissionFlow(pub(super) CaptureFlow);

impl PermissionFlow {
    pub(super) fn request(self, media_type: &'static AVMediaType) -> Result<(), String> {
        let CaptureFlow {
            ticket_id,
            root_generation,
            copy,
        } = self.0;
        ScannerHost::with_mut(|host| host.requesting = Some(ticket_id));
        let handler = RcBlock::new(move |granted: Bool| {
            let copy = copy.clone();
            DispatchQueue::main().exec_async(move || {
                let current = ScannerHost::with_mut(|host| {
                    if host.requesting != Some(ticket_id) || host.root_generation != root_generation
                    {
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
                let flow = CaptureFlow {
                    ticket_id,
                    root_generation,
                    copy,
                };
                let outcome = if granted.as_bool() {
                    flow.present(marker)
                } else {
                    flow.present_denied(marker)
                };
                if let Err(message) = outcome {
                    ScannerHost::report(QrScanResult::error(ticket_id, message));
                }
            });
        });
        unsafe {
            AVCaptureDevice::requestAccessForMediaType_completionHandler(media_type, &handler);
        }
        Ok(())
    }
}

pub(super) struct CaptureFlow {
    pub(super) ticket_id: u64,
    pub(super) root_generation: u64,
    pub(super) copy: QrScannerCopy,
}

impl CaptureFlow {
    pub(super) fn present_denied(self, marker: MainThreadMarker) -> Result<(), String> {
        let root =
            ScannerHost::with(|host| host.root(self.root_generation, &self.copy.unavailable))?;
        let message = self.copy.denied_message();
        let controller = ScannerController::new(
            marker,
            self.ticket_id,
            self.root_generation,
            None,
            &message,
            &self.copy,
        );
        controller.setModalPresentationStyle(UIModalPresentationStyle::FullScreen);
        ScannerHost::with_mut(|host| {
            host.active = Some(self.ticket_id);
            host.controller = Some(controller.clone());
        });
        root.presentViewController_animated_completion(&controller, true, None);
        Ok(())
    }

    pub(super) fn present(self, marker: MainThreadMarker) -> Result<(), String> {
        let root =
            ScannerHost::with(|host| host.root(self.root_generation, &self.copy.unavailable))?;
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
            host.active = Some(self.ticket_id);
            host.controller = Some(controller.clone());
        });
        root.presentViewController_animated_completion(&controller, true, None);
        Ok(())
    }
}
