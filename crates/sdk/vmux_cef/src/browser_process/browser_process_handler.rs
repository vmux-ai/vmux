use std::mem;
use std::ptr;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use bevy_winit::WinitUserEvent;
use cef::rc::{Rc, RcImpl};
use cef::*;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};
use vmux_time::ClockHandle;
use winit::event_loop::EventLoopProxy;

use crate::browser_process::{Extensions, MessageLoopTimer, MessageLoopWake};
use crate::embedded_page::{EMBEDDED_CONFIG_SWITCH, EXTENSIONS_SWITCH, EmbeddedPageEnvConfig};

pub type WakeProxy = EventLoopProxy<WinitUserEvent>;

struct EmbeddedConfigState {
    receiver: ChannelReceiver<EmbeddedPageEnvConfig>,
    latest: Mutex<EmbeddedPageEnvConfig>,
}

#[derive(Clone)]
pub struct EmbeddedConfigSync(Arc<EmbeddedConfigState>);

impl From<EmbeddedPageEnvConfig> for (ChannelSender<EmbeddedPageEnvConfig>, EmbeddedConfigSync) {
    fn from(initial: EmbeddedPageEnvConfig) -> Self {
        let (tx, ch) = ChannelSender::unbounded();
        let sync = EmbeddedConfigSync(Arc::new(EmbeddedConfigState {
            receiver: ch.0,
            latest: Mutex::new(initial),
        }));
        (tx, sync)
    }
}

impl From<&EmbeddedConfigSync> for EmbeddedPageEnvConfig {
    fn from(sync: &EmbeddedConfigSync) -> Self {
        let latest_update = sync.0.receiver.drain().into_iter().last();
        let mut guard = sync
            .0
            .latest
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(next) = latest_update {
            *guard = next;
        }
        guard.clone()
    }
}

pub struct BrowserProcessHandlerBuilder {
    object: *mut RcImpl<cef_dll_sys::_cef_browser_process_handler_t, Self>,
    message_loop_working_requester: Sender<MessageLoopTimer>,
    extensions: Extensions,
    embedded_config: EmbeddedConfigSync,
    wake_request_tx: Option<Sender<MessageLoopTimer>>,
}

impl
    From<(
        Sender<MessageLoopTimer>,
        Extensions,
        EmbeddedConfigSync,
        Option<Sender<MessageLoopTimer>>,
    )> for BrowserProcessHandlerBuilder
{
    fn from(
        (message_loop_working_requester, extensions, embedded_config, wake_request_tx): (
            Sender<MessageLoopTimer>,
            Extensions,
            EmbeddedConfigSync,
            Option<Sender<MessageLoopTimer>>,
        ),
    ) -> Self {
        Self {
            object: ptr::null_mut(),
            message_loop_working_requester,
            extensions,
            embedded_config,
            wake_request_tx,
        }
    }
}

impl From<BrowserProcessHandlerBuilder> for BrowserProcessHandler {
    fn from(builder: BrowserProcessHandlerBuilder) -> Self {
        Self::new(builder)
    }
}

pub(crate) fn spawn_wake_throttler(
    proxy: WakeProxy,
    wake_policy: MessageLoopWake,
) -> Sender<MessageLoopTimer> {
    let (tx, rx) = mpsc::channel::<MessageLoopTimer>();
    thread::Builder::new()
        .name("cef-wake-throttle".into())
        .spawn(move || {
            let clock = ClockHandle::default();
            let mut last_fire: Option<Instant> = None;
            while let Ok(timer) = rx.recv() {
                if wait_for_wake_deadline(&rx, timer, last_fire, &wake_policy, &clock).is_none() {
                    break;
                }
                let _ = proxy.send_event(WinitUserEvent::WakeUp);
                last_fire = Some(Instant::from(&clock));
            }
        })
        .expect("failed to spawn cef-wake-throttle thread");
    tx
}

