use dioxus::prelude::*;
use vmux_api::address::PageAddressUiState;
use vmux_api::input::KeyClaimsUiState;
use vmux_api::page_location::PageLocationUiState;
use vmux_project::contract::{ProjectUiState, ProjectView};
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
    let state = use_ui_state::<ProjectUiState>().state;
    let snapshot = state();
    match snapshot.view {
        ProjectView::Detail(detail) => rsx! { ProjectDashboard { detail, sessions } },
        ProjectView::Loading => {
            rsx! { ProjectList { view: None, collection_view: snapshot.collection_view } }
        }
        ProjectView::Catalog(view) => {
            rsx! { ProjectList { view: Some(view), collection_view: snapshot.collection_view } }
        }
        ProjectView::Error(error) => {
            rsx! { ProjectList { error, collection_view: snapshot.collection_view } }
        }
    }
}

#[derive(Clone, Copy)]
struct ProjectPath<'a>(&'a str);

impl<'a> ProjectPath<'a> {
    fn clean(self) -> &'a str {
        self.0.trim_end_matches('/')
    }

    fn same(self, other: &str) -> bool {
        self.clean() == ProjectPath(other).clean()
    }
}
