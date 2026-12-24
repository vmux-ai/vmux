use dioxus::prelude::*;
#[cfg(test)]
use vmux_session::SessionSummary;
#[cfg(test)]
use vmux_session::StageSummary;
use vmux_ui::hooks::use_ui_state;
#[cfg(test)]
use vmux_ui::i18n::translate;

pub(super) use detail::ProjectDashboard;
#[cfg(test)]
use detail::{ProjectSessionList, ProjectSessions, ProjectSessionsProps};
pub(super) use list::ProjectList;

use crate::project::{ProjectUiState, ProjectView};

mod detail;
mod list;

#[component]
pub(super) fn ProjectPage() -> Element {
    let state = use_ui_state::<ProjectUiState>().state;
    let snapshot = state();
    match snapshot.view {
        ProjectView::Detail(detail) => rsx! { ProjectDashboard { detail } },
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

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{AttributeValue, Mutation};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};

    #[test]
    fn project_sessions_switch_to_board_on_the_first_click() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let _runtime = runtime.enter();
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let stage = StageSummary {
            id: "active".into(),
            name: "Active".into(),
            order: 0,
            terminal: false,
        };
        let projection = ProjectSessionList {
            groups: vec![vmux_session::manager::StageGroup {
                stage: stage.clone(),
                sessions: vec![SessionSummary {
                    id: "test".into(),
                    sid: "test".into(),
                    name: "Example session".into(),
                    stage: "active".into(),
                    ..Default::default()
                }],
            }],
            visible: 1,
            stages: vec![stage],
        };
        let mut dom =
            VirtualDom::new_with_props(ProjectSessions, ProjectSessionsProps { projection });
        let first = dom.rebuild_to_vec();
        let title = translate("sessions-view-board");
        let button = first
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "title",
                    value: AttributeValue::Text(value),
                    id,
                    ..
                } if value == &title => Some(*id),
                _ => None,
            })
            .expect("board toggle");
        assert!(!dioxus_ssr::render(&dom).contains("<article"));
        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            button,
        );
        dom.render_immediate_to_vec();
        assert!(dioxus_ssr::render(&dom).contains("<article"));
    }
}
