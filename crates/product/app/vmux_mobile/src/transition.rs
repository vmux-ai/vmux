use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::message::MessageReader;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::NonSendMarker;
use vmux_remote::client::{InvalidateSet, SessionClosed, SessionOpened};

pub(crate) struct MobileTransitionPlugin;

impl BevyPlugin for MobileTransitionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (close_sheet, open_sheet).chain().after(InvalidateSet),
        );
    }
}

pub(crate) struct MobileSheetHost;

impl MobileSheetHost {
    pub(crate) fn install(window: &dioxus::mobile::DesktopContext) {
        platform::SheetHost::install(window);
    }
}

fn open_sheet(_main_thread: NonSendMarker, mut opened: MessageReader<SessionOpened>) {
    if opened.read().count() > 0 {
        platform::SheetHost::open();
    }
}

fn close_sheet(_main_thread: NonSendMarker, mut closed: MessageReader<SessionClosed>) {
    if closed.read().count() > 0 {
        platform::SheetHost::close();
    }
}

#[cfg(target_os = "ios")]
mod platform {
    use std::cell::RefCell;
    use std::mem;
    use std::ptr;

    use block2::RcBlock;
    use dioxus::mobile::tao::platform::ios::WindowExtIOS;
    use dioxus::mobile::wry::WebViewExtIOS;
    use dispatch2::{DispatchQueue, DispatchTime};
    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_ui_kit::{
        UIModalPresentationStyle, UIModalTransitionStyle, UIView, UIViewAutoresizing,
        UIViewController,
    };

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
    }

    struct SheetDismissal(u64);

    impl SheetDismissal {
        fn schedule(self) {
            let generation = self.0;
            let when = DispatchTime::NOW.time(DISMISS_DELAY_NS);
            if DispatchQueue::main()
                .after(when, move || {
                    Self(generation).dismiss();
                })
                .is_err()
            {
                self.dismiss();
            }
        }

        fn dismiss(self) {
            let modal = SheetHost::with_mut(|sheet| {
                let sheet = sheet.as_mut()?;
                let (modal, current) = sheet.closing.as_ref()?;
                (*current == self.0).then(|| modal.clone())
            });
            let Some(modal) = modal else {
                return;
            };
            if modal.presentingViewController().is_none() {
                self.finish();
                return;
            }
            let generation = self.0;
            let completion = RcBlock::new(move || {
                Self(generation).finish();
            });
            modal.dismissViewControllerAnimated_completion(true, Some(&completion));
        }

        fn finish(self) {
            let reopen = SheetHost::with_mut(|sheet| {
                let Some(sheet) = sheet.as_mut() else {
                    return false;
                };
                let matches = sheet
                    .closing
                    .as_ref()
                    .is_some_and(|(_, current)| *current == self.0);
                if !matches {
                    return false;
                }
                sheet.closing = None;
                mem::take(&mut sheet.reopen_after_close)
            });
            if reopen {
                SheetHost::open();
            }
        }
    }

    pub(super) struct SheetHost {
        root_controller: Retained<UIViewController>,
        root_view: Retained<UIView>,
        web_view: Retained<UIView>,
        presented: Option<Retained<UIViewController>>,
        closing: Option<(Retained<UIViewController>, u64)>,
        reopen_after_close: bool,
        generation: u64,
    }

    impl SheetHost {
        fn with_mut<R>(f: impl FnOnce(&mut Option<Self>) -> R) -> R {
            thread_local! {
                static SHEET: RefCell<Option<SheetHost>> = const { RefCell::new(None) };
            }
            SHEET.with_borrow_mut(f)
        }

        fn modal_controller(&self) -> Option<Retained<UIViewController>> {
            let marker = MainThreadMarker::new()?;
            let controller = UIViewController::initWithNibName_bundle(
                UIViewController::alloc(marker),
                None,
                None,
            );
            controller.setView(Some(&*self.web_view));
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

        pub(super) fn install(window: &dioxus::mobile::DesktopContext) {
            let controller: *mut UIViewController = window.window.ui_view_controller().cast();
            let root: *mut UIView = window.window.ui_view().cast();
            let webview = window.webview.webview();
            let web: &UIView = &webview;
            let adopted = unsafe {
                (
                    Retained::retain(controller),
                    Retained::retain(root),
                    Retained::retain(ptr::from_ref(web).cast_mut()),
                )
            };
            let (Some(root_controller), Some(root_view), Some(web_view)) = adopted else {
                return;
            };
            Self::with_mut(|slot| {
                let generation = slot
                    .as_ref()
                    .map_or(0, |previous| previous.generation.wrapping_add(1));
                *slot = Some(Self {
                    root_controller,
                    root_view,
                    web_view,
                    presented: None,
                    closing: None,
                    reopen_after_close: false,
                    generation,
                });
            });
        }

        pub(super) fn open() {
            let presentation = Self::with_mut(|sheet| {
                let sheet = sheet.as_mut()?;
                if sheet.closing.is_some() {
                    sheet.reopen_after_close = true;
                    return None;
                }
                if sheet.presented.is_some()
                    || sheet.root_controller.presentedViewController().is_some()
                {
                    return None;
                }
                let modal = sheet.modal_controller()?;
                sheet.web_view.removeFromSuperview();
                SheetView(&sheet.web_view).size_to(&sheet.root_view);
                sheet.presented = Some(modal.clone());
                Some((sheet.root_controller.clone(), modal))
            });
            if let Some((root_controller, modal)) = presentation {
                root_controller.presentViewController_animated_completion(&modal, true, None);
            }
        }

        pub(super) fn close() {
            let generation = Self::with_mut(|sheet| {
                let sheet = sheet.as_mut()?;
                if sheet.closing.is_some() {
                    sheet.reopen_after_close = false;
                    return None;
                }
                let modal = sheet.presented.take()?;
                SheetView(&sheet.web_view).detach_from(&modal, &sheet.root_view);
                sheet.generation = sheet.generation.wrapping_add(1).max(1);
                let generation = sheet.generation;
                sheet.closing = Some((modal, generation));
                sheet.reopen_after_close = false;
                Some(generation)
            });
            if let Some(generation) = generation {
                SheetDismissal(generation).schedule();
            }
        }
    }
}

#[cfg(not(target_os = "ios"))]
mod platform {
    pub(super) struct SheetHost(());

    impl SheetHost {
        pub(super) fn install(_: &dioxus::mobile::DesktopContext) {}

        pub(super) fn open() {}

        pub(super) fn close() {}
    }
}
