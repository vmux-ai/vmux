use bevy_app::{App, Plugin};

pub struct LspRuntimePlugin;

impl Plugin for LspRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_os::installer::http::ArtifactHttpPlugin,
            crate::install_runtime::InstallPlugin,
            crate::catalog::CatalogPlugin,
            crate::inventory::LspInventoryPlugin,
            crate::tool_runtime::LspToolPlugin,
            crate::server_request::ServerRequestPlugin,
        ));
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<vmux_tool::io::ObservationIoPlugin>(),
            "LspRuntimePlugin requires vmux_tool::io::ObservationIoPlugin"
        );
    }
}
