use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_ecs::{PageMetadata, UiEvent, UiPageReady, UiState, UiStateWrite};

use crate::route::ToolRoute;
use vmux_tool::catalog::{Catalog, Inventory, InventoryView, ProjectionSet};
use vmux_tool::state::{
    McpDraftState, McpDraftUpdateRequest, ToolOperationKey, ToolOperationNotice, ToolSelectionKey,
    ToolsConfirmExtensionRequest, ToolsFilterRequest, ToolsNavigateRequest, ToolsRefreshRequest,
    ToolsSelectRequest, ToolsUiState, ToolsViewModeRequest,
};
use vmux_tool::tool_inventory::{Registry, Sequence};

#[cfg(test)]
pub(crate) mod tests;

pub(crate) struct ToolPagePlugin;

impl Plugin for ToolPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(ready)
            .add_observer(filter)
            .add_observer(set_view_mode)
            .add_observer(select_tool)
            .add_observer(confirm_extension)
            .add_observer(navigate)
            .add_observer(refresh)
            .add_observer(update_draft)
            .add_systems(Update, retire.before(ProjectionSet))
            .add_systems(Update, publish.in_set(ProjectionSet));
    }
}

#[derive(Component)]
#[require(UiState<ToolsUiState>)]
pub(crate) struct State {
    pub(crate) generation: u64,
    pub(crate) source: Option<(Entity, vmux_tool::ToolStore)>,
    route: String,
    query: String,
    notice: Option<ToolOperationNotice>,
    mcp_draft: McpDraftState,
    grid_view: bool,
    selected: Option<ToolSelectionKey>,
    confirm_extension: Option<String>,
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
            grid_view: false,
            selected: None,
            confirm_extension: None,
            revision: 1,
            emitted: 0,
            catalog: None,
        }
    }
}

#[derive(SystemParam)]
pub(crate) struct PageStates<'w, 's> {
    pub(crate) states: Query<'w, 's, &'static mut State>,
    pub(crate) commands: Commands<'w, 's>,
}

impl PageStates<'_, '_> {
    pub(crate) fn is_bound(state: &State, registry: Entity, store: &vmux_tool::ToolStore) -> bool {
        state
            .source
            .as_ref()
            .is_some_and(|(source, captured)| *source == registry && captured == store)
    }

    pub(crate) fn begin(&mut self, target: Entity) {
        if let Ok(mut state) = self.states.get_mut(target) {
            state.notice = None;
            state.revision = state.revision.wrapping_add(1).max(1);
        }
    }

    pub(crate) fn complete(
        &mut self,
        target: Entity,
        context: &Context,
        notice: ToolOperationNotice,
    ) {
        let Ok(mut state) = self.states.get_mut(target) else {
            return;
        };
        if state.generation != context.generation
            || !Self::is_bound(&state, context.registry, &context.store)
        {
            return;
        }
        state.notice = Some(notice);
        state.revision = state.revision.wrapping_add(1).max(1);
    }

    pub(crate) fn canceled(&mut self, target: Entity, context: &Context) {
        let Ok(mut state) = self.states.get_mut(target) else {
            return;
        };
        if state.generation == context.generation
            && Self::is_bound(&state, context.registry, &context.store)
        {
            state.revision = state.revision.wrapping_add(1).max(1);
        }
    }

    pub(crate) fn bind_state(
        state: &mut State,
        registry: Entity,
        store: &vmux_tool::ToolStore,
        generation: u64,
    ) {
        if Self::is_bound(state, registry, store) {
            return;
        }
        state.source = Some((registry, store.clone()));
        state.generation = generation;
        state.notice = None;
        state.revision = state.revision.wrapping_add(1).max(1);
    }

    pub(crate) fn navigate_state(state: &mut State, route: &ToolRoute) {
        if state.route == route.id() {
            return;
        }
        state.route = route.id().to_string();
        state.selected = None;
        state.confirm_extension = None;
        state.revision = state.revision.wrapping_add(1).max(1);
    }

    pub(crate) fn clear_mcp_draft(&mut self, target: Entity) {
        let Ok(mut state) = self.states.get_mut(target) else {
            return;
        };
        let transport = if state.mcp_draft.transport.is_empty() {
            "http".to_string()
        } else {
            state.mcp_draft.transport.clone()
        };
        let cleared = McpDraftState {
            transport,
            ..Default::default()
        };
        if state.mcp_draft != cleared {
            state.mcp_draft = cleared;
            state.revision = state.revision.wrapping_add(1).max(1);
        }
    }
}

#[derive(Component)]
pub(crate) struct Context {
    pub(crate) operation_id: u64,
    pub(crate) target: Entity,
    pub(crate) generation: u64,
    pub(crate) operation: ToolOperationKey,
    pub(crate) registry: Entity,
    pub(crate) store: vmux_tool::ToolStore,
}

