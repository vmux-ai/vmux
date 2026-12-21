use bevy::ecs::relationship::Relationship;
use bevy::prelude::*;
use vmux_api::protocol::NodeKind;
use vmux_ecs::agent::CommandOrigin;
use vmux_layout::pane::Pane;

#[derive(bevy::ecs::system::SystemParam)]
pub struct AgentBrowserResolve<'w, 's> {
    agent_terms: Query<'w, 's, (Entity, &'static vmux_ecs::ProcessId, &'static ChildOf)>,
    session_targets: Query<'w, 's, &'static vmux_ecs::EntityTarget<vmux_session::Session>>,
    session_anchors: Query<
        'w,
        's,
        (
            &'static vmux_ecs::ProcessAnchor,
            &'static vmux_session::SessionId,
        ),
        With<vmux_session::Session>,
    >,
    session_ids: Query<'w, 's, &'static vmux_session::SessionId>,
    child_of: Query<'w, 's, &'static ChildOf>,
    panes: Query<'w, 's, (), With<Pane>>,
    pane_children: Query<'w, 's, &'static Children, With<Pane>>,
    stack_q: Query<
        'w,
        's,
        Entity,
        (
            With<vmux_layout::stack::Stack>,
            Without<vmux_layout::presentation::Retiring>,
        ),
    >,
    browser_stacks: Query<'w, 's, &'static ChildOf, With<vmux_layout::Browser>>,
    active: vmux_layout::active_pane::ActivePaneQuery<'w, 's>,
    spaces: vmux_layout::space::SpaceHierarchy<'w, 's>,
    tabs: vmux_layout::tab::TabHierarchy<'w, 's>,
}

#[allow(unknown_lints, vmux_ecs_ownership)]
pub(super) struct AgentBrowserPaneClaim {
    pub(super) pane: Entity,
    pub(super) stack: Option<Entity>,
    pub(super) activation: vmux_layout::active_pane::ActivatePane,
}

pub struct AgentBrowserPaneResolution {
    pub pane: Option<String>,
    pub activation: Option<vmux_layout::active_pane::ActivatePane>,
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
    ) -> Option<AgentBrowserPaneClaim> {
        let pane = self.browser_pane_for(self.agent_pane(anchor)?)?;
        let profile =
            vmux_layout::active_pane::ProfileId::agent(BrowserPaneLookup(self).profile_key(anchor));
        let stack = self
            .active
            .get(&profile)
            .filter(|active| active.pane == Some(pane))
            .and_then(|active| active.stack)
            .filter(|stack| {
                self.stack_q.contains(*stack)
                    && self.child_of.get(*stack).is_ok_and(|co| co.get() == pane)
            });
        Some(AgentBrowserPaneClaim {
            pane,
            stack,
            activation: vmux_layout::active_pane::ActivatePane {
                profile,
                active: vmux_layout::active_pane::ActiveStack {
                    tab: None,
                    pane: Some(pane),
                    stack,
                },
            },
        })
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
        let claim = self.claim_browser_pane(anchor)?;
        let pane = if let Some(stack) = claim.stack {
            NodeKind::Stack.id(stack.to_bits())
        } else {
            NodeKind::Pane.id(claim.pane.to_bits())
        };
        Some(AgentBrowserPaneResolution {
            pane: Some(pane),
            activation: Some(claim.activation),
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
            && let Ok(target) = self.0.session_targets.get(term_co.parent())
            && let Ok(id) = self
                .0
                .session_ids
                .get(vmux_ecs::EntityTargetOps(*target).entity())
        {
            return id.0.clone();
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
