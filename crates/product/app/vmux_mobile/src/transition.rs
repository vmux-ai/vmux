use std::ffi::c_void;

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{NonSendMut, Res};
#[cfg(target_os = "ios")]
use dioxus::mobile::tao::platform::ios::WindowExtIOS;
#[cfg(target_os = "ios")]
use dioxus::mobile::wry::WebViewExtIOS;
use vmux_ecs::channel::{AsyncChannelPlugin, ChannelSet, MessageSender};
use vmux_remote::client::{InvalidateSet, RuntimeHandle, SessionClosed, SessionOpened};

pub(crate) struct MobileTransitionPlugin;

impl BevyPlugin for MobileTransitionPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<platform::SheetHost>()
            .add_message::<SheetRootInstalled>()
            .add_plugins((
                AsyncChannelPlugin::message::<SheetDismissDue>(),
                AsyncChannelPlugin::message::<SheetDismissCompleted>(),
            ))
            .add_systems(
                PreUpdate,
                (
                    install_sheet,
                    dismiss_sheet,
                    finish_sheet,
                    close_sheet,
                    open_sheet,
                )
                    .chain()
                    .after(ChannelSet::Drain)
                    .after(InvalidateSet),
            );
    }
}

#[derive(Clone, Copy)]
struct RawHandle(*mut c_void);

unsafe impl Send for RawHandle {}

unsafe impl Sync for RawHandle {}

#[derive(Message, Clone, Copy)]
struct SheetRootInstalled {
    root_controller: RawHandle,
    root_view: RawHandle,
    web_view: RawHandle,
}

#[derive(Message, Clone, Copy)]
struct SheetDismissDue(u64);

#[derive(Message, Clone, Copy)]
struct SheetDismissCompleted(u64);

pub(crate) struct MobileSheetHost {
    #[cfg(target_os = "ios")]
    runtime: RuntimeHandle,
    #[cfg(not(target_os = "ios"))]
    _runtime: RuntimeHandle,
}

impl MobileSheetHost {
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
        let root_controller = window.window.ui_view_controller().cast();
        let root_view = window.window.ui_view().cast();
        let webview = window.webview.webview();
        let web: &objc2_ui_kit::UIView = &webview;
        let web_view = std::ptr::from_ref(web).cast_mut().cast();
        self.runtime.send(SheetRootInstalled {
            root_controller: RawHandle(root_controller),
            root_view: RawHandle(root_view),
            web_view: RawHandle(web_view),
        });
    }

    #[cfg(not(target_os = "ios"))]
    pub(crate) fn install(self, _: &dioxus::mobile::DesktopContext) {}
}

fn install_sheet(
    mut host: NonSendMut<platform::SheetHost>,
    mut installed: MessageReader<SheetRootInstalled>,
) {
    for event in installed.read() {
        unsafe {
            host.install(event.root_controller.0, event.root_view.0, event.web_view.0);
        }
    }
}

fn dismiss_sheet(
    mut host: NonSendMut<platform::SheetHost>,
    mut due: MessageReader<SheetDismissDue>,
    completed_sender: Res<MessageSender<SheetDismissCompleted>>,
) {
    for event in due.read() {
        host.dismiss(event.0, &completed_sender);
    }
}

fn finish_sheet(
    mut host: NonSendMut<platform::SheetHost>,
    mut completed: MessageReader<SheetDismissCompleted>,
) {
    for event in completed.read() {
        host.finish(event.0);
    }
}

fn open_sheet(mut host: NonSendMut<platform::SheetHost>, mut opened: MessageReader<SessionOpened>) {
    if opened.read().count() > 0 {
        host.open();
    }
}

fn close_sheet(
    mut host: NonSendMut<platform::SheetHost>,
    mut closed: MessageReader<SessionClosed>,
    due_sender: Res<MessageSender<SheetDismissDue>>,
    completed_sender: Res<MessageSender<SheetDismissCompleted>>,
) {
    if closed.read().count() > 0 {
        host.close(&due_sender, &completed_sender);
    }
}

