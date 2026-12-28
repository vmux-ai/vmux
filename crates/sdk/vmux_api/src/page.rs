use bevy_ecs::message::Message;
use HighSerializer;
use rkyv::rancor;
use ArenaHandle;
use AlignedVec;
pub use vmux_channel::wire::page::UiEventPermissions;
use vmux_channel::wire::page::UiPermissionAllowed;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiPermissionQuery<'a> {
    pub page_url: &'a str,
    pub permission: &'a str,
}

impl<'a> UiPermissionQuery<'a> {
    pub const fn new(page_url: &'a str, permission: &'a str) -> Self {
        Self {
            page_url,
            permission,
        }
    }

    pub fn allowed_by_page(&self, page: &UiEventPermissions) -> bool {
        UiPermissionAllowed::from((page, self.page_url, self.permission)).0
    }

    pub fn allowed_by<'p>(&self, pages: impl IntoIterator<Item = &'p UiEventPermissions>) -> bool {
        UiPermissionAllowed::from((pages, self.page_url, self.permission)).0
    }
}

#[derive(Message)]
pub struct UiStateEmit {
    pub id: String,
    pub bytes: Vec<u8>,
}

impl UiStateEmit {
    pub fn from_state<T>(state: &T) -> Option<Self>
    where
        T: crate::UiState,
        crate::UiStateFrame<T, T::Update>: for<'a> rkyv::Serialize<
                HighSerializer<
                    AlignedVec,
                    ArenaHandle<'a>,
                    rancor::Error,
                >,
            >,
    {
        let frame = crate::UiStateFrame::<T, T::Update>::Snapshot(state.clone());
        let bytes = rkyv::to_bytes::<rancor::Error>(&frame).ok()?;
        Some(Self {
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
        let emit = UiStateEmit::from_state(&TestState { value: 7 }).unwrap();
        let frame = rkyv::from_bytes::<
            crate::UiStateFrame<TestState, TestState>,
            rancor::Error,
        >(&emit.bytes)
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

        assert!(
            UiPermissionQuery::new("vmux://tools/npm", "ToolsRefreshRequest")
                .allowed_by_page(&permissions)
        );
        assert!(
            !UiPermissionQuery::new("vmux://tools/npm", "ToolInstallRequest")
                .allowed_by_page(&permissions)
        );
        assert!(
            !UiPermissionQuery::new("vmux://layout/", "ToolsRefreshRequest")
                .allowed_by_page(&permissions)
        );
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

        assert!(UiPermissionQuery::new("vmux://tools/lsp", "LspRequest").allowed_by(&pages));
        assert!(!UiPermissionQuery::new("vmux://tools/lsp", "BroadRequest").allowed_by(&pages));
        assert!(UiPermissionQuery::new("vmux://tools/npm", "BroadRequest").allowed_by(&pages));
    }
}
