use bevy_ecs::message::Message;
use rkyv::api::high::HighSerializer;
use rkyv::rancor;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;
pub use vmux_ecs::channel::wire::page::UiEventPermissions;
use vmux_ecs::channel::wire::page::UiPermissionAllowed;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiPermissionQuery<'a> {
    pub page_url: &'a str,
    pub permission: &'a str,
}

#[derive(Clone, Copy, Debug)]
pub struct UiPermissionCheck<'a, I>(pub UiPermissionQuery<'a>, pub I);

impl<'p, I> From<UiPermissionCheck<'_, I>> for bool
where
    I: IntoIterator<Item = &'p UiEventPermissions>,
{
    fn from(input: UiPermissionCheck<'_, I>) -> Self {
        let UiPermissionCheck(query, pages) = input;
        UiPermissionAllowed::from((pages, query.page_url, query.permission)).0
    }
}

#[derive(Message)]
pub struct UiStateEmit {
    pub id: String,
    pub bytes: Vec<u8>,
}

pub struct UiStateSnapshot<'a, T>(pub &'a T);

impl<T> TryFrom<UiStateSnapshot<'_, T>> for UiStateEmit
where
    T: crate::UiState,
    crate::UiStateFrame<T, T::Update>:
        for<'a> rkyv::Serialize<HighSerializer<AlignedVec, ArenaHandle<'a>, rancor::Error>>,
{
    type Error = rancor::Error;

    fn try_from(input: UiStateSnapshot<'_, T>) -> Result<Self, Self::Error> {
        let frame = crate::UiStateFrame::<T, T::Update>::Snapshot(input.0.clone());
        let bytes = rkyv::to_bytes::<rancor::Error>(&frame)?;
        Ok(Self {
            id: T::id().to_string(),
            bytes: bytes.to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[vmux_api::ui_state(Default, Eq)]
    struct TestState {
        value: u32,
    }

    #[test]
    fn ui_state_emit_uses_the_shared_frame_contract() {
        let emit = UiStateEmit::try_from(UiStateSnapshot(&TestState { value: 7 })).unwrap();
        let frame = rkyv::from_bytes::<crate::UiStateFrame<TestState, TestState>, rancor::Error>(
            &emit.bytes,
        )
        .unwrap();

        assert_eq!(frame, crate::UiStateFrame::Snapshot(TestState { value: 7 }));
    }

    #[test]
    fn page_permissions_use_exact_names() {
        let permissions = UiEventPermissions {
            url: "vmux://tools/",
            owns_subtree: true,
            permissions: &["ToolsRefreshRequest"],
        };

        assert!(bool::from(UiPermissionCheck(
            UiPermissionQuery {
                page_url: "vmux://tools/npm",
                permission: "ToolsRefreshRequest",
            },
            [&permissions],
        )));
        assert!(!bool::from(UiPermissionCheck(
            UiPermissionQuery {
                page_url: "vmux://tools/npm",
                permission: "ToolInstallRequest",
            },
            [&permissions],
        )));
        assert!(!bool::from(UiPermissionCheck(
            UiPermissionQuery {
                page_url: "vmux://layout/",
                permission: "ToolsRefreshRequest",
            },
            [&permissions],
        )));
    }

    #[test]
    fn the_most_specific_page_owns_its_permissions() {
        let pages = [
            UiEventPermissions {
                url: "vmux://tools/",
                owns_subtree: true,
                permissions: &["BroadRequest"],
            },
            UiEventPermissions {
                url: "vmux://tools/lsp",
                owns_subtree: false,
                permissions: &["LspRequest"],
            },
        ];

        assert!(bool::from(UiPermissionCheck(
            UiPermissionQuery {
                page_url: "vmux://tools/lsp",
                permission: "LspRequest",
            },
            &pages,
        )));
        assert!(!bool::from(UiPermissionCheck(
            UiPermissionQuery {
                page_url: "vmux://tools/lsp",
                permission: "BroadRequest",
            },
            &pages,
        )));
        assert!(bool::from(UiPermissionCheck(
            UiPermissionQuery {
                page_url: "vmux://tools/npm",
                permission: "BroadRequest",
            },
            &pages,
        )));
    }
}
