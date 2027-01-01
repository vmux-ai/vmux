use std::ffi::c_void;
#[cfg(target_os = "ios")]
use std::mem;
#[cfg(target_os = "ios")]
use std::ptr;

use bevy_app::{App, Plugin, PreUpdate};
#[cfg(target_os = "ios")]
use bevy_ecs::message::MessageWriter;
use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::schedule::IntoScheduleConfigs;
#[cfg(target_os = "ios")]
use bevy_ecs::system::{NonSendMut, Res};
#[cfg(target_os = "ios")]
use block2::RcBlock;
use dioxus::mobile::DesktopContext;
#[cfg(target_os = "ios")]
use dioxus::mobile::tao::platform::ios::WindowExtIOS;
#[cfg(target_os = "ios")]
use dioxus::mobile::wry::WebViewExtIOS;
#[cfg(target_os = "ios")]
use dispatch2::{DispatchQueue, DispatchTime};
#[cfg(target_os = "ios")]
use objc2::rc::Retained;
#[cfg(target_os = "ios")]
use objc2::{MainThreadMarker, MainThreadOnly};
#[cfg(target_os = "ios")]
use objc2_ui_kit::{
    UIModalPresentationStyle, UIModalTransitionStyle, UIView, UIViewAutoresizing, UIViewController,
};
#[cfg(target_os = "ios")]
use vmux_ecs::channel::MessageSender;
use vmux_ecs::channel::{AsyncChannelPlugin, ChannelSet};
use vmux_ecs::system_set;
use vmux_mobile::client::{InvalidateSet, RuntimeHandle, SessionClosed, SessionOpened};

#[cfg(target_os = "ios")]
const DISMISS_DELAY_NS: i64 = 48_000_000;

pub(crate) struct MobileTransitionPlugin;

impl Plugin for MobileTransitionPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<SheetHost>()
            .add_message::<SheetRootInstalled>()
            .add_plugins((
                AsyncChannelPlugin::message::<SheetDismissDue>(),
                AsyncChannelPlugin::message::<SheetDismissCompleted>(),
            ))
            .configure_sets(
                PreUpdate,
                (SheetSet::Install, SheetSet::Dismiss, SheetSet::Present)
                    .chain()
                    .after(ChannelSet::Drain)
                    .after(InvalidateSet),
            )
            .add_systems(PreUpdate, install_sheet.in_set(SheetSet::Install))
            .add_systems(
                PreUpdate,
                (dismiss_sheet, finish_sheet)
                    .chain()
                    .in_set(SheetSet::Dismiss),
            )
            .add_systems(
                PreUpdate,
                (close_sheet, open_sheet).chain().in_set(SheetSet::Present),
            );
    }
}

