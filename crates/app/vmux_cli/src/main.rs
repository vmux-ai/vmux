use bevy_app::{App, AppExit};

#[cfg(feature = "runtime")]
mod agent;
mod command;
#[cfg(feature = "runtime")]
mod driver;
#[cfg(feature = "runtime")]
mod plugin;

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
            command::CliRuntimePlugin,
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
            app.add_plugins((vmux_dx::DxPlugin, command::CliRuntimePlugin));
            return app.run();
        }
    }
    run()
}

#[cfg(feature = "runtime")]
#[tokio::main]
async fn run() -> AppExit {
    let mut app = App::new();
    app.add_plugins(plugin::CliPlugin);
    app.run()
}

#[cfg(not(feature = "runtime"))]
fn run() -> AppExit {
    let mut app = App::new();
    app.add_plugins((vmux_dx::DxPlugin, command::CliRuntimePlugin));
    app.run()
}
