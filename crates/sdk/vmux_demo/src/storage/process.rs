use std::collections::BTreeMap;
use std::fs;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use crate::Result;
use crate::demo::telemetry::{ProcessSample, SamplePhase};

pub(crate) struct ProcessControl;

impl ProcessControl {
    pub(crate) fn ensure_display_unlocked() -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            if let Ok(output) = Command::new("ioreg")
                .args(["-n", "Root", "-d1", "-a"])
                .output()
            {
                let text = String::from_utf8_lossy(&output.stdout);
                if let Some((_, after)) = text.split_once("<key>IOConsoleLocked</key>")
                    && after.trim_start().starts_with("<true/>")
                {
                    return Err(
                        "macOS screen is locked (IOConsoleLocked=true); unlock display before running vmux dx demo"
                            .into(),
                    );
                }
            }
        }
        Ok(())
    }

    pub(crate) fn spawn_app_in(
        app_bin: &Path,
        env_map: &BTreeMap<String, String>,
        cwd: Option<&Path>,
    ) -> Result<Child> {
        let mut cmd = Command::new(app_bin);
        cmd.envs(env_map)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        #[cfg(unix)]
        cmd.process_group(0);
        Ok(cmd.spawn()?)
    }

    pub(crate) fn sample_processes(
        root_pid: u32,
        demo_app: &Path,
        data_dir: &Path,
        desktop_binary: &str,
        phase: SamplePhase,
    ) -> Option<ProcessSample> {
        #[cfg(unix)]
        {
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
        #[cfg(not(unix))]
        {
            let _ = (root_pid, demo_app, data_dir, desktop_binary, phase);
            None
        }
    }

    pub(crate) fn matching_pids(demo_app: &Path, data_dir: &Path) -> Vec<u32> {
        #[cfg(unix)]
        {
            let Ok(output) = Command::new("ps").args(["-eo", "pid=,args="]).output() else {
                return Vec::new();
            };
            let self_pid = std::process::id() as libc::pid_t;
            let app_needle = demo_app.display().to_string();
            let data_needle = data_dir.display().to_string();
            let mut pids = Vec::new();
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                let trimmed = line.trim_start();
                let Some((pid_str, args)) = trimmed.split_once(char::is_whitespace) else {
                    continue;
                };
                let Ok(pid) = pid_str.parse::<libc::pid_t>() else {
                    continue;
                };
                if pid <= 1 || pid == self_pid {
                    continue;
                }
                let is_vmux_proc = args.contains("Vmux") && !args.contains("dx demo");
                let arg_line = ArgBoundary(args);
                let matches_target = (!app_needle.is_empty() && arg_line.contains(&app_needle))
                    || (!data_needle.is_empty() && arg_line.contains(&data_needle));
                if is_vmux_proc && matches_target {
                    pids.push(pid as u32);
                }
            }
            pids
        }
        #[cfg(not(unix))]
        {
            let _ = (demo_app, data_dir);
            Vec::new()
        }
    }

    pub(crate) fn stop_app(mut app: Child, demo_app: &Path, data_dir: &Path) {
        #[cfg(unix)]
        {
            let pid = app.id() as libc::pid_t;
            unsafe {
                libc::killpg(pid, libc::SIGTERM);
            }
            thread::sleep(Duration::from_millis(800));
            unsafe {
                libc::killpg(pid, libc::SIGKILL);
            }
        }
        let _ = app.kill();
        let _ = app.wait();
        #[cfg(unix)]
        Self::stop_matching_vmux(demo_app, data_dir);
    }

    #[cfg(unix)]
    fn stop_matching_vmux(demo_app: &Path, data_dir: &Path) {
        let Ok(output) = Command::new("ps").args(["-eo", "pid=,args="]).output() else {
            return;
        };
        let self_pid = std::process::id() as libc::pid_t;
        let app_needle = demo_app.display().to_string();
        let data_needle = data_dir.display().to_string();
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let trimmed = line.trim_start();
            let Some((pid_str, args)) = trimmed.split_once(char::is_whitespace) else {
                continue;
            };
            let Ok(pid) = pid_str.parse::<libc::pid_t>() else {
                continue;
            };
            if pid <= 1 || pid == self_pid {
                continue;
            }
            let is_vmux_proc = args.contains("Vmux") && !args.contains("dx demo");
            let arg_line = ArgBoundary(args);
            let matches_target = (!app_needle.is_empty() && arg_line.contains(&app_needle))
                || (!data_needle.is_empty() && arg_line.contains(&data_needle));
            if is_vmux_proc && matches_target {
                unsafe {
                    libc::kill(pid, libc::SIGTERM);
                }
            }
        }
    }

    pub(crate) fn boot_isolated_vm(
        cli_bin: &Path,
        data_dir: &Path,
        repo_root: &Path,
        env_map: &BTreeMap<String, String>,
    ) -> Result<PathBuf> {
        let cdir = data_dir.join("test").join("containers");
        fs::create_dir_all(&cdir)?;
        if let Some(home) = std::env::var_os("HOME") {
            let src = PathBuf::from(&home)
                .join("Library")
                .join("Application Support")
                .join("Vmux")
                .join("containers");
            if src.is_dir() {
                for item in [
                    "alpine.tar.gz",
                    "data.raw",
                    "helpers",
                    "kernel.raw",
                    "rootfs",
                    "ssh-key",
                ] {
                    let from = src.join(item);
                    if from.exists() {
                        let _ = Command::new("cp")
                            .args(["-c", "-R"])
                            .arg(&from)
                            .arg(cdir.join(item))
                            .status();
                    }
                }
            }
            let settings = format!(
                "(\n    directory: {:?},\n    shared_directory: {:?},\n    cpus: 2,\n    memory_mib: 2048,\n    disk_gib: 32,\n)\n",
                cdir.display().to_string(),
                PathBuf::from(&home).display().to_string(),
            );
            vmux_path::AtomicFile::write_with_mode(
                cdir.join("settings.ron"),
                settings.as_bytes(),
                0o644,
            )?;
        }

        let start_status = Command::new(cli_bin)
            .args(["container", "start"])
            .envs(env_map)
            .status()?;
        if !start_status.success() {
            return Err("vmux container start failed".into());
        }
        let sock = cdir.join("docker.sock");
        let compose_file = repo_root
            .join("examples")
            .join("containers")
            .join("compose.yaml");
        let up_status = Command::new("docker")
            .args(["compose", "-f"])
            .arg(&compose_file)
            .args(["up", "-d"])
            .envs(env_map)
            .env("DOCKER_HOST", format!("unix://{}", sock.display()))
            .status()?;
        if !up_status.success() {
            return Err("docker compose up -d failed".into());
        }
        for _ in 0..20 {
            let ready = Command::new("curl")
                .args(["-fsS", "-m", "2", "http://127.0.0.1:8080/"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success());
            if ready {
                println!("  [vm] Linux VM + vmux-demo-web-1 live on http://127.0.0.1:8080/");
                return Ok(sock);
            }
            thread::sleep(Duration::from_millis(500));
        }
        Err("isolated container http://127.0.0.1:8080/ did not respond".into())
    }
}

#[cfg(unix)]
struct ArgBoundary<'a>(&'a str);

#[cfg(unix)]
impl ArgBoundary<'_> {
    fn contains(&self, needle: &str) -> bool {
        let mut rest = self.0;
        while let Some((_, after)) = rest.split_once(needle) {
            let boundary_ok = match after.chars().next() {
                None => true,
                Some(ch) => ch.is_whitespace() || matches!(ch, '/' | '\'' | '"' | ':' | '='),
            };
            if boundary_ok {
                return true;
            }
            rest = after;
        }
        false
    }
}
