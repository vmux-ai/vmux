#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
pub use root::Page;
#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
pub use shared::{DiffView, GitFooter};

#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
mod branches;
#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
mod changes;
#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
mod dashboard;
#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
mod diff;
#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
mod empty;
#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
mod history;
#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
mod model;
#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
mod operation;
#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
mod review;
#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
mod root;
#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
mod shared;
#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
mod shortcuts;
pub(crate) mod state;
#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
mod status;

#[cfg(all(any(target_os = "ios", target_os = "macos"), feature = "desktop"))]
#[vmux_page::page(
    component = Page,
    document_url = "git://git/",
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::state::GitUiState, crate::review::GitReviewUiState, vmux_api::annotation::AnnotationUiState, vmux_api::input::KeyClaimsUiState, vmux_api::page_location::PageLocationUiState],
    subtree
)]
pub(crate) struct GitPage;
