use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread;
use std::time::Duration;

use libc::{SIGKILL, SIGTERM, c_int, kill, pid_t};

use super::DemoPlatform;
use crate::Result;
use crate::demo::telemetry::{ProcessSample, SamplePhase};
use crate::screenshot::{CaptureFrame, ScreenshotRequest};

pub(crate) struct Host;

impl DemoPlatform for Host {
    fn ensure_studio_screenshot_supported() -> Result<()> {
        Err("vmux dx screenshot requires macOS with Screen Recording permission".into())
    }

    fn capture_screenshot(_request: &ScreenshotRequest) -> Result<CaptureFrame> {
        Err("vmux dx screenshot requires macOS with Screen Recording permission".into())
    }

    fn ensure_display_unlocked() -> Result<()> {
        Ok(())
    }

    fn os_wallpaper_path() -> Option<PathBuf> {
        None
    }

    fn configure_app_command(command: &mut Command) {
        command.process_group(0);
    }

    fn sample_processes(
        root_pid: u32,
        demo_app: &Path,
        data_dir: &Path,
        desktop_binary: &str,
        phase: SamplePhase,
    ) -> Option<ProcessSample> {
        let output = Command::new("ps")
            .args(["-eo", "pid=,ppid=,pcpu=,rss=,args="])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let app_needle = demo_app.display().to_string();
        let data_needle = data_dir.display().to_string();
        Some(ProcessSample::parse_ps(
            &stdout,
            root_pid,
            &app_needle,
            &data_needle,
            desktop_binary,
            std::process::id(),
            phase,
        ))
    }

    fn matching_pids(demo_app: &Path, data_dir: &Path) -> Vec<u32> {
        let Ok(output) = Command::new("ps").args(["-eo", "pid=,args="]).output() else {
            return Vec::new();
        };
        let self_pid = std::process::id();
        let app_needle = demo_app.display().to_string();
        let data_needle = data_dir.display().to_string();
        let mut pids = Vec::new();
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let trimmed = line.trim_start();
            let Some((pid_str, args)) = trimmed.split_once(char::is_whitespace) else {
                continue;
            };
            let Ok(pid) = pid_str.parse::<u32>() else {
                continue;
            };
            if pid <= 1 || pid == self_pid {
                continue;
            }
            if !args.contains("Vmux") || args.contains("dx demo") {
                continue;
            }
            let mut matches_target = false;
            for needle in [app_needle.as_str(), data_needle.as_str()] {
                if needle.is_empty() {
                    continue;
                }
                let mut rest = args;
                while let Some((_, after)) = rest.split_once(needle) {
                    let boundary_ok = match after.chars().next() {
                        None => true,
                        Some(ch) => {
                            ch.is_whitespace() || matches!(ch, '/' | '\'' | '"' | ':' | '=')
                        }
                    };
                    if boundary_ok {
                        matches_target = true;
                        break;
                    }
                    rest = after;
                }
                if matches_target {
                    break;
                }
            }
            if matches_target {
                pids.push(pid);
            }
        }
        pids
    }

    fn stop_app(mut app: Child, demo_app: &Path, data_dir: &Path) {
        let signal = |target_pid: u32, process_group: bool, sig: c_int| {
            let Ok(raw_pid) = pid_t::try_from(target_pid) else {
                return;
            };
            if raw_pid <= 1 {
                return;
            }
            let target = if process_group { -raw_pid } else { raw_pid };
            let _ = unsafe { kill(target, sig) };
        };
        let pid = app.id();
        signal(pid, true, SIGTERM);
        thread::sleep(Duration::from_millis(800));
        signal(pid, true, SIGKILL);
        let _ = app.kill();
        let _ = app.wait();
        for matched_pid in Self::matching_pids(demo_app, data_dir) {
            signal(matched_pid, false, SIGTERM);
        }
    }
}
