use std::collections::HashMap;
use std::time::{Duration, Instant};

use bevy::prelude::*;

use crate::platform::{Host, ProcessSamplerBackend, TerminalPlatform};

pub(crate) struct ProcessSnapshot {
    pub(crate) samples: HashMap<u32, ProcSample>,
    pub(crate) local: Vec<(u32, LocalProcess)>,
    pub(crate) cpu_ready: bool,
}

pub(crate) struct ProcSample {
    pub(crate) parent: Option<u32>,
    pub(crate) cpu: f32,
    pub(crate) mem: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LocalProcess {
    pub(crate) shell: String,
    pub(crate) cwd: String,
    pub(crate) uptime_secs: u64,
}

impl LocalProcess {
    pub(crate) fn matches(name: &str, executable: &str) -> bool {
        let executable_name = executable.rsplit(['/', '\\']).next().unwrap_or(executable);
        Self::matches_name(name) || Self::matches_name(executable_name)
    }

    fn matches_name(name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        let stem = name.strip_suffix(".exe").unwrap_or(name.as_str());
        matches!(
            stem,
            "vmux" | "vmux_desktop" | "vmux_service" | "vmux service"
        ) || stem.starts_with("vmux_desktop helper")
    }
}

struct DiscoveryGate {
    poll: Timer,
    requested: bool,
    since_last: Option<Duration>,
}

impl Default for DiscoveryGate {
    fn default() -> Self {
        Self {
            poll: Timer::from_seconds(Self::POLL_INTERVAL_SECONDS, TimerMode::Repeating),
            requested: false,
            since_last: None,
        }
    }
}

impl DiscoveryGate {
    const POLL_INTERVAL_SECONDS: f32 = 300.0;
    const REQUEST_MIN_INTERVAL: Duration = Duration::from_secs(2);

    fn tick(&mut self, delta: Duration, requested: bool) {
        if let Some(elapsed) = &mut self.since_last {
            *elapsed = elapsed.saturating_add(delta);
        }
        self.poll.tick(delta);
        self.requested |= requested || self.poll.just_finished();
    }

    fn due(&self, undiscovered: bool) -> bool {
        undiscovered
            || (self.requested
                && self
                    .since_last
                    .is_none_or(|elapsed| elapsed >= Self::REQUEST_MIN_INTERVAL))
    }

    fn finish(&mut self) {
        self.poll.reset();
        self.requested = false;
        self.since_last = Some(Duration::ZERO);
    }
}

pub(super) struct ProcessSampler {
    sample_poll: Timer,
    discovery: DiscoveryGate,
    sampled: bool,
    backend: ProcessSamplerBackend,
}

impl Default for ProcessSampler {
    fn default() -> Self {
        Self {
            sample_poll: Timer::new(Self::CPU_WARMUP_INTERVAL, TimerMode::Repeating),
            discovery: DiscoveryGate::default(),
            sampled: false,
            backend: ProcessSamplerBackend::default(),
        }
    }
}

impl ProcessSampler {
    const PROCESS_TREE_LIMIT: usize = 4096;
    const SAMPLE_INTERVAL: Duration = Duration::from_secs(5);
    const CPU_WARMUP_INTERVAL: Duration = Duration::from_millis(250);

    pub fn refresh(
        &mut self,
        delta: Duration,
        immediate: bool,
        rediscover: bool,
        service_roots: impl IntoIterator<Item = u32>,
    ) -> Option<ProcessSnapshot> {
        self.sample_poll.tick(delta);
        self.discovery.tick(delta, rediscover);
        if !immediate && !self.sample_poll.just_finished() {
            return None;
        }
        if self
            .discovery
            .due(Host::needs_initial_discovery(&self.backend))
        {
            Host::discover(&mut self.backend);
            self.discovery.finish();
        }
        self.sample_poll.reset();
        let mut snapshot = Host::snapshot(
            &mut self.backend,
            service_roots.into_iter().collect(),
            Self::PROCESS_TREE_LIMIT,
            Instant::now(),
        );
        snapshot.cpu_ready = self.sampled;
        self.sample_poll.set_duration(if self.sampled {
            Self::SAMPLE_INTERVAL
        } else {
            Self::CPU_WARMUP_INTERVAL
        });
        self.sampled = true;
        Some(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_discovery_requests_are_throttled() {
        let mut discovery = DiscoveryGate::default();
        discovery.finish();
        discovery.tick(Duration::ZERO, true);

        assert!(!discovery.due(false));
        discovery.tick(DiscoveryGate::REQUEST_MIN_INTERVAL, false);
        assert!(discovery.due(false));
    }

    #[test]
    fn periodic_discovery_stays_requested_until_sampling() {
        let mut discovery = DiscoveryGate::default();
        discovery.tick(Duration::from_secs(300), false);
        discovery.tick(Duration::ZERO, false);

        assert!(discovery.due(false));
    }

    #[test]
    fn vmux_process_match_uses_process_or_executable_name() {
        assert!(LocalProcess::matches("vmux_desktop Helper", ""));
        assert!(LocalProcess::matches(
            "helper",
            "/Applications/Vmux.app/Contents/MacOS/vmux_service"
        ));
        assert!(LocalProcess::matches("vmux_desktop.exe", ""));
        assert!(LocalProcess::matches(
            "service",
            r"C:\Program Files\Vmux\Vmux Service.exe"
        ));
        assert!(LocalProcess::matches(
            "helper",
            r"C:\Program Files\Vmux\vmux_service.exe"
        ));
        assert!(!LocalProcess::matches(
            "codex",
            "/Users/test/.vmux/projects/repo/codex"
        ));
        assert!(!LocalProcess::matches("vmux-lookalike", ""));
        assert!(!LocalProcess::matches("helper", "/tmp/not-vmux"));
    }
}
