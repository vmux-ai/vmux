use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_ecs::{PageMetadata, UiState, UiStateWrite};

use crate::catalog::{Catalog, Inventory, ProjectionSet};
use crate::route::ToolRoute;
use crate::state::{
    McpDraftState, McpDraftUpdateRequest, ToolOperationKey, ToolOperationNotice,
    ToolsFilterRequest, ToolsNavigateRequest, ToolsRefreshRequest, ToolsUiState,
};
use crate::tool_inventory::{Registry, Sequence, SequenceMut};

#[cfg(test)]
pub(crate) mod tests;

pub(crate) struct ToolPagePlugin;

impl Plugin for ToolPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(ready)
            .add_observer(filter)
            .add_observer(navigate)
            .add_observer(refresh)
            .add_observer(update_mcp_draft)
            .add_systems(Update, retire.before(ProjectionSet))
            .add_systems(Update, publish.in_set(ProjectionSet));
    }
}

#[derive(Component)]
#[require(UiState<ToolsUiState>)]
pub(crate) struct State {
    pub(crate) generation: u64,
    source: Option<(Entity, crate::ToolStore)>,
    route: String,
    query: String,
    notice: Option<ToolOperationNotice>,
    mcp_draft: McpDraftState,
    revision: u64,
    emitted: u64,
    catalog: Option<u64>,
}

impl State {
    pub(crate) fn new(generation: u64) -> Self {
        Self {
            generation,
            source: None,
            route: String::new(),
            query: String::new(),
            notice: None,
            mcp_draft: McpDraftState {
                transport: "http".to_string(),
                ..Default::default()
            },
            revision: 1,
            emitted: 0,
            catalog: None,
        }
    }
}

pub(crate) struct StateOps<'a>(pub(crate) &'a State);

impl StateOps<'_> {
    pub(crate) fn bound(&self, registry: Entity, store: &crate::ToolStore) -> bool {
        self.0
            .source
            .as_ref()
            .is_some_and(|(source, captured)| *source == registry && captured == store)
    }
}

pub(crate) struct StateMut<'a>(pub(crate) &'a mut State);

impl StateMut<'_> {
    pub(crate) fn begin(&mut self) {
        self.0.notice = None;
        self.touch();
    }

    pub(crate) fn complete(&mut self, context: &Context, notice: ToolOperationNotice) {
        if self.0.generation != context.generation
            || !StateOps(self.0).bound(context.registry, &context.store)
        {
            return;
        }
        self.0.notice = Some(notice);
        self.touch();
    }

    pub(crate) fn canceled(&mut self, context: &Context) {
        if self.0.generation == context.generation
            && StateOps(self.0).bound(context.registry, &context.store)
        {
            self.touch();
        }
    }

    pub(crate) fn bind(&mut self, registry: Entity, store: &crate::ToolStore, generation: u64) {
        if StateOps(self.0).bound(registry, store) {
            return;
        }
        self.0.source = Some((registry, store.clone()));
        self.0.generation = generation;
        self.0.notice = None;
        self.touch();
    }

    pub(crate) fn navigate(&mut self, route: &ToolRoute) {
        if self.0.route == route.id() {
            return;
        }
        self.0.route = route.id().to_string();
        self.touch();
    }

    fn filter(&mut self, query: &str) {
        if self.0.query == query {
            return;
        }
        self.0.query = query.to_string();
        self.touch();
    }

    pub(crate) fn patch_mcp_draft(&mut self, patch: &McpDraftUpdateRequest) {
        let mut next = self.0.mcp_draft.clone();
        if let Some(id) = &patch.id {
            next.id = id.clone();
        }
        if let Some(transport) = &patch.transport {
            next.transport = if transport.is_empty() {
                "http".to_string()
            } else {
                transport.clone()
            };
        } else if next.transport.is_empty() {
            next.transport = "http".to_string();
        }
        if let Some(target) = &patch.target {
            next.target = target.clone();
        }
        if let Some(args) = &patch.args {
            next.args = args.clone();
        }
        if let Some(bearer) = &patch.bearer_token_env_var {
            next.bearer_token_env_var = bearer.clone();
        }
        if let Some(oauth) = patch.oauth {
            next.oauth = oauth;
        }
        if self.0.mcp_draft == next {
            return;
        }
        self.0.mcp_draft = next;
        self.touch();
    }

    pub(crate) fn clear_mcp_draft(&mut self) {
        let transport = if self.0.mcp_draft.transport.is_empty() {
            "http".to_string()
        } else {
            self.0.mcp_draft.transport.clone()
        };
        let cleared = McpDraftState {
            transport,
            ..Default::default()
        };
        if self.0.mcp_draft != cleared {
            self.0.mcp_draft = cleared;
            self.touch();
        }
    }

    fn touch(&mut self) {
        self.0.revision = self.0.revision.wrapping_add(1).max(1);
    }
}

#[derive(Component)]
pub(crate) struct Context {
    pub(crate) operation_id: u64,
    pub(crate) target: Entity,
    pub(crate) generation: u64,
    pub(crate) operation: ToolOperationKey,
    pub(crate) registry: Entity,
    pub(crate) store: crate::ToolStore,
}

