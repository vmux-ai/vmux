#[cfg(feature = "approvals")]
pub use approval::{ApprovalPlugin, Grant, PendingScope, Remember, Scoped};
#[cfg(feature = "host")]
pub use host::AcpPlugin;
#[cfg(feature = "service")]
pub use service::AcpServicePlugin;
#[cfg(feature = "host")]
pub use session::AcpSessionId;
#[cfg(any(feature = "host", feature = "service"))]
pub use settings::{AcpAgentConfig, AgentSettings, AgentSettingsPlugin};
#[cfg(any(feature = "host", feature = "tool"))]
pub use settings_tool::SettingToolPlugin;

#[cfg(any(feature = "host", feature = "tool"))]
#[vmux_manifest::manifest("vmux.ron")]
pub(crate) struct Feature;

#[cfg(feature = "service")]
mod acp;
#[cfg(feature = "approvals")]
pub mod approval;
#[cfg(any(feature = "host", feature = "service"))]
pub mod executable;
#[cfg(feature = "host")]
mod host;
#[cfg(any(feature = "host", feature = "service"))]
mod platform;
#[cfg(feature = "host")]
mod policy;
#[cfg(feature = "service")]
mod remote;
#[cfg(feature = "service")]
mod remote_broker;
#[cfg(feature = "service")]
mod remote_media;
#[cfg(feature = "service")]
mod service;
#[cfg(feature = "host")]
mod session;
#[cfg(any(feature = "host", feature = "service"))]
pub mod settings;
#[cfg(any(feature = "host", feature = "tool"))]
mod settings_tool;
#[cfg(feature = "host")]
pub(crate) mod storage;

#[cfg(all(
    test,
    any(feature = "host", feature = "service", feature = "approvals")
))]
mod tests {
    use std::any;

    use bevy_ecs::component::StorageType;
    use bevy_ecs::prelude::*;

    #[cfg(feature = "service")]
    use crate::service::task::Joined;

    fn assert_sparse_set<T: Component>(world: &mut World) {
        let id = world.register_component::<T>();
        assert_eq!(
            world.components().get_info(id).unwrap().storage_type(),
            StorageType::SparseSet,
            "expected {} to use StorageType::SparseSet",
            any::type_name::<T>(),
        );
    }

    #[test]
    fn transient_marker_components_use_sparse_set_storage() {
        let mut world = World::new();

        #[cfg(feature = "approvals")]
        assert_sparse_set::<crate::PendingScope>(&mut world);

        #[cfg(feature = "service")]
        assert_sparse_set::<Joined>(&mut world);
    }
}
