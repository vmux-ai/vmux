use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::error::Error;
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProcessGroup {
    Desktop,
    Helper,
    Service,
    Vm,
    #[default]
    Other,
}

impl From<ProcessGroup> for &'static str {
    fn from(group: ProcessGroup) -> Self {
        match group {
            ProcessGroup::Desktop => "desktop",
            ProcessGroup::Helper => "helpers",
            ProcessGroup::Service => "service",
            ProcessGroup::Vm => "vm",
            ProcessGroup::Other => "other",
        }
    }
}

impl From<(&str, &str)> for ProcessGroup {
    fn from((args, desktop_binary): (&str, &str)) -> Self {
        if args.contains("Helper") {
            return Self::Helper;
        }
        if args.contains(" Service") || args.contains("_service") {
            return Self::Service;
        }
        if args.contains("_vm") {
            return Self::Vm;
        }
        if (!desktop_binary.is_empty() && args.contains(desktop_binary))
            || args.contains("/Contents/MacOS/")
        {
            return Self::Desktop;
        }
        Self::Other
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SamplePhase {
    Setup,
    #[default]
    Action,
    Idle,
    Teardown,
}

impl SamplePhase {
    pub(crate) fn hold_duration(hold_sec: f64) -> Duration {
        let sec = if hold_sec.is_finite() && hold_sec > 0.0 {
            hold_sec.min(3600.0)
        } else {
            2.8
        };
        Duration::from_secs_f64(sec)
    }

    pub(crate) fn sleep_sampled(self, total: Duration, sampler: &mut dyn FnMut(Self)) {
        let mut remaining = total;
        let tick = Duration::from_millis(500);
        loop {
            sampler(self);
            if remaining.is_zero() {
                break;
            }
            let step = remaining.min(tick);
            thread::sleep(step);
            remaining = remaining.saturating_sub(step);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct ProcessSample {
    pub phase: SamplePhase,
    pub total_rss_kib: u64,
    pub total_cpu_pct: f64,
    pub process_count: usize,
    pub by_group_rss_kib: BTreeMap<String, u64>,
    pub by_group_cpu_pct: BTreeMap<String, f64>,
}

impl From<(&str, u32, &str, &str, &str, u32, SamplePhase)> for ProcessSample {
    fn from(
        (stdout, root_pid, demo_app, data_dir, desktop_binary, self_pid, phase): (
            &str,
            u32,
            &str,
            &str,
            &str,
            u32,
            SamplePhase,
        ),
    ) -> Self {
        let mut rows: Vec<(u32, u32, f64, u64, &str)> = Vec::new();
        let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for line in stdout.lines() {
            let Some((pid_s, after)) = line.trim_start().split_once(char::is_whitespace) else {
                continue;
            };
            let Some((ppid_s, after)) = after.trim_start().split_once(char::is_whitespace) else {
                continue;
            };
            let Some((cpu_s, after)) = after.trim_start().split_once(char::is_whitespace) else {
                continue;
            };
            let Some((rss_s, after)) = after.trim_start().split_once(char::is_whitespace) else {
                continue;
            };
            let (Ok(pid), Ok(ppid), Ok(cpu), Ok(rss)) = (
                pid_s.parse::<u32>(),
                ppid_s.parse::<u32>(),
                cpu_s.parse::<f64>(),
                rss_s.parse::<u64>(),
            ) else {
                continue;
            };
            let rest = after.trim_start();
            if pid <= 1 || pid == self_pid || rest.contains("dx demo") {
                continue;
            }
            children.entry(ppid).or_default().push(pid);
            rows.push((pid, ppid, cpu, rss, rest));
        }

        let mut matched = BTreeSet::new();
        let mut queue = VecDeque::new();
        if root_pid > 1 {
            matched.insert(root_pid);
            queue.push_back(root_pid);
        }
        for &(pid, _, _, _, args) in &rows {
            let matches_app = !demo_app.is_empty() && args.contains(demo_app);
            let matches_data = !data_dir.is_empty() && args.contains(data_dir);
            if (matches_app || matches_data) && matched.insert(pid) {
                queue.push_back(pid);
            }
        }
        while let Some(parent) = queue.pop_front() {
            if let Some(kids) = children.get(&parent) {
                for &kid in kids {
                    if matched.insert(kid) {
                        queue.push_back(kid);
                    }
                }
            }
        }

        let mut sample = Self {
            phase,
            ..Self::default()
        };
        for &(pid, _, cpu, rss, args) in &rows {
            if !matched.contains(&pid) {
                continue;
            }
            let cpu = if cpu.is_finite() && cpu >= 0.0 {
                cpu
            } else {
                0.0
            };
            sample.process_count += 1;
            sample.total_rss_kib = sample.total_rss_kib.saturating_add(rss);
            sample.total_cpu_pct += cpu;
            let key = <&str>::from(ProcessGroup::from((args, desktop_binary))).to_owned();
            *sample.by_group_rss_kib.entry(key.clone()).or_insert(0) += rss;
            *sample.by_group_cpu_pct.entry(key).or_insert(0.0) += cpu;
        }
        sample.total_cpu_pct = (sample.total_cpu_pct * 10.0).round() / 10.0;
        for value in sample.by_group_cpu_pct.values_mut() {
            *value = (*value * 10.0).round() / 10.0;
        }
        sample
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ResourceBudget {
    pub max_peak_rss_mib: Option<f64>,
    pub max_desktop_idle_cpu_pct: Option<f64>,
    pub max_total_idle_cpu_pct: Option<f64>,
    pub max_process_count: Option<usize>,
    pub forbid_leaked_pids: bool,
}

impl Default for ResourceBudget {
    fn default() -> Self {
        Self {
            max_peak_rss_mib: None,
            max_desktop_idle_cpu_pct: None,
            max_total_idle_cpu_pct: None,
            max_process_count: None,
            forbid_leaked_pids: true,
        }
    }
}

struct EffectiveBudget(Option<ResourceBudget>);

impl From<(Option<&ResourceBudget>, Option<&ResourceBudget>)> for EffectiveBudget {
    fn from((defaults, scenario): (Option<&ResourceBudget>, Option<&ResourceBudget>)) -> Self {
        Self(match (defaults, scenario) {
            (None, None) => None,
            (Some(base), None) => Some(base.clone()),
            (None, Some(over)) => Some(over.clone()),
            (Some(base), Some(over)) => Some(ResourceBudget {
                max_peak_rss_mib: over.max_peak_rss_mib.or(base.max_peak_rss_mib),
                max_desktop_idle_cpu_pct: over
                    .max_desktop_idle_cpu_pct
                    .or(base.max_desktop_idle_cpu_pct),
                max_total_idle_cpu_pct: over.max_total_idle_cpu_pct.or(base.max_total_idle_cpu_pct),
                max_process_count: over.max_process_count.or(base.max_process_count),
                forbid_leaked_pids: over.forbid_leaked_pids,
            }),
        })
    }
}

struct BudgetViolations(Vec<String>);

impl From<(&ResourceBudget, &DemoTelemetry)> for BudgetViolations {
    fn from((budget, telemetry): (&ResourceBudget, &DemoTelemetry)) -> Self {
        let mut violations = Vec::new();
        if let Some(limit) = budget.max_peak_rss_mib
            && telemetry.peak_rss_mib > limit
        {
            violations.push(format!(
                "peak RSS {:.1} MiB exceeded budget {:.1} MiB",
                telemetry.peak_rss_mib, limit
            ));
        }
        if let Some(limit) = budget.max_desktop_idle_cpu_pct
            && telemetry.desktop_idle_cpu_p95_pct > limit
        {
            violations.push(format!(
                "desktop idle p95 CPU {:.1}% exceeded budget {:.1}%",
                telemetry.desktop_idle_cpu_p95_pct, limit
            ));
        }
        if let Some(limit) = budget.max_total_idle_cpu_pct
            && telemetry.idle_cpu_p95_pct > limit
        {
            violations.push(format!(
                "total idle p95 CPU {:.1}% exceeded budget {:.1}%",
                telemetry.idle_cpu_p95_pct, limit
            ));
        }
        if let Some(limit) = budget.max_process_count
            && telemetry.max_process_count > limit
        {
            violations.push(format!(
                "process count {} exceeded budget {}",
                telemetry.max_process_count, limit
            ));
        }
        if budget.forbid_leaked_pids && !telemetry.leaked_pids_after_stop.is_empty() {
            violations.push(format!(
                "leaked {} process(es) after stop: {:?}",
                telemetry.leaked_pids_after_stop.len(),
                telemetry.leaked_pids_after_stop
            ));
        }
        Self(violations)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StepLatency {
    pub action: String,
    pub duration_ms: u64,
    #[serde(default)]
    pub settle_ms: Vec<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct DemoTelemetry {
    pub sample_count: usize,
    pub peak_rss_mib: f64,
    pub end_rss_mib: f64,
    #[serde(default)]
    pub peak_rss_by_group_mib: BTreeMap<String, f64>,
    pub avg_cpu_pct: f64,
    pub peak_cpu_pct: f64,
    pub idle_cpu_p95_pct: f64,
    pub desktop_idle_cpu_p95_pct: f64,
    pub max_process_count: usize,
    #[serde(default)]
    pub leaked_pids_after_stop: Vec<u32>,
    pub total_settle_ms: u64,
    pub max_settle_ms: u64,
    #[serde(default)]
    pub steps: Vec<StepLatency>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub budget_violations: Vec<String>,
}

impl
    From<(
        &[ProcessSample],
        Vec<StepLatency>,
        Vec<u32>,
        Option<&ResourceBudget>,
    )> for DemoTelemetry
{
    fn from(
        (samples, steps, leaked_pids_after_stop, budget): (
            &[ProcessSample],
            Vec<StepLatency>,
            Vec<u32>,
            Option<&ResourceBudget>,
        ),
    ) -> Self {
        let mut peak_rss_kib = 0u64;
        let mut peak_by_group: BTreeMap<String, u64> = BTreeMap::new();
        let mut cpu_sum = 0.0f64;
        let mut peak_cpu_pct = 0.0f64;
        let mut idle_total_cpus = Vec::new();
        let mut idle_desktop_cpus = Vec::new();
        let mut max_process_count = 0usize;

        for sample in samples {
            peak_rss_kib = peak_rss_kib.max(sample.total_rss_kib);
            cpu_sum += sample.total_cpu_pct;
            peak_cpu_pct = peak_cpu_pct.max(sample.total_cpu_pct);
            max_process_count = max_process_count.max(sample.process_count);
            for (group, &rss) in &sample.by_group_rss_kib {
                let entry = peak_by_group.entry(group.clone()).or_insert(0);
                *entry = (*entry).max(rss);
            }
            if sample.phase == SamplePhase::Idle {
                idle_total_cpus.push(sample.total_cpu_pct);
                idle_desktop_cpus.push(
                    sample
                        .by_group_cpu_pct
                        .get(<&str>::from(ProcessGroup::Desktop))
                        .copied()
                        .unwrap_or(0.0),
                );
            }
        }

        let end_rss_kib = samples.last().map(|s| s.total_rss_kib).unwrap_or(0);
        let avg_cpu_pct = if samples.is_empty() {
            0.0
        } else {
            ((cpu_sum / samples.len() as f64) * 10.0).round() / 10.0
        };
        let peak_rss_by_group_mib = peak_by_group
            .into_iter()
            .map(|(k, v)| (k, ((v as f64 / 1024.0) * 10.0).round() / 10.0))
            .collect();
        let total_settle_ms: u64 = steps.iter().flat_map(|s| s.settle_ms.iter().copied()).sum();
        let max_settle_ms = steps
            .iter()
            .flat_map(|s| s.settle_ms.iter().copied())
            .max()
            .unwrap_or(0);
        let percentile_95 = |mut values: Vec<f64>| -> f64 {
            if values.is_empty() {
                return 0.0;
            }
            values.sort_by(|a, b| a.total_cmp(b));
            let idx = ((values.len() as f64 * 0.95).ceil() as usize)
                .saturating_sub(1)
                .min(values.len() - 1);
            (values[idx] * 10.0).round() / 10.0
        };

        let mut summary = Self {
            sample_count: samples.len(),
            peak_rss_mib: ((peak_rss_kib as f64 / 1024.0) * 10.0).round() / 10.0,
            end_rss_mib: ((end_rss_kib as f64 / 1024.0) * 10.0).round() / 10.0,
            peak_rss_by_group_mib,
            avg_cpu_pct,
            peak_cpu_pct: (peak_cpu_pct * 10.0).round() / 10.0,
            idle_cpu_p95_pct: percentile_95(idle_total_cpus),
            desktop_idle_cpu_p95_pct: percentile_95(idle_desktop_cpus),
            max_process_count,
            leaked_pids_after_stop,
            total_settle_ms,
            max_settle_ms,
            steps,
            budget_violations: Vec::new(),
        };
        if let Some(budget) = budget {
            summary.budget_violations = BudgetViolations::from((budget, &summary)).0;
        }
        summary
    }
}

impl
    TryFrom<(
        &[ProcessSample],
        Vec<StepLatency>,
        Vec<u32>,
        Option<&ResourceBudget>,
        Option<&ResourceBudget>,
        &str,
    )> for DemoTelemetry
{
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (samples, steps, leaked_pids_after_stop, defaults, scenario, slug): (
            &[ProcessSample],
            Vec<StepLatency>,
            Vec<u32>,
            Option<&ResourceBudget>,
            Option<&ResourceBudget>,
            &str,
        ),
    ) -> crate::Result<Self> {
        let budget = EffectiveBudget::from((defaults, scenario)).0;
        let summary = Self::from((samples, steps, leaked_pids_after_stop, budget.as_ref()));
        println!("{}", summary.summary_line(slug));
        if !summary.budget_violations.is_empty() {
            return Err(format!(
                "[{slug}] resource budget violated: {}",
                summary.budget_violations.join("; ")
            )
            .into());
        }
        Ok(summary)
    }
}

impl DemoTelemetry {
    pub(crate) fn summary_line(&self, slug: &str) -> String {
        format!(
            "  [telemetry] {slug}: peak_rss={:.1}MiB end_rss={:.1}MiB cpu_avg={:.1}% cpu_peak={:.1}% idle_p95={:.1}% (desktop={:.1}%) procs={} settle_max={}ms leaked={}",
            self.peak_rss_mib,
            self.end_rss_mib,
            self.avg_cpu_pct,
            self.peak_cpu_pct,
            self.idle_cpu_p95_pct,
            self.desktop_idle_cpu_p95_pct,
            self.max_process_count,
            self.max_settle_ms,
            self.leaked_pids_after_stop.len()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ps_tree_including_descendants_and_excludes_unrelated_or_dx_demo() {
        let ps = "\
  100     1   3.2 204800 /tmp/Vmux (demo-vid-layout-9).app/Contents/MacOS/vmux_desktop --profile gregor
  101   100   8.5 307200 /tmp/Vmux (demo-vid-layout-9).app/Contents/Frameworks/Vmux Helper (Renderer).app/Contents/MacOS/Vmux Helper (Renderer) --type=renderer
  102   100   1.4  51200 /tmp/Vmux (demo-vid-layout-9).app/Contents/MacOS/Vmux Service --data-dir /tmp/vmux-demo-run-layout
  103   102   0.5  20480 /bin/zsh -c cargo test
  200     1  42.0 999999 /Applications/Vmux.app/Contents/MacOS/vmux_desktop --profile personal
  300     1   5.0  40960 /usr/local/bin/vmux dx demo --only layout
";
        let sample = ProcessSample::from((
            ps,
            100,
            "/tmp/Vmux (demo-vid-layout-9).app",
            "/tmp/vmux-demo-run-layout",
            "vmux_desktop",
            999,
            SamplePhase::Idle,
        ));
        assert_eq!(sample.process_count, 4);
        assert_eq!(sample.total_rss_kib, 204800 + 307200 + 51200 + 20480);
        assert_eq!(sample.total_cpu_pct, 13.6);
        assert_eq!(sample.by_group_rss_kib.get("desktop"), Some(&204800));
        assert_eq!(sample.by_group_rss_kib.get("helpers"), Some(&307200));
        assert_eq!(sample.by_group_rss_kib.get("service"), Some(&51200));
        assert_eq!(sample.by_group_rss_kib.get("other"), Some(&20480));
        assert_eq!(sample.by_group_cpu_pct.get("desktop"), Some(&3.2));
    }

    #[test]
    fn summarizes_samples_latencies_and_evaluates_resource_budget() {
        let mut action_by_rss = BTreeMap::new();
        action_by_rss.insert("desktop".into(), 204800);
        action_by_rss.insert("helpers".into(), 409600);
        let mut action_by_cpu = BTreeMap::new();
        action_by_cpu.insert("desktop".into(), 45.0);
        action_by_cpu.insert("helpers".into(), 65.0);

        let mut idle_by_rss = BTreeMap::new();
        idle_by_rss.insert("desktop".into(), 215040);
        let mut idle_by_cpu = BTreeMap::new();
        idle_by_cpu.insert("desktop".into(), 24.5);

        let samples = vec![
            ProcessSample {
                phase: SamplePhase::Action,
                total_rss_kib: 614400,
                total_cpu_pct: 110.0,
                process_count: 6,
                by_group_rss_kib: action_by_rss,
                by_group_cpu_pct: action_by_cpu,
            },
            ProcessSample {
                phase: SamplePhase::Idle,
                total_rss_kib: 215040,
                total_cpu_pct: 26.0,
                process_count: 5,
                by_group_rss_kib: idle_by_rss,
                by_group_cpu_pct: idle_by_cpu,
            },
        ];
        let steps = vec![StepLatency {
            action: "navigate".into(),
            duration_ms: 3200,
            settle_ms: vec![420, 810],
        }];
        let budget = ResourceBudget {
            max_peak_rss_mib: Some(500.0),
            max_desktop_idle_cpu_pct: Some(15.0),
            max_total_idle_cpu_pct: Some(30.0),
            max_process_count: Some(5),
            forbid_leaked_pids: true,
        };
        let summary = DemoTelemetry::from((samples.as_slice(), steps, vec![4242], Some(&budget)));
        assert_eq!(summary.sample_count, 2);
        assert_eq!(summary.peak_rss_mib, 600.0);
        assert_eq!(summary.end_rss_mib, 210.0);
        assert_eq!(summary.peak_cpu_pct, 110.0);
        assert_eq!(summary.desktop_idle_cpu_p95_pct, 24.5);
        assert_eq!(summary.idle_cpu_p95_pct, 26.0);
        assert_eq!(summary.total_settle_ms, 1230);
        assert_eq!(summary.max_settle_ms, 810);
        assert_eq!(summary.budget_violations.len(), 4);
        assert!(summary.summary_line("layout").contains("peak_rss=600.0MiB"));
    }

    #[test]
    fn effective_budget_overrides_defaults_field_by_field() {
        let base = ResourceBudget {
            max_peak_rss_mib: Some(2048.0),
            max_desktop_idle_cpu_pct: Some(20.0),
            max_total_idle_cpu_pct: None,
            max_process_count: Some(40),
            forbid_leaked_pids: true,
        };
        let over = ResourceBudget {
            max_peak_rss_mib: Some(4096.0),
            max_desktop_idle_cpu_pct: None,
            max_total_idle_cpu_pct: Some(50.0),
            max_process_count: None,
            forbid_leaked_pids: false,
        };
        let merged = EffectiveBudget::from((Some(&base), Some(&over))).0.unwrap();
        assert_eq!(merged.max_peak_rss_mib, Some(4096.0));
        assert_eq!(merged.max_desktop_idle_cpu_pct, Some(20.0));
        assert_eq!(merged.max_total_idle_cpu_pct, Some(50.0));
        assert_eq!(merged.max_process_count, Some(40));
        assert!(!merged.forbid_leaked_pids);
    }
}
