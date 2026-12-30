use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ptr::{self, NonNull};
use std::rc::Rc;
use std::time::{Duration, Instant};

use bevy_app::prelude::{App, Last, Plugin, PreUpdate, Update};
use bevy_ecs::prelude::{
    Entity, IntoScheduleConfigs, MessageWriter, NonSend, PopulatedMessageReader, Query, Res, With,
};
use bevy_window::prelude::Window;
use bevy_winit::{EventLoopProxyWrapper, WINIT_WINDOWS, WinitUserEvent};
use objc2::{MainThreadMarker, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSApp, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSView};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use vmux_api::input::KeyModifiers;
use vmux_ecs::UnixMillis;

use super::NativeWindowHandles;
use super::codec::{
    ClampedDoubleClickMs, InputDisplayBackend, InputKeyboardLayout, MacosDoubleClickSeconds,
};
use crate::keyboard::{
    KeyboardEffect, KeyboardInitializeSet, KeyboardPress, KeyboardPublishSet, KeyboardRouteSet,
    KeyboardStream, KeyboardSuppression,
};
use crate::pointer::PointerState;
use crate::{InputEnvironment, NativeKey, NativeKeyInput};
use keycode::MacosKeyCode;
use pointer::MacosNativeWindows;

mod keycode;
mod pointer;

impl From<()> for InputEnvironment {
    fn from((): ()) -> Self {
        let flags = NSEvent::modifierFlags_class();
        Self {
            layout: InputKeyboardLayout {
                layout: "us".to_string(),
                backend: InputDisplayBackend::AppKit,
                ..Default::default()
            },
            double_click_interval_ms: ClampedDoubleClickMs::from(MacosDoubleClickSeconds(
                NSEvent::doubleClickInterval(),
            ))
            .0,
            primary_modifier_is_super: true,
            modifiers: KeyModifiers {
                ctrl: flags.contains(NSEventModifierFlags::Control),
                shift: flags.contains(NSEventModifierFlags::Shift),
                alt: flags.contains(NSEventModifierFlags::Option),
                super_key: flags.contains(NSEventModifierFlags::Command),
            },
        }
    }
}

impl From<&Query<'_, '_, (Entity, &Window, &PointerState)>> for NativeWindowHandles {
    fn from(windows: &Query<'_, '_, (Entity, &Window, &PointerState)>) -> Self {
        Self(MacosNativeWindows::from(windows).0)
    }
}

pub(crate) struct MacosKeyboardPlugin;

impl Plugin for MacosKeyboardPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, drain.after(KeyboardInitializeSet))
            .add_systems(Update, (retire, apply).chain().after(KeyboardRouteSet))
            .add_systems(Last, publish.after(KeyboardPublishSet))
            .insert_non_send(NativeKeyboardTransport::default());
    }
}

#[derive(Clone, Default)]
struct NativeKeyboardQueue(Rc<RefCell<NativeKeyboardMailbox>>);

const FORWARDED_TTL: Duration = Duration::from_millis(500);

#[derive(Default)]
struct NativeKeyboardMailbox {
    hint: Option<KeyboardSuppression>,
    next: u64,
    pending: VecDeque<KeyboardPress>,
    held: HashMap<u64, (Entity, Retained<NSEvent>)>,
    forwarded: HashMap<usize, (Instant, Retained<NSEvent>)>,
    overflowed: bool,
    monitor: Option<Retained<AnyObject>>,
}

#[derive(Default)]
struct NativeKeyboardTransport {
    queue: NativeKeyboardQueue,
}

impl TryFrom<(&NativeKeyboardQueue, &NSEvent)> for KeyboardPress {
    type Error = ();