fn wait_for_wake_deadline(
    rx: &mpsc::Receiver<MessageLoopTimer>,
    mut timer: MessageLoopTimer,
    last_fire: Option<Instant>,
    wake_policy: &MessageLoopWake,
    clock: &ClockHandle,
) -> Option<MessageLoopTimer> {
    loop {
        timer = drain_earliest_timer(rx, timer);
        let deadline = wake_deadline(timer, last_fire, Duration::from(wake_policy), clock);
        let remaining = deadline.saturating_duration_since(Instant::from(clock));
        if remaining.is_zero() {
            return Some(drain_earliest_timer(rx, timer));
        }
        match rx.recv_timeout(remaining) {
            Ok(next) => timer = timer.min(next),
            Err(mpsc::RecvTimeoutError::Timeout) => return Some(drain_earliest_timer(rx, timer)),
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
}

fn drain_earliest_timer(
    rx: &mpsc::Receiver<MessageLoopTimer>,
    mut timer: MessageLoopTimer,
) -> MessageLoopTimer {
    while let Ok(next) = rx.try_recv() {
        timer = timer.min(next);
    }
    timer
}

fn wake_deadline(
    timer: MessageLoopTimer,
    last_fire: Option<Instant>,
    min_interval: Duration,
    clock: &ClockHandle,
) -> Instant {
    let earliest_interval = last_fire
        .and_then(|instant| instant.checked_add(min_interval))
        .unwrap_or_else(|| Instant::from(clock));
    timer.0.max(earliest_interval)
}

impl Rc for BrowserProcessHandlerBuilder {
    fn as_base(&self) -> &cef_dll_sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl WrapBrowserProcessHandler for BrowserProcessHandlerBuilder {
    fn wrap_rc(&mut self, object: *mut RcImpl<cef_dll_sys::_cef_browser_process_handler_t, Self>) {
        self.object = object;
    }
}

impl Clone for BrowserProcessHandlerBuilder {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self {
            object,
            message_loop_working_requester: self.message_loop_working_requester.clone(),
            extensions: self.extensions.clone(),
            embedded_config: self.embedded_config.clone(),
            wake_request_tx: self.wake_request_tx.clone(),
        }
    }
}

impl ImplBrowserProcessHandler for BrowserProcessHandlerBuilder {
    fn on_before_child_process_launch(&self, command_line: Option<&mut CommandLine>) {
        let Some(command_line) = command_line else {
            return;
        };
        crate::platform::configure_child_process_command_line(command_line);
        command_line.append_switch(Some(&"disable-session-crashed-bubble".into()));
        if !self.extensions.0.is_empty()
            && let Ok(json) = serde_json::to_string(&self.extensions.0)
        {
            command_line.append_switch_with_value(
                Some(&EXTENSIONS_SWITCH.into()),
                Some(&json.as_str().into()),
            );
        }
        let embedded = EmbeddedPageEnvConfig::from(&self.embedded_config);
        if let Ok(json) = serde_json::to_string(&embedded) {
            command_line.append_switch_with_value(
                Some(&EMBEDDED_CONFIG_SWITCH.into()),
                Some(&json.as_str().into()),
            );
        }
    }

    fn on_schedule_message_pump_work(&self, delay_ms: i64) {
        let timer = MessageLoopTimer::from(delay_ms);
        let _ = self.message_loop_working_requester.send(timer);
        if let Some(tx) = &self.wake_request_tx {
            let _ = tx.send(timer);
        }
    }

    #[inline]
    fn get_raw(&self) -> *mut cef_dll_sys::_cef_browser_process_handler_t {
        self.object.cast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cef_wake_throttle_uses_policy_interval() {
        let clock = ClockHandle::default();
        let now = Instant::from(&clock);
        let timer = MessageLoopTimer::from(0);
        let deadline = wake_deadline(timer, Some(now), Duration::from_millis(250), &clock);

        assert!(deadline >= now + Duration::from_millis(250));
    }

    #[test]
    fn cef_wake_throttle_keeps_earliest_timer() {
        let (tx, rx) = mpsc::channel();
        let later = MessageLoopTimer::from(100);
        let earlier = MessageLoopTimer::from(0);
        tx.send(earlier).unwrap();

        assert_eq!(drain_earliest_timer(&rx, later).0, earlier.0);
    }
}
