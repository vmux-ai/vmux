use bevy_ecs::message::Message;

#[derive(bevy_ecs::component::Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiEventPermissions {
    pub url: &'static str,
    pub owns_subtree: bool,
    pub permissions: &'static [&'static str],
}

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
        crate::RoutePattern::new(page.url, page.owns_subtree).matches(self.page_url)
            && page.permissions.contains(&self.permission)
    }

    pub fn allowed_by<'p>(&self, pages: impl IntoIterator<Item = &'p UiEventPermissions>) -> bool {
        let mut specificity = None;
        let mut allowed = false;
        for page in pages {
            let Some(candidate) =
                crate::RoutePattern::new(page.url, page.owns_subtree).specificity(self.page_url)
            else {
                continue;
            };
            match specificity {
                Some(current) if candidate < current => {}
                Some(current) if candidate == current => {
                    allowed |= page.permissions.contains(&self.permission);
                }
                _ => {
                    specificity = Some(candidate);
                    allowed = page.permissions.contains(&self.permission);
                }
            }
        }
        allowed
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
                rkyv::api::high::HighSerializer<
                    rkyv::util::AlignedVec,
                    rkyv::ser::allocator::ArenaHandle<'a>,
                    rkyv::rancor::Error,
                >,
            >,
    {
        let frame = crate::UiStateFrame::<T, T::Update>::Snapshot(state.clone());
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&frame).ok()?;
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
            rkyv::rancor::Error,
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
