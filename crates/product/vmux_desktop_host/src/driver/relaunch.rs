use std::ffi::OsString;
use std::path::Path;

pub(crate) struct RelaunchProcess;

impl RelaunchProcess {
    pub(crate) fn plan(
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

    pub(crate) fn spawn_current_exe(profile: &str) -> Result<(), String> {
        let exe =
            std::env::current_exe().map_err(|_| "current_exe() is unavailable".to_string())?;
        let dyld = std::env::var("DYLD_LIBRARY_PATH").ok();
        let data_dir = std::env::var("VMUX_DATA_DIR").ok();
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
}
