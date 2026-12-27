#[cfg(feature = "ui")]
pub use root::Page;
#[cfg(feature = "ui")]
pub use shared::{DiffView, GitFooter};

#[cfg(feature = "ui")]
mod branches;
#[cfg(feature = "ui")]
mod changes;
#[cfg(feature = "ui")]
mod dashboard;
#[cfg(feature = "ui")]
mod diff;
#[cfg(feature = "ui")]
mod empty;
#[cfg(feature = "ui")]
mod history;
#[cfg(feature = "ui")]
mod model;
#[cfg(feature = "ui")]
mod operation;
#[cfg(feature = "ui")]
mod review;
#[cfg(feature = "ui")]
mod root;
#[cfg(feature = "ui")]
mod shared;
#[cfg(feature = "ui")]
mod shortcuts;
pub(crate) mod state;
#[cfg(feature = "ui")]
mod status;

#[cfg(feature = "ui")]
#[vmux_page::page(
    component = Page,
    document_url = "git://git/",
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::state::GitUiState, crate::review::GitReviewUiState, vmux_api::annotation::AnnotationUiState, vmux_api::input::KeyClaimsUiState, vmux_api::page_location::PageLocationUiState],
    subtree
)]
pub(crate) struct GitPage;
