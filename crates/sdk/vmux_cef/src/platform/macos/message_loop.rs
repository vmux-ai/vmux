#[cfg(feature = "browser-process")]
use core::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "browser-process")]
use objc2::rc::autoreleasepool;
#[cfg(feature = "debug")]
use std::env;
#[cfg(feature = "debug")]
use std::ffi::CString;
#[cfg(feature = "debug")]
use std::fs;
#[cfg(feature = "browser-process")]
use std::os::raw::{c_char, c_void};
#[cfg(feature = "debug")]
use std::os::unix::ffi::OsStrExt;
#[cfg(feature = "debug")]
use std::path::PathBuf;
#[cfg(feature = "browser-process")]
use std::ptr;
#[cfg(all(test, feature = "browser-process"))]
use std::sync::mpsc;
#[cfg(feature = "browser-process")]
use std::sync::mpsc::Receiver;
#[cfg(feature = "browser-process")]
use std::time::Duration;
#[cfg(feature = "browser-process")]
use std::time::Instant;

#[cfg(feature = "browser-process")]
use cef::shutdown;
#[cfg(feature = "debug")]
use cef::{load_library, unload_library};
#[cfg(feature = "browser-process")]
use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
#[cfg(feature = "browser-process")]
use objc2::sel;
#[cfg(feature = "browser-process")]
use vmux_time::ClockHandle;

#[cfg(feature = "browser-process")]
use crate::browser_process::{MessageLoopTimer, MessageLoopWake};

#[cfg(feature = "debug")]
const FRAMEWORK_PATH: &str = "Chromium Embedded Framework.framework/Chromium Embedded Framework";

#[cfg(feature = "debug")]
pub struct DebugLibraryLoader {
    pub(crate) path: PathBuf,
}

#[cfg(feature = "debug")]
impl Default for DebugLibraryLoader {
    fn default() -> Self {
        let base = env::home_dir()
            .unwrap_or_default()
            .join(".local")
            .join("share")
            .join(FRAMEWORK_PATH);
        let path = fs::canonicalize(&base).unwrap_or(base);
        Self { path }
    }
}

#[cfg(feature = "debug")]
impl Drop for DebugLibraryLoader {
    fn drop(&mut self) {
        if unload_library() != 1 {
            eprintln!("cannot unload framework {}", self.path.display());
        }
    }
}

#[cfg(feature = "debug")]
pub fn load_debug_library(loader: &DebugLibraryLoader) -> bool {
    let Ok(name) = CString::new(loader.path.as_os_str().as_bytes()) else {
        return false;
    };
    unsafe { load_library(Some(&*name.as_ptr().cast())) == 1 }
}

#[cfg(feature = "browser-process")]
const IDLE_PUMP_INTERVAL: Duration = Duration::from_secs(1);

#[cfg(feature = "browser-process")]
type CFRunLoopRef = *mut c_void;
#[cfg(feature = "browser-process")]
type CFRunLoopTimerRef = *mut c_void;

#[cfg(feature = "browser-process")]
#[repr(C)]
struct CFRunLoopTimerContext {
    version: isize,
    info: *mut c_void,
    retain: Option<extern "C" fn(*const c_void) -> *const c_void>,
    release: Option<extern "C" fn(*const c_void)>,
    copy_description: Option<extern "C" fn(*const c_void) -> *const c_void>,
}

#[cfg(feature = "browser-process")]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopCommonModes: *const c_void;
    static kCFRunLoopDefaultMode: *const c_void;
    fn CFRunLoopGetMain() -> CFRunLoopRef;
    fn CFAbsoluteTimeGetCurrent() -> f64;
    fn CFRunLoopAddTimer(rl: CFRunLoopRef, timer: CFRunLoopTimerRef, mode: *const c_void);
    fn CFRunLoopRemoveTimer(rl: CFRunLoopRef, timer: CFRunLoopTimerRef, mode: *const c_void);
    fn CFRunLoopRunInMode(
        mode: *const c_void,
        seconds: f64,
        return_after_source_handled: u8,
    ) -> i32;
    fn CFRunLoopTimerCreate(
        allocator: *const c_void,
        fire_date: f64,
        interval: f64,
        flags: u64,
        order: isize,
        callout: extern "C" fn(CFRunLoopTimerRef, *mut c_void),
        context: *mut CFRunLoopTimerContext,
    ) -> CFRunLoopTimerRef;
    fn CFRunLoopTimerInvalidate(timer: CFRunLoopTimerRef);
    fn CFRelease(cf: *const c_void);
}

