use dioxus::prelude::*;
use vmux_api::inspect::{AgentPromptKind, EcsSection, InspectorView, MutationActor, TraceBoundary};

#[derive(Clone, Default, PartialEq)]
pub struct Callbacks {
    pub on_select_view: EventHandler<InspectorView>,
    pub on_select_section: EventHandler<EcsSection>,
    pub on_filter: EventHandler<(String, String, String, u32)>,
    pub on_select_plugin: EventHandler<Option<String>>,
    pub on_select_entity: EventHandler<Option<u64>>,
    pub on_select_resource: EventHandler<Option<String>>,
    pub on_refresh: EventHandler<bool>,
    pub on_snapshot_capture: EventHandler<String>,
    pub on_snapshot_delete: EventHandler<String>,
    pub on_snapshot_pin: EventHandler<(String, bool)>,
    pub on_snapshot_diff: EventHandler<(String, Option<String>, bool)>,
    pub on_open_source: EventHandler<(String, Option<u32>)>,
    pub on_prompt: EventHandler<(AgentPromptKind, String)>,
    pub on_select_runtime: EventHandler<String>,
    pub on_trace_toggle: EventHandler<bool>,
    pub on_trace_clear: EventHandler<()>,
    pub on_trace_filter: EventHandler<(
        Option<TraceBoundary>,
        String,
        Option<u64>,
        Option<u64>,
        Option<u64>,
    )>,
    pub on_select_trace: EventHandler<Option<u64>>,
    pub on_trace_load_more: EventHandler<()>,
    pub on_toggle_sidebar: EventHandler<bool>,
    pub on_trace_stream_mode: EventHandler<bool>,
    pub on_trace_stream_follow: EventHandler<bool>,
    pub on_trace_stream_level: EventHandler<u8>,
    pub on_entities_load_more: EventHandler<()>,
    pub on_mutation_unlock: EventHandler<bool>,
    pub on_mutate_component: EventHandler<(u64, String, String, String, MutationActor)>,
    pub on_rollback_mutation: EventHandler<(String, MutationActor)>,
}
