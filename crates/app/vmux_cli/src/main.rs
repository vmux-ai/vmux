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
    vmux_cli::CliRuntime::block_on(async {
        let mut app = App::new();
        app.add_plugins(vmux_cli::CliPlugin);
        app.run()
    })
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
