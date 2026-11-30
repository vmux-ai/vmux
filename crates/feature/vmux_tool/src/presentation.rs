use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_ecs::{PageMetadata, UiState, UiStateWrite};

use crate::catalog::{Catalog, Inventory, ProjectionSet};
use crate::route::ToolRoute;
use crate::state::{
    ToolOperationKey, ToolOperationNotice, ToolsFilterRequest, ToolsNavigateRequest,
    ToolsRefreshRequest, ToolsUiState,
};
use crate::tool_inventory::{Registry, Sequence};

#[cfg(test)]
pub(crate) mod tests;

pub(crate) struct ToolPagePlugin;

impl Plugin for ToolPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(ready)
            .add_observer(filter)
            .add_observer(navigate)
            .add_observer(refresh)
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
            revision: 1,
            emitted: 0,
            catalog: None,
        }
    }

    pub(crate) fn begin(&mut self) {
        self.notice = None;
        self.touch();
    }

    pub(crate) fn complete(&mut self, context: &Context, notice: ToolOperationNotice) {
        if self.generation != context.generation || !self.bound(context.registry, &context.store) {
            return;
        }
        self.notice = Some(notice);
        self.touch();
    }

    pub(crate) fn canceled(&mut self, context: &Context) {
        if self.generation == context.generation && self.bound(context.registry, &context.store) {
            self.touch();
        }
    }

    pub(crate) fn bound(&self, registry: Entity, store: &crate::ToolStore) -> bool {
        self.source
            .as_ref()
            .is_some_and(|(source, captured)| *source == registry && captured == store)
    }

    pub(crate) fn bind(&mut self, registry: Entity, store: &crate::ToolStore, generation: u64) {
        if self.bound(registry, store) {
            return;
        }
        self.source = Some((registry, store.clone()));
        self.generation = generation;
        self.notice = None;
        self.touch();
    }

    pub(crate) fn navigate(&mut self, route: &ToolRoute) {
        if self.route == route.id() {
            return;
        }
        self.route = route.id().to_string();
        self.touch();
    }

    fn filter(&mut self, query: &str) {
        if self.query == query {
            return;
        }
        self.query = query.to_string();
        self.touch();
    }

    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1).max(1);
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
            if !state.bound(registry, store) {
                state.bind(registry, store, sequence.next());
            }
            refresh = Some(registry);
        }
        state.navigate(&route);
    } else {
        let mut state = State::new(0);
        if let Ok((registry, store, mut sequence)) = registries.single_mut() {
            state.bind(registry, store, sequence.next());
            refresh = Some(registry);
        }
        state.navigate(&route);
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
        state.filter(&trigger.event().payload.query);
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
        state.navigate(&route);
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
        let mut state = State::new(sequence.next());
        state.bind(registry, store, state.generation);
        state.navigate(&route);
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
        if !state.bound(registry, store) {
            state.bind(registry, store, sequence.next());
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
        };
        for (_, operation) in pending {
            value.pending.push(operation);
        }
        commands.trigger(UiStateWrite::<ToolsUiState>::from_event(entity, &value));
        state.emitted = state.revision;
        state.catalog = Some(catalog.revision);
    }
}
