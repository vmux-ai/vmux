#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_explorer::ui::{ProjectPage, ProjectSection};
use vmux_project::contract::{ProjectFormUiState, ProjectSessionsViewRequest};
use vmux_session::StageSummary;
use vmux_session::state::SessionScopeUiState;
use vmux_ui::components::manager::{ManagerView, ManagerViewToggle};
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::icon::LineIcon;

#[vmux_page::page(
    owner = vmux_explorer::Feature,
    page = "projects",
    component = ProjectsPageView,
    states = [
        vmux_api::address::PageAddressUiState,
        vmux_ui::theme::ThemeUiState,
        vmux_project::contract::ProjectUiState,
        vmux_project::contract::ProjectFormUiState,
        vmux_session::state::SessionScopeUiState,
        vmux_git::event::RepositorySummaryUiState,
        vmux_git::state::RepositoryUiState,
        vmux_api::input::KeyClaimsUiState,
        vmux_api::page_location::PageLocationUiState
    ],
    dom_group = "explorer",
    subtree,
    takes = vmux_ecs::PageMetadata
)]
pub(crate) struct ProjectsPage;

#[component]
fn ProjectsPageView() -> Element {
    rsx! {
        ProjectPage {
            sessions: rsx! { ProjectSessionsPanel {} },
        }
    }
}

#[component]
fn ProjectSessionsPanel() -> Element {
    let sessions = use_ui_state::<SessionScopeUiState>();
    let projection = sessions.use_selector(|state| ProjectSessionList {
        groups: state.groups.clone(),
        stages: state.stages.clone(),
        visible: state.visible_count,
    });
    rsx! { ProjectSessions { projection: projection() } }
}

#[derive(Clone, Default, PartialEq)]
struct ProjectSessionList {
    groups: Vec<vmux_session::manager::StageGroup>,
    visible: usize,
    stages: Vec<StageSummary>,
}

#[component]
fn ProjectSessions(projection: ProjectSessionList) -> Element {
    let form = use_ui_state::<ProjectFormUiState>().state;
    let selected_view = match form.read().sessions_view {
        vmux_ecs::CollectionView::List => ManagerView::List,
        vmux_ecs::CollectionView::Grid => ManagerView::Grid,
    };
    let visible = projection.visible;
    rsx! {
        ProjectSection {
            title: translate("sessions-title"),
            count: visible,
            actions: rsx! {
                if visible > 0 {
                    ManagerViewToggle {
                        view: selected_view,
                        list_label: translate("tools-view-list"),
                        grid_label: translate("sessions-view-board"),
                        grid_icon: LineIcon::Columns3,
                        onchange: move |next| {
                            let view = match next {
                                ManagerView::List => vmux_ecs::CollectionView::List,
                                ManagerView::Grid => vmux_ecs::CollectionView::Grid,
                            };
                            let _ = send(&ProjectSessionsViewRequest { view });
                        },
                    }
                }
            },
            if visible == 0 {
                div { class: "flex min-h-20 items-center justify-center px-3 text-xs text-muted-foreground",
                    {translate("sessions-inbox-empty")}
                }
            } else {
                vmux_session::ui::SessionCollection {
                    groups: projection.groups,
                    stages: projection.stages,
                    view: selected_view,
                    preview: Some(5),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::future::Future;
    use std::rc::Rc;
    use std::task::{Context, Waker};

    use super::*;
    use dioxus::core::{AttributeValue, Mutation};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};
    use vmux_api::{BinEvent, UiState, UiStateFrame};
    use vmux_session::SessionSummary;
    use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

    #[test]
    fn project_sessions_switch_to_board_on_the_first_click() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let _runtime = runtime.enter();
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let listeners: Rc<RefCell<Vec<BytesListener>>> = Rc::new(RefCell::new(Vec::new()));
        let current = Rc::new(RefCell::new(ProjectFormUiState::default()));
        let listen_ref = Rc::clone(&listeners);
        let emit_listeners = Rc::clone(&listeners);
        let emit_state = Rc::clone(&current);
        let binding = HostBinding::new(PageHost {
            listen: Box::new(move |id, listener| {
                if id == ProjectFormUiState::id() {
                    listen_ref.borrow_mut().push(listener);
                }
                Ok(())
            }),
            send: Box::new(move |id, payload| {
                if id == ProjectSessionsViewRequest::id() {
                    let request =
                        rkyv::from_bytes::<ProjectSessionsViewRequest, rkyv::rancor::Error>(
                            payload,
                        )
                        .unwrap();
                    let mut state = emit_state.borrow_mut();
                    state.sessions_view = request.view;
                    let frame = UiStateFrame::<
                        ProjectFormUiState,
                        <ProjectFormUiState as UiState>::Update,
                    >::Snapshot(state.clone());
                    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&frame).unwrap();
                    for listener in emit_listeners.borrow_mut().iter_mut() {
                        listener(&bytes);
                    }
                }
                Ok(())
            }),
            ..PageHost::default()
        });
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
        dom.provide_root_context(binding);
        let first = dom.rebuild_to_vec();
        for _ in 0..4 {
            let mut context = Context::from_waker(Waker::noop());
            let _ = std::pin::pin!(dom.wait_for_work()).poll(&mut context);
            dom.render_immediate_to_vec();
        }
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
