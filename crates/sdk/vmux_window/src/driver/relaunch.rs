use std::ffi::OsString;
use std::path::Path;

pub struct RelaunchProcess;

impl RelaunchProcess {
    pub fn plan(
        exe: &Path,
        pid: u32,
        dyld_library_path: Option<&str>,
        profile: Option<&str>,
        data_dir: Option<&str>,
    ) -> Vec<OsString> {
        let app_bundle = exe.ancestors().nth(3).filter(|path| {
            path.extension().and_then(|extension| extension.to_str()) == Some("app")
        });
        let mut plan: Vec<OsString> = match (app_bundle, dyld_library_path, profile) {
            (Some(app), _, Some(profile)) => vec![
                "-c".into(),
                format!(
                    "while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; open --env \"$2\" \"$1\""
                )
                .into(),
                "vmux-relauncher".into(),
                app.as_os_str().into(),
                format!("VMUX_PROFILE={profile}").into(),
            ],
            (Some(app), _, None) => vec![
                "-c".into(),
                format!("while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; open \"$1\"").into(),
                "vmux-relauncher".into(),
                app.as_os_str().into(),
            ],
            (None, Some(dyld), Some(profile)) if !dyld.is_empty() => vec![
                "-c".into(),
                format!(
                    "while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; DYLD_LIBRARY_PATH=\"$2\" VMUX_PROFILE=\"$3\" \"$1\""
                )
                .into(),
                "vmux-relauncher".into(),
                exe.as_os_str().into(),
                dyld.into(),
                profile.into(),
            ],
            (None, _, Some(profile)) => vec![
                "-c".into(),
                format!(
                    "while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; VMUX_PROFILE=\"$2\" \"$1\""
                )
                .into(),
                "vmux-relauncher".into(),
                exe.as_os_str().into(),
                profile.into(),
            ],
            (None, Some(dyld), None) if !dyld.is_empty() => vec![
                "-c".into(),
                format!(
                    "while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; DYLD_LIBRARY_PATH=\"$2\" \"$1\""
                )
                .into(),
                "vmux-relauncher".into(),
                exe.as_os_str().into(),
                dyld.into(),
            ],
            (None, _, None) => vec![
                "-c".into(),
                format!("while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; \"$1\"").into(),
                "vmux-relauncher".into(),
                exe.as_os_str().into(),
            ],
        };
        if app_bundle.is_some()
            && let Some(data_dir) = data_dir
        {
            let position = plan.len() - 2;
            let script = plan[1]
                .to_string_lossy()
                .replace("done; open ", &format!("done; open --env \"${position}\" "));
            plan[1] = script.into();
            plan.push(format!("VMUX_DATA_DIR={data_dir}").into());
        }
        plan
    }

