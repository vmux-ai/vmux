use std::marker::PhantomData;

use super::{UiEventSet, UiStateSet};

pub const MAX_UI_CONTRACT_PERMISSIONS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiPermissionTable {
    pub items: [&'static str; MAX_UI_CONTRACT_PERMISSIONS],
    pub len: usize,
}

impl UiPermissionTable {
    pub const EMPTY: Self = Self {
        items: [""; MAX_UI_CONTRACT_PERMISSIONS],
        len: 0,
    };
}

#[derive(Clone, Copy)]
pub struct UiContractPermissions<S, E>(PhantomData<fn() -> (S, E)>);

impl<S: UiStateSet, E: UiEventSet> UiContractPermissions<S, E> {
    const TABLE: UiPermissionTable = {
        let mut out = S::PERMISSIONS;
        let other = E::PERMISSIONS;
        let mut index = 0;
        while index < other.len {
            let permission = other.items[index];
            let mut exists = false;
            let mut cursor = 0;
            while cursor < out.len {
                let left = out.items[cursor].as_bytes();
                let right = permission.as_bytes();
                if left.len() == right.len() {
                    let mut same = true;
                    let mut byte = 0;
                    while byte < left.len() {
                        if left[byte] != right[byte] {
                            same = false;
                            break;
                        }
                        byte += 1;
                    }
                    if same {
                        exists = true;
                        break;
                    }
                }
                cursor += 1;
            }
            if !exists {
                assert!(
                    out.len < MAX_UI_CONTRACT_PERMISSIONS,
                    "UI contract exceeds maximum permission count"
                );
                out.items[out.len] = permission;
                out.len += 1;
            }
            index += 1;
        }
        out
    };
    const ITEMS: &'static [&'static str; MAX_UI_CONTRACT_PERMISSIONS] = &Self::TABLE.items;
    pub const PERMISSIONS: &'static [&'static str] = Self::ITEMS.split_at(Self::TABLE.len).0;
}
