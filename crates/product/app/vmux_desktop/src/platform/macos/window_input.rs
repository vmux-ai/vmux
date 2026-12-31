use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ops::Deref;
use std::rc::Rc;

use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSEventType, NSWindowStyleMask};
use objc2_foundation::{NSString, NSUserDefaults};
use vmux_flex::{ComputedNode, NodeRect, NodeRectPoint};

use super::window_interaction::WindowFrame;
pub(super) use plugin::{WindowInput, WindowInputKind, WindowInputPlugin};

mod effects;
mod gestures;
mod plugin;

#[derive(Clone, Default)]
pub(crate) struct WindowInputInbox(Rc<RefCell<WindowInputMailbox>>);

#[derive(Default)]
pub(crate) struct WindowInputMailbox {
    next: u64,
    pub(super) pending: VecDeque<QueuedWindowInput>,
    pub(crate) handles: HashMap<u64, Retained<NSEvent>>,
    pub(crate) captured: Vec<Entity>,
    pub(crate) suppressed: Vec<Entity>,
    pub(crate) windowed: Vec<Entity>,
    pub(crate) resize_regions: Vec<(Entity, WindowFrame)>,
    pub(crate) layout: Vec<Entity>,
    pub(crate) pane_grips: Vec<(Entity, ComputedNode)>,
    pub(crate) drag_regions: vmux_browser::PublishedWindowDragRegions,
    pub(super) reset: bool,
    pub(super) deactivated: bool,
}

pub(super) struct QueuedWindowInput {
    pub(super) window: Entity,
    token: u64,
    event: Option<Retained<NSEvent>>,
    live_resize: Option<bool>,
}

impl Deref for WindowInputInbox {
    type Target = RefCell<WindowInputMailbox>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl TryFrom<(QueuedWindowInput, &mut HashMap<u64, Retained<NSEvent>>)> for WindowInput {
    type Error = ();

    fn try_from(
        (queued, handles): (QueuedWindowInput, &mut HashMap<u64, Retained<NSEvent>>),
    ) -> Result<Self, Self::Error> {
        let mut input = Self {
            window: queued.window,
            token: queued.token,
            kind: WindowInputKind::Cancel,
            frame: Default::default(),
            screen: Default::default(),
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
            return Ok(input);
        }
        let event = queued.event.ok_or(())?;
        let mtm = MainThreadMarker::new().ok_or(())?;
        let window = event.window(mtm).ok_or(())?;
        input.kind = match event.r#type() {
            NSEventType::LeftMouseDown => WindowInputKind::Down,
            NSEventType::LeftMouseDragged => WindowInputKind::Drag,
            NSEventType::LeftMouseUp => WindowInputKind::Up,
            _ => return Err(()),
        };
        input.frame = window.frame().into();
        input.screen = window
            .screen()
            .map(|screen| screen.visibleFrame().into())
            .unwrap_or(input.frame);
        let cursor = window.convertPointToScreen(event.locationInWindow());
        input.cursor = Vec2::new(cursor.x as f32, cursor.y as f32);
        let position = PhysicalPosition::from(&*event).0.ok_or(())?;
        input.position = Vec2::new(position.0, position.1);
        let minimum = window.minSize();
        input.minimum = Vec2::new(
            minimum.width.max(1.0) as f32,
            minimum.height.max(1.0) as f32,
        );
        input.timestamp = event.timestamp();
        input.interval = NSEvent::doubleClickInterval();
        input.fullscreen = window.styleMask().contains(NSWindowStyleMask::FullScreen);
        input.preference = NSUserDefaults::standardUserDefaults()
            .stringForKey(&NSString::from_str("AppleActionOnDoubleClick"))
            .map(|value| value.to_string());
        handles.insert(queued.token, event);
        Ok(input)
    }
}

impl Extend<(Entity, bool)> for WindowInputMailbox {
    fn extend<T: IntoIterator<Item = (Entity, bool)>>(&mut self, iter: T) {
        for (window, active) in iter {
            if self.pending.len() == 256 {
                self.pending.clear();
                self.reset = true;
            }
            self.pending.push_back(QueuedWindowInput {
                window,
                token: 0,
                event: None,
                live_resize: Some(active),
            });
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PhysicalPosition(pub(super) Option<(f32, f32)>);

impl From<&NSEvent> for PhysicalPosition {
    fn from(event: &NSEvent) -> Self {
        let Some(mtm) = MainThreadMarker::new() else {
            return Self(None);
        };
        let Some(mut window) = event.window(mtm) else {
            return Self(None);
        };
        let screen = window.convertPointToScreen(event.locationInWindow());
        for _ in 0..8 {
            let Some(parent) = window.parentWindow() else {
                break;
            };
            window = parent;
        }
        let Some(content) = window.contentView() else {
            return Self(None);
        };
        let point = content.convertPoint_fromView(window.convertPointFromScreen(screen), None);
        let scale = window.backingScaleFactor();
        let x = point.x * scale;
        let y = if content.isFlipped() {
            point.y
        } else {
            content.bounds().size.height - point.y
        } * scale;
        if x.is_finite() && y.is_finite() {
            Self(Some((x as f32, y as f32)))
        } else {
            Self(None)
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct WindowInboxReset;

impl From<(&WindowInputInbox, bool)> for WindowInboxReset {
    fn from((inbox, deactivate): (&WindowInputInbox, bool)) -> Self {
        let mut mailbox = inbox.0.borrow_mut();
        mailbox.pending.clear();
        mailbox.suppressed.clear();
        mailbox.reset = true;
        if deactivate {
            mailbox.handles.clear();
            mailbox.deactivated = true;
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct QueuedToken(pub(super) u64);

impl From<(&WindowInputInbox, Entity, &NSEvent)> for QueuedToken {
    fn from((inbox, window, event): (&WindowInputInbox, Entity, &NSEvent)) -> Self {
        if !matches!(
            event.r#type(),
            NSEventType::LeftMouseDown | NSEventType::LeftMouseDragged | NSEventType::LeftMouseUp
        ) {
            return Self(0);
        }
        let Some(event) = (unsafe { Retained::retain(event as *const NSEvent as *mut NSEvent) })
        else {
            return Self(0);
        };
        let mut mailbox = inbox.0.borrow_mut();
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
        Self(token)
    }
}

#[derive(Clone, Copy)]
pub(super) struct SuppressedInput(pub(super) bool);

impl From<(&WindowInputInbox, Entity, &NSEvent, Option<Vec2>)> for SuppressedInput {
    fn from(
        (inbox, window, event, position): (&WindowInputInbox, Entity, &NSEvent, Option<Vec2>),
    ) -> Self {
        let mut mailbox = inbox.0.borrow_mut();
        let suppressed = match event.r#type() {
            NSEventType::LeftMouseDown => {
                let drag = position.is_some_and(|position| {
                    bool::from(vmux_browser::DragPointQuery(
                        &mailbox.drag_regions,
                        window,
                        position.x,
                        position.y,
                    ))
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
                        *owner == window
                            && bool::from(NodeRectPoint(NodeRect::from(grip), position))
                    })
                });
                if drag || edge || pane {
                    if !mailbox.suppressed.contains(&window) {
                        mailbox.suppressed.push(window);
                    }
                    true
                } else {
                    mailbox.suppressed.retain(|owner| *owner != window);
                    false
                }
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
        };
        Self(suppressed)
    }
}