    fn try_from((queue, event): (&NativeKeyboardQueue, &NSEvent)) -> Result<Self, Self::Error> {
        let pointer = event as *const NSEvent as usize;
        let mut mailbox = queue.0.borrow_mut();
        let now = Instant::now();
        mailbox
            .forwarded
            .retain(|_, (at, _)| now.saturating_duration_since(*at) < FORWARDED_TTL);
        if mailbox.forwarded.remove(&pointer).is_some() {
            return Err(());
        }
        let key_down = event.r#type() == NSEventType::KeyDown;
        let busy = !mailbox.held.is_empty() || !mailbox.forwarded.is_empty();
        if !key_down && !busy {
            return Err(());
        }
        let hint = mailbox.hint.as_ref();
        if hint.is_none() && !busy {
            return Err(());
        }
        let input = if key_down {
            MacosKeyEvent::from(event).0
        } else {
            MacosKeyEvent::default().0
        };
        let combo = input.key.map(|key| NativeKey {
            key,
            modifiers: input.modifiers,
        });
        let interested = busy
            || hint.is_some_and(|hint| {
                hint.all_keys
                    || combo
                        .as_ref()
                        .is_some_and(|combo| hint.keys.contains(combo))
            });
        if !interested {
            return Err(());
        }
        let stream = hint.map(|hint| hint.stream).unwrap_or(Entity::PLACEHOLDER);
        if mailbox.held.len() + mailbox.forwarded.len() >= 256 {
            mailbox.pending.clear();
            mailbox.held.clear();
            mailbox.forwarded.clear();
            mailbox.overflowed = true;
            return Err(());
        }
        let Some(retained) = (unsafe { Retained::retain(event as *const NSEvent as *mut NSEvent) })
        else {
            return Err(());
        };
        mailbox.next = mailbox.next.wrapping_add(1).max(1);
        let token = mailbox.next;
        mailbox.held.insert(token, (stream, retained));
        Ok(KeyboardPress {
            stream,
            token,
            key_down,
            window: MacosEventWindow::from(event).0,
            input,
            observed_at: Instant::now(),
            overflowed: false,
        })
    }
}

impl Drop for NativeKeyboardTransport {
    fn drop(&mut self) {
        let monitor = {
            let mut mailbox = self.queue.0.borrow_mut();
            mailbox.hint = None;
            mailbox.pending.clear();
            mailbox.held.clear();
            mailbox.forwarded.clear();
            mailbox.overflowed = false;
            mailbox.monitor.take()
        };
        if let Some(monitor) = monitor {
            unsafe {
                NSEvent::removeMonitor(&monitor);
            }
        }
    }
}

fn drain(transport: NonSend<NativeKeyboardTransport>, mut inputs: MessageWriter<KeyboardPress>) {
    let mut mailbox = transport.queue.0.borrow_mut();
    let now = Instant::now();
    mailbox
        .forwarded
        .retain(|_, (at, _)| now.saturating_duration_since(*at) < FORWARDED_TTL);
    if mailbox.overflowed {
        mailbox.overflowed = false;
        if let Some(hint) = &mailbox.hint {
            inputs.write(KeyboardPress {
                stream: hint.stream,
                token: 0,
                key_down: true,
                window: None,
                input: MacosKeyEvent::default().0,
                observed_at: Instant::now(),
                overflowed: true,
            });
        }
    }
    for input in mailbox.pending.drain(..) {
        inputs.write(input);
    }
}

fn retire(transport: NonSend<NativeKeyboardTransport>, streams: Query<(), With<KeyboardStream>>) {
    let owner = transport
        .queue
        .0
        .borrow()
        .hint
        .as_ref()
        .map(|hint| hint.stream);
    if owner.is_none_or(|owner| !streams.contains(owner)) {
        let monitor = {
            let mut mailbox = transport.queue.0.borrow_mut();
            mailbox.hint = None;
            mailbox
                .pending
                .retain(|packet| !packet.key_down || packet.stream == Entity::PLACEHOLDER);
            mailbox.held.retain(|_, (stream, event)| {
                *stream == Entity::PLACEHOLDER || event.r#type() != NSEventType::KeyDown
            });
            mailbox.overflowed = false;
            let now = Instant::now();
            mailbox
                .forwarded
                .retain(|_, (at, _)| now.saturating_duration_since(*at) < FORWARDED_TTL);
            (mailbox.held.is_empty() && mailbox.forwarded.is_empty())
                .then(|| mailbox.monitor.take())
                .flatten()
        };
        if let Some(monitor) = monitor {
            unsafe {
                NSEvent::removeMonitor(&monitor);
            }
        }
    }
}

