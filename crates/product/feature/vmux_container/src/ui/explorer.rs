#![allow(non_snake_case)]

pub use http::HttpExplorerView;
pub use sql::SqlExplorerView;

mod http;
mod json;
mod sql;
mod sql_highlight;

#[cfg(feature = "host")]
#[vmux_page::page(
    page = "http",
    component = HttpExplorerView,
    document_url = "vmux://http/",
    no_favicon,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::explorer::HttpExplorerUiState]
)]
pub(crate) struct HttpPage;

#[cfg(feature = "host")]
#[vmux_page::page(
    page = "sql",
    component = SqlExplorerView,
    document_url = "vmux://sql/",
    no_favicon,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::explorer::SqlExplorerUiState]
)]
pub(crate) struct SqlPage;
