use std::marker::PhantomData;

use crate::{UiEventSet, UiStateSet};

pub const MAX_UI_CONTRACT_PERMISSIONS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiPermissionTable {
    items: [&'static str; MAX_UI_CONTRACT_PERMISSIONS],
    len: usize,
}

impl UiPermissionTable {
    pub const EMPTY: Self = Self {
        items: [""; MAX_UI_CONTRACT_PERMISSIONS],
        len: 0,
    };

    pub const fn single(permission: &'static str) -> Self {
        let mut table = Self::EMPTY;
        table.items[0] = permission;
        table.len = 1;
        table
    }

    pub const fn with_table(mut self, other: Self) -> Self {
        let mut index = 0;
        while index < other.len {
            let permission = other.items[index];
            if !self.contains(permission) {
                assert!(
                    self.len < MAX_UI_CONTRACT_PERMISSIONS,
                    "UI contract exceeds maximum permission count"
                );
                self.items[self.len] = permission;
                self.len += 1;
            }
            index += 1;
        }
        self
    }

    pub const fn contains(&self, permission: &str) -> bool {
        let mut index = 0;
        while index < self.len {
            if Self::str_eq(self.items[index], permission) {
                return true;
            }
            index += 1;
        }
        false
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    const fn str_eq(left: &str, right: &str) -> bool {
        let left = left.as_bytes();
        let right = right.as_bytes();
        if left.len() != right.len() {
            return false;
        }
        let mut index = 0;
        while index < left.len() {
            if left[index] != right[index] {
                return false;
            }
            index += 1;
        }
        true
    }
}

#[derive(Clone, Copy)]
pub struct UiContractPermissions<S, E>(PhantomData<fn() -> (S, E)>);

impl<S: UiStateSet, E: UiEventSet> UiContractPermissions<S, E> {
    const TABLE: UiPermissionTable = S::PERMISSIONS.with_table(E::PERMISSIONS);
    const ITEMS: &'static [&'static str; MAX_UI_CONTRACT_PERMISSIONS] = &Self::TABLE.items;
    pub const PERMISSIONS: &'static [&'static str] = Self::ITEMS.split_at(Self::TABLE.len).0;
}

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
