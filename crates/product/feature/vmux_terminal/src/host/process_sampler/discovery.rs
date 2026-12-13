use bevy_time::{Timer, TimerMode};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub(in crate::host) struct ProcessSnapshot {
    pub samples: HashMap<u32, ProcSample>,
    pub local: Vec<(u32, LocalProcess)>,
    pub cpu_ready: bool,
}

pub(in crate::host) struct ProcSample {
    pub parent: Option<u32>,
    pub cpu: f32,
    pub mem: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::host) struct LocalProcess {
    pub shell: String,
    pub cwd: String,
    pub uptime_secs: u64,
}

impl LocalProcess {
    pub(super) fn matches(name: &str, executable: &str) -> bool {
        let executable_name = executable.rsplit('/').next().unwrap_or(executable);
        Self::matches_name(name) || Self::matches_name(executable_name)
    }

    fn matches_name(name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        matches!(name.as_str(), "vmux" | "vmux_desktop" | "vmux_service")
            || name.starts_with("vmux_desktop helper")
    }
}

pub(super) struct DiscoveryGate {
    poll: Timer,
    requested: bool,
    pub(super) last: Option<Instant>,
}

impl Default for DiscoveryGate {
    fn default() -> Self {
        Self {
            poll: Timer::from_seconds(Self::POLL_INTERVAL_SECONDS, TimerMode::Repeating),
            requested: false,
            last: None,
        }
    }
}

impl DiscoveryGate {
    const POLL_INTERVAL_SECONDS: f32 = 300.0;
    pub(super) const REQUEST_MIN_INTERVAL: Duration = Duration::from_secs(2);

    pub(super) fn tick(&mut self, delta: Duration, requested: bool) {
        self.poll.tick(delta);
        self.requested |= requested || self.poll.just_finished();
    }

    pub(super) fn due(&self, undiscovered: bool) -> bool {
        undiscovered
            || (self.requested
                && self
                    .last
                    .is_none_or(|last| last.elapsed() >= Self::REQUEST_MIN_INTERVAL))
    }

    pub(super) fn finish(&mut self) {
        self.poll.reset();
        self.requested = false;
        self.last = Some(Instant::now());
    }
}