#[system_set]
enum SheetSet {
    Install,
    Dismiss,
    Present,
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

#[derive(Clone, Copy)]
pub(crate) struct MobileSheetInstall;

#[cfg(target_os = "ios")]
impl From<(&RuntimeHandle, &DesktopContext)> for MobileSheetInstall {
    fn from((runtime, window): (&RuntimeHandle, &DesktopContext)) -> Self {
        let root_controller = window.window.ui_view_controller().cast();
        let root_view = window.window.ui_view().cast();
        let webview = window.webview.webview();
        let web: &UIView = &webview;
        let web_view = ptr::from_ref(web).cast_mut().cast();
        let _ = RuntimeHandle::from((
            runtime,
            SheetRootInstalled {
                root_controller: RawHandle(root_controller),
                root_view: RawHandle(root_view),
                web_view: RawHandle(web_view),
            },
        ));
        Self
    }
}

#[cfg(not(target_os = "ios"))]
impl From<(&RuntimeHandle, &DesktopContext)> for MobileSheetInstall {
    fn from(_: (&RuntimeHandle, &DesktopContext)) -> Self {
        Self
    }
}

#[cfg(target_os = "ios")]
struct MountedSheet {
    root_controller: Retained<UIViewController>,
    root_view: Retained<UIView>,
    web_view: Retained<UIView>,
    presented: Option<Retained<UIViewController>>,
    closing: Option<(Retained<UIViewController>, u64)>,
    reopen_after_close: bool,
    pending_open: bool,
    generation: u64,
}

#[cfg(target_os = "ios")]
#[derive(Default)]
struct SheetHost {
    sheet: Option<MountedSheet>,
}

#[cfg(not(target_os = "ios"))]
#[derive(Clone, Copy, Default)]
struct SheetHost;

#[cfg(target_os = "ios")]
fn install_sheet(
    mut host: NonSendMut<SheetHost>,
    mut installed: MessageReader<SheetRootInstalled>,
) {
    for event in installed.read() {
        let controller: *mut UIViewController = event.root_controller.0.cast();
        let root: *mut UIView = event.root_view.0.cast();
        let web: *mut UIView = event.web_view.0.cast();
        let adopted = unsafe {
            (
                Retained::retain(controller),
                Retained::retain(root),
                Retained::retain(web),
            )
        };
        let (Some(root_controller), Some(root_view), Some(web_view)) = adopted else {
            continue;
        };
        let generation = host
            .sheet
            .as_ref()
            .map_or(0, |previous| previous.generation.wrapping_add(1));
        host.sheet = Some(MountedSheet {
            root_controller,
            root_view,
            web_view,
            presented: None,
            closing: None,
            reopen_after_close: false,
            pending_open: false,
            generation,
        });
    }
}

#[cfg(not(target_os = "ios"))]
fn install_sheet(mut installed: MessageReader<SheetRootInstalled>) {
    for event in installed.read() {
        let _ = (event.root_controller.0, event.root_view.0, event.web_view.0);
    }
}

#[cfg(target_os = "ios")]
fn dismiss_sheet(
    mut host: NonSendMut<SheetHost>,
    mut due: MessageReader<SheetDismissDue>,
    completed_sender: Res<MessageSender<SheetDismissCompleted>>,
    mut completed_writer: MessageWriter<SheetDismissCompleted>,
) {
    for event in due.read() {
        let Some(sheet) = host.sheet.as_mut() else {
            continue;
        };
        let Some((modal, current)) = sheet.closing.as_ref() else {
            continue;
        };
        if *current != event.0 {
            continue;
        }
        let modal = modal.clone();
        if modal.presentingViewController().is_none() {
            completed_writer.write(SheetDismissCompleted(event.0));
            continue;
        }
        let generation = event.0;
        let sender = completed_sender.0.clone();
        let completion = RcBlock::new(move || {
            let _ = sender.send(SheetDismissCompleted(generation));
        });
        modal.dismissViewControllerAnimated_completion(true, Some(&completion));
    }
}

#[cfg(not(target_os = "ios"))]
fn dismiss_sheet(mut due: MessageReader<SheetDismissDue>) {
    for event in due.read() {
        let _ = event.0;
    }
}

#[cfg(target_os = "ios")]
fn finish_sheet(
    mut host: NonSendMut<SheetHost>,
    mut completed: MessageReader<SheetDismissCompleted>,
) {
    for event in completed.read() {
        let Some(sheet) = host.sheet.as_mut() else {
            continue;
        };
        let matches = sheet
            .closing
            .as_ref()
            .is_some_and(|(_, current)| *current == event.0);
        if !matches {
            continue;
        }
        sheet.closing = None;
        if mem::take(&mut sheet.reopen_after_close) {
            sheet.pending_open = true;
        }
    }
}

#[cfg(not(target_os = "ios"))]
fn finish_sheet(mut completed: MessageReader<SheetDismissCompleted>) {
    for event in completed.read() {
        let _ = event.0;
    }
}

#[cfg(target_os = "ios")]
fn open_sheet(mut host: NonSendMut<SheetHost>, mut opened: MessageReader<SessionOpened>) {
    let requested = opened.read().count() > 0;
    let Some(sheet) = host.sheet.as_mut() else {
        return;
    };
    let should_open = requested || mem::take(&mut sheet.pending_open);
    if !should_open {
        return;
    }
    if sheet.closing.is_some() {
        sheet.reopen_after_close = true;
        return;
    }
    if sheet.presented.is_some() || sheet.root_controller.presentedViewController().is_some() {
        return;
    }
    let Some(marker) = MainThreadMarker::new() else {
        return;
    };
    let modal =
        UIViewController::initWithNibName_bundle(UIViewController::alloc(marker), None, None);
    modal.setView(Some(&sheet.web_view));
    modal.setModalPresentationStyle(UIModalPresentationStyle::PageSheet);
    modal.setModalTransitionStyle(UIModalTransitionStyle::CoverVertical);
    modal.setModalInPresentation(true);
    if let Some(presentation) = modal.sheetPresentationController() {
        presentation.setPrefersGrabberVisible(true);
        presentation.setPreferredCornerRadius(24.0);
        presentation.setPrefersEdgeAttachedInCompactHeight(true);
    }
    sheet.web_view.removeFromSuperview();
    sheet.web_view.setFrame(sheet.root_view.bounds());
    sheet.web_view.setAutoresizingMask(
        UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
    );
    sheet.presented = Some(modal.clone());
    sheet
        .root_controller
        .presentViewController_animated_completion(&modal, true, None);
}

#[cfg(not(target_os = "ios"))]
fn open_sheet(mut opened: MessageReader<SessionOpened>) {
    let _ = opened.read().count();
}

#[cfg(target_os = "ios")]
fn close_sheet(
    mut host: NonSendMut<SheetHost>,
    mut closed: MessageReader<SessionClosed>,
    due_sender: Res<MessageSender<SheetDismissDue>>,
) {
    if closed.read().count() == 0 {
        return;
    }
    let Some(sheet) = host.sheet.as_mut() else {
        return;
    };
    if sheet.closing.is_some() {
        sheet.reopen_after_close = false;
        return;
    }
    let Some(modal) = sheet.presented.take() else {
        return;
    };
    let snapshot = sheet.web_view.snapshotViewAfterScreenUpdates(false);
    sheet.web_view.removeFromSuperview();
    if let Some(snapshot) = snapshot {
        modal.setView(Some(&snapshot));
    } else if let Some(marker) = MainThreadMarker::new() {
        let placeholder = UIView::new(marker);
        placeholder.setFrame(sheet.root_view.bounds());
        placeholder.setAutoresizingMask(
            UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
        );
        modal.setView(Some(&placeholder));
    } else {
        modal.setView(None);
    }
    sheet.web_view.setFrame(sheet.root_view.bounds());
    sheet.web_view.setAutoresizingMask(
        UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
    );
    sheet.root_view.addSubview(&sheet.web_view);
    sheet.generation = sheet.generation.wrapping_add(1).max(1);
    let generation = sheet.generation;
    sheet.closing = Some((modal, generation));
    sheet.reopen_after_close = false;
    sheet.pending_open = false;
    let when = DispatchTime::NOW.time(DISMISS_DELAY_NS);
    let sender = due_sender.0.clone();
    if DispatchQueue::main()
        .after(when, move || {
            let _ = sender.send(SheetDismissDue(generation));
        })
        .is_err()
    {
        let _ = due_sender.0.send(SheetDismissDue(generation));
    }
}

#[cfg(not(target_os = "ios"))]
fn close_sheet(mut closed: MessageReader<SessionClosed>) {
    let _ = closed.read().count();
}