fn ready(
    trigger: On<UiInput<vmux_ecs::page::PageReady>>,
    pages: Query<&PageMetadata>,
    mut states: Query<&mut State>,
    mut registries: Query<(Entity, &crate::ToolStore, &mut Sequence), With<Registry>>,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let Ok(page) = pages.get(entity) else {
        return;
    };
    let Some(route) = ToolRoute::parse(&page.url) else {
        return;
    };
    let mut refresh = None;
    if let Ok(mut state) = states.get_mut(entity) {
        if let Ok((registry, store, mut sequence)) = registries.single_mut() {
            if !StateOps(&state).bound(registry, store) {
                StateMut(&mut state).bind(registry, store, SequenceMut(&mut sequence).next());
            }
            refresh = Some(registry);
        }
        StateMut(&mut state).navigate(&route);
    } else {
        let mut state = State::new(0);
        if let Ok((registry, store, mut sequence)) = registries.single_mut() {
            StateMut(&mut state).bind(registry, store, SequenceMut(&mut sequence).next());
            refresh = Some(registry);
        }
        StateMut(&mut state).navigate(&route);
        commands.entity(entity).insert(state);
    }
    if let Some(registry) = refresh {
        commands.trigger(crate::tool_inventory::RefreshRequest {
            entity: registry,
            refresh_catalogs: false,
        });
    }
}

fn filter(trigger: On<UiInput<ToolsFilterRequest>>, mut states: Query<&mut State>) {
    if let Ok(mut state) = states.get_mut(trigger.event().webview) {
        StateMut(&mut state).filter(&trigger.event().payload.query);
    }
}

fn update_mcp_draft(trigger: On<UiInput<McpDraftUpdateRequest>>, mut states: Query<&mut State>) {
    if let Ok(mut state) = states.get_mut(trigger.event().webview) {
        StateMut(&mut state).patch_mcp_draft(&trigger.event().payload);
    }
}

fn navigate(
    trigger: On<UiInput<ToolsNavigateRequest>>,
    mut states: Query<&mut State>,
    mut pages: Query<&mut PageMetadata>,
) {
    let Some(route) = ToolRoute::from_request(&trigger.event().payload) else {
        return;
    };
    let entity = trigger.event().webview;
    let Ok(mut page) = pages.get_mut(entity) else {
        return;
    };
    if ToolRoute::parse(&page.url).is_none() {
        return;
    }
    if let Ok(mut state) = states.get_mut(entity) {
        StateMut(&mut state).navigate(&route);
    }
    page.url = route.url();
}

fn refresh(
    trigger: On<UiInput<ToolsRefreshRequest>>,
    mut registry: Query<(Entity, &crate::ToolStore, &mut Sequence), With<Registry>>,
    pages: Query<&PageMetadata>,
    states: Query<(), With<State>>,
    mut commands: Commands,
) {
    let Ok(page) = pages.get(trigger.event().webview) else {
        return;
    };
    let Some(route) = ToolRoute::parse(&page.url) else {
        return;
    };
    let Ok((registry, store, mut sequence)) = registry.single_mut() else {
        return;
    };
    if !states.contains(trigger.event().webview) {
        let generation = SequenceMut(&mut sequence).next();
        let mut state = State::new(generation);
        StateMut(&mut state).bind(registry, store, generation);
        StateMut(&mut state).navigate(&route);
        commands.entity(trigger.event().webview).insert(state);
    }
    commands.trigger(crate::tool_inventory::RefreshRequest {
        entity: registry,
        refresh_catalogs: trigger.event().payload.refresh,
    });
}

fn retire(pages: Query<(Entity, &PageMetadata), With<State>>, mut commands: Commands) {
    for (entity, page) in &pages {
        if ToolRoute::parse(&page.url).is_none() {
            commands
                .entity(entity)
                .remove::<(State, UiState<ToolsUiState>)>();
        }
    }
}

fn publish(
    mut registry: Query<(Entity, &Catalog, &crate::ToolStore, &mut Sequence), With<Registry>>,
    inventory: Inventory,
    mut states: Query<(Entity, &mut State)>,
    contexts: Query<&Context>,
    mut commands: Commands,
) {
    let Ok((registry, catalog, store, mut sequence)) = registry.single_mut() else {
        return;
    };
    let mut snapshot = None;
    for (entity, mut state) in &mut states {
        if !StateOps(&state).bound(registry, store) {
            StateMut(&mut state).bind(registry, store, SequenceMut(&mut sequence).next());
        }
        if state.emitted == state.revision && state.catalog == Some(catalog.revision) {
            continue;
        }
        if snapshot.is_none() {
            snapshot = inventory.snapshot(registry);
        }
        let Some(snapshot) = &snapshot else {
            continue;
        };
        let Some(view) = inventory.view(registry, &state.route, &state.query) else {
            continue;
        };
        let mut pending = Vec::new();
        for context in &contexts {
            if context.target == entity
                && context.generation == state.generation
                && context.registry == registry
                && &context.store == store
            {
                pending.push((context.operation_id, context.operation.clone()));
            }
        }
        pending.sort_by_key(|(order, _)| *order);
        let mut value = ToolsUiState {
            snapshot: snapshot.clone(),
            view,
            notice: state.notice.clone(),
            pending: Vec::new(),
            mcp_draft: state.mcp_draft.clone(),
        };
        for (_, operation) in pending {
            value.pending.push(operation);
        }
        commands.trigger(UiStateWrite::<ToolsUiState>::from_event(entity, &value));
        state.emitted = state.revision;
        state.catalog = Some(catalog.revision);
    }
}
