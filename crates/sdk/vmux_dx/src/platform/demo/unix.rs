#[cfg(not(target_os = "macos"))]
use std::error::Error;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{self, Child, Command};
use std::thread;
use std::time::Duration;

use libc::{SIGKILL, SIGTERM, c_int, kill, pid_t};

use super::{AppCommandConfigured, AppStopped, MatchingPids, SampledProcesses};
#[cfg(not(target_os = "macos"))]
use super::{CapturedScreenshot, DisplayUnlocked, OsWallpaperPath, StudioScreenshotSupported};
#[cfg(not(target_os = "macos"))]
use crate::Result;
use crate::demo::run::telemetry::{ProcessSample, SamplePhase};
#[cfg(not(target_os = "macos"))]
use crate::demo::screenshot::ScreenshotRequest;

#[cfg(not(target_os = "macos"))]
impl TryFrom<()> for StudioScreenshotSupported {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((): ()) -> Result<Self> {
        Err("vmux dx screenshot requires macOS with Screen Recording permission".into())
    }
}

#[cfg(not(target_os = "macos"))]
impl TryFrom<&ScreenshotRequest> for CapturedScreenshot {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(_request: &ScreenshotRequest) -> Result<Self> {
        Err("vmux dx screenshot requires macOS with Screen Recording permission".into())
    }
}

#[cfg(not(target_os = "macos"))]
impl TryFrom<()> for DisplayUnlocked {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((): ()) -> Result<Self> {
        Ok(Self)
    }
}

#[cfg(not(target_os = "macos"))]
impl From<()> for OsWallpaperPath {
    fn from((): ()) -> Self {
        Self(None)
    }
}

impl From<&mut Command> for AppCommandConfigured {
    fn from(command: &mut Command) -> Self {
        command.process_group(0);
        Self
    }
}

impl From<(u32, &Path, &Path, &str, SamplePhase)> for SampledProcesses {
    fn from(
        (root_pid, demo_app, data_dir, desktop_binary, phase): (
            u32,
            &Path,
            &Path,
            &str,
            SamplePhase,
        ),
    ) -> Self {
        let Ok(output) = Command::new("ps")
            .args(["-eo", "pid=,ppid=,pcpu=,rss=,args="])
            .output()
        else {
            return Self(None);
        };
        if !output.status.success() {
            return Self(None);
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let app_needle = demo_app.display().to_string();
        let data_needle = data_dir.display().to_string();
        Self(Some(ProcessSample::from((
            stdout.as_ref(),
            root_pid,
            app_needle.as_str(),
            data_needle.as_str(),
            desktop_binary,
            process::id(),
            phase,
        ))))
    }
}

impl From<(&Path, &Path)> for MatchingPids {
    fn from((demo_app, data_dir): (&Path, &Path)) -> Self {
        let Ok(output) = Command::new("ps").args(["-eo", "pid=,args="]).output() else {
            return Self(Vec::new());
        };
        let self_pid = process::id();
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
        Self(pids)
    }
}

impl From<(Child, &Path, &Path)> for AppStopped {
    fn from((mut app, demo_app, data_dir): (Child, &Path, &Path)) -> Self {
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
        for matched_pid in MatchingPids::from((demo_app, data_dir)).0 {
            signal(matched_pid, false, SIGTERM);
        }
        Self
    }
}
