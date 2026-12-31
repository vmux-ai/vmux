use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_api::protocol::{NodeId, NodeKind};
use vmux_api::session::SessionId;
use vmux_contract::agent::AgentRequestRouteSet;
use vmux_contract::browser::BrowserSource;
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::space::SpaceHierarchy;
use vmux_contract::layout::stack::{ActivatePane, ActiveStack, FocusedStack, ProfileId, Stack};
use vmux_contract::layout::surface::Browser;
use vmux_contract::layout::tab::Retiring;
use vmux_ecs::{ProcessAnchor, ProcessId};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct AgentPaneSyncSet;

pub(super) struct AgentPaneSyncPlugin;

impl Plugin for AgentPaneSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (sync_panes, ApplyDeferred, sync_activations)
                .chain()
                .in_set(AgentPaneSyncSet)
                .after(AgentRequestRouteSet)
                .before(crate::BrowserSystemSet::Navigate),
        )
        .add_systems(
            PostUpdate,
            (sync_panes, ApplyDeferred, sync_activations)
                .chain()
                .in_set(AgentPaneSyncSet)
                .before(crate::BrowserSystemSet::Scroll),
        );
    }
}

#[derive(Clone)]
pub(super) struct AgentBrowserPaneResolution {
    pub(super) pane: Option<String>,
    pub(super) activation: Option<ActivatePane>,
}

#[derive(Component, Clone, Default)]
pub(super) struct AgentBrowserTarget {
    pub(super) agent_pane: Option<Entity>,
    pub(super) agent_space: Option<Entity>,
    pub(super) claimed_pane: Option<Entity>,
    pub(super) activation: Option<ActivatePane>,
    pub(super) claimed_resolution: Option<AgentBrowserPaneResolution>,
}

#[derive(QueryData)]
struct AgentLayoutNode {
    entity: Entity,
    parent: Option<&'static ChildOf>,
    children: Option<&'static Children>,
    source: Option<&'static BrowserSource>,
    is_pane: Has<Pane>,
    is_stack: Has<Stack>,
    is_retiring: Has<Retiring>,
    is_browser: Has<Browser>,
}

fn sync_panes(
    mut agent_terms: Query<(Entity, &ChildOf, Option<&mut AgentBrowserTarget>), With<ProcessId>>,
    nodes: Query<AgentLayoutNode>,
    spaces: SpaceHierarchy,
    mut commands: Commands,
) {
    let browser_stacks: Vec<Entity> = nodes
        .iter()
        .filter_map(|node| {
            node.is_browser
                .then(|| node.parent.map(Relationship::get))
                .flatten()
        })
        .collect();
    for (term_entity, term_co, existing) in &mut agent_terms {
        let agent_pane = nodes
            .get(term_co.get())
            .ok()
            .and_then(|node| node.parent.map(Relationship::get));
        let agent_space = agent_pane.and_then(|pane| spaces.get(pane));
        let claimed_pane = agent_pane.and_then(|agent_pane| {
            let agent_parent = nodes
                .get(agent_pane)
                .ok()
                .and_then(|node| node.parent.map(Relationship::get))?;
            browser_stacks.iter().find_map(|&stack| {
                let pane = nodes.get(stack).ok()?.parent.map(Relationship::get)?;
                if pane == agent_pane {
                    return None;
                }
                let pane_node = nodes.get(pane).ok()?;
                if !pane_node.is_pane
                    || pane_node.parent.map(Relationship::get) != Some(agent_parent)
                {
                    return None;
                }
                let children = pane_node.children?;
                let mut found = false;
                for child in children.iter() {
                    if !nodes
                        .get(child)
                        .is_ok_and(|node| node.is_stack && !node.is_retiring)
                    {
                        continue;
                    }
                    found = true;
                    if !browser_stacks.contains(&child) {
                        return None;
                    }
                }
                found.then_some(pane)
            })
        });
        match existing {
            Some(mut current) => {
                current.agent_pane = agent_pane;
                current.agent_space = agent_space;
                current.claimed_pane = claimed_pane;
            }
            None => {
                commands.entity(term_entity).insert(AgentBrowserTarget {
                    agent_pane,
                    agent_space,
                    claimed_pane,
                    activation: None,
                    claimed_resolution: None,
                });
            }
        }
    }
}

fn sync_activations(
    mut agent_terms: Query<(&ProcessId, &ChildOf, &mut AgentBrowserTarget)>,
    session_anchors: Query<(&ProcessAnchor, &SessionId)>,
    nodes: Query<AgentLayoutNode>,
    active: FocusedStack,
) {
    for (pid, term_co, mut target) in &mut agent_terms {
        let Some(pane) = target.claimed_pane else {
            target.activation = None;
            target.claimed_resolution = None;
            continue;
        };
        let profile_key = session_anchors
            .iter()
            .find(|(anchor, _)| anchor.0 == *pid)
            .map(|(_, id)| id.0.clone())
            .or_else(|| {
                nodes
                    .get(term_co.parent())
                    .ok()
                    .and_then(|node| node.source.map(|source| source.id.clone()))
            })
            .unwrap_or_else(|| format!("{pid:?}"));
        let profile = ProfileId::from(profile_key);
        let stack = active
            .get(&profile)
            .filter(|active| active.pane == Some(pane))
            .and_then(|active| active.stack)
            .filter(|stack| {
                nodes.get(*stack).is_ok_and(|node| {
                    node.is_stack
                        && !node.is_retiring
                        && node.parent.map(Relationship::get) == Some(pane)
                })
            });
        let activation = ActivatePane {
            profile,
            active: ActiveStack {
                tab: None,
                pane: Some(pane),
                stack,
            },
        };
        let pane_id = match stack {
            Some(stack) => NodeId(NodeKind::Stack, stack.to_bits()).to_string(),
            None => NodeId(NodeKind::Pane, pane.to_bits()).to_string(),
        };
        target.activation = Some(activation.clone());
        target.claimed_resolution = Some(AgentBrowserPaneResolution {
            pane: Some(pane_id),
            activation: Some(activation),
        });
    }
}
