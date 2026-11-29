use std::cell::{Cell, RefCell};
use std::ptr;

use bevy_ecs::entity::Entity;
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_av_foundation::{
    AVCaptureMetadataOutput, AVCaptureMetadataOutputObjectsDelegate, AVCaptureSession,
    AVCaptureSessionRuntimeErrorNotification, AVCaptureVideoPreviewLayer,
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
use vmux_ecs::EntityTarget;
use vmux_ui::i18n::translate;

use crate::connection::{ActiveScan, CancelScan, ScanCompleted, ScanTicket};
use crate::runtime::RuntimeHandle;

pub(super) struct ScannerHost {
    pub(super) root_controller: *mut UIViewController,
    pub(super) root_generation: u64,
    pub(super) active: Option<ScanTicket>,
    pub(super) controller: Option<Retained<ScannerController>>,
    pub(super) requesting: Option<ScanTicket>,
    pub(super) runtime: Option<RuntimeHandle>,
}

impl ScannerHost {
    const fn empty() -> Self {
        Self {
            root_controller: ptr::null_mut(),
            root_generation: 0,
            active: None,
            controller: None,
            requesting: None,
            runtime: None,
        }
    }

    pub(super) fn with<R>(f: impl FnOnce(&Self) -> R) -> R {
        thread_local! {
            static HOST: RefCell<ScannerHost> = const { RefCell::new(ScannerHost::empty()) };
        }
        HOST.with_borrow(f)
    }

    pub(super) fn with_mut<R>(f: impl FnOnce(&mut Self) -> R) -> R {
        thread_local! {
            static HOST: RefCell<ScannerHost> = const { RefCell::new(ScannerHost::empty()) };
        }
        HOST.with_borrow_mut(f)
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
    ticket: ScanTicket,
    root_generation: u64,
    capture: Option<Capture>,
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
    #[ivars = (EntityTarget<ActiveScan>, ScannerIvars)]
    pub(super) struct ScannerController;

    impl ScannerController {
        #[unsafe(method(viewDidLoad))]
        fn view_did_load(&self) {
            unsafe {
                let _: () = msg_send![super(self), viewDidLoad];
            }
            let Some(view) = self.view() else { return };
            view.setBackgroundColor(Some(&UIColor::blackColor()));
            match &self.ivars().1.capture {
                Some(capture) => view.layer().addSublayer(&capture.preview),
                None => view.addSubview(&self.ivars().1.settings),
            }
            view.addSubview(&self.ivars().1.title);
            view.addSubview(&self.ivars().1.cancel);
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
            if let Some(capture) = &self.ivars().1.capture {
                capture.preview.setFrame(bounds);
            }
            let title_top = if self.ivars().1.capture.is_some() {
                safe.top + 54.0
            } else {
                (bounds.size.height * 0.32).max(safe.top + 54.0)
            };
            let title_height = if self.ivars().1.capture.is_some() {
                56.0
            } else {
                140.0
            };
            self.ivars().1.title.setFrame(CGRect::new(
                CGPoint::new(32.0, title_top),
                CGSize::new(width, title_height),
            ));
            self.ivars().1.cancel.setFrame(CGRect::new(
                CGPoint::new(18.0, safe.top + 8.0),
                CGSize::new(76.0, 40.0),
            ));
            if self.ivars().1.capture.is_none() {
                self.ivars().1.settings.setFrame(CGRect::new(
                    CGPoint::new(32.0, title_top + title_height + 24.0),
                    CGSize::new(width, 48.0),
                ));
            }
        }

        #[unsafe(method(cancel))]
        fn cancel(&self) {
            close_controller(self, None);
        }

        #[unsafe(method(openSettings))]
        fn open_settings(&self) {
            let Some(marker) = MainThreadMarker::new() else {
                return;
            };
            let Some(url) = (unsafe { NSURL::URLWithString(UIApplicationOpenSettingsURLString) })
            else {
                return;
            };
            unsafe {
                UIApplication::sharedApplication(marker)
                    .openURL_options_completionHandler(&url, &NSDictionary::new(), None);
            }
            close_controller(self, None);
        }

        #[unsafe(method(sessionRuntimeError:))]
        fn session_runtime_error(&self, _notification: &NSNotification) {
            close_controller(self, Some(Err(translate("mobile-qr-session-error"))));
        }
    }

    unsafe impl NSObjectProtocol for ScannerController {}

    unsafe impl AVCaptureMetadataOutputObjectsDelegate for ScannerController {
        #[unsafe(method(captureOutput:didOutputMetadataObjects:fromConnection:))]
        fn capture_output(
            &self,
            _output: &AVCaptureMetadataOutput,
            metadata_objects: &NSArray<AVMetadataObject>,
            _connection: &objc2_av_foundation::AVCaptureConnection,
        ) {
            for object in metadata_objects {
                let Some(code) = object.downcast_ref::<AVMetadataMachineReadableCodeObject>()
                else {
                    continue;
                };
                let Some(value) = (unsafe { code.stringValue() }) else {
                    continue;
                };
                close_controller(self, Some(Ok(value.to_string())));
                return;
            }
        }
    }
);

pub(super) fn new_controller(
    marker: MainThreadMarker,
    source: Entity,
    ticket: ScanTicket,
    root_generation: u64,
    capture: Option<Capture>,
    message: &str,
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
        Some(&NSString::from_str(&translate("mobile-qr-cancel"))),
        UIControlState::Normal,
    );
    cancel.setTitleColor_forState(Some(&UIColor::whiteColor()), UIControlState::Normal);
    cancel.setBackgroundColor(Some(&UIColor::colorWithWhite_alpha(0.0, 0.45)));
    cancel.layer().setCornerRadius(16.0);

    let settings = UIButton::buttonWithType(UIButtonType::System, marker);
    settings.setTitle_forState(
        Some(&NSString::from_str(&translate("mobile-qr-open-settings"))),
        UIControlState::Normal,
    );
    settings.setTitleColor_forState(Some(&UIColor::blackColor()), UIControlState::Normal);
    settings.setBackgroundColor(Some(&UIColor::whiteColor()));
    settings.layer().setCornerRadius(16.0);

    let this = ScannerController::alloc(marker).set_ivars((
        EntityTarget::new(source),
        ScannerIvars {
            ticket,
            root_generation,
            capture,
            title,
            cancel,
            settings,
        },
    ));
    let this: Retained<ScannerController> = unsafe { msg_send![super(this), init] };
    bind_controller(&this);
    this
}

fn bind_controller(controller: &ScannerController) {
    unsafe {
        controller
            .ivars()
            .1
            .cancel
            .addTarget_action_forControlEvents(
                Some(controller),
                sel!(cancel),
                UIControlEvents::TouchUpInside,
            );
        controller
            .ivars()
            .1
            .settings
            .addTarget_action_forControlEvents(
                Some(controller),
                sel!(openSettings),
                UIControlEvents::TouchUpInside,
            );
        if let Some(capture) = &controller.ivars().1.capture {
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
    if let Some(capture) = &controller.ivars().1.capture {
        unsafe {
            NSNotificationCenter::defaultCenter().removeObserver(controller);
            capture.session.stopRunning();
        }
    }
}

fn close_controller(controller: &ScannerController, result: Option<Result<String, String>>) {
    let ticket = controller.ivars().1.ticket;
    let root_generation = controller.ivars().1.root_generation;
    let deliver = ScannerHost::with_mut(|host| {
        if host.active != Some(ticket) {
            return false;
        }
        host.active = None;
        host.controller = None;
        host.root_generation == root_generation
    });
    stop_capture(controller);
    if deliver && let Some(result) = result {
        report(ticket, result);
    }
    controller.dismissViewControllerAnimated_completion(true, None);
}

pub(super) fn report(ticket: ScanTicket, result: Result<String, String>) {
    ScannerHost::with(|host| {
        let Some(runtime) = host.runtime.as_ref() else {
            return;
        };
        runtime.send(ScanCompleted { ticket, result });
    });
}

impl CancelScan {
    pub(crate) fn cancel_native() {
        let displaced = ScannerHost::with_mut(|host| {
            host.active = None;
            host.requesting = None;
            host.controller.take()
        });
        if let Some(previous) = displaced {
            stop_capture(&previous);
            previous.dismissViewControllerAnimated_completion(true, None);
        }
    }
}
