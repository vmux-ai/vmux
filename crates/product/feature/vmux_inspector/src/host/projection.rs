use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_api::inspect::{InspectorView, RuntimeTargetRow};
use vmux_inspect::MUTATION_BUILD_ENABLED;

use super::InspectorSession;
use crate::{DebugRoute, InspectorUiState};

impl From<(&InspectorSession, &str, Vec<RuntimeTargetRow>, bool)> for InspectorUiState {
    fn from(
        (session, url, runtimes, non_local): (&InspectorSession, &str, Vec<RuntimeTargetRow>, bool),
    ) -> Self {
        let options = [
            InspectorView::Plugins,
            InspectorView::Ecs,
            InspectorView::Timeline,
            InspectorView::Snapshots,
        ]
        .into_iter()
        .map(|view| {
            let route = DebugRoute { view };
            AddressOption {
                label_key: route.title_key().into(),
                intent: Some(AddressIntent::Navigate {
                    url: route.url().into(),
                }),
                ..Default::default()
            }
        })
        .collect();
        let current_route = DebugRoute { view: session.view };
        let address = PageAddress {
            url: url.to_string(),
            current: AddressOption {
                label_key: "inspector-title".into(),
                icon: Some(vmux_api::BuiltinIcon::Activity),
                intent: Some(AddressIntent::Navigate {
                    url: "vmux://debug/".into(),
                }),
                ..Default::default()
            },
            fixed: vec![AddressCrumb {
                entry: AddressOption {
                    label_key: current_route.title_key().into(),
                    intent: Some(AddressIntent::Navigate {
                        url: current_route.url().into(),
                    }),
                    ..Default::default()
                },
                options,
                active: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let active_runtime = if session.active_runtime.is_empty() {
            runtimes
                .first()
                .map(|row| row.id.clone())
                .unwrap_or_default()
        } else {
            session.active_runtime.clone()
        };
        Self {
            address,
            runtimes,
            active_runtime,
            view: session.view,
            section: session.section,
            search: session.search.clone(),
            component_filter: session.component_filter.clone(),
            plugin_owner: session.plugin_owner.clone(),
            selected_plugin: session.selected_plugin.clone(),
            selected_entity: session.selected_entity,
            selected_resource: session.selected_resource.clone(),
            compare_before: session.compare_before.clone(),
            compare_after: session.compare_after.clone(),
            compare_live: session.compare_live,
            graph: session.graph.clone(),
            world: session.world.clone(),
            entity_detail: session.entity_detail.clone(),
            resource_detail: session.resource_detail.clone(),
            snapshots: session.snapshots.clone(),
            diff: session.diff.clone(),
            diff_pending: session.diff_pending,
            trace: session.trace.clone(),
            trace_has_more: session.trace_limit.clamp(200, 500) < 500
                && (session.trace.entries.len() as u64)
                    < session
                        .trace
                        .total_recorded
                        .saturating_sub(session.trace.dropped_count),
            trace_loading_more: session.trace_loading_more,
            entities_loading_more: session.entities_loading_more,
            trace_boundary: session.trace_boundary,
            trace_search: session.trace_search.clone(),
            trace_entity: session.trace_entity,
            trace_from_seq: session.trace_from_seq,
            trace_to_seq: session.trace_to_seq,
            selected_trace_seq: session.selected_trace_seq,
            mutation_build_enabled: MUTATION_BUILD_ENABLED,
            mutation_unlocked: MUTATION_BUILD_ENABLED && session.mutation_unlocked && !non_local,
            mutations: session.mutations.clone(),
            status_error: session.status_error.clone(),
            last_updated_ms: session.last_updated_ms,
            effect: session.effect.clone(),
        }
    }
}