#[cfg(feature = "browser-process")]
unsafe extern "C" {
    fn class_addMethod(
        cls: *const AnyClass,
        name: Sel,
        imp: *const c_void,
        types: *const c_char,
    ) -> Bool;
}

#[cfg(feature = "browser-process")]
static IS_HANDLING_SEND_EVENT: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "browser-process")]
static IN_PUMP: AtomicBool = AtomicBool::new(false);

#[cfg(feature = "browser-process")]
extern "C" fn is_handling_send_event(_: *const AnyObject, _: Sel) -> Bool {
    Bool::new(IS_HANDLING_SEND_EVENT.load(Ordering::Relaxed))
}

#[cfg(feature = "browser-process")]
extern "C" fn set_handling_send_event(_: *const AnyObject, _: Sel, flag: Bool) {
    IS_HANDLING_SEND_EVENT.swap(flag.as_bool(), Ordering::Relaxed);
}

#[cfg(feature = "browser-process")]
struct PumpGuard;

#[cfg(feature = "browser-process")]
impl Drop for PumpGuard {
    fn drop(&mut self) {
        IN_PUMP.store(false, Ordering::Release);
    }
}

#[cfg(feature = "browser-process")]
struct PumpState {
    receiver: Receiver<MessageLoopTimer>,
    next: Option<MessageLoopTimer>,
    last_pump: Instant,
    wake_policy: MessageLoopWake,
}

#[cfg(feature = "browser-process")]
struct PumpDecision(bool);

#[cfg(feature = "browser-process")]
impl From<(&mut PumpState, Instant)> for PumpDecision {
    fn from((state, now): (&mut PumpState, Instant)) -> Self {
        while let Ok(timer) = state.receiver.try_recv() {
            state.next = Some(state.next.map_or(timer, |next| next.min(timer)));
        }
        let requested = state.next.is_some_and(|timer| timer.0 <= now);
        let fallback = now.duration_since(state.last_pump) >= IDLE_PUMP_INTERVAL;
        let wake_allowed =
            now.duration_since(state.last_pump) >= Duration::from(&state.wake_policy);
        if requested && !wake_allowed {
            return Self(false);
        }
        if !requested && !fallback {
            return Self(false);
        }
        if requested {
            state.next = None;
        }
        state.last_pump = now;
        Self(true)
    }
}

#[cfg(feature = "browser-process")]
extern "C" fn pump(_timer: CFRunLoopTimerRef, info: *mut c_void) {
    if info.is_null() {
        return;
    }
    if IN_PUMP
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let _reentrancy_guard = PumpGuard;
    let now = Instant::from(&ClockHandle::default());
    let should_pump = PumpDecision::from((unsafe { &mut *info.cast::<PumpState>() }, now)).0;
    if should_pump {
        cef::do_message_loop_work();
    }
}

#[cfg(feature = "browser-process")]
pub struct MessageLoopPumpController {
    run_loop: CFRunLoopRef,
    timer: CFRunLoopTimerRef,
    state: *mut PumpState,
    stopped: bool,
}

#[cfg(feature = "browser-process")]
impl Drop for MessageLoopPumpController {
    fn drop(&mut self) {
        stop_message_loop_pump(self);
    }
}

#[cfg(feature = "browser-process")]
pub fn stop_message_loop_pump(controller: &mut MessageLoopPumpController) {
    if controller.stopped {
        return;
    }
    controller.stopped = true;
    unsafe {
        CFRunLoopRemoveTimer(controller.run_loop, controller.timer, kCFRunLoopCommonModes);
        CFRunLoopTimerInvalidate(controller.timer);
        CFRelease(controller.timer.cast_const());
        if !controller.state.is_null() {
            drop(Box::from_raw(controller.state));
            controller.state = ptr::null_mut();
        }
    }
}

