#![cfg(all(
    feature = "power",
    feature = "notify",
    feature = "autostart",
    feature = "shell",
    feature = "crash",
    feature = "update",
    feature = "acl",
    feature = "installer-jobs"
))]

use bevy_app::App;
use vmux_job::JobsPlugin;
use vmux_os::OsPlugin;
use vmux_os::acl::AclPlugin;
use vmux_os::autostart::{AutostartBackend, AutostartBackendKind, AutostartPlugin};
use vmux_os::crash::CrashPlugin;
use vmux_os::installer::activation::PackageActivationPlugin;
use vmux_os::installer::http::ArtifactHttpPlugin;
use vmux_os::installer::install_io::InstallIoPlugin;
use vmux_os::installer::temporary::TemporaryIoPlugin;
use vmux_os::notify::{NotificationBackend, NotifyPlugin};
use vmux_os::power::{MockPowerBackend, PowerPlugin};
use vmux_os::shell::{ShellBackend, ShellPlugin};
use vmux_os::update::UpdatePlugin;

#[test]
fn os_plugin_all_installs_every_os_capability_cleanly() {
    let mut app = App::new();
    app.insert_resource(MockPowerBackend::default())
        .insert_resource(AutostartBackend {
            kind: AutostartBackendKind::Memory,
            ..Default::default()
        })
        .insert_resource(NotificationBackend::DryRun)
        .insert_resource(ShellBackend::DryRun)
        .add_plugins((JobsPlugin, OsPlugin::all()));
    app.update();

    assert!(app.is_plugin_added::<PowerPlugin>());
    assert!(app.is_plugin_added::<NotifyPlugin>());
    assert!(app.is_plugin_added::<AutostartPlugin>());
    assert!(app.is_plugin_added::<ShellPlugin>());
    assert!(app.is_plugin_added::<CrashPlugin>());
    assert!(app.is_plugin_added::<UpdatePlugin>());
    assert!(app.is_plugin_added::<AclPlugin>());
    assert!(app.is_plugin_added::<ArtifactHttpPlugin>());
    assert!(app.is_plugin_added::<TemporaryIoPlugin>());
    assert!(app.is_plugin_added::<InstallIoPlugin>());
    assert!(app.is_plugin_added::<PackageActivationPlugin>());
}
