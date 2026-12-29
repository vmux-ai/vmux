use std::fmt::Write as _;
use std::path::PathBuf;

use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{EntityEvent, MessageWriter, On, Query};
use vmux_api::inspect::{AgentPromptKind, InspectorEffect, InspectorEffectKind};
use vmux_contract::NewTabRequest;
use vmux_ecs::{PageOpenRequest, PageOpenTarget, UiEvent};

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
    event: On<UiEvent<InspectorOpenSourceRequest>>,
    mut sessions: Query<&mut InspectorSession>,
    mut opens: MessageWriter<PageOpenRequest>,
) {
    let raw = event.payload.file.trim();
    if raw.is_empty() {
        return;
    }
    let candidate = PathBuf::from(raw);
    let path = if candidate.is_absolute() {
        candidate
    } else {
        let manifest_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        match manifest_root.ancestors().nth(4) {
            Some(workspace_root) => workspace_root.join(&candidate),
            None => candidate,
        }
    };
    let mut url = String::from("file://");
    for byte in path.to_string_lossy().as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':') {
            url.push(*byte as char);
        } else {
            let _ = write!(url, "%{byte:02X}");
        }
    }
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
        session.effect = InspectorEffect {
            revision: session.effect.revision.wrapping_add(1),
            kind: InspectorEffectKind::OpenedSource,
            message: url,
        };
        session.dirty = true;
    }
}

fn launch_agent(
    event: On<UiEvent<InspectorAgentActionRequest>>,
    mut sessions: Query<&mut InspectorSession>,
    mut tabs: MessageWriter<NewTabRequest>,
) {
    let Ok(mut session) = sessions.get_mut(event.event_target()) else {
        return;
    };
    let prompt = ContextPromptBuilder {
        session: &session,
        kind: event.payload.kind,
        target_label: &event.payload.target_label,
    }
    .build();
    tabs.write(NewTabRequest {
        url: "vmux://sessions/".to_string(),
        pending_prompt: Some(prompt),
    });
    session.effect = InspectorEffect {
        revision: session.effect.revision.wrapping_add(1),
        kind: InspectorEffectKind::StartedAgent,
        message: event.payload.target_label.clone(),
    };
    session.dirty = true;
}

struct ContextPromptBuilder<'a> {
    session: &'a InspectorSession,
    kind: AgentPromptKind,
    target_label: &'a str,
}

impl ContextPromptBuilder<'_> {
    fn build(&self) -> String {
        let verb = match self.kind {
            AgentPromptKind::Explain => "Explain the selected Vmux ECS state and plugin ownership.",
            AgentPromptKind::Diagnose => {
                "Diagnose potential issues, unexpected state, or ownership bugs in this Vmux ECS slice."
            }
            AgentPromptKind::ModifyPlugin => {
                "VMX-222 Modify Plugin Handoff: prepare an isolated worktree plan to modify the owning Vmux plugin. Requirements: (1) create a dedicated feature worktree without editing the primary checkout, (2) obtain explicit user approval before modifying files or building, (3) verify build provenance and signatures before activating any custom build, (4) define a clear rollback path. Do not mutate source files, swap plugins in-place, or activate builds silently."
            }
        };
        let mut out = format!(
            "{verb}\n\nRuntime profile: {}\nTarget: {}\n",
            self.session.graph.profile.target, self.target_label
        );
        let selected_plugin = self
            .session
            .selected_plugin
            .as_deref()
            .and_then(|id| self.session.graph.plugins.iter().find(|p| p.id == id))
            .or_else(|| {
                self.session
                    .graph
                    .plugins
                    .iter()
                    .find(|p| p.name == self.target_label || p.id == self.target_label)
            });
        if let Some(plugin) = selected_plugin {
            let dependents: Vec<&str> = self
                .session
                .graph
                .plugins
                .iter()
                .filter(|other| other.dependencies.iter().any(|dep| dep == &plugin.id))
                .map(|other| other.id.as_str())
                .collect();
            out.push_str(&format!(
                "\nPlugin: {} ({})\nID: {}\nCrate: {}\nSource: {}:{}\nEnabled: {}\nCapabilities: {:?}\nPermissions: {:?}\nDependencies: {:?}\nDependents: {:?}\nPages: {:?}\nTools: {:?}\nTargets: {:?}\n",
                plugin.name,
                plugin.type_name,
                plugin.id,
                plugin.crate_name,
                plugin.source_file,
                plugin.source_line,
                plugin.enabled,
                plugin.capabilities,
                plugin.permissions,
                plugin.dependencies,
                dependents,
                plugin.pages,
                plugin.tools,
                plugin.targets
            ));
        }
        if let Some(entity) = &self.session.entity_detail {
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
                    Self::truncate_chars(&comp.value_json, 400)
                };
                out.push_str(&format!("- {}: {}\n", comp.short_name, preview));
            }
        }
        if let Some(resource) = &self.session.resource_detail {
            let preview = if resource.value_json.is_empty() {
                format!("<opaque {}B>", resource.size_bytes)
            } else {
                Self::truncate_chars(&resource.value_json, 1200)
            };
            out.push_str(&format!("\nResource: {}\n{}\n", resource.name, preview));
        }
        if let Some(diff) = &self.session.diff {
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
        Self::truncate_chars(&out, 16_000)
    }

    fn truncate_chars(text: &str, max_bytes: usize) -> String {
        if text.len() <= max_bytes {
            return text.to_string();
        }
        let end = text.floor_char_boundary(max_bytes);
        format!("{}…", text.get(..end).unwrap_or_default())
    }
}
