use std::ptr::NonNull;

use bevy::prelude::*;
use bevy::winit::WINIT_WINDOWS;
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSEvent, NSWindowStyleMask,
};
use objc2_foundation::NSRect;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use vmux_input::{PointerCapture, PointerSet};

use super::{WindowEffect, WindowGestureFinished, WindowInputPhase, WindowNativeDrag};
use crate::platform::{WindowInputInbox, WindowInputInboxOps};
use crate::window_interaction::{WindowFrame, WindowGestures, WindowTitlebarGesture};

pub(super) struct WindowInputEffectsPlugin;

impl Plugin for WindowInputEffectsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, effects.in_set(WindowInputPhase::Effects))
            .add_systems(
                Last,
                (publish, publish_drag_regions)
                    .chain()
                    .after(PointerSet::Publish),
            );
    }
}

fn effects(
    mut requests: MessageReader<WindowEffect>,
    inbox: NonSend<WindowInputInbox>,
    drags: Query<&WindowNativeDrag>,
    mut windows: Query<(&mut Window, &vmux_input::PointerState)>,
    mut finished: MessageWriter<WindowGestureFinished>,
) {
    for request in requests.read() {
        if windows
            .get(request.window)
            .is_ok_and(|(_, pointer)| pointer.cancelled)
        {
            continue;
        }
        let Some(event) = inbox.mailbox_mut().handles.remove(&request.token) else {
            continue;
        };
        let Some(mtm) = objc2::MainThreadMarker::new() else {
            continue;
        };
        let Some(window) = event.window(mtm) else {
            continue;
        };
        let valid = WINIT_WINDOWS.with_borrow(|native| {
            let Some(native) = native.get_window(request.window) else {
                return false;
            };
            let Ok(handle) = native.window_handle() else {
                return false;
            };
            let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
                return false;
            };
            let view: &objc2_app_kit::NSView =
                unsafe { &*handle.ns_view.as_ptr().cast::<objc2_app_kit::NSView>() };
            view.window()
                .is_some_and(|current| std::ptr::eq(&*current, &*window))
        });
        if !valid {
            continue;
        }
        if let Some(frame) = request.frame {
            let target = NSRect::from(frame);
            if request.gesture == WindowTitlebarGesture::Zoom {
                let duration = window.animationResizeTime(target);
                let changes = block2::RcBlock::new(move |context: NonNull<NSAnimationContext>| {
                    unsafe { context.as_ref() }.setDuration(duration);
                    window.animator().setFrame_display(target, true);
                });
                NSAnimationContext::runAnimationGroup(&changes);
            } else {
                let style = window.styleMask();
                if !style.contains(NSWindowStyleMask::Resizable) {
                    window.setStyleMask(style | NSWindowStyleMask::Resizable);
                }
                window.setFrame_display(target, true);
                if let (Some(content), Ok((mut canonical, _))) =
                    (window.contentView(), windows.get_mut(request.window))
                {
                    let bounds = content.bounds();
                    let scale = window.backingScaleFactor();
                    canonical.resolution.set_physical_resolution(
                        (bounds.size.width * scale).round().max(1.0) as u32,
                        (bounds.size.height * scale).round().max(1.0) as u32,
                    );
                }
            }
        } else {
            match request.gesture {
                WindowTitlebarGesture::Drag => {
                    if !drags
                        .get(request.window)
                        .is_ok_and(|drag| drag.0 == Some(request.token))
                    {
                        continue;
                    }
                    if drags
                        .get(request.window)
                        .is_ok_and(|drag| drag.0 == Some(request.token))
                        && NSEvent::pressedMouseButtons() & 1 != 0
                    {
                        window.performWindowDragWithEvent(&event);
                    }
                    let buttons = NSEvent::pressedMouseButtons();
                    finished.write(WindowGestureFinished {
                        window: request.window,
                        token: request.token,
                        buttons: bevy_cef::core::prelude::NativeMouseButtons {
                            left: buttons & 1 != 0,
                            right: buttons & 2 != 0,
                            middle: buttons & 4 != 0,
                        },
                    });
                }
                WindowTitlebarGesture::Miniaturize => window.miniaturize(None),
                WindowTitlebarGesture::Zoom | WindowTitlebarGesture::Ignore => {}
            }
        }
    }
    inbox.mailbox_mut().handles.clear();
}

fn publish(
    inbox: NonSend<WindowInputInbox>,
    windows: Query<
        (
            Entity,
            &PointerCapture,
            Option<&vmux_browser::WindowPointerRegions>,
            Option<&vmux_layout::pane::ResizeGripMasks>,
        ),
        With<Window>,
    >,
    drags: Query<(), With<vmux_layout::pane::PaneDrag>>,
) {
    let mut mailbox = inbox.mailbox_mut();
    mailbox.captured.clear();
    mailbox.windowed.clear();
    mailbox.layout.clear();
    mailbox.resize_regions.clear();
    mailbox.pane_grips.clear();
    WINIT_WINDOWS.with_borrow(|native| {
        for (entity, _, _, _) in &windows {
            let Some(window) = native.get_window(entity) else {
                continue;
            };
            let Ok(handle) = window.window_handle() else {
                continue;
            };
            let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
                continue;
            };
            let view: &objc2_app_kit::NSView =
                unsafe { &*handle.ns_view.as_ptr().cast::<objc2_app_kit::NSView>() };
            let Some(window) = view.window() else {
                continue;
            };
            if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
                continue;
            }
            let frame = window.frame();
            let grip = WindowGestures::GRIP_PX;
            let x = frame.origin.x;
            let y = frame.origin.y;
            let width = frame.size.width;
            let height = frame.size.height;
            for rect in [
                WindowFrame {
                    x: x - grip,
                    y: y - grip,
                    width: grip * 2.0,
                    height: height + grip * 2.0,
                },
                WindowFrame {
                    x: x + width - grip,
                    y: y - grip,
                    width: grip * 2.0,
                    height: height + grip * 2.0,
                },
                WindowFrame {
                    x: x - grip,
                    y: y - grip,
                    width: width + grip * 2.0,
                    height: grip * 2.0,
                },
                WindowFrame {
                    x: x - grip,
                    y: y + height - grip,
                    width: width + grip * 2.0,
                    height: grip * 2.0,
                },
            ] {
                mailbox.resize_regions.push((entity, rect));
            }
        }
    });
    for (window, capture, regions, masks) in &windows {
        if vmux_input::PointerCaptureRef(capture)
            .owner()
            .is_some_and(|owner| owner == window || drags.contains(owner))
        {
            mailbox.captured.push(window);
        }
        if let Some(masks) = masks {
            for grip in &masks.0 {
                mailbox.pane_grips.push((window, *grip));
            }
        }
        if let Some(regions) = regions {
            if regions.windowed {
                mailbox.windowed.push(window);
            }
            if regions.layout {
                mailbox.layout.push(window);
            }
        }
    }
    let captured = mailbox.captured.clone();
    mailbox
        .suppressed
        .retain(|window| captured.contains(window));
}

fn publish_drag_regions(
    inbox: NonSend<WindowInputInbox>,
    drag_regions: Option<Res<vmux_browser::PublishedWindowDragRegions>>,
) {
    inbox.mailbox_mut().drag_regions = drag_regions.map_or_else(
        vmux_browser::PublishedWindowDragRegions::default,
        |regions| regions.clone(),
    );
}