fn ready(
    trigger: On<UiPageReady>,
    pages: Query<&PageMetadata>,
    mut states: Query<&mut State>,
    mut registries: Query<(Entity, &vmux_tool::ToolStore, &mut Sequence), With<Registry>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(page) = pages.get(entity) else {
        return;
    };
    let Some(route) = ToolRoute::parse(&page.url) else {
        return;
    };
    let mut refresh = None;
    if let Ok(mut state) = states.get_mut(entity) {
        if let Ok((registry, store, mut sequence)) = registries.single_mut() {
            if !PageStates::is_bound(&state, registry, store) {
                let order = sequence.0;
                sequence.0 = sequence.0.wrapping_add(1);
                PageStates::bind_state(&mut state, registry, store, order);
            }
            refresh = Some(registry);
        }
        PageStates::navigate_state(&mut state, &route);
    } else {
        let mut state = State::new(0);
        if let Ok((registry, store, mut sequence)) = registries.single_mut() {
            let order = sequence.0;
            sequence.0 = sequence.0.wrapping_add(1);
            PageStates::bind_state(&mut state, registry, store, order);
            refresh = Some(registry);
        }
        PageStates::navigate_state(&mut state, &route);
        commands.entity(entity).insert(state);
    }
    if let Some(registry) = refresh {
        commands.trigger(vmux_tool::tool_inventory::RefreshRequest {
            entity: registry,
            refresh_catalogs: false,
        });
    }
}

fn filter(trigger: On<UiEvent<ToolsFilterRequest>>, mut states: Query<&mut State>) {
    if let Ok(mut state) = states.get_mut(trigger.event_target())
        && state.query != trigger.event().payload.query
    {
        state.query = trigger.event().payload.query.clone();
        state.revision = state.revision.wrapping_add(1).max(1);
    }
}

fn set_view_mode(trigger: On<UiEvent<ToolsViewModeRequest>>, mut states: Query<&mut State>) {
    if let Ok(mut state) = states.get_mut(trigger.event_target())
        && state.grid_view != trigger.event().payload.grid
    {
        state.grid_view = trigger.event().payload.grid;
        state.revision = state.revision.wrapping_add(1).max(1);
    }
}

fn select_tool(trigger: On<UiEvent<ToolsSelectRequest>>, mut states: Query<&mut State>) {
    if let Ok(mut state) = states.get_mut(trigger.event_target())
        && state.selected != trigger.event().payload.selection
    {
        state.selected = trigger.event().payload.selection.clone();
        state.revision = state.revision.wrapping_add(1).max(1);
    }
}

fn confirm_extension(
    trigger: On<UiEvent<ToolsConfirmExtensionRequest>>,
    mut states: Query<&mut State>,
) {
    if let Ok(mut state) = states.get_mut(trigger.event_target())
        && state.confirm_extension != trigger.event().payload.id
    {
        state.confirm_extension = trigger.event().payload.id.clone();
        state.revision = state.revision.wrapping_add(1).max(1);
    }
}

fn update_draft(trigger: On<UiEvent<McpDraftUpdateRequest>>, mut states: Query<&mut State>) {
    let Ok(mut state) = states.get_mut(trigger.event_target()) else {
        return;
    };
    let patch = &trigger.event().payload;
    let mut next = state.mcp_draft.clone();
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
    if state.mcp_draft != next {
        state.mcp_draft = next;
        state.revision = state.revision.wrapping_add(1).max(1);
    }
}

fn navigate(
    trigger: On<UiEvent<ToolsNavigateRequest>>,
    mut states: Query<&mut State>,
    mut pages: Query<&mut PageMetadata>,
) {
    let Some(route) = ToolRoute::from_request(&trigger.event().payload) else {
        return;
    };
    let entity = trigger.event_target();
    let Ok(mut page) = pages.get_mut(entity) else {
        return;
    };
    if ToolRoute::parse(&page.url).is_none() {
        return;
    }
    if let Ok(mut state) = states.get_mut(entity) {
        PageStates::navigate_state(&mut state, &route);
    }
    page.url = route.url();
}

fn refresh(
    trigger: On<UiEvent<ToolsRefreshRequest>>,
    mut registry: Query<(Entity, &vmux_tool::ToolStore, &mut Sequence), With<Registry>>,
    pages: Query<&PageMetadata>,
    states: Query<(), With<State>>,
    mut commands: Commands,
) {
    let Ok(page) = pages.get(trigger.event_target()) else {
        return;
    };
    let Some(route) = ToolRoute::parse(&page.url) else {
        return;
    };
    let Ok((registry, store, mut sequence)) = registry.single_mut() else {
        return;
    };
    if !states.contains(trigger.event_target()) {
        let generation = sequence.0;
        sequence.0 = sequence.0.wrapping_add(1);
        let mut state = State::new(generation);
        PageStates::bind_state(&mut state, registry, store, generation);
        PageStates::navigate_state(&mut state, &route);
        commands.entity(trigger.event_target()).insert(state);
    }
    commands.trigger(vmux_tool::tool_inventory::RefreshRequest {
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
    mut registry: Query<(Entity, &Catalog, &vmux_tool::ToolStore, &mut Sequence), With<Registry>>,
    inventory: Inventory,
    views: InventoryView,
    mut states: Query<(Entity, &mut State)>,
    contexts: Query<&Context>,
    mut commands: Commands,
) {
    let Ok((registry, catalog, store, mut sequence)) = registry.single_mut() else {
        return;
    };
    let mut snapshot = None;
    for (entity, mut state) in &mut states {
        if !PageStates::is_bound(&state, registry, store) {
            let order = sequence.0;
            sequence.0 = sequence.0.wrapping_add(1);
            PageStates::bind_state(&mut state, registry, store, order);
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
        let Some(view) = views.view(registry, &state.route, &state.query) else {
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
            grid_view: state.grid_view,
            selected: state.selected.clone(),
            confirm_extension: state.confirm_extension.clone(),
        };
        for (_, operation) in pending {
            value.pending.push(operation);
        }
        commands.trigger(UiStateWrite::<ToolsUiState>::from_event(entity, &value));
        state.emitted = state.revision;
        state.catalog = Some(catalog.revision);
    }
}
