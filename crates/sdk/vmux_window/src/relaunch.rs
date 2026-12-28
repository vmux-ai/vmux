use std::env;
use std::ffi::OsString;
use std::path::Path;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::error::{ContextExt, Result as EcsResult, ResultSeverityExt};
use bevy_ecs::prelude::{
    IntoScheduleConfigs, Message, MessageReader, MessageWriter, Res, Resource,
};

use crate::platform::{RelaunchRequest, SpawnedRelaunch};

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct RelaunchEnvConfig {
    pub data_dir: Option<String>,
    pub dyld_library_path: Option<String>,
}

struct ProcessRelaunchEnv;

impl From<ProcessRelaunchEnv> for RelaunchEnvConfig {
    fn from(_: ProcessRelaunchEnv) -> Self {
        let mut config = Self::default();
        for (key, value) in env::vars() {
            match key.as_str() {
                "VMUX_DATA_DIR" => config.data_dir = Some(value),
                "DYLD_LIBRARY_PATH" => config.dyld_library_path = Some(value),
                _ => {}
            }
        }
        config
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct RelaunchPlugin;

impl Plugin for RelaunchPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<RelaunchEnvConfig>() {
            app.insert_resource(RelaunchEnvConfig::from(ProcessRelaunchEnv));
        }
        app.add_message::<RelaunchExeRequest>()
            .add_message::<RelaunchExeSpawned>()
            .add_systems(Update, spawn.in_set(RelaunchSet::Spawn));
    }
}

#[vmux_ecs::system_set]
pub enum RelaunchSet {
    Spawn,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RelaunchExeRequest {
    pub profile: String,
    pub restarting: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RelaunchExeSpawned {
    pub profile: String,
    pub restarting: bool,
}

pub(crate) struct UnixRelaunchSpec<'a> {
    pub(crate) exe: &'a Path,
    pub(crate) pid: u32,
    pub(crate) dyld_library_path: Option<&'a str>,
    pub(crate) profile: Option<&'a str>,
    pub(crate) data_dir: Option<&'a str>,
}

impl From<UnixRelaunchSpec<'_>> for Vec<OsString> {
    fn from(spec: UnixRelaunchSpec<'_>) -> Self {
        let app_bundle = spec.exe.ancestors().nth(3).filter(|path| {
            path.extension().and_then(|extension| extension.to_str()) == Some("app")
        });
        let pid = spec.pid;
        let mut plan: Vec<OsString> = match (app_bundle, spec.dyld_library_path, spec.profile) {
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
                spec.exe.as_os_str().into(),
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
                spec.exe.as_os_str().into(),
                profile.into(),
            ],
            (None, Some(dyld), None) if !dyld.is_empty() => vec![
                "-c".into(),
                format!(
                    "while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; DYLD_LIBRARY_PATH=\"$2\" \"$1\""
                )
                .into(),
                "vmux-relauncher".into(),
                spec.exe.as_os_str().into(),
                dyld.into(),
            ],
            (None, _, None) => vec![
                "-c".into(),
                format!("while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; \"$1\"").into(),
                "vmux-relauncher".into(),
                spec.exe.as_os_str().into(),
            ],
        };
        if app_bundle.is_some()
            && let Some(data_dir) = spec.data_dir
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
}

fn spawn(
    mut requests: MessageReader<RelaunchExeRequest>,
    env_config: Res<RelaunchEnvConfig>,
    mut spawned: MessageWriter<RelaunchExeSpawned>,
) -> EcsResult {
    let Some(request) = requests.read().last().cloned() else {
        return Ok(());
    };
    let exe = env::current_exe()
        .context("failed to spawn relauncher: current_exe() is unavailable")
        .error()?;
    SpawnedRelaunch::try_from(RelaunchRequest {
        exe: &exe,
        profile: &request.profile,
        data_dir: env_config.data_dir.as_deref(),
        dyld_library_path: env_config.dyld_library_path.as_deref(),
    })
    .with_context(|| {
        format!(
            "failed to spawn relauncher for profile '{}'",
            request.profile
        )
    })
    .error()?;
    spawned.write(RelaunchExeSpawned {
        profile: request.profile,
        restarting: request.restarting,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(
        exe: &Path,
        pid: u32,
        dyld_library_path: Option<&str>,
        profile: Option<&str>,
        data_dir: Option<&str>,
    ) -> Vec<OsString> {
        Vec::from(UnixRelaunchSpec {
            exe,
            pid,
            dyld_library_path,
            profile,
            data_dir,
        })
    }

    #[test]
    fn relaunch_plan_opens_app_bundle() {
        let exe = Path::new("/Applications/Vmux.app/Contents/MacOS/vmux_desktop");
        let args = plan(exe, 4242, None, None, None);
        assert_eq!(args[0], "-c");
        assert!(args[1].to_string_lossy().contains("kill -0 4242"));
        assert!(args[1].to_string_lossy().contains("open \"$1\""));
        assert_eq!(args[3], "/Applications/Vmux.app");
    }

    #[test]
    fn relaunch_plan_reexecs_bare_binary_in_dev_with_dyld() {
        let exe = Path::new("/tmp/target/debug/vmux_desktop");
        let args = plan(exe, 7, Some("/rust/lib:/tmp/target/debug/deps"), None, None);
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
        let args = plan(exe, 8, Some(""), None, None);
        let script = args[1].to_string_lossy();
        assert!(!script.contains("DYLD_LIBRARY_PATH"));
        assert!(script.contains("\"$1\""));
        assert_eq!(args.len(), 4);
        assert_eq!(args[3], "/tmp/target/debug/vmux_desktop");
    }

    #[test]
    fn relaunch_plan_keeps_shell_syntax_out_of_script() {
        let exe = Path::new("/tmp/$(touch vmux-injected)");
        let args = plan(exe, 9, Some("`touch vmux-dyld-injected`"), None, None);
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
        let directory = vmux_test::TestTempDir::new("vmux-relaunch").unwrap();
        let launcher = directory
            .write_file(
                "open",
                "#!/bin/sh\nprintf '%s\\0' \"$@\" > \"$VMUX_RELAUNCH_CAPTURE\"\n",
            )
            .unwrap();
        vmux_path::SecurePath::set_mode(&launcher, 0o755).unwrap();
        let capture = directory.join("arguments");
        for profile in [None, Some("work")] {
            let args = plan(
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
        let args = plan(exe, 10, None, Some("client-work"), None);

        assert!(
            args[1]
                .to_string_lossy()
                .contains("open --env \"$2\" \"$1\"")
        );
        assert_eq!(args[3], "/Applications/Vmux.app");
        assert_eq!(args[4], "VMUX_PROFILE=client-work");
    }

    #[test]
    fn relaunch_plugin_preserves_injected_env_config() {
        let expected = RelaunchEnvConfig {
            data_dir: Some("/tmp/injected-vmux-data".to_string()),
            dyld_library_path: Some("/tmp/injected-libs".to_string()),
        };
        let mut app = App::new();
        app.insert_resource(expected.clone())
            .add_plugins(RelaunchPlugin);
        assert_eq!(app.world().resource::<RelaunchEnvConfig>(), &expected);
    }
}
