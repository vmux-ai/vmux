use bevy_app::{App, Plugin};
use vmux_contract::address::AddressPlugin;
use vmux_contract::agent::AgentRequestDispatchPlugin;
use vmux_ecs::page::PagePlugin;

pub struct VmuxRuntimePlugin;

impl Plugin for VmuxRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_flex::WindowViewportPlugin,
            vmux_profile::ProfilePlugin,
            vmux_ecs::UiIpcPlugin,
            AgentRequestDispatchPlugin,
            PagePlugin,
            AddressPlugin,
            vmux_runner::WinitWakePlugin,
        ));
        #[cfg(feature = "feature-flags")]
        app.add_plugins(vmux_flag::FlagOverrideSyncPlugin);
    }
}
