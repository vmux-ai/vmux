use bevy_app::{App, Plugin};

pub struct VmuxRuntimePlugin;

impl Plugin for VmuxRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_flex::WindowViewportPlugin,
            vmux_profile::ProfilePlugin,
            vmux_ecs::UiIpcPlugin,
            vmux_contract::agent::AgentRequestDispatchPlugin,
            vmux_ecs::page::PagePlugin,
            vmux_contract::address::AddressPlugin,
            vmux_runner::WinitWakePlugin,
        ));
        #[cfg(feature = "menu")]
        app.add_plugins(vmux_window::menu::MenuWakePlugin);
        #[cfg(feature = "feature-flags")]
        app.add_plugins(vmux_flag::FlagOverrideSyncPlugin);
    }
}
