use std::cell::Cell;

use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_av_foundation::{
    AVCaptureConnection, AVCaptureMetadataOutput, AVCaptureMetadataOutputObjectsDelegate,
    AVCaptureSession, AVCaptureSessionRuntimeErrorNotification, AVCaptureVideoPreviewLayer,
    AVMetadataMachineReadableCodeObject, AVMetadataObject,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSArray, NSDictionary, NSNotification, NSNotificationCenter, NSString, NSURL,
};
use objc2_ui_kit::{
    NSTextAlignment, UIApplication, UIApplicationOpenSettingsURLString, UIButton, UIButtonType,
    UIColor, UIControlEvents, UIControlState, UIFont, UILabel, UIViewController,
};

use crate::qr::{QrClosedCallback, QrScanResult, QrScannerCopy, QrSessionClosed};

pub(super) struct ScannerIvars {
    ticket_id: u64,
    root_generation: u64,
    capture: Option<Capture>,
    session_error: String,
    closed: Cell<bool>,
    on_closed: QrClosedCallback,
    title: Retained<UILabel>,
    cancel: Retained<UIButton>,
    settings: Retained<UIButton>,
}

pub(super) struct Capture {
    pub(super) session: Retained<AVCaptureSession>,
    pub(super) preview: Retained<AVCaptureVideoPreviewLayer>,
}

pub(super) struct ScannerControllerSpec<'a> {
    pub(super) marker: MainThreadMarker,
    pub(super) ticket_id: u64,
    pub(super) root_generation: u64,
    pub(super) capture: Option<Capture>,
    pub(super) message: &'a str,
    pub(super) copy: &'a QrScannerCopy,
    pub(super) on_closed: QrClosedCallback,
}

#[derive(Clone, Copy)]
pub(super) struct CaptureStopped;

#[derive(Clone, Copy)]
struct ScannerClosed;

define_class!(
    #[unsafe(super(UIViewController))]
    #[thread_kind = MainThreadOnly]
    #[name = "VmuxQrScannerController"]
    #[ivars = ScannerIvars]
    pub(super) struct ScannerController;

    impl ScannerController {
        #[unsafe(method(viewDidLoad))]
        fn view_did_load(&self) {
            unsafe {
                let _: () = msg_send![super(self), viewDidLoad];
            }
            let Some(view) = self.view() else { return };
            view.setBackgroundColor(Some(&UIColor::blackColor()));
            match &self.ivars().capture {
                Some(capture) => view.layer().addSublayer(&capture.preview),
                None => view.addSubview(&self.ivars().settings),
            }
            view.addSubview(&self.ivars().title);
            view.addSubview(&self.ivars().cancel);
        }

        #[unsafe(method(viewDidLayoutSubviews))]
        fn view_did_layout_subviews(&self) {
            unsafe {
                let _: () = msg_send![super(self), viewDidLayoutSubviews];
            }
            let Some(view) = self.view() else { return };
            let bounds = view.bounds();
            let safe = view.safeAreaInsets();
            let width = (bounds.size.width - 64.0).max(0.0);
            if let Some(capture) = &self.ivars().capture {
                capture.preview.setFrame(bounds);
            }
            let title_top = if self.ivars().capture.is_some() {
                safe.top + 54.0
            } else {
                (bounds.size.height * 0.32).max(safe.top + 54.0)
            };
            let title_height = if self.ivars().capture.is_some() {
                56.0
            } else {
                140.0
            };
            self.ivars().title.setFrame(CGRect::new(
                CGPoint::new(32.0, title_top),
                CGSize::new(width, title_height),
            ));
            self.ivars().cancel.setFrame(CGRect::new(
                CGPoint::new(18.0, safe.top + 8.0),
                CGSize::new(76.0, 40.0),
            ));
            if self.ivars().capture.is_none() {
                self.ivars().settings.setFrame(CGRect::new(
                    CGPoint::new(32.0, title_top + title_height + 24.0),
                    CGSize::new(width, 48.0),
                ));
            }
        }

        #[unsafe(method(cancel))]
        fn cancel(&self) {
            let ticket_id = self.ivars().ticket_id;
            let _ = ScannerClosed::from((
                self,
                QrScanResult {
                    ticket_id,
                    ..Default::default()
                },
            ));
        }

        #[unsafe(method(openSettings))]
        fn open_settings(&self) {
            let ticket_id = self.ivars().ticket_id;
            if let Some(marker) = MainThreadMarker::new()
                && let Some(url) = unsafe { NSURL::URLWithString(UIApplicationOpenSettingsURLString) }
            {
                unsafe {
                    UIApplication::sharedApplication(marker)
                        .openURL_options_completionHandler(&url, &NSDictionary::new(), None);
                }
            }
            let _ = ScannerClosed::from((
                self,
                QrScanResult {
                    ticket_id,
                    ..Default::default()
                },
            ));
        }

        #[unsafe(method(sessionRuntimeError:))]
        fn session_runtime_error(&self, _notification: &NSNotification) {
            let ticket_id = self.ivars().ticket_id;
            let root_generation = self.ivars().root_generation;
            let message = self.ivars().session_error.clone();
            let on_closed = self.ivars().on_closed.clone();
            DispatchQueue::main().exec_async(move || {
                on_closed(QrSessionClosed {
                    ticket_id,
                    root_generation,
                    dismiss: true,
                    result: QrScanResult {
                        ticket_id,
                        payload: None,
                        error: Some(message),
                    },
                });
            });
        }
    }

    unsafe impl NSObjectProtocol for ScannerController {}

    unsafe impl AVCaptureMetadataOutputObjectsDelegate for ScannerController {
        #[unsafe(method(captureOutput:didOutputMetadataObjects:fromConnection:))]
        fn capture_output(
            &self,
            _output: &AVCaptureMetadataOutput,
            metadata_objects: &NSArray<AVMetadataObject>,
            _connection: &AVCaptureConnection,
        ) {
            for object in metadata_objects {
                let Some(code) = object.downcast_ref::<AVMetadataMachineReadableCodeObject>()
                else {
                    continue;
                };
                let Some(value) = (unsafe { code.stringValue() }) else {
                    continue;
                };
                let ticket_id = self.ivars().ticket_id;
                let _ = ScannerClosed::from((
                    self,
                    QrScanResult {
                        ticket_id,
                        payload: Some(value.to_string()),
                        error: None,
                    },
                ));
                return;
            }
        }
    }
);

