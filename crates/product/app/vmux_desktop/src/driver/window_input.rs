use std::cell::{RefCell, RefMut};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use bevy::prelude::*;
use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSEventType, NSWindowStyleMask};
use objc2_foundation::{NSString, NSUserDefaults};
use vmux_flex::{ComputedNode, ComputedNodeOps};

use crate::window_input::{WindowInput, WindowInputKind};
use crate::window_interaction::WindowFrame;

#[derive(Clone, Default)]
pub(crate) struct WindowInputInbox(Rc<RefCell<WindowInputMailbox>>);

#[derive(Default)]
pub(crate) struct WindowInputMailbox {
    next: u64,
    pending: VecDeque<QueuedWindowInput>,
    pub(crate) handles: HashMap<u64, Retained<NSEvent>>,
    pub(crate) captured: Vec<Entity>,
    pub(crate) suppressed: Vec<Entity>,
    pub(crate) windowed: Vec<Entity>,
    pub(crate) resize_regions: Vec<(Entity, WindowFrame)>,
    pub(crate) layout: Vec<Entity>,
    pub(crate) pane_grips: Vec<(Entity, ComputedNode)>,
    reset: bool,
    deactivated: bool,
}

struct QueuedWindowInput {
    window: Entity,
    token: u64,
    event: Option<Retained<NSEvent>>,
    live_resize: Option<bool>,
}

