pub use plugin::AcpPlugin;

mod plugin;

mod acp;
mod approval;
mod attach;
mod attach_view;
mod attachment;
mod attention;
mod attention_context;
mod command;
mod command_bar;
mod continuation;
mod credentials;
mod event;
pub(crate) mod external;
mod follow;
mod follow_layout;
mod handoff;
mod ingress;
pub(crate) mod local_models;
mod model_selection;
mod navigation;
mod onboarding;
mod page_opener;
mod plan;
mod prompt_workspace;
mod runtime;
mod toast;

#[cfg(test)]
mod test_support;

mod tidy;

#[cfg(test)]
mod tests {
    use bevy_ecs::component::StorageType;
    use bevy_ecs::prelude::*;

    fn assert_sparse_set<T: Component>(world: &mut World) {
        let id = world.register_component::<T>();
        assert_eq!(
            world.components().get_info(id).unwrap().storage_type(),
            StorageType::SparseSet,
            "expected {} to use StorageType::SparseSet",
            std::any::type_name::<T>(),
        );
    }

    #[test]
    fn transient_marker_components_use_sparse_set_storage() {
        let mut world = World::new();

        assert_sparse_set::<super::acp::AcpLaunchStarted>(&mut world);
        assert_sparse_set::<super::acp::AcpSpawnQueued>(&mut world);
        assert_sparse_set::<super::handoff::PendingHandoff>(&mut world);
        assert_sparse_set::<super::handoff::HandoffSaved>(&mut world);
        assert_sparse_set::<super::navigation::PreparingAgentChatView>(&mut world);
        assert_sparse_set::<super::navigation::InlineTransitionSnapshot>(&mut world);
        assert_sparse_set::<super::page_opener::RetryRequested>(&mut world);
        assert_sparse_set::<super::runtime::PreferencesBlocked>(&mut world);
        assert_sparse_set::<super::toast::ErrorSurfaced>(&mut world);
    }
}
