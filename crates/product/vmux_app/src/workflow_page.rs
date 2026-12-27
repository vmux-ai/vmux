use bevy_app::{App, Plugin};
use dioxus::prelude::*;
use vmux_api::address::PageAddressUiState;
use vmux_api::command_bar::PromptRequest;
use vmux_contract::workflow::{
    WorkflowCancelRequest, WorkflowPageBridgePlugin, WorkflowRefreshRequest, WorkflowRunRequest,
    WorkflowSelectJobRequest, WorkflowSelectRequest, WorkflowUiState,
};
use vmux_ecs::page::HostedUiPlugin;
use vmux_feature::manifest::FeaturePlugin;
use vmux_ui::components::page_address::PageBreadcrumbs;
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::theme::ThemeUiState;
use vmux_workflow::Session;
use vmux_workflow::ui::Board;

#[vmux_feature::manifest("vmux.ron")]
pub(crate) struct WorkflowFeature;

#[vmux_page::page(
    owner = WorkflowFeature,
    component = WorkflowsPageView,
    states = [
        PageAddressUiState,
        ThemeUiState,
        WorkflowUiState
    ],
    subtree
)]
pub(crate) struct WorkflowsPage;

pub(crate) struct WorkflowPagePlugin;

impl Plugin for WorkflowPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(WorkflowFeature::MANIFEST),
            HostedUiPlugin::<Session>::new(WorkflowsPage::manifest()),
            WorkflowPageBridgePlugin,
            WorkflowsPage::plugin(),
        ));
    }
}

#[component]
fn WorkflowsPageView() -> Element {
    let binding = use_ui_state::<WorkflowUiState>();
    let current = (binding.state)();

    rsx! {
        Board {
            workflows: current.workflows,
            slash_entries: current.slash_workflows,
            selected_workflow: current.selected_workflow,
            selected_job: current.selected_job,
            jobs: current.jobs,
            active_run_status: current.active_run_status,
            logs: current.logs,
            status_error: current.status_error,
            header_prefix: Some(rsx! { PageBreadcrumbs { state: current.address } }),
            on_refresh: move |_| {
                let _ = send(&WorkflowRefreshRequest { root: None });
            },
            on_select_workflow: move |workflow_id: String| {
                let _ = send(&WorkflowSelectRequest { workflow_id });
            },
            on_select_job: move |job_id: Option<String>| {
                let _ = send(&WorkflowSelectJobRequest { job_id });
            },
            on_run: move |(workflow_id, job_id): (String, Option<String>)| {
                let _ = send(&WorkflowRunRequest {
                    workflow_id,
                    job_id,
                });
            },
            on_cancel: move |_| {
                let _ = send(&WorkflowCancelRequest {});
            },
            on_run_slash: move |text: String| {
                let _ = send(&PromptRequest {
                    text,
                    target_url: None,
                    attachments: Vec::new(),
                });
            },
        }
    }
}
