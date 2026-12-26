use bevy::prelude::*;
use vmux_ecs::{PageMetadata, UiEvent};

use crate::presentation::State as ToolPageState;
use vmux_tool::ToolStore;
use vmux_tool::state::{
    McpDraftState, McpRegisterRequest, ToolForgetRequest, ToolOperationKey, ToolOperationKind,
    ToolOperationNotice, ToolProvider,
};
use vmux_tool::tool_inventory::{Registry as ToolRegistry, Sequence as OperationRequestSequence};

use crate::{
    McpAuthSpec, McpDeleteEntry, McpMutationOutcome, McpSaveEntry, McpServerOverride, McpServerSpec,
};

use super::DrainSet;

pub(super) struct McpHostPlugin;

impl Plugin for McpHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(register)
            .add_observer(forget_config)
            .add_systems(Update, drain_mutations.in_set(DrainSet::Mcp));
    }
}

#[derive(Component)]
struct McpPageMutation {
    target: Entity,
    generation: u64,
    registry: Entity,
    store: ToolStore,
    id: String,
    kind: ToolOperationKind,
}

impl From<&McpRegisterRequest> for McpServerSpec {
    fn from(payload: &McpRegisterRequest) -> Self {
        let target_value = payload.target.trim().to_string();
        let args = payload
            .args
            .split_whitespace()
            .map(str::to_string)
            .collect::<Vec<_>>();
        let bearer = (!payload.bearer_token_env_var.trim().is_empty())
            .then(|| payload.bearer_token_env_var.trim().to_string());
        let auth = if payload.oauth {
            McpAuthSpec::OAuth { scopes: Vec::new() }
        } else {
            McpAuthSpec::None
        };
        match payload.transport.trim().to_ascii_lowercase().as_str() {
            "http" => Self::Http {
                url: target_value,
                headers: Default::default(),
                header_env: Default::default(),
                bearer_token_env_var: bearer,
                auth,
                enabled: true,
                agents: Vec::new(),
                disclosure: crate::McpDisclosure::Compact,
            },
            "sse" => Self::Sse {
                url: target_value,
                headers: Default::default(),
                header_env: Default::default(),
                bearer_token_env_var: bearer,
                auth,
                enabled: true,
                agents: Vec::new(),
                disclosure: crate::McpDisclosure::Compact,
            },
            _ => Self::Stdio {
                command: target_value,
                args,
                env: Default::default(),
                cwd: None,
                enabled: true,
                agents: Vec::new(),
                disclosure: crate::McpDisclosure::Compact,
            },
        }
    }
}

fn register(
    trigger: On<UiEvent<McpRegisterRequest>>,
    mut registries: Query<(Entity, &ToolStore, &mut OperationRequestSequence), With<ToolRegistry>>,
    mut states: Query<&mut ToolPageState>,
    metadata: Query<&PageMetadata>,
    mut commands: Commands,
) {
    let target = trigger.event_target();
    let Ok(metadata) = metadata.get(target) else {
        return;
    };
    let Some(route) = crate::route::ToolRoute::parse(&metadata.url) else {
        return;
    };
    let Ok((registry, store, mut sequence)) = registries.single_mut() else {
        return;
    };
    let payload = &trigger.event().payload;
    let operation_id = sequence.0;
    sequence.0 = sequence.0.wrapping_add(1);
    let generation = match states.get_mut(target) {
        Ok(mut page) => {
            if !page
                .source
                .as_ref()
                .is_some_and(|(source, captured)| *source == registry && captured == store)
            {
                page.source = Some((registry, store.clone()));
                page.generation = operation_id;
            }
            if page.route != route.id() {
                page.route = route.id().to_string();
                page.selected = None;
                page.confirm_extension = None;
            }
            let transport = if page.mcp_draft.transport.is_empty() {
                "http".to_string()
            } else {
                page.mcp_draft.transport.clone()
            };
            page.mcp_draft = McpDraftState {
                transport,
                ..Default::default()
            };
            page.notice = None;
            page.revision = page.revision.wrapping_add(1).max(1);
            page.generation
        }
        Err(_) => {
            let mut page = ToolPageState::new(operation_id);
            page.source = Some((registry, store.clone()));
            page.route = route.id().to_string();
            page.revision = page.revision.wrapping_add(1).max(1);
            commands.entity(target).insert(page);
            operation_id
        }
    };
    let id = payload.id.trim().to_string();
    let spec = McpServerSpec::from(payload);
    commands.spawn((
        McpPageMutation {
            target,
            generation,
            registry,
            store: store.clone(),
            id: id.clone(),
            kind: ToolOperationKind::Adopt,
        },
        McpSaveEntry {
            path: store.paths.config_dir().join("mcp.ron"),
            id: id.clone(),
            entry: McpServerOverride::Define(spec),
            summary: format!("{id} registered in mcp.ron"),
        },
    ));
}

fn forget_config(
    trigger: On<UiEvent<ToolForgetRequest>>,
    registries: Query<&ToolStore, With<ToolRegistry>>,
    metadata: Query<&PageMetadata>,
    mut commands: Commands,
) {
    let payload = &trigger.event().payload;
    if !payload.provider.is("mcp") {
        return;
    }
    let Ok(metadata) = metadata.get(trigger.event_target()) else {
        return;
    };
    if crate::route::ToolRoute::parse(&metadata.url).is_none() {
        return;
    }
    let Ok(store) = registries.single() else {
        return;
    };
    commands.spawn(McpDeleteEntry {
        path: store.paths.config_dir().join("mcp.ron"),
        id: payload.id.clone(),
        summary: format!("{} removed from mcp.ron", payload.id),
        ignore_missing: true,
    });
}

fn drain_mutations(
    mutations: Query<(Entity, Option<&McpPageMutation>, &McpMutationOutcome)>,
    mut registry: Query<(Entity, &ToolStore, &mut ToolRegistry)>,
    mut states: Query<&mut ToolPageState>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let Ok((registry_entity, store, mut state)) = registry.single_mut() else {
        for (entity, _, _) in &mutations {
            commands.entity(entity).despawn();
        }
        return;
    };
    for (entity, page_mutation, result) in &mutations {
        let mut refresh = false;
        if let Some(mutation) = page_mutation {
            let (success, message) = match &result.0 {
                Ok(message) => {
                    refresh = true;
                    (true, message.clone())
                }
                Err(error) => (false, error.clone()),
            };
            if let Ok(mut page) = states.get_mut(mutation.target)
                && page.generation == mutation.generation
                && page.source.as_ref().is_some_and(|(source, captured)| {
                    *source == mutation.registry && captured == &mutation.store
                })
            {
                page.notice = Some(ToolOperationNotice {
                    operation: ToolOperationKey::new(
                        ToolProvider::new("mcp"),
                        mutation.kind,
                        mutation.id.clone(),
                    ),
                    success,
                    message,
                });
                page.revision = page.revision.wrapping_add(1).max(1);
            }
            if refresh && mutation.registry == registry_entity && &mutation.store == store {
                state.dirty = true;
                state.generation = state.generation.wrapping_add(1);
                if let Some(wake) = wake.as_deref() {
                    wake.0.wake_by_ref();
                }
            }
        } else if result.0.is_ok() {
            state.dirty = true;
            state.generation = state.generation.wrapping_add(1);
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
        }
        commands.entity(entity).despawn();
    }
}