fn apply(
    transport: NonSend<NativeKeyboardTransport>,
    mut effects: PopulatedMessageReader<KeyboardEffect>,
) {
    for effect in effects.read() {
        let Some((stream, event)) = transport.queue.0.borrow_mut().held.remove(&effect.token)
        else {
            continue;
        };
        if !effect.forward || effect.stream != stream {
            continue;
        }
        if event.r#type() == NSEventType::KeyDown
            && stream != Entity::PLACEHOLDER
            && transport
                .queue
                .0
                .borrow()
                .hint
                .as_ref()
                .is_none_or(|hint| hint.stream != stream)
        {
            continue;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            continue;
        };
        if event.window(mtm).is_some_and(|window| !window.isVisible()) {
            continue;
        }
        let pointer = &*event as *const NSEvent as usize;
        transport
            .queue
            .0
            .borrow_mut()
            .forwarded
            .insert(pointer, (Instant::now(), event.clone()));
        NSApp(mtm).postEvent_atStart(&event, false);
    }
}

fn publish(
    transport: NonSend<NativeKeyboardTransport>,
    mut hints: PopulatedMessageReader<KeyboardSuppression>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
) {
    let Some(proxy) = proxy else {
        hints.clear();
        return;
    };
    for hint in hints.read() {
        let (old_monitor, has_monitor) = {
            let mut mailbox = transport.queue.0.borrow_mut();
            let old_monitor = if mailbox
                .hint
                .as_ref()
                .is_some_and(|old| old.stream != hint.stream)
            {
                mailbox
                    .pending
                    .retain(|packet| !packet.key_down || packet.stream == Entity::PLACEHOLDER);
                mailbox.held.retain(|_, (stream, event)| {
                    *stream == Entity::PLACEHOLDER || event.r#type() != NSEventType::KeyDown
                });
                mailbox.overflowed = false;
                let now = Instant::now();
                mailbox
                    .forwarded
                    .retain(|_, (at, _)| now.saturating_duration_since(*at) < FORWARDED_TTL);
                (mailbox.held.is_empty() && mailbox.forwarded.is_empty())
                    .then(|| mailbox.monitor.take())
                    .flatten()
            } else {
                None
            };
            mailbox.hint = Some(hint.clone());
            (old_monitor, mailbox.monitor.is_some())
        };
        if let Some(monitor) = old_monitor {
            unsafe {
                NSEvent::removeMonitor(&monitor);
            }
        }
        if has_monitor {
            continue;
        }
        let queue = transport.queue.clone();
        let proxy = (**proxy).clone();
        let block = block2::RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            let consumed = match KeyboardPress::try_from((&queue, unsafe { event.as_ref() })) {
                Ok(press) => {
                    queue.0.borrow_mut().pending.push_back(press);
                    true
                }
                Err(()) => false,
            };
            let _ = proxy.send_event(WinitUserEvent::WakeUp);
            if consumed {
                ptr::null_mut()
            } else {
                event.as_ptr()
            }
        });
        let mask = NSEventMask::KeyDown | NSEventMask::KeyUp | NSEventMask::FlagsChanged;
        let monitor =
            unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
        transport.queue.0.borrow_mut().monitor = monitor;
    }
}

struct MacosKeyEvent(NativeKeyInput);

impl Default for MacosKeyEvent {
    fn default() -> Self {
        Self(NativeKeyInput {
            key: None,
            native_code: 0,
            text: String::new(),
            modifiers: Default::default(),
            repeat: false,
            captured: false,
            claim: None,
            pressed_at_ms: 0,
        })
    }
}

impl From<&NSEvent> for MacosKeyEvent {
    fn from(event: &NSEvent) -> Self {
        let flags = event.modifierFlags();
        Self(NativeKeyInput {
            key: MacosKeyCode::try_from(event.keyCode())
                .ok()
                .map(|code| code.0),
            native_code: event.keyCode(),
            text: event
                .charactersIgnoringModifiers()
                .map(|text| text.to_string())
                .unwrap_or_default(),
            modifiers: KeyModifiers {
                ctrl: flags.contains(NSEventModifierFlags::Control),
                shift: flags.contains(NSEventModifierFlags::Shift),
                alt: flags.contains(NSEventModifierFlags::Option),
                super_key: flags.contains(NSEventModifierFlags::Command),
            },
            repeat: event.isARepeat(),
            captured: false,
            claim: None,
            pressed_at_ms: UnixMillis::now().0,
        })
    }
}

