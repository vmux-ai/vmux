use dioxus::prelude::*;
use vmux_api::address::PageAddressUiState;
use vmux_api::input::KeyClaimsUiState;
use vmux_api::page_location::PageLocationUiState;
use vmux_project::contract::{ProjectsUiState, View};
use vmux_ui::hooks::{use_theme, use_ui_state};

use detail::ProjectDashboard;
pub use detail::ProjectSection;
use list::ProjectList;

mod detail;
mod list;

#[component]
pub fn ProjectPage(#[props(default = rsx! {})] sessions: Element) -> Element {
    use_theme();
    use_ui_state::<PageAddressUiState>();
    use_ui_state::<PageLocationUiState>();
    use_ui_state::<KeyClaimsUiState>();
    let state = use_ui_state::<ProjectsUiState>().state;
    let snapshot = state();
    match snapshot.view {
        View::Detail(detail) => rsx! { ProjectDashboard { detail, sessions } },
        View::Loading => {
            rsx! { ProjectList { view: None, collection_view: snapshot.collection_view } }
        }
        View::Catalog(view) => {
            rsx! { ProjectList { view: Some(view), collection_view: snapshot.collection_view } }
        }
        View::Error(error) => {
            rsx! { ProjectList { error, collection_view: snapshot.collection_view } }
        }
    }
}
