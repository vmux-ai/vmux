#[cfg(all(ui, feature = "desktop"))]
pub use root::Page;
#[cfg(all(ui, feature = "desktop"))]
pub use shared::{DiffView, GitFooter};

#[cfg(all(ui, feature = "desktop"))]
mod branches;
#[cfg(all(ui, feature = "desktop"))]
mod changes;
#[cfg(all(ui, feature = "desktop"))]
mod dashboard;
#[cfg(all(ui, feature = "desktop"))]
mod diff;
#[cfg(all(ui, feature = "desktop"))]
mod empty;
#[cfg(all(ui, feature = "desktop"))]
mod history;
#[cfg(all(ui, feature = "desktop"))]
mod model;
#[cfg(all(ui, feature = "desktop"))]
mod operation;
#[cfg(all(ui, feature = "desktop"))]
mod review;
#[cfg(all(ui, feature = "desktop"))]
mod root;
#[cfg(all(ui, feature = "desktop"))]
mod shared;
#[cfg(all(ui, feature = "desktop"))]
mod shortcuts;
pub(crate) mod state;
#[cfg(all(ui, feature = "desktop"))]
mod status;

#[cfg(all(ui, feature = "desktop"))]
#[vmux_page::page(
    component = Page,
    document_url = "git://git/",
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::state::GitUiState, crate::review::GitReviewUiState, vmux_api::annotation::AnnotationUiState, vmux_api::input::KeyClaimsUiState, vmux_api::page_location::PageLocationUiState],
    subtree
)]
pub(crate) struct GitPage;
