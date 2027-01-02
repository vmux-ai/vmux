#[cfg(any(feature = "dx", feature = "runtime"))]
use std::env;
#[cfg(feature = "dx")]
use std::num::NonZero;
#[cfg(feature = "runtime")]
use std::path::PathBuf;

use bevy_app::{App, AppExit};
#[cfg(feature = "runtime")]
use bevy_ecs::name::Name;
#[cfg(feature = "runtime")]
use vmux_api::inspect::RuntimeKind;
#[cfg(feature = "dx")]
use vmux_dx::ci::{CiFeature, CiWorkflowPlugin};
#[cfg(feature = "dx")]
use vmux_dx::package::PackageWorkflowPlugin;
#[cfg(feature = "dx")]
use vmux_dx::package::updates::AutoUpdateSession;
use vmux_ecs::time::TimePlugin;
#[cfg(feature = "dx")]
use vmux_manifest::manifest::FeatureManifest;
#[cfg(feature = "runtime")]
use vmux_path::EnvText;

fn main() -> AppExit {
    #[cfg(feature = "runtime")]
    let entrypoint = CliEntrypoint::default();
    #[cfg(all(feature = "dx", feature = "runtime"))]
    if env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "tui" || arg == "start")
    {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::ErrorHandlerPlugin::default(),
            vmux_manifest::RegistryPlugin,
            vmux_dx::ManifestPlugin,
            vmux_tui::TuiPlugin,
            vmux_cli::CliRuntimePlugin,
        ));
        let _ = PostMortemAttached::from((entrypoint, &mut app));
        return app.run();
    }
    #[cfg(feature = "dx")]
    if let Some(code) = AutoUpdateSession::default().0 {
        return match NonZero::new(code) {
            None => AppExit::Success,
            Some(code) => AppExit::Error(code),
        };
    }
    #[cfg(feature = "dx")]
    {
        let args = env::args_os().skip(1);
        let ci_manifest: &'static FeatureManifest = CiFeature::MANIFEST.into();
        if vmux_dx::DxSelection::from((args.collect(), [ci_manifest.clone()].as_slice())).0 {
            let mut app = App::new();
            app.add_plugins((
                vmux_ecs::ErrorHandlerPlugin::default(),
                TimePlugin,
                vmux_ecs::OperationPlugin,
                vmux_dx::JobsPlugin,
                vmux_manifest::RegistryPlugin,
                vmux_dx::DxPlugin,
                PackageWorkflowPlugin,
                CiWorkflowPlugin,
                vmux_cli::CliRuntimePlugin,
            ));
            #[cfg(feature = "demo")]
            app.add_plugins(vmux_cli::DemoDxPlugin);
            #[cfg(feature = "runtime")]
            let _ = PostMortemAttached::from((entrypoint, &mut app));
            return app.run();
        }
    }
    #[cfg(feature = "runtime")]
    {
        AppExit::from(entrypoint)
    }
    #[cfg(not(feature = "runtime"))]
    {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::ErrorHandlerPlugin::default(),
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_dx::JobsPlugin,
            vmux_manifest::RegistryPlugin,
            vmux_dx::DxPlugin,
            PackageWorkflowPlugin,
            CiWorkflowPlugin,
            vmux_cli::CliRuntimePlugin,
        ));
        #[cfg(feature = "demo")]
        app.add_plugins(vmux_cli::DemoDxPlugin);
        app.run()
    }
}

#[cfg(feature = "runtime")]
struct CliEntrypoint {
    snapshot_path: Option<PathBuf>,
}

#[cfg(feature = "runtime")]
impl Default for CliEntrypoint {
    fn default() -> Self {
        if let Some(raw) = EnvText::from("VMUX_INSPECT_SNAPSHOT").0
            && !raw.trim().is_empty()
        {
            return Self {
                snapshot_path: Some(PathBuf::from(raw)),
            };
        }
        let mut args = env::args_os().skip(1);
        let mut snapshot_path = None;
        while let Some(arg) = args.next() {
            if arg == "--" {
                break;
            }
            if arg == "--inspect-snapshot" {
                snapshot_path = args.next().map(PathBuf::from);
                break;
            }
            if let Some(value) = arg
                .to_str()
                .and_then(|s| s.strip_prefix("--inspect-snapshot="))
                && !value.is_empty()
            {
                snapshot_path = Some(PathBuf::from(value));
                break;
            }
        }
        Self { snapshot_path }
    }
}

#[cfg(feature = "runtime")]
#[derive(Clone, Copy)]
struct PostMortemAttached;

#[cfg(feature = "runtime")]
impl From<(CliEntrypoint, &mut App)> for PostMortemAttached {
    fn from((entrypoint, app): (CliEntrypoint, &mut App)) -> Self {
        if let Some(path) = entrypoint.snapshot_path {
            app.world_mut().spawn((
                Name::new("CLI runtime"),
                vmux_inspect::RuntimeIdentity::from(RuntimeKind::Cli),
                vmux_cli::CliPostMortem(path),
            ));
            app.add_plugins(vmux_inspect::InspectProbePlugin);
        }
        Self
    }
}

#[cfg(feature = "runtime")]
impl From<CliEntrypoint> for AppExit {
    fn from(entrypoint: CliEntrypoint) -> Self {
        vmux_ecs::AsyncRuntime::new().handle.block_on(async {
            let mut app = App::new();
            let runtime = app
                .world_mut()
                .spawn((
                    Name::new("CLI runtime"),
                    vmux_inspect::RuntimeIdentity::from(RuntimeKind::Cli),
                ))
                .id();
            app.add_plugins((vmux_inspect::InspectProbePlugin, vmux_cli::CliPlugin));
            if let Some(path) = entrypoint.snapshot_path {
                app.world_mut()
                    .entity_mut(runtime)
                    .insert(vmux_cli::CliPostMortem(path));
            }
            app.run()
        })
    }
}
