use std::path::PathBuf;

use bevy::prelude::{App, EntityEvent, MessageWriter, On, Plugin, Query};
use bevy_cef::prelude::UiInput;
use vmux_api::inspect::{AgentPromptKind, InspectorEffectKind};
use vmux_ecs::{PageOpenRequest, PageOpenTarget};
use vmux_layout::NewTabRequest;

use super::InspectorSession;
use crate::{InspectorAgentActionRequest, InspectorOpenSourceRequest};

pub(super) struct ActionsPlugin;

impl Plugin for ActionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PageOpenRequest>()
            .add_message::<NewTabRequest>()
            .add_observer(open_source)
            .add_observer(launch_agent);
    }
}

fn open_source(
    event: On<UiInput<InspectorOpenSourceRequest>>,
    mut sessions: Query<&mut InspectorSession>,
    mut opens: MessageWriter<PageOpenRequest>,
) {
    let raw = event.payload.file.trim();
    if raw.is_empty() {
        return;
    }
    let path = resolve_source_path(raw);
    let mut url = format!("file://{}", path.display());
    if let Some(line) = event.payload.line
        && line > 0
    {
        url.push_str(&format!("#L{line}"));
    }
    opens.write(PageOpenRequest {
        target: PageOpenTarget::NewStack,
        url: url.clone(),
        request_id: None,
    });
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.set_effect(InspectorEffectKind::OpenedSource, url);
    }
}

fn launch_agent(
    event: On<UiInput<InspectorAgentActionRequest>>,
    mut sessions: Query<&mut InspectorSession>,
    mut tabs: MessageWriter<NewTabRequest>,
) {
    let Ok(mut session) = sessions.get_mut(event.event_target()) else {
        return;
    };
    let prompt = build_context_prompt(&session, event.payload.kind, &event.payload.target_label);
    tabs.write(NewTabRequest {
        url: "vmux://sessions/".to_string(),
        pending_prompt: Some(prompt),
    });
    session.set_effect(
        InspectorEffectKind::StartedAgent,
        event.payload.target_label.clone(),
    );
}

fn resolve_source_path(file: &str) -> PathBuf {
    let path = PathBuf::from(file);
    if path.is_absolute() {
        return path;
    }
    let manifest_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if let Some(workspace_root) = manifest_root
        .parent()
        .and_then(|parent| parent.parent())
        .and_then(|parent| parent.parent())
    {
        let candidate = workspace_root.join(&path);
        if candidate.exists() {
            return candidate;
        }
    }
    path
}

fn build_context_prompt(
    session: &InspectorSession,
    kind: AgentPromptKind,
    target_label: &str,
) -> String {
    let verb = match kind {
        AgentPromptKind::Explain => "Explain the selected Vmux ECS state and plugin ownership.",
        AgentPromptKind::Diagnose => {
            "Diagnose potential issues, unexpected state, or ownership bugs in this Vmux ECS slice."
        }
        AgentPromptKind::ModifyPlugin => {
            "Propose a clean, isolated worktree plan to modify the owning Vmux plugin."
        }
    };
    let mut out = format!(
        "{verb}\n\nRuntime profile: {}\nTarget: {target_label}\n",
        session.graph.profile.target
    );
    if let Some(plugin_id) = &session.selected_plugin
        && let Some(plugin) = session.graph.plugins.iter().find(|p| &p.id == plugin_id)
    {
        out.push_str(&format!(
            "\nPlugin: {} ({})\nCrate: {}\nSource: {}:{}\nDependencies: {:?}\nPages: {:?}\nTools: {:?}\n",
            plugin.name,
            plugin.type_name,
            plugin.crate_name,
            plugin.source_file,
            plugin.source_line,
            plugin.dependencies,
            plugin.pages,
            plugin.tools
        ));
    }
    if let Some(entity) = &session.entity_detail {
        out.push_str(&format!(
            "\nEntity: {} (bits={})\nComponents ({}):\n",
            entity.name,
            entity.entity,
            entity.components.len()
        ));
        for comp in entity.components.iter().take(16) {
            let preview = if comp.value_json.is_empty() {
                format!("<opaque {}B>", comp.size_bytes)
            } else {
                truncate_chars(&comp.value_json, 400)
            };
            out.push_str(&format!("- {}: {}\n", comp.short_name, preview));
        }
    }
    if let Some(resource) = &session.resource_detail {
        let preview = if resource.value_json.is_empty() {
            format!("<opaque {}B>", resource.size_bytes)
        } else {
            truncate_chars(&resource.value_json, 1200)
        };
        out.push_str(&format!("\nResource: {}\n{}\n", resource.name, preview));
    }
    if let Some(diff) = &session.diff {
        out.push_str(&format!(
            "\nSnapshot Diff ({} -> {}): +{} added, -{} removed, ~{} modified entities, ~{} modified resources\n",
            diff.before_id,
            diff.after_id,
            diff.added_entities.len(),
            diff.removed_entities.len(),
            diff.modified_entities.len(),
            diff.modified_resources.len()
        ));
    }
    truncate_chars(&out, 16_000)
}

fn truncate_chars(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}
