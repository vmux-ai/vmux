use std::fmt::Write as _;
use std::path::PathBuf;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Entity, IntoScheduleConfigs, Message, MessageWriter, PopulatedMessageReader, Query,
};
use vmux_api::inspect::{AgentPromptKind, InspectorEffect, InspectorEffectKind};
use vmux_ecs::{PageOpenRequest, PageOpenTarget};

use super::{InspectorStage, Session};
use crate::{OpenSourceRequest, PromptRequest};

pub(super) struct ActionsPlugin;

impl Plugin for ActionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PageOpenRequest>()
            .add_message::<PromptDispatchRequest>()
            .add_systems(
                Update,
                (open_source, launch_agent).in_set(InspectorStage::Handle),
            );
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PromptDispatchRequest {
    pub target: Entity,
    pub kind: AgentPromptKind,
    pub target_label: String,
    pub prompt: String,
}

fn open_source(
    mut requests: PopulatedMessageReader<OpenSourceRequest>,
    mut sessions: Query<&mut Session>,
    mut opens: MessageWriter<PageOpenRequest>,
) {
    for request in requests.read() {
        let raw = request.file.trim();
        if raw.is_empty() {
            continue;
        }
        let candidate = PathBuf::from(raw);
        let path = if candidate.is_absolute() {
            candidate
        } else {
            let manifest_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            match manifest_root.ancestors().nth(3) {
                Some(workspace_root) => workspace_root.join(&candidate),
                None => candidate,
            }
        };
        let mut url = String::from("file://");
        for byte in path.to_string_lossy().as_bytes() {
            if byte.is_ascii_alphanumeric()
                || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':')
            {
                url.push(*byte as char);
            } else {
                let _ = write!(url, "%{byte:02X}");
            }
        }
        if let Some(line) = request.line
            && line > 0
        {
            url.push_str(&format!("#L{line}"));
        }
        opens.write(PageOpenRequest {
            target: PageOpenTarget::NewStack,
            url: url.clone(),
            request_id: None,
        });
        if let Ok(mut session) = sessions.get_mut(request.target) {
            session.effect = InspectorEffect {
                revision: session.effect.revision.wrapping_add(1),
                kind: InspectorEffectKind::OpenedSource,
                message: url,
            };
            session.dirty = true;
        }
    }
}

fn launch_agent(
    mut requests: PopulatedMessageReader<PromptRequest>,
    mut sessions: Query<&mut Session>,
    mut dispatches: MessageWriter<PromptDispatchRequest>,
) {
    for request in requests.read() {
        let Ok(mut session) = sessions.get_mut(request.target) else {
            continue;
        };
        let dispatch = PromptDispatchRequest::from((&*session, request));
        dispatches.write(dispatch);
        session.effect = InspectorEffect {
            revision: session.effect.revision.wrapping_add(1),
            kind: InspectorEffectKind::StartedAgent,
            message: request.target_label.clone(),
        };
        session.dirty = true;
    }
}

impl From<(&Session, &PromptRequest)> for PromptDispatchRequest {
    fn from((session, request): (&Session, &PromptRequest)) -> Self {
        let truncate = |text: &str, max_bytes: usize| -> String {
            if text.len() <= max_bytes {
                return text.to_string();
            }
            let end = text.floor_char_boundary(max_bytes);
            format!("{}…", text.get(..end).unwrap_or_default())
        };
        let target_label = request.target_label.as_str();
        let verb = match request.kind {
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
            session.graph.profile.target, target_label
        );
        let selected_plugin = session
            .selected_plugin
            .as_deref()
            .and_then(|id| session.graph.plugins.iter().find(|p| p.id == id))
            .or_else(|| {
                session
                    .graph
                    .plugins
                    .iter()
                    .find(|p| p.name == target_label || p.id == target_label)
            });
        if let Some(p) = selected_plugin {
            let deps: Vec<&str> = session
                .graph
                .plugins
                .iter()
                .filter(|o| o.dependencies.iter().any(|d| d == &p.id))
                .map(|o| o.id.as_str())
                .collect();
            out.push_str(&format!(
                "\nPlugin: {} ({})\nID: {}\nCrate: {}\nSource: {}:{}\nEnabled: {}\nCapabilities: {:?}\nPermissions: {:?}\nDependencies: {:?}\nDependents: {:?}\nPages: {:?}\nTools: {:?}\nTargets: {:?}\n",
                p.name, p.type_name, p.id, p.crate_name, p.source_file, p.source_line,
                p.enabled, p.capabilities, p.permissions, p.dependencies, deps,
                p.pages, p.tools, p.targets
            ));
        }
        if let Some(e) = &session.entity_detail {
            out.push_str(&format!(
                "\nEntity: {} (bits={})\nComponents ({}):\n",
                e.name,
                e.entity,
                e.components.len()
            ));
            for c in e.components.iter().take(16) {
                let preview = if c.value_json.is_empty() {
                    format!("<opaque {}B>", c.size_bytes)
                } else {
                    truncate(&c.value_json, 400)
                };
                out.push_str(&format!("- {}: {}\n", c.short_name, preview));
            }
        }
        if let Some(r) = &session.resource_detail {
            let preview = if r.value_json.is_empty() {
                format!("<opaque {}B>", r.size_bytes)
            } else {
                truncate(&r.value_json, 1200)
            };
            out.push_str(&format!("\nResource: {}\n{}\n", r.name, preview));
        }
        if let Some(d) = &session.diff {
            out.push_str(&format!(
                "\nSnapshot Diff ({} -> {}): +{} added, -{} removed, ~{} modified entities, ~{} modified resources\n",
                d.before_id, d.after_id, d.added_entities.len(), d.removed_entities.len(), d.modified_entities.len(), d.modified_resources.len()
            ));
        }
        Self {
            target: request.target,
            kind: request.kind,
            target_label: request.target_label.clone(),
            prompt: truncate(&out, 16_000),
        }
    }
}
