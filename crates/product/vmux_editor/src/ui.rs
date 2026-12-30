#![allow(non_snake_case)]

pub(crate) use input::EditorFocus;
pub use workspace::Page;
pub(super) use workspace::{HOVER_DELAY_MS, Mode, SCROLL_ID};

mod address;
mod diagnostic;
mod directory;
mod dom;
mod editor;
mod explorer;
mod input;
mod kanban;
mod key;
mod markdown;
mod markdown_diff;
mod menu;
mod note;
mod note_data;
mod note_embeds;
mod note_text;
mod outline_navigation;
mod pdf;
mod sidebar;
mod state;
mod status;
mod text_geometry;
mod text_style;
mod toolbar;
mod workspace;

#[vmux_page::page(
    component = Page,
    document_url = "vmux://files/",
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, vmux_contract::event::FileUiState, vmux_contract::event::ProjectNavigation, vmux_api::input::KeyClaimsUiState, vmux_api::page_location::PageLocationUiState, crate::event::ExplorerSearchPaginationUiState],
    dom_group = "editor",
    subtree,
    reactive_takes,
    takes = vmux_contract::WorkspaceKind
)]
pub(crate) struct FilePage;

#[vmux_page::page(
    page = "pdf",
    component = Page,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, vmux_contract::event::FileUiState, vmux_contract::event::ProjectNavigation, vmux_api::input::KeyClaimsUiState, vmux_api::page_location::PageLocationUiState],
    dom_group = "editor",
    subtree,
    reactive_takes,
    takes = vmux_contract::WorkspaceKind
)]
pub(crate) struct PdfPage;
