use std::collections::HashMap;
use std::time::{Duration, Instant};

use vmux_ecs::time::ThrottlePolicy;

use crate::platform::{
    ProcessSamplerBackend, SamplerDiscovered, SamplerNeedsDiscovery, SamplerSnapshotRequest,
};

#[derive(Default)]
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

#[derive(Default)]
struct DiscoveryGate {
    started_at: Option<Instant>,
    last_fired: Option<Instant>,
    trailing_due: Option<Instant>,
    requested: bool,
}

impl DiscoveryGate {
    const POLL_INTERVAL: Duration = Duration::from_secs(300);
    const REQUEST_POLICY: ThrottlePolicy = ThrottlePolicy::new(Duration::from_secs(2));

    fn note(&mut self, now: Instant, requested: bool) {
        let anchor = *self.started_at.get_or_insert(now);
        let since = self.last_fired.unwrap_or(anchor);
        if now.saturating_duration_since(since) >= Self::POLL_INTERVAL {
            self.requested = true;
        }
        self.requested |= requested;
    }

    fn take_due(&mut self, now: Instant, undiscovered: bool) -> bool {
        if undiscovered {
            self.started_at.get_or_insert(now);
            self.last_fired = Some(now);
            self.trailing_due = None;
            self.requested = false;
            return true;
        }
        if !self.requested && self.trailing_due.is_none_or(|due| now < due) {
            return false;
        }
        let decision =
            Self::REQUEST_POLICY.evaluate(now, &mut self.last_fired, &mut self.trailing_due);
        if decision.should_fire() {
            self.requested = false;
            return true;
        }
        false
    }
}

pub(super) struct ProcessSampler {
    last_sample: Option<Instant>,
    sample_interval: Duration,
    discovery: DiscoveryGate,
    sampled: bool,
    backend: ProcessSamplerBackend,
}

impl Default for ProcessSampler {
    fn default() -> Self {
        Self {
            last_sample: None,
            sample_interval: Self::CPU_WARMUP_INTERVAL,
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
        now: Instant,
        immediate: bool,
        rediscover: bool,
        service_roots: impl IntoIterator<Item = u32>,
    ) -> Option<ProcessSnapshot> {
        self.discovery.note(now, rediscover);
        if immediate {
            self.last_sample = Some(now);
        } else {
            let mut trailing = None;
            let _ = self.last_sample.get_or_insert(now);
            let decision = ThrottlePolicy::leading_only(self.sample_interval).evaluate(
                now,
                &mut self.last_sample,
                &mut trailing,
            );
            if !decision.should_fire() {
                return None;
            }
        }
        if self
            .discovery
            .take_due(now, SamplerNeedsDiscovery::from(&self.backend).0)
        {
            let _ = SamplerDiscovered::from(&mut self.backend);
        }
        let mut snapshot = ProcessSnapshot::from(SamplerSnapshotRequest {
            backend: &mut self.backend,
            service_roots: service_roots.into_iter().collect(),
            tree_limit: Self::PROCESS_TREE_LIMIT,
            now,
        });
        snapshot.cpu_ready = self.sampled;
        self.sample_interval = if self.sampled {
            Self::SAMPLE_INTERVAL
        } else {
            Self::CPU_WARMUP_INTERVAL
        };
        self.sampled = true;
        Some(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_discovery_requests_are_throttled() {
        let origin = Instant::now();
        let mut discovery = DiscoveryGate::default();
        assert!(discovery.take_due(origin, true));
        discovery.note(origin, true);

        assert!(!discovery.take_due(origin, false));
        assert!(discovery.take_due(origin + DiscoveryGate::REQUEST_POLICY.interval, false));
    }

    #[test]
    fn periodic_discovery_stays_requested_until_sampling() {
        let origin = Instant::now();
        let mut discovery = DiscoveryGate::default();
        discovery.note(origin, false);
        discovery.note(origin + DiscoveryGate::POLL_INTERVAL, false);
        discovery.note(origin + DiscoveryGate::POLL_INTERVAL, false);

        assert!(discovery.take_due(origin + DiscoveryGate::POLL_INTERVAL, false));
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
