use std::collections::HashMap;
use std::time::{Duration, Instant};

use vmux_ecs::time::{ThrottleDecision, ThrottlePolicy};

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

impl TryFrom<(&str, &str)> for LocalProcess {
    type Error = ();

    fn try_from((name, executable): (&str, &str)) -> Result<Self, Self::Error> {
        let matches_name = |candidate: &str| {
            let lower = candidate.to_ascii_lowercase();
            let stem = lower.strip_suffix(".exe").unwrap_or(lower.as_str());
            matches!(
                stem,
                "vmux" | "vmux_desktop" | "vmux_service" | "vmux service"
            ) || stem.starts_with("vmux_desktop helper")
        };
        let executable_name = executable.rsplit(['/', '\\']).next().unwrap_or(executable);
        if matches_name(name) || matches_name(executable_name) {
            Ok(Self {
                shell: if executable.is_empty() {
                    name.to_string()
                } else {
                    executable.to_string()
                },
                cwd: String::new(),
                uptime_secs: 0,
            })
        } else {
            Err(())
        }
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
    const REQUEST_POLICY: ThrottlePolicy = ThrottlePolicy {
        interval: Duration::from_secs(2),
        leading: true,
        trailing: true,
    };
}

impl From<(&mut DiscoveryGate, Instant, bool, Option<bool>)> for SamplerNeedsDiscovery {
    fn from(
        (gate, now, requested, undiscovered): (&mut DiscoveryGate, Instant, bool, Option<bool>),
    ) -> Self {
        let anchor = *gate.started_at.get_or_insert(now);
        let since = gate.last_fired.unwrap_or(anchor);
        if now.saturating_duration_since(since) >= DiscoveryGate::POLL_INTERVAL {
            gate.requested = true;
        }
        gate.requested |= requested;
        let Some(undiscovered) = undiscovered else {
            return Self(false);
        };
        if undiscovered {
            gate.started_at.get_or_insert(now);
            gate.last_fired = Some(now);
            gate.trailing_due = None;
            gate.requested = false;
            return Self(true);
        }
        if !gate.requested && gate.trailing_due.is_none_or(|due| now < due) {
            return Self(false);
        }
        let decision = ThrottleDecision::from((
            DiscoveryGate::REQUEST_POLICY,
            now,
            &mut gate.last_fired,
            &mut gate.trailing_due,
        ));
        if decision.fire_now {
            gate.requested = false;
            return Self(true);
        }
        Self(false)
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
}

impl TryFrom<(&mut ProcessSampler, Instant, bool, bool, Vec<u32>)> for ProcessSnapshot {
    type Error = ();

    fn try_from(
        (sampler, now, immediate, rediscover, service_roots): (
            &mut ProcessSampler,
            Instant,
            bool,
            bool,
            Vec<u32>,
        ),
    ) -> Result<Self, Self::Error> {
        let _ = SamplerNeedsDiscovery::from((&mut sampler.discovery, now, rediscover, None));
        if immediate {
            sampler.last_sample = Some(now);
        } else {
            let mut trailing = None;
            let _ = sampler.last_sample.get_or_insert(now);
            let decision = ThrottleDecision::from((
                ThrottlePolicy {
                    interval: sampler.sample_interval,
                    leading: true,
                    trailing: false,
                },
                now,
                &mut sampler.last_sample,
                &mut trailing,
            ));
            if !decision.fire_now {
                return Err(());
            }
        }
        if SamplerNeedsDiscovery::from((
            &mut sampler.discovery,
            now,
            false,
            Some(SamplerNeedsDiscovery::from(&sampler.backend).0),
        ))
        .0
        {
            let _ = SamplerDiscovered::from(&mut sampler.backend);
        }
        let mut snapshot = ProcessSnapshot::from(SamplerSnapshotRequest {
            backend: &mut sampler.backend,
            service_roots,
            tree_limit: ProcessSampler::PROCESS_TREE_LIMIT,
            now,
        });
        snapshot.cpu_ready = sampler.sampled;
        sampler.sample_interval = if sampler.sampled {
            ProcessSampler::SAMPLE_INTERVAL
        } else {
            ProcessSampler::CPU_WARMUP_INTERVAL
        };
        sampler.sampled = true;
        Ok(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_discovery_requests_are_throttled() {
        let origin = Instant::now();
        let mut discovery = DiscoveryGate::default();
        assert!(SamplerNeedsDiscovery::from((&mut discovery, origin, false, Some(true))).0);
        let _ = SamplerNeedsDiscovery::from((&mut discovery, origin, true, None));

        assert!(!SamplerNeedsDiscovery::from((&mut discovery, origin, false, Some(false))).0);
        assert!(
            SamplerNeedsDiscovery::from((
                &mut discovery,
                origin + DiscoveryGate::REQUEST_POLICY.interval,
                false,
                Some(false),
            ))
            .0
        );
    }

    #[test]
    fn periodic_discovery_stays_requested_until_sampling() {
        let origin = Instant::now();
        let mut discovery = DiscoveryGate::default();
        let _ = SamplerNeedsDiscovery::from((&mut discovery, origin, false, None));
        let _ = SamplerNeedsDiscovery::from((
            &mut discovery,
            origin + DiscoveryGate::POLL_INTERVAL,
            false,
            None,
        ));
        let _ = SamplerNeedsDiscovery::from((
            &mut discovery,
            origin + DiscoveryGate::POLL_INTERVAL,
            false,
            None,
        ));

        assert!(
            SamplerNeedsDiscovery::from((
                &mut discovery,
                origin + DiscoveryGate::POLL_INTERVAL,
                false,
                Some(false),
            ))
            .0
        );
    }

    #[test]
    fn vmux_process_match_uses_process_or_executable_name() {
        assert!(LocalProcess::try_from(("vmux_desktop Helper", "")).is_ok());
        assert!(
            LocalProcess::try_from((
                "helper",
                "/Applications/Vmux.app/Contents/MacOS/vmux_service"
            ))
            .is_ok()
        );
        assert!(LocalProcess::try_from(("vmux_desktop.exe", "")).is_ok());
        assert!(
            LocalProcess::try_from(("service", r"C:\Program Files\Vmux\Vmux Service.exe")).is_ok()
        );
        assert!(
            LocalProcess::try_from(("helper", r"C:\Program Files\Vmux\vmux_service.exe")).is_ok()
        );
        assert!(
            LocalProcess::try_from(("codex", "/Users/test/.vmux/projects/repo/codex")).is_err()
        );
        assert!(LocalProcess::try_from(("vmux-lookalike", "")).is_err());
        assert!(LocalProcess::try_from(("helper", "/tmp/not-vmux")).is_err());
    }
}
