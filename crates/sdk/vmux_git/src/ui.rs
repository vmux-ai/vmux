#[cfg(feature = "desktop")]
pub use root::Page;
#[cfg(feature = "desktop")]
pub use shared::{DiffView, GitFooter};

#[cfg(feature = "desktop")]
mod branches;
#[cfg(feature = "desktop")]
mod changes;
#[cfg(feature = "desktop")]
mod dashboard;
#[cfg(feature = "desktop")]
mod diff;
#[cfg(feature = "desktop")]
mod empty;
#[cfg(feature = "desktop")]
mod history;
#[cfg(feature = "desktop")]
mod model;
#[cfg(feature = "desktop")]
mod operation;
#[cfg(feature = "desktop")]
mod review;
#[cfg(feature = "desktop")]
mod root;
#[cfg(feature = "desktop")]
mod shared;
#[cfg(feature = "desktop")]
mod shortcuts;
pub(crate) mod state;
#[cfg(feature = "desktop")]
mod status;

#[cfg(feature = "desktop")]
#[vmux_page::page(
    component = Page,
    document_url = "git://git/",
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::state::GitUiState, crate::review::GitReviewUiState, vmux_api::annotation::AnnotationUiState, vmux_api::input::KeyClaimsUiState, vmux_api::page_location::PageLocationUiState],
    subtree
)]
pub(crate) struct GitPage;