impl From<ScannerControllerSpec<'_>> for Retained<ScannerController> {
    fn from(spec: ScannerControllerSpec<'_>) -> Self {
        let denied = spec.capture.is_none();
        let title = UILabel::initWithFrame(UILabel::alloc(spec.marker), CGRect::ZERO);
        title.setText(Some(&NSString::from_str(spec.message)));
        unsafe {
            title.setTextColor(Some(&UIColor::whiteColor()));
            title.setFont(Some(&UIFont::boldSystemFontOfSize(17.0)));
        }
        title.setTextAlignment(NSTextAlignment(1));
        title.setNumberOfLines(if denied { 0 } else { 2 });

        let cancel = UIButton::buttonWithType(UIButtonType::System, spec.marker);
        cancel.setTitle_forState(
            Some(&NSString::from_str(&spec.copy.cancel)),
            UIControlState::Normal,
        );
        cancel.setTitleColor_forState(Some(&UIColor::whiteColor()), UIControlState::Normal);
        cancel.setBackgroundColor(Some(&UIColor::colorWithWhite_alpha(0.0, 0.45)));
        cancel.layer().setCornerRadius(16.0);

        let settings = UIButton::buttonWithType(UIButtonType::System, spec.marker);
        settings.setTitle_forState(
            Some(&NSString::from_str(&spec.copy.open_settings)),
            UIControlState::Normal,
        );
        settings.setTitleColor_forState(Some(&UIColor::blackColor()), UIControlState::Normal);
        settings.setBackgroundColor(Some(&UIColor::whiteColor()));
        settings.layer().setCornerRadius(16.0);

        let this = ScannerController::alloc(spec.marker).set_ivars(ScannerIvars {
            ticket_id: spec.ticket_id,
            root_generation: spec.root_generation,
            capture: spec.capture,
            session_error: spec.copy.session_error.clone(),
            closed: Cell::new(false),
            on_closed: spec.on_closed,
            title,
            cancel,
            settings,
        });
        let this: Self = unsafe { msg_send![super(this), init] };
        unsafe {
            this.ivars().cancel.addTarget_action_forControlEvents(
                Some(&*this),
                sel!(cancel),
                UIControlEvents::TouchUpInside,
            );
            this.ivars().settings.addTarget_action_forControlEvents(
                Some(&*this),
                sel!(openSettings),
                UIControlEvents::TouchUpInside,
            );
            if let Some(capture) = &this.ivars().capture {
                NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                    &*this,
                    sel!(sessionRuntimeError:),
                    Some(AVCaptureSessionRuntimeErrorNotification),
                    Some(&capture.session),
                );
            }
        }
        this
    }
}

impl From<&ScannerController> for CaptureStopped {
    fn from(controller: &ScannerController) -> Self {
        if let Some(capture) = &controller.ivars().capture {
            unsafe {
                NSNotificationCenter::defaultCenter().removeObserver(controller);
                capture.session.stopRunning();
            }
        }
        Self
    }
}

impl From<(&ScannerController, QrScanResult)> for ScannerClosed {
    fn from((controller, result): (&ScannerController, QrScanResult)) -> Self {
        if controller.ivars().closed.replace(true) {
            return Self;
        }
        let ticket_id = controller.ivars().ticket_id;
        let root_generation = controller.ivars().root_generation;
        let on_closed = controller.ivars().on_closed.clone();
        let _ = CaptureStopped::from(controller);
        controller.dismissViewControllerAnimated_completion(true, None);
        on_closed(QrSessionClosed {
            ticket_id,
            root_generation,
            dismiss: false,
            result,
        });
        Self
    }
}
