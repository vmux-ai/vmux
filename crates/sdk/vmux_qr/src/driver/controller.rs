use std::cell::{Cell, RefCell};

use dispatch2::DispatchQueue;
use objc2::rc::{Retained, Weak};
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

use crate::{QrResultCallback, QrScanResult, QrScannerCopy};

pub(super) struct ScannerHost {
    pub(super) root_controller: Option<Weak<UIViewController>>,
    pub(super) root_generation: u64,
    pub(super) active: Option<u64>,
    pub(super) controller: Option<Retained<ScannerController>>,
    pub(super) requesting: Option<u64>,
    pub(super) on_result: Option<QrResultCallback>,
}

impl ScannerHost {
    const fn empty() -> Self {
        Self {
            root_controller: None,
            root_generation: 0,
            active: None,
            controller: None,
            requesting: None,
            on_result: None,
        }
    }

    fn with_cell<R>(f: impl FnOnce(&RefCell<Self>) -> R) -> R {
        thread_local! {
            static HOST: RefCell<ScannerHost> = const { RefCell::new(ScannerHost::empty()) };
        }
        HOST.with(f)
    }

    pub(super) fn with<R>(f: impl FnOnce(&Self) -> R) -> R {
        Self::with_cell(|cell| f(&cell.borrow()))
    }

    pub(super) fn with_mut<R>(f: impl FnOnce(&mut Self) -> R) -> R {
        Self::with_cell(|cell| f(&mut cell.borrow_mut()))
    }

    pub(super) fn root(
        &self,
        generation: u64,
        unavailable: &str,
    ) -> Result<Retained<UIViewController>, String> {
        let root = (self.root_generation == generation)
            .then(|| self.root_controller.as_ref()?.load())
            .flatten()
            .ok_or_else(|| unavailable.to_string())?;
        if root.presentedViewController().is_some() {
            return Err(unavailable.to_string());
        }
        Ok(root)
    }

    pub(super) fn next_root_generation() -> u64 {
        thread_local! {
            static NEXT_ROOT_GENERATION: Cell<u64> = const { Cell::new(0) };
        }
        NEXT_ROOT_GENERATION.with(|cell| {
            let next = cell.get().wrapping_add(1).max(1);
            cell.set(next);
            next
        })
    }
}

pub(super) struct ScannerIvars {
    ticket_id: u64,
    root_generation: u64,
    capture: Option<Capture>,
    session_error: String,
    title: Retained<UILabel>,
    cancel: Retained<UIButton>,
    settings: Retained<UIButton>,
}

pub(super) struct Capture {
    pub(super) session: Retained<AVCaptureSession>,
    pub(super) preview: Retained<AVCaptureVideoPreviewLayer>,
}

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
            close_controller(self, QrScanResult::canceled(ticket_id));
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
            close_controller(self, QrScanResult::canceled(ticket_id));
        }

        #[unsafe(method(sessionRuntimeError:))]
        fn session_runtime_error(&self, _notification: &NSNotification) {
            let ticket_id = self.ivars().ticket_id;
            let message = self.ivars().session_error.clone();
            DispatchQueue::main().exec_async(move || {
                let controller = ScannerHost::with(|host| {
                    if host.active != Some(ticket_id) {
                        return None;
                    }
                    host.controller.clone()
                });
                if let Some(controller) = controller {
                    close_controller(&controller, QrScanResult::error(ticket_id, message));
                }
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
                close_controller(self, QrScanResult::payload(ticket_id, value.to_string()));
                return;
            }
        }
    }
);

pub(super) fn new_controller(
    marker: MainThreadMarker,
    ticket_id: u64,
    root_generation: u64,
    capture: Option<Capture>,
    message: &str,
    copy: &QrScannerCopy,
) -> Retained<ScannerController> {
    let denied = capture.is_none();
    let title = UILabel::initWithFrame(UILabel::alloc(marker), CGRect::ZERO);
    title.setText(Some(&NSString::from_str(message)));
    unsafe {
        title.setTextColor(Some(&UIColor::whiteColor()));
        title.setFont(Some(&UIFont::boldSystemFontOfSize(17.0)));
    }
    title.setTextAlignment(NSTextAlignment(1));
    title.setNumberOfLines(if denied { 0 } else { 2 });

    let cancel = UIButton::buttonWithType(UIButtonType::System, marker);
    cancel.setTitle_forState(
        Some(&NSString::from_str(&copy.cancel)),
        UIControlState::Normal,
    );
    cancel.setTitleColor_forState(Some(&UIColor::whiteColor()), UIControlState::Normal);
    cancel.setBackgroundColor(Some(&UIColor::colorWithWhite_alpha(0.0, 0.45)));
    cancel.layer().setCornerRadius(16.0);

    let settings = UIButton::buttonWithType(UIButtonType::System, marker);
    settings.setTitle_forState(
        Some(&NSString::from_str(&copy.open_settings)),
        UIControlState::Normal,
    );
    settings.setTitleColor_forState(Some(&UIColor::blackColor()), UIControlState::Normal);
    settings.setBackgroundColor(Some(&UIColor::whiteColor()));
    settings.layer().setCornerRadius(16.0);

    let this = ScannerController::alloc(marker).set_ivars(ScannerIvars {
        ticket_id,
        root_generation,
        capture,
        session_error: copy.session_error.clone(),
        title,
        cancel,
        settings,
    });
    let this: Retained<ScannerController> = unsafe { msg_send![super(this), init] };
    bind_controller(&this);
    this
}

fn bind_controller(controller: &ScannerController) {
    unsafe {
        controller.ivars().cancel.addTarget_action_forControlEvents(
            Some(controller),
            sel!(cancel),
            UIControlEvents::TouchUpInside,
        );
        controller
            .ivars()
            .settings
            .addTarget_action_forControlEvents(
                Some(controller),
                sel!(openSettings),
                UIControlEvents::TouchUpInside,
            );
        if let Some(capture) = &controller.ivars().capture {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                controller,
                sel!(sessionRuntimeError:),
                Some(AVCaptureSessionRuntimeErrorNotification),
                Some(&capture.session),
            );
        }
    }
}

pub(super) fn stop_capture(controller: &ScannerController) {
    if let Some(capture) = &controller.ivars().capture {
        unsafe {
            NSNotificationCenter::defaultCenter().removeObserver(controller);
            capture.session.stopRunning();
        }
    }
}

fn close_controller(controller: &ScannerController, result: QrScanResult) {
    let ticket_id = controller.ivars().ticket_id;
    let root_generation = controller.ivars().root_generation;
    let (deliver, _retained) = ScannerHost::with_mut(|host| {
        if host.active != Some(ticket_id) {
            return (false, None);
        }
        host.active = None;
        let retained = host.controller.take();
        (host.root_generation == root_generation, retained)
    });
    stop_capture(controller);
    if deliver {
        report(result);
    }
    controller.dismissViewControllerAnimated_completion(true, None);
}

pub(super) fn report(result: QrScanResult) {
    let callback = ScannerHost::with(|host| host.on_result.clone());
    if let Some(on_result) = callback {
        on_result(result);
    }
}