#[cfg(feature = "browser-process")]
pub fn install_message_loop_pump(
    receiver: Receiver<MessageLoopTimer>,
    wake_policy: MessageLoopWake,
    interval: f64,
) -> Option<MessageLoopPumpController> {
    let state = Box::into_raw(Box::new(PumpState {
        receiver,
        next: Some(MessageLoopTimer::from(0)),
        last_pump: Instant::from(&ClockHandle::default()),
        wake_policy,
    }));
    let mut context = CFRunLoopTimerContext {
        version: 0,
        info: state.cast(),
        retain: None,
        release: None,
        copy_description: None,
    };
    unsafe {
        let timer = CFRunLoopTimerCreate(
            ptr::null(),
            CFAbsoluteTimeGetCurrent() + interval,
            interval,
            0,
            0,
            pump,
            &mut context,
        );
        if timer.is_null() {
            drop(Box::from_raw(state));
            panic!("failed to create CEF CFRunLoop timer");
        }
        let run_loop = CFRunLoopGetMain();
        CFRunLoopAddTimer(run_loop, timer, kCFRunLoopCommonModes);
        Some(MessageLoopPumpController {
            run_loop,
            timer,
            state,
            stopped: false,
        })
    }
}

#[cfg(feature = "browser-process")]
pub fn should_use_bevy_tick_pump() -> bool {
    false
}

#[cfg(feature = "browser-process")]
pub(super) fn install_cef_app_protocol() {
    unsafe {
        let cls = AnyClass::get(c"NSApplication").expect("NSApplication class not found");
        let success = class_addMethod(
            cls as *const AnyClass,
            sel!(isHandlingSendEvent),
            is_handling_send_event as *const c_void,
            c"c@:".as_ptr(),
        );
        assert!(
            success.as_bool(),
            "Failed to add isHandlingSendEvent to NSApplication"
        );
        let success2 = class_addMethod(
            cls as *const AnyClass,
            sel!(setHandlingSendEvent:),
            set_handling_send_event as *const c_void,
            c"v@:c".as_ptr(),
        );
        assert!(
            success2.as_bool(),
            "Failed to add setHandlingSendEvent: to NSApplication"
        );
    }
}

#[cfg(feature = "browser-process")]
pub fn pump_shutdown_iteration() {
    autoreleasepool(|_| {
        cef::do_message_loop_work();
        unsafe {
            let _ = CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.001, 1);
        }
    });
}

#[cfg(feature = "browser-process")]
pub fn finalize_cef_shutdown() {
    autoreleasepool(|_| {
        cef::do_message_loop_work();
        shutdown();
    });
}

#[cfg(feature = "browser-process")]
pub fn early_exit_if_subprocess() {}

#[cfg(all(test, feature = "browser-process"))]
mod tests {
    use super::*;

    fn state(receiver: Receiver<MessageLoopTimer>) -> PumpState {
        PumpState {
            receiver,
            next: None,
            last_pump: Instant::from(&ClockHandle::default()),
            wake_policy: MessageLoopWake::default(),
        }
    }

    #[test]
    fn immediate_requests_coalesce_into_one_pump() {
        let (tx, rx) = mpsc::channel();
        tx.send(MessageLoopTimer::from(0)).unwrap();
        tx.send(MessageLoopTimer::from(0)).unwrap();
        let mut state = state(rx);
        state.last_pump =
            Instant::from(&ClockHandle::default()) - Duration::from(&state.wake_policy);

        assert!(PumpDecision::from((&mut state, Instant::from(&ClockHandle::default()))).0);
        assert!(!PumpDecision::from((&mut state, Instant::from(&ClockHandle::default()))).0);
    }

    #[test]
    fn future_request_waits_for_its_deadline() {
        let (tx, rx) = mpsc::channel();
        tx.send(MessageLoopTimer::from(100)).unwrap();
        let mut state = state(rx);

        assert!(!PumpDecision::from((&mut state, Instant::from(&ClockHandle::default()))).0);
    }

    #[test]
    fn idle_fallback_keeps_cef_alive() {
        let (_tx, rx) = mpsc::channel();
        let mut state = state(rx);
        state.last_pump = Instant::from(&ClockHandle::default()) - IDLE_PUMP_INTERVAL;

        assert!(PumpDecision::from((&mut state, Instant::from(&ClockHandle::default()))).0);
    }

    #[test]
    fn immediate_requests_follow_the_wake_policy() {
        let (tx, rx) = mpsc::channel();
        let mut state = state(rx);
        let _ = MessageLoopWake::from((&state.wake_policy, Duration::from_millis(100)));
        tx.send(MessageLoopTimer::from(0)).unwrap();

        assert!(!PumpDecision::from((&mut state, Instant::from(&ClockHandle::default()))).0);
        state.last_pump = Instant::from(&ClockHandle::default()) - Duration::from_millis(100);
        assert!(PumpDecision::from((&mut state, Instant::from(&ClockHandle::default()))).0);
    }
}
