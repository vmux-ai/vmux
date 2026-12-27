use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_api::protocol::NodeKind;
use vmux_contract::agent::CommandOrigin;
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::space::SpaceHierarchy;
use vmux_contract::layout::stack::{ActivatePane, ActiveStack, FocusedStack, ProfileId, Stack};
use vmux_contract::layout::surface::Browser;
use vmux_contract::layout::tab::{Retiring, TabHierarchy};

#[derive(bevy_ecs::system::SystemParam)]
pub struct AgentBrowserResolve<'w, 's> {
    agent_terms: Query<'w, 's, (Entity, &'static vmux_ecs::ProcessId, &'static ChildOf)>,
    browser_sources: Query<'w, 's, &'static vmux_contract::browser::BrowserSource>,
    session_anchors: Query<
        'w,
        's,
        (
            &'static vmux_ecs::ProcessAnchor,
            &'static vmux_api::session::SessionId,
        ),
    >,
    child_of: Query<'w, 's, &'static ChildOf>,
    panes: Query<'w, 's, (), With<Pane>>,
    pane_children: Query<'w, 's, &'static Children, With<Pane>>,
    stack_q: Query<'w, 's, Entity, (With<Stack>, Without<Retiring>)>,
    browser_stacks: Query<'w, 's, &'static ChildOf, With<Browser>>,
    active: FocusedStack<'w, 's>,
    spaces: SpaceHierarchy<'w, 's>,
    tabs: TabHierarchy<'w, 's>,
}

pub struct AgentBrowserPaneResolution {
    pub pane: Option<String>,
    pub activation: Option<ActivatePane>,
}

impl AgentBrowserResolve<'_, '_> {
    fn browser_pane_for(&self, agent_pane: Entity) -> Option<Entity> {
        BrowserPaneLookup(self).find_for(agent_pane)
    }

    pub fn agent_pane(&self, anchor: vmux_ecs::ProcessId) -> Option<Entity> {
        let (_, _, term_co) = self
            .agent_terms
            .iter()
            .find(|(_, pid, _)| **pid == anchor)?;
        self.child_of.get(term_co.get()).ok().map(|co| co.get())
    }

    pub fn working_directory(&self, anchor: vmux_ecs::ProcessId) -> Option<std::path::PathBuf> {
        self.working_directory_for_pane(self.agent_pane(anchor)?)
    }

    pub fn working_directory_for_pane(&self, pane: Entity) -> Option<std::path::PathBuf> {
        BrowserPaneLookup(self).working_directory_for_pane(pane)
    }

    pub(super) fn claim_browser_pane(
        &self,
        anchor: vmux_ecs::ProcessId,
    ) -> Option<(Entity, Option<Entity>, ActivatePane)> {
        let pane = self.browser_pane_for(self.agent_pane(anchor)?)?;
        let profile = ProfileId::from(BrowserPaneLookup(self).profile_key(anchor));
        let stack = self
            .active
            .get(&profile)
            .filter(|active| active.pane == Some(pane))
            .and_then(|active| active.stack)
            .filter(|stack| {
                self.stack_q.contains(*stack)
                    && self.child_of.get(*stack).is_ok_and(|co| co.get() == pane)
            });
        Some((
            pane,
            stack,
            ActivatePane {
                profile,
                active: ActiveStack {
                    tab: None,
                    pane: Some(pane),
                    stack,
                },
            },
        ))
    }

    pub fn resolve_pane(
        &self,
        pane: &Option<String>,
        anchor: &Option<vmux_ecs::ProcessId>,
    ) -> Option<AgentBrowserPaneResolution> {
        if let Some(pane) = pane {
            if let Some(anchor) = anchor {
                let agent_pane = self.agent_pane(*anchor)?;
                let (kind, bits) = NodeKind::parse_id(pane)
                    .ok()
                    .or_else(|| pane.parse::<u64>().ok().map(|b| (NodeKind::Pane, b)))?;
                let target = Entity::try_from_bits(bits)?;
                let valid = (kind == NodeKind::Pane && self.panes.contains(target))
                    || (kind == NodeKind::Stack && self.stack_q.contains(target));
                if !valid || self.spaces.get(agent_pane) != self.spaces.get(target) {
                    return None;
                }
            }
            return Some(AgentBrowserPaneResolution {
                pane: Some(pane.clone()),
                activation: None,
            });
        }
        let Some(anchor) = *anchor else {
            return Some(AgentBrowserPaneResolution {
                pane: None,
                activation: None,
            });
        };
        let (claimed_pane, stack, activation) = self.claim_browser_pane(anchor)?;
        let pane = if let Some(stack) = stack {
            NodeKind::Stack.id(stack.to_bits())
        } else {
            NodeKind::Pane.id(claimed_pane.to_bits())
        };
        Some(AgentBrowserPaneResolution {
            pane: Some(pane),
            activation: Some(activation),
        })
    }

    pub(crate) fn command_pane(
        &self,
        pane: &Option<String>,
        origin: &CommandOrigin,
    ) -> Option<AgentBrowserPaneResolution> {
        let anchor = match origin {
            CommandOrigin::Agent { anchor, .. } => *anchor,
            _ => None,
        };
        self.resolve_pane(pane, &anchor)
    }
}

struct BrowserPaneLookup<'a, 'w, 's>(&'a AgentBrowserResolve<'w, 's>);

impl BrowserPaneLookup<'_, '_, '_> {
    fn working_directory_for_pane(&self, pane: Entity) -> Option<std::path::PathBuf> {
        let path = std::path::PathBuf::from(self.0.tabs.startup_dir(pane)?.trim());
        if !path.is_absolute() {
            return None;
        }
        let canonical = path.canonicalize().ok()?;
        canonical.is_dir().then_some(canonical)
    }

    fn profile_key(&self, anchor: vmux_ecs::ProcessId) -> String {
        if let Some((_, id)) = self
            .0
            .session_anchors
            .iter()
            .find(|(process_anchor, _)| process_anchor.0 == anchor)
        {
            return id.0.clone();
        }
        if let Some((_, _, term_co)) = self
            .0
            .agent_terms
            .iter()
            .find(|(_, pid, _)| **pid == anchor)
            && let Ok(source) = self.0.browser_sources.get(term_co.parent())
        {
            return source.id.clone();
        }
        format!("{anchor:?}")
    }

    fn find_for(&self, agent_pane: Entity) -> Option<Entity> {
        let agent_parent = self.0.child_of.get(agent_pane).ok()?.get();
        for browser_co in self.0.browser_stacks.iter() {
            let stack = browser_co.get();
            let Ok(pane_co) = self.0.child_of.get(stack) else {
                continue;
            };
            let pane = pane_co.get();
            if pane == agent_pane || !self.0.panes.contains(pane) {
                continue;
            }
            if let Ok(parent_co) = self.0.child_of.get(pane)
                && parent_co.get() == agent_parent
                && self.pane_has_only_browser_stacks(pane)
            {
                return Some(pane);
            }
        }
        None
    }

    fn pane_has_only_browser_stacks(&self, pane: Entity) -> bool {
        let Ok(children) = self.0.pane_children.get(pane) else {
            return false;
        };
        let mut found = false;
        for child in children.iter() {
            if !self.0.stack_q.contains(child) {
                continue;
            }
            found = true;
            let has_browser = self
                .0
                .browser_stacks
                .iter()
                .any(|browser_co| browser_co.get() == child);
            if !has_browser {
                return false;
            }
        }
        found
    }
}
