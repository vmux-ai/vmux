pub use root::Page;
pub use vmux_ui::git_diff::{DiffView, GitFooter};

mod branches;
mod changes;
mod dashboard;
mod diff;
mod empty;
mod history;
mod model;
mod operation;
mod review;
mod root;
mod shortcuts;
pub(crate) mod state;
mod status;

#[cfg(test)]
mod tests;

#[vmux_page::page(
    component = Page,
    document_url = "git://git/",
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, vmux_git::state::GitUiState, vmux_git::review::GitReviewUiState, vmux_api::annotation::AnnotationUiState, vmux_api::input::KeyClaimsUiState, vmux_api::page_location::PageLocationUiState],
    subtree
)]
pub(crate) struct GitPage;