    pub fn spawn_current_exe(profile: &str) -> Result<(), String> {
        let exe =
            std::env::current_exe().map_err(|_| "current_exe() is unavailable".to_string())?;
        let data_dir = std::env::var("VMUX_DATA_DIR").ok();
        #[cfg(unix)]
        {
            let dyld = std::env::var("DYLD_LIBRARY_PATH").ok();
            let args = Self::plan(
                &exe,
                std::process::id(),
                dyld.as_deref(),
                Some(profile),
                data_dir.as_deref(),
            );
            std::process::Command::new("sh")
                .args(&args)
                .spawn()
                .map_err(|error| error.to_string())?;
            Ok(())
        }
        #[cfg(target_os = "windows")]
        {
            let mut command = std::process::Command::new("powershell.exe");
            command
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    "try { Wait-Process -Id ([int]$env:VMUX_RELAUNCH_PID) -ErrorAction SilentlyContinue } catch {}; Start-Process -FilePath $env:VMUX_RELAUNCH_EXE",
                ])
                .env("VMUX_RELAUNCH_PID", std::process::id().to_string())
                .env("VMUX_RELAUNCH_EXE", &exe)
                .env("VMUX_PROFILE", profile);
            if let Some(data_dir) = data_dir {
                command.env("VMUX_DATA_DIR", data_dir);
            }
            command.spawn().map_err(|error| error.to_string())?;
            Ok(())
        }
        #[cfg(not(any(unix, target_os = "windows")))]
        {
            let _ = (exe, profile, data_dir);
            Err("relaunch is unsupported on this platform".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn relaunch_plan_opens_app_bundle() {
        let exe = Path::new("/Applications/Vmux.app/Contents/MacOS/vmux_desktop");
        let args = RelaunchProcess::plan(exe, 4242, None, None, None);
        assert_eq!(args[0], "-c");
        assert!(args[1].to_string_lossy().contains("kill -0 4242"));
        assert!(args[1].to_string_lossy().contains("open \"$1\""));
        assert_eq!(args[3], "/Applications/Vmux.app");
    }

    #[test]
    fn relaunch_plan_reexecs_bare_binary_in_dev_with_dyld() {
        let exe = Path::new("/tmp/target/debug/vmux_desktop");
        let args =
            RelaunchProcess::plan(exe, 7, Some("/rust/lib:/tmp/target/debug/deps"), None, None);
        let script = args[1].to_string_lossy();
        assert!(script.contains("kill -0 7"));
        assert!(script.contains("DYLD_LIBRARY_PATH=\"$2\" \"$1\""));
        assert!(!script.contains("open \""));
        assert_eq!(args[3], "/tmp/target/debug/vmux_desktop");
        assert_eq!(args[4], "/rust/lib:/tmp/target/debug/deps");
    }

    #[test]
    fn relaunch_plan_reexecs_bare_binary_without_empty_dyld() {
        let exe = Path::new("/tmp/target/debug/vmux_desktop");
        let args = RelaunchProcess::plan(exe, 8, Some(""), None, None);
        let script = args[1].to_string_lossy();
        assert!(!script.contains("DYLD_LIBRARY_PATH"));
        assert!(script.contains("\"$1\""));
        assert_eq!(args.len(), 4);
        assert_eq!(args[3], "/tmp/target/debug/vmux_desktop");
    }

    #[test]
    fn relaunch_plan_keeps_shell_syntax_out_of_script() {
        let exe = Path::new("/tmp/$(touch vmux-injected)");
        let args = RelaunchProcess::plan(exe, 9, Some("`touch vmux-dyld-injected`"), None, None);
        let script = args[1].to_string_lossy();
        assert!(!script.contains("vmux-injected"));
        assert!(!script.contains("vmux-dyld-injected"));
        assert_eq!(args[3], "/tmp/$(touch vmux-injected)");
        assert_eq!(args[4], "`touch vmux-dyld-injected`");
    }

    #[cfg(unix)]
    #[test]
    fn bundled_restart_preserves_the_copied_data_root_without_shell_evaluation() {
        let exe = Path::new("/Applications/Vmux.app/Contents/MacOS/vmux_desktop");
        let directory = tempfile::tempdir().unwrap();
        let launcher = directory.path().join("open");
        std::fs::write(
            &launcher,
            "#!/bin/sh\nprintf '%s\\0' \"$@\" > \"$VMUX_RELAUNCH_CAPTURE\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
        let capture = directory.path().join("arguments");
        for profile in [None, Some("work")] {
            let args = RelaunchProcess::plan(
                exe,
                999_999,
                None,
                profile,
                Some("/tmp/copy with spaces/$(injected)"),
            );
            let status = std::process::Command::new("/bin/sh")
                .args(args)
                .env("PATH", directory.path())
                .env("VMUX_RELAUNCH_CAPTURE", &capture)
                .status()
                .unwrap();
            assert!(status.success());
            let mut expected = vec!["--env", "VMUX_DATA_DIR=/tmp/copy with spaces/$(injected)"];
            if profile.is_some() {
                expected.extend(["--env", "VMUX_PROFILE=work"]);
            }
            expected.push("/Applications/Vmux.app");
            let actual = std::fs::read_to_string(&capture).unwrap();
            assert_eq!(actual.split_terminator('\0').collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn relaunch_plan_passes_the_selected_profile() {
        let exe = Path::new("/Applications/Vmux.app/Contents/MacOS/vmux_desktop");
        let args = RelaunchProcess::plan(exe, 10, None, Some("client-work"), None);

        assert!(
            args[1]
                .to_string_lossy()
                .contains("open --env \"$2\" \"$1\"")
        );
        assert_eq!(args[3], "/Applications/Vmux.app");
        assert_eq!(args[4], "VMUX_PROFILE=client-work");
    }
}