struct MacosEventWindow(Option<Entity>);

impl From<&NSEvent> for MacosEventWindow {
    fn from(event: &NSEvent) -> Self {
        let Some(mtm) = MainThreadMarker::new() else {
            return Self(None);
        };
        let Some(mut window) = event.window(mtm) else {
            return Self(None);
        };
        for _ in 0..8 {
            let found = WINIT_WINDOWS.with_borrow(|native| {
                for entity in native.entity_to_winit.keys() {
                    let Some(native) = native.get_window(*entity) else {
                        continue;
                    };
                    let Ok(handle) = native.window_handle() else {
                        continue;
                    };
                    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
                        continue;
                    };
                    let view = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
                    if view
                        .window()
                        .is_some_and(|current| ptr::eq(&*current, &*window))
                    {
                        return Some(*entity);
                    }
                }
                None
            });
            if found.is_some() {
                return Self(found);
            }
            let Some(parent) = window.parentWindow() else {
                break;
            };
            window = parent;
        }
        Self(None)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use bevy_ecs::prelude::World;
    use bevy_ecs::system::RunSystemOnce;

    use super::*;

    struct NativeEvents {
        queue: NativeKeyboardQueue,
    }

    impl NativeEvents {
        fn new(hint: KeyboardSuppression) -> Self {
            let queue = NativeKeyboardQueue::default();
            queue.0.borrow_mut().hint = Some(hint);
            Self { queue }
        }

        fn press(&self, kind: NSEventType) -> bool {
            let text: Retained<_> = unsafe {
                objc2::msg_send![objc2::class!(NSString), stringWithUTF8String: c"h".as_ptr()]
            };
            let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind,
                Default::default(),
                NSEventModifierFlags::empty(),
                0.0,
                0,
                None,
                &text,
                &text,
                false,
                0x04,
            )
            .unwrap();
            match KeyboardPress::try_from((&self.queue, &*event)) {
                Ok(press) => {
                    self.queue.0.borrow_mut().pending.push_back(press);
                    true
                }
                Err(()) => false,
            }
        }

        fn drain(&self) -> Vec<KeyboardPress> {
            self.queue.0.borrow_mut().pending.drain(..).collect()
        }
    }

    #[test]
    fn native_key_up_stays_behind_a_retained_key_down() {
        let events = NativeEvents::new(KeyboardSuppression {
            stream: Entity::PLACEHOLDER,
            keys: HashSet::new(),
            all_keys: true,
        });
        assert!(events.press(NSEventType::KeyDown));
        assert!(events.press(NSEventType::KeyUp));
        let packets = events.drain();
        let phases: Vec<_> = packets.iter().map(|packet| packet.key_down).collect();
        assert_eq!(phases, [true, false]);
    }

    #[test]
    fn native_retirement_preserves_releases_and_following_unclaimed_input() {
        let mut world = World::new();
        let stream = world.spawn(KeyboardStream).id();
        let events = NativeEvents::new(KeyboardSuppression {
            stream,
            keys: HashSet::new(),
            all_keys: true,
        });
        world.insert_non_send(NativeKeyboardTransport {
            queue: events.queue.clone(),
        });
        assert!(events.press(NSEventType::KeyDown));
        assert!(events.press(NSEventType::KeyUp));
        world.despawn(stream);
        world.run_system_once(retire).unwrap();
        assert!(events.press(NSEventType::KeyDown));
        world.run_system_once(retire).unwrap();
        let packets = events.drain();
        assert_eq!(packets.len(), 2);
        assert!(!packets[0].key_down);
        assert_eq!(packets[0].stream, stream);
        assert!(packets[1].key_down);
        assert_eq!(packets[1].stream, Entity::PLACEHOLDER);
    }
}
