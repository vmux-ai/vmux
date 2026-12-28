#[vmux_page::page(
    owner = vmux_knowledge::Feature,
    component = vmux_editor::ui::Page,
    states = [
        vmux_api::address::PageAddressUiState,
        vmux_ui::theme::ThemeUiState,
        vmux_contract::event::FileUiState,
        vmux_contract::event::ProjectNavigation,
        vmux_api::input::KeyClaimsUiState,
        vmux_api::page_location::PageLocationUiState
    ],
    dom_group = "editor",
    subtree,
    reactive_takes,
    takes = vmux_contract::WorkspaceKind
)]
pub(crate) struct KnowledgePage;
