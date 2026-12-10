use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_ecs::PageMetadata;

use crate::presentation::{Context as ToolOperationContext, State as ToolPageState};
use crate::state::{
    McpRegisterRequest, ToolForgetRequest, ToolOperationKey, ToolOperationKind,
    ToolOperationNotice, ToolProvider,
};
use crate::tool_inventory::{Registry as ToolRegistry, Sequence as OperationRequestSequence};
use crate::{
    McpAuthSpec, McpDeleteEntry, McpMutationResult, McpSaveEntry, McpServerOverride, McpServerSpec,
    ToolStore,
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

fn register(
    trigger: On<UiInput<McpRegisterRequest>>,
    mut registries: Query<(Entity, &ToolStore, &mut OperationRequestSequence), With<ToolRegistry>>,
    mut pages: Query<&mut ToolPageState>,
    metadata: Query<&PageMetadata>,
    mut commands: Commands,
) {
    let target = trigger.event().webview;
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
    let operation_id = crate::tool_inventory::SequenceMut(&mut sequence).next();
    let generation = match pages.get_mut(target) {
        Ok(mut page) => {
            crate::presentation::StateMut(&mut page).bind(registry, store, operation_id);
            crate::presentation::StateMut(&mut page).navigate(&route);
            crate::presentation::StateMut(&mut page).clear_mcp_draft();
            crate::presentation::StateMut(&mut page).begin();
            page.generation
        }
        Err(_) => {
            let mut page = ToolPageState::new(operation_id);
            crate::presentation::StateMut(&mut page).bind(registry, store, operation_id);
            crate::presentation::StateMut(&mut page).navigate(&route);
            commands.entity(target).insert(page);
            operation_id
        }
    };
    let id = payload.id.trim().to_string();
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
    let spec = match payload.transport.trim().to_ascii_lowercase().as_str() {
        "http" => McpServerSpec::Http {
            url: target_value,
            headers: Default::default(),
            header_env: Default::default(),
            bearer_token_env_var: bearer,
            auth,
            enabled: true,
            agents: Vec::new(),
            disclosure: crate::McpDisclosure::Compact,
        },
        "sse" => McpServerSpec::Sse {
            url: target_value,
            headers: Default::default(),
            header_env: Default::default(),
            bearer_token_env_var: bearer,
            auth,
            enabled: true,
            agents: Vec::new(),
            disclosure: crate::McpDisclosure::Compact,
        },
        _ => McpServerSpec::Stdio {
            command: target_value,
            args,
            env: Default::default(),
            cwd: None,
            enabled: true,
            agents: Vec::new(),
            disclosure: crate::McpDisclosure::Compact,
        },
    };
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
            path: crate::ToolStoreOps(store).mcp_config_path(),
            id: id.clone(),
            entry: McpServerOverride::Define(spec),
            summary: format!("{id} registered in mcp.ron"),
        },
    ));
}

fn forget_config(
    trigger: On<UiInput<ToolForgetRequest>>,
    registries: Query<&ToolStore, With<ToolRegistry>>,
    metadata: Query<&PageMetadata>,
    mut commands: Commands,
) {
    let payload = &trigger.event().payload;
    if !payload.provider.is("mcp") {
        return;
    }
    let Ok(metadata) = metadata.get(trigger.event().webview) else {
        return;
    };
    if crate::route::ToolRoute::parse(&metadata.url).is_none() {
        return;
    }
    let Ok(store) = registries.single() else {
        return;
    };
    commands.spawn(McpDeleteEntry {
        path: crate::ToolStoreOps(store).mcp_config_path(),
        id: payload.id.clone(),
        summary: format!("{} removed from mcp.ron", payload.id),
        ignore_missing: true,
    });
}

fn drain_mutations(
    mutations: Query<(Entity, Option<&McpPageMutation>, &McpMutationResult)>,
    mut registry: Query<(Entity, &ToolStore, &mut ToolRegistry)>,
    mut pages: Query<&mut ToolPageState>,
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
            if let Ok(mut page) = pages.get_mut(mutation.target) {
                let context = ToolOperationContext {
                    operation_id: 0,
                    target: mutation.target,
                    generation: mutation.generation,
                    operation: ToolOperationKey::new(
                        ToolProvider::new("mcp"),
                        mutation.kind,
                        mutation.id.clone(),
                    ),
                    registry: mutation.registry,
                    store: mutation.store.clone(),
                };
                crate::presentation::StateMut(&mut page).complete(
                    &context,
                    ToolOperationNotice {
                        operation: context.operation.clone(),
                        success,
                        message,
                    },
                );
            }
            if refresh && mutation.registry == registry_entity && &mutation.store == store {
                state.dirty = true;
                state.generation = state.generation.wrapping_add(1);
                vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
            }
        } else if result.0.is_ok() {
            state.dirty = true;
            state.generation = state.generation.wrapping_add(1);
            vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
        }
        commands.entity(entity).despawn();
    }
}