impl WindowInputInbox {
    pub(crate) fn mailbox_mut(&self) -> RefMut<'_, WindowInputMailbox> {
        self.0.borrow_mut()
    }

    pub(crate) fn physical_position(event: &NSEvent) -> Option<(f32, f32)> {
        let mtm = objc2::MainThreadMarker::new()?;
        let mut window = event.window(mtm)?;
        let screen = window.convertPointToScreen(event.locationInWindow());
        for _ in 0..8 {
            let Some(parent) = window.parentWindow() else {
                break;
            };
            window = parent;
        }
        let content = window.contentView()?;
        let point = content.convertPoint_fromView(window.convertPointFromScreen(screen), None);
        let scale = window.backingScaleFactor();
        let x = point.x * scale;
        let y = if content.isFlipped() {
            point.y
        } else {
            content.bounds().size.height - point.y
        } * scale;
        if x.is_finite() && y.is_finite() {
            Some((x as f32, y as f32))
        } else {
            None
        }
    }

    pub(crate) fn was_windowed(&self, window: Entity) -> bool {
        self.0.borrow().windowed.contains(&window)
    }

    pub(crate) fn layout_inside(&self, window: Entity) -> bool {
        self.0.borrow().layout.contains(&window)
    }

    pub(crate) fn grip_inside(&self, window: Entity, position: Vec2) -> bool {
        self.0
            .borrow()
            .pane_grips
            .iter()
            .any(|(owner, grip)| *owner == window && ComputedNodeOps(grip).contains(position))
    }

    pub(crate) fn cancel_captured(&self) {
        let mut mailbox = self.0.borrow_mut();
        mailbox.pending.clear();
        mailbox.suppressed.clear();
        mailbox.reset = true;
    }

    pub(crate) fn deactivate(&self) {
        let mut mailbox = self.0.borrow_mut();
        mailbox.pending.clear();
        mailbox.handles.clear();
        mailbox.suppressed.clear();
        mailbox.reset = true;
        mailbox.deactivated = true;
    }

    pub(crate) fn queue(&self, window: Entity, event: &NSEvent) -> u64 {
        if !matches!(
            event.r#type(),
            NSEventType::LeftMouseDown | NSEventType::LeftMouseDragged | NSEventType::LeftMouseUp
        ) {
            return 0;
        }
        let Some(event) = (unsafe { Retained::retain(event as *const NSEvent as *mut NSEvent) })
        else {
            return 0;
        };
        let mut mailbox = self.0.borrow_mut();
        mailbox.next = mailbox.next.wrapping_add(1).max(1);
        let token = mailbox.next;
        if mailbox.pending.len() == 256 {
            mailbox.pending.clear();
            mailbox.reset = true;
        }
        mailbox.pending.push_back(QueuedWindowInput {
            window,
            token,
            event: Some(event),
            live_resize: None,
        });
        token
    }

    pub(crate) fn queue_resize(&self, window: Entity, active: bool) {
        let mut mailbox = self.0.borrow_mut();
        if mailbox.pending.len() == 256 {
            mailbox.pending.clear();
            mailbox.reset = true;
        }
        mailbox.pending.push_back(QueuedWindowInput {
            window,
            token: 0,
            event: None,
            live_resize: Some(active),
        });
    }

    pub(crate) fn suppress(&self, window: Entity, event: &NSEvent, position: Option<Vec2>) -> bool {
        let mut mailbox = self.0.borrow_mut();
        match event.r#type() {
            NSEventType::LeftMouseDown => {
                let drag = position.is_some_and(|position| {
                    vmux_browser::WindowDragRegion::contains_point(window, position.x, position.y)
                });
                let cursor = NSEvent::mouseLocation();
                let edge = mailbox.resize_regions.iter().any(|(owner, frame)| {
                    *owner == window
                        && cursor.x >= frame.x
                        && cursor.x <= frame.x + frame.width
                        && cursor.y >= frame.y
                        && cursor.y <= frame.y + frame.height
                });
                let pane = position.is_some_and(|position| {
                    mailbox.pane_grips.iter().any(|(owner, grip)| {
                        *owner == window && ComputedNodeOps(grip).contains(position)
                    })
                });
                if drag || edge || pane {
                    if !mailbox.suppressed.contains(&window) {
                        mailbox.suppressed.push(window);
                    }
                    return true;
                }
                mailbox.suppressed.retain(|owner| *owner != window);
                false
            }
            NSEventType::LeftMouseDragged => {
                mailbox.captured.contains(&window) || mailbox.suppressed.contains(&window)
            }
            NSEventType::LeftMouseUp => {
                let suppressed =
                    mailbox.captured.contains(&window) || mailbox.suppressed.contains(&window);
                mailbox.suppressed.retain(|owner| *owner != window);
                suppressed
            }
            _ => false,
        }
    }

    pub(crate) fn drain(&self, windows: &[Entity]) -> (Vec<WindowInput>, bool) {
        let mut mailbox = self.0.borrow_mut();
        let mut output = Vec::new();
        let deactivated = std::mem::take(&mut mailbox.deactivated);
        if std::mem::take(&mut mailbox.reset) {
            for &window in windows {
                output.push(WindowInput {
                    window,
                    token: 0,
                    kind: WindowInputKind::Cancel,
                    frame: default(),
                    screen: default(),
                    cursor: Vec2::ZERO,
                    position: Vec2::ZERO,
                    minimum: Vec2::ONE,
                    timestamp: 0.0,
                    interval: 0.0,
                    fullscreen: false,
                    preference: None,
                });
            }
        }
        let queued = mailbox.pending.drain(..).collect::<Vec<_>>();
        for queued in queued {
            if !windows.contains(&queued.window) {
                continue;
            }
            let mut input = WindowInput {
                window: queued.window,
                token: queued.token,
                kind: WindowInputKind::Cancel,
                frame: default(),
                screen: default(),
                cursor: Vec2::ZERO,
                position: Vec2::ZERO,
                minimum: Vec2::ONE,
                timestamp: 0.0,
                interval: 0.0,
                fullscreen: false,
                preference: None,
            };
            if let Some(active) = queued.live_resize {
                input.kind = if active {
                    WindowInputKind::LiveResizeStart
                } else {
                    WindowInputKind::LiveResizeEnd
                };
                output.push(input);
                continue;
            }
            let Some(event) = queued.event else {
                continue;
            };
            let Some(mtm) = objc2::MainThreadMarker::new() else {
                continue;
            };
            let Some(window) = event.window(mtm) else {
                continue;
            };
            input.kind = match event.r#type() {
                NSEventType::LeftMouseDown => WindowInputKind::Down,
                NSEventType::LeftMouseDragged => WindowInputKind::Drag,
                NSEventType::LeftMouseUp => WindowInputKind::Up,
                _ => continue,
            };
            input.frame = window.frame().into();
            input.screen = window
                .screen()
                .map(|screen| screen.visibleFrame().into())
                .unwrap_or(input.frame);
            let cursor = window.convertPointToScreen(event.locationInWindow());
            input.cursor = Vec2::new(cursor.x as f32, cursor.y as f32);
            let Some(position) = Self::physical_position(&event) else {
                continue;
            };
            input.position = Vec2::new(position.0, position.1);
            let minimum = window.minSize();
            input.minimum = Vec2::new(
                minimum.width.max(1.0) as f32,
                minimum.height.max(1.0) as f32,
            );
            input.timestamp = event.timestamp();
            input.interval = NSEvent::doubleClickInterval();
            input.fullscreen = window.styleMask().contains(NSWindowStyleMask::FullScreen);
            let preference = NSUserDefaults::standardUserDefaults()
                .stringForKey(&NSString::from_str("AppleActionOnDoubleClick"))
                .map(|value| value.to_string());
            input.preference = preference;
            mailbox.handles.insert(queued.token, event);
            output.push(input);
        }
        (output, deactivated)
    }
}
