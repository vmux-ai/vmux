pub use vmux_ecs::channel::wire::ui_contract::{
    MAX_UI_CONTRACT_PERMISSIONS, UiContractPermissions, UiPermissionTable,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BinEvent;

    #[vmux_api::ui_state(Default, Eq)]
    struct FirstState {
        value: u32,
    }

    #[vmux_api::ui_state(Default, Eq)]
    struct SecondState {
        label: String,
    }

    #[vmux_api::ui_event(Eq)]
    struct FirstEvent {
        delta: i32,
    }

    #[vmux_api::ui_event(Eq)]
    struct SecondEvent;

    #[test]
    fn derives_deduplicated_const_permission_slices_for_contract_tuples() {
        assert_eq!(
            UiContractPermissions::<FirstState, FirstEvent>::PERMISSIONS,
            &[FirstState::PERMISSION, FirstEvent::PERMISSION]
        );
        assert_eq!(
            UiContractPermissions::<(FirstState, SecondState), (FirstEvent, SecondEvent)>::PERMISSIONS,
            &[
                FirstState::PERMISSION,
                SecondState::PERMISSION,
                FirstEvent::PERMISSION,
                SecondEvent::PERMISSION,
            ]
        );
        assert_eq!(
            UiContractPermissions::<(FirstState, FirstState), (FirstEvent, FirstEvent)>::PERMISSIONS,
            &[FirstState::PERMISSION, FirstEvent::PERMISSION]
        );
        assert_eq!(UiContractPermissions::<(), ()>::PERMISSIONS, &[] as &[&str]);
    }
}
