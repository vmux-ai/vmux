use bevy_app::{App, AppExit};

fn main() -> AppExit {
    #[cfg(all(feature = "dx", feature = "runtime"))]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "tui" || arg == "start")
    {
        let mut app = App::new();
        app.add_plugins((
            vmux_dx::ManifestPlugin,
            vmux_tui::TuiPlugin,
            vmux_cli::CliRuntimePlugin,
        ));
        return app.run();
    }
    #[cfg(feature = "dx")]
    if let Some(code) = vmux_dx::updates::UpdatesPlugin::automatic() {
        return if code == 0 {
            AppExit::Success
        } else {
            AppExit::Error(std::num::NonZero::new(code).unwrap())
        };
    }
    #[cfg(feature = "dx")]
    {
        let args = std::env::args_os().skip(1);
        if vmux_dx::DxPlugin::selected(args) {
            let mut app = App::new();
            app.add_plugins((
                vmux_dx::DxPlugin,
                vmux_cli::ProductDxPlugin,
                vmux_cli::CliRuntimePlugin,
            ));
            return app.run();
        }
    }
    run()
}

#[cfg(feature = "runtime")]
fn run() -> AppExit {
    let snapshot_path = extract_inspect_snapshot_path();
    vmux_cli::CliRuntime::block_on(async {
        let mut app = App::new();
        app.world_mut().spawn((
            bevy_ecs::name::Name::new("CLI runtime"),
            vmux_inspect::RuntimeIdentity::local_cli(),
        ));
        app.add_plugins((vmux_inspect::InspectProbePlugin, vmux_cli::CliPlugin));
        let exit = app.run();
        if let Some(path) = snapshot_path {
            let archive = vmux_inspect::PostMortemArchive::capture(app.world_mut());
            if let Ok(bytes) = archive.encode() {
                let _ = vmux_path::AtomicFile::write_private(&path, &bytes);
            }
        }
        exit
    })
}

#[cfg(feature = "runtime")]
fn extract_inspect_snapshot_path() -> Option<std::path::PathBuf> {
    if let Ok(raw) = std::env::var("VMUX_INSPECT_SNAPSHOT")
        && !raw.trim().is_empty()
    {
        return Some(std::path::PathBuf::from(raw));
    }
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--inspect-snapshot" {
            return args.next().map(std::path::PathBuf::from);
        }
        if let Some(value) = arg
            .to_str()
            .and_then(|s| s.strip_prefix("--inspect-snapshot="))
            && !value.is_empty()
        {
            return Some(std::path::PathBuf::from(value));
        }
    }
    None
}

#[cfg(not(feature = "runtime"))]
fn run() -> AppExit {
    let mut app = App::new();
    app.add_plugins((
        vmux_dx::DxPlugin,
        vmux_cli::ProductDxPlugin,
        vmux_cli::CliRuntimePlugin,
    ));
    app.run()
}