#[cfg(target_os = "ios")]
mod platform {
    use std::ffi::c_void;
    use std::mem;

    use block2::RcBlock;
    use dispatch2::{DispatchQueue, DispatchTime};
    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_ui_kit::{
        UIModalPresentationStyle, UIModalTransitionStyle, UIView, UIViewAutoresizing,
        UIViewController,
    };
    use vmux_ecs::channel::MessageSender;

    use super::{SheetDismissCompleted, SheetDismissDue};

    const DISMISS_DELAY_NS: i64 = 48_000_000;

    struct SheetView<'a>(&'a UIView);

    impl SheetView<'_> {
        fn size_to(&self, parent: &UIView) {
            self.0.setFrame(parent.bounds());
            self.0.setAutoresizingMask(
                UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
            );
        }

        fn detach_from(&self, modal: &UIViewController, root_view: &UIView) {
            let snapshot = self.0.snapshotViewAfterScreenUpdates(false);
            self.0.removeFromSuperview();
            if let Some(snapshot) = snapshot {
                modal.setView(Some(&snapshot));
            } else if let Some(marker) = MainThreadMarker::new() {
                let placeholder = UIView::new(marker);
                Self(&placeholder).size_to(root_view);
                modal.setView(Some(&placeholder));
            } else {
                modal.setView(None);
            }
            self.size_to(root_view);
            root_view.addSubview(self.0);
        }

        fn modal_controller(&self) -> Option<Retained<UIViewController>> {
            let marker = MainThreadMarker::new()?;
            let controller = UIViewController::initWithNibName_bundle(
                UIViewController::alloc(marker),
                None,
                None,
            );
            controller.setView(Some(self.0));
            controller.setModalPresentationStyle(UIModalPresentationStyle::PageSheet);
            controller.setModalTransitionStyle(UIModalTransitionStyle::CoverVertical);
            controller.setModalInPresentation(true);
            if let Some(sheet) = controller.sheetPresentationController() {
                sheet.setPrefersGrabberVisible(true);
                sheet.setPreferredCornerRadius(24.0);
                sheet.setPrefersEdgeAttachedInCompactHeight(true);
            }
            Some(controller)
        }
    }

    struct MountedSheet {
        root_controller: Retained<UIViewController>,
        root_view: Retained<UIView>,
        web_view: Retained<UIView>,
        presented: Option<Retained<UIViewController>>,
        closing: Option<(Retained<UIViewController>, u64)>,
        reopen_after_close: bool,
        generation: u64,
    }

    impl MountedSheet {
        fn open(&mut self) {
            if self.closing.is_some() {
                self.reopen_after_close = true;
                return;
            }
            if self.presented.is_some() || self.root_controller.presentedViewController().is_some()
            {
                return;
            }
            let Some(modal) = SheetView(&self.web_view).modal_controller() else {
                return;
            };
            self.web_view.removeFromSuperview();
            SheetView(&self.web_view).size_to(&self.root_view);
            self.presented = Some(modal.clone());
            self.root_controller
                .presentViewController_animated_completion(&modal, true, None);
        }

        fn close(
            &mut self,
            due_sender: &MessageSender<SheetDismissDue>,
            completed_sender: &MessageSender<SheetDismissCompleted>,
        ) {
            if self.closing.is_some() {
                self.reopen_after_close = false;
                return;
            }
            let Some(modal) = self.presented.take() else {
                return;
            };
            SheetView(&self.web_view).detach_from(&modal, &self.root_view);
            self.generation = self.generation.wrapping_add(1).max(1);
            let generation = self.generation;
            self.closing = Some((modal, generation));
            self.reopen_after_close = false;
            let when = DispatchTime::NOW.time(DISMISS_DELAY_NS);
            let sender = due_sender.0.clone();
            if DispatchQueue::main()
                .after(when, move || {
                    let _ = sender.send(SheetDismissDue(generation));
                })
                .is_err()
            {
                self.dismiss(generation, completed_sender);
            }
        }

        fn dismiss(
            &mut self,
            generation: u64,
            completed_sender: &MessageSender<SheetDismissCompleted>,
        ) {
            let Some((modal, current)) = self.closing.as_ref() else {
                return;
            };
            if *current != generation {
                return;
            }
            let modal = modal.clone();
            if modal.presentingViewController().is_none() {
                self.finish(generation);
                return;
            }
            let sender = completed_sender.0.clone();
            let completion = RcBlock::new(move || {
                let _ = sender.send(SheetDismissCompleted(generation));
            });
            modal.dismissViewControllerAnimated_completion(true, Some(&completion));
        }

        fn finish(&mut self, generation: u64) {
            let matches = self
                .closing
                .as_ref()
                .is_some_and(|(_, current)| *current == generation);
            if !matches {
                return;
            }
            self.closing = None;
            if mem::take(&mut self.reopen_after_close) {
                self.open();
            }
        }
    }

    #[derive(Default)]
    pub(super) struct SheetHost {
        sheet: Option<MountedSheet>,
    }

    impl SheetHost {
        #[allow(clippy::missing_safety_doc)]
        pub(super) unsafe fn install(
            &mut self,
            root_controller: *mut c_void,
            root_view: *mut c_void,
            web_view: *mut c_void,
        ) {
            let controller: *mut UIViewController = root_controller.cast();
            let root: *mut UIView = root_view.cast();
            let web: *mut UIView = web_view.cast();
            let adopted = unsafe {
                (
                    Retained::retain(controller),
                    Retained::retain(root),
                    Retained::retain(web),
                )
            };
            let (Some(root_controller), Some(root_view), Some(web_view)) = adopted else {
                return;
            };
            let generation = self
                .sheet
                .as_ref()
                .map_or(0, |previous| previous.generation.wrapping_add(1));
            self.sheet = Some(MountedSheet {
                root_controller,
                root_view,
                web_view,
                presented: None,
                closing: None,
                reopen_after_close: false,
                generation,
            });
        }

        pub(super) fn open(&mut self) {
            if let Some(sheet) = self.sheet.as_mut() {
                sheet.open();
            }
        }

        pub(super) fn close(
            &mut self,
            due_sender: &MessageSender<SheetDismissDue>,
            completed_sender: &MessageSender<SheetDismissCompleted>,
        ) {
            if let Some(sheet) = self.sheet.as_mut() {
                sheet.close(due_sender, completed_sender);
            }
        }

        pub(super) fn dismiss(
            &mut self,
            generation: u64,
            completed_sender: &MessageSender<SheetDismissCompleted>,
        ) {
            if let Some(sheet) = self.sheet.as_mut() {
                sheet.dismiss(generation, completed_sender);
            }
        }

        pub(super) fn finish(&mut self, generation: u64) {
            if let Some(sheet) = self.sheet.as_mut() {
                sheet.finish(generation);
            }
        }
    }
}

#[cfg(not(target_os = "ios"))]
mod platform {
    use std::ffi::c_void;

    use vmux_ecs::channel::MessageSender;

    use super::{SheetDismissCompleted, SheetDismissDue};

    #[derive(Default)]
    pub(super) struct SheetHost(());

    impl SheetHost {
        #[allow(clippy::missing_safety_doc)]
        pub(super) unsafe fn install(
            &mut self,
            _root_controller: *mut c_void,
            _root_view: *mut c_void,
            _web_view: *mut c_void,
        ) {
        }

        pub(super) fn open(&mut self) {}

        pub(super) fn close(
            &mut self,
            _due_sender: &MessageSender<SheetDismissDue>,
            _completed_sender: &MessageSender<SheetDismissCompleted>,
        ) {
        }

        pub(super) fn dismiss(
            &mut self,
            _generation: u64,
            _completed_sender: &MessageSender<SheetDismissCompleted>,
        ) {
        }

        pub(super) fn finish(&mut self, _generation: u64) {}
    }
}
