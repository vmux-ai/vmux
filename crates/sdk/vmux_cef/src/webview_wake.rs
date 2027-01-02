use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::Resource;
use bevy_winit::{EventLoopProxyWrapper, WinitUserEvent};
use vmux_time::ClockHandle;

use crate::core::prelude::{
    DEFAULT_WINDOWLESS_FRAME_RATE, TextureWake, windowless_frame_interval_from_frame_rate,
};

pub(crate) enum WakeSignal {
    Frame,
    IntervalChanged,
}

#[derive(Resource, Clone)]
pub(crate) struct TextureCallbackWake(pub(crate) Option<TextureWake>);

#[derive(Resource, Clone)]
pub(crate) struct TextureIntervalWake {
    pub(crate) min_interval_nanos: Arc<AtomicU64>,
    pub(crate) signal_tx: Option<mpsc::Sender<WakeSignal>>,
}

impl Default for TextureIntervalWake {
    fn default() -> Self {
        let nanos = windowless_frame_interval_from_frame_rate(DEFAULT_WINDOWLESS_FRAME_RATE)
            .as_nanos()
            .min(u64::MAX as u128) as u64;
        Self {
            min_interval_nanos: Arc::new(AtomicU64::new(nanos)),
            signal_tx: None,
        }
    }
}

pub(crate) fn set_texture_wake_min_interval(policy: &TextureIntervalWake, interval: Duration) {
    let nanos = interval.as_nanos().min(u64::MAX as u128) as u64;
    let prev = policy.min_interval_nanos.swap(nanos, Ordering::AcqRel);
    if nanos < prev
        && let Some(tx) = &policy.signal_tx
    {
        let _ = tx.send(WakeSignal::IntervalChanged);
    }
}

pub(crate) fn wait_remaining_interval(
    min_interval_nanos: &AtomicU64,
    rx: &mpsc::Receiver<WakeSignal>,
    last_fire: Instant,
    clock: &ClockHandle,
) -> bool {
    loop {
        let min_interval = Duration::from_nanos(min_interval_nanos.load(Ordering::Acquire));
        let elapsed = Instant::from(clock).saturating_duration_since(last_fire);
        if elapsed >= min_interval {
            return true;
        }
        let remaining = min_interval - elapsed;
        match rx.recv_timeout(remaining) {
            Ok(WakeSignal::IntervalChanged | WakeSignal::Frame) => continue,
            Err(mpsc::RecvTimeoutError::Timeout) => return true,
            Err(mpsc::RecvTimeoutError::Disconnected) => return false,
        }
    }
}

pub(crate) fn spawn_texture_wake_throttler(
    wrapper: &EventLoopProxyWrapper,
    min_interval_nanos: Arc<AtomicU64>,
) -> (TextureWake, mpsc::Sender<WakeSignal>) {
    let proxy = (**wrapper).clone();
    let (tx, rx) = mpsc::channel::<WakeSignal>();
    let control_tx = tx.clone();
    thread::Builder::new()
        .name("cef-texture-wake-throttle".into())
        .spawn(move || {
            let clock = ClockHandle::default();
            let mut last_fire: Option<Instant> = None;
            while let Ok(signal) = rx.recv() {
                if matches!(signal, WakeSignal::IntervalChanged) {
                    continue;
                }
                if let Some(prev) = last_fire
                    && !wait_remaining_interval(&min_interval_nanos, &rx, prev, &clock)
                {
                    break;
                }
                while rx.try_recv().is_ok() {}
                let _ = proxy.send_event(WinitUserEvent::WakeUp);
                last_fire = Some(Instant::from(&clock));
            }
        })
        .expect("failed to spawn cef-texture-wake-throttle thread");

    let wake = Arc::new(move || {
        let _ = tx.send(WakeSignal::Frame);
    }) as TextureWake;
    (wake, control_tx)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, mpsc};
    use std::thread;
    use std::time::Duration;

    use vmux_time::{ClockHandle, Instant};

    use super::{
        TextureIntervalWake, WakeSignal, set_texture_wake_min_interval, wait_remaining_interval,
    };
    use crate::core::prelude::{
        DEFAULT_WINDOWLESS_FRAME_RATE, windowless_frame_interval_from_frame_rate,
    };

    #[test]
    fn texture_wake_throttle_defaults_to_120hz_interval() {
        let policy = TextureIntervalWake::default();
        assert_eq!(
            Duration::from_nanos(policy.min_interval_nanos.load(Ordering::Acquire)),
            windowless_frame_interval_from_frame_rate(DEFAULT_WINDOWLESS_FRAME_RATE)
        );
    }

    #[test]
    fn shortening_texture_wake_interval_interrupts_wait() {
        let (tx, rx) = mpsc::channel::<WakeSignal>();
        let policy = TextureIntervalWake {
            signal_tx: Some(tx),
            ..Default::default()
        };
        set_texture_wake_min_interval(&policy, Duration::from_secs(5));
        let nanos = Arc::clone(&policy.min_interval_nanos);
        let clock = ClockHandle::default();
        let start = Instant::from(&clock);
        let handle = thread::spawn(move || {
            let thread_clock = ClockHandle::default();
            wait_remaining_interval(&nanos, &rx, start, &thread_clock);
        });
        thread::sleep(Duration::from_millis(20));
        set_texture_wake_min_interval(&policy, Duration::from_millis(1));
        handle.join().expect("join waiter thread");
        assert!(Instant::from(&clock).saturating_duration_since(start) < Duration::from_secs(1));
    }
}
