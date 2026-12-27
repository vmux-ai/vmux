use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_api::protocol::ProcessId;
use vmux_contract::layout::pane::{Pane, PaneSplit, SpawnCounter, SpawnSeq};
use vmux_contract::layout::stack::Stack;
use vmux_contract::layout::tab::Tab;
use vmux_contract::space::WorkspaceCwd;
use vmux_ecs::PageMetadata;

use crate::launch::TerminalLaunch;
use crate::{AgentRunTerminal, LiveTerminal, Terminal};

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct AgentTerminalRegion {
    pub(super) run_terminal: Option<ProcessId>,
    pub(super) run_pane: Option<Entity>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RunTerminalCandidate {
    pub(super) terminal: Entity,
    pub(super) pid: ProcessId,
    pub(super) stack: Entity,
    pub(super) pane: Entity,
    pub(super) pane_spawn_seq: u64,
}

impl RunTerminalCandidate {
    pub(super) fn choose_reusable_terminal(
        region: &AgentTerminalRegion,
        agent_pane: Entity,
        candidates: &[Self],
    ) -> Option<Self> {
        if let Some(pid) = region.run_terminal
            && let Some(candidate) = candidates.iter().find(|candidate| candidate.pid == pid)
        {
            return Some(*candidate);
        }
        if let Some(pane) = region.run_pane
            && let Some(candidate) = candidates
                .iter()
                .filter(|candidate| candidate.pane == pane)
                .max_by_key(|candidate| candidate.pane_spawn_seq)
        {
            return Some(*candidate);
        }
        candidates
            .iter()
            .filter(|c| c.pane != agent_pane)
            .max_by_key(|c| c.pane_spawn_seq)
            .copied()
    }

    pub(super) fn choose_bucket_pane(
        region: &AgentTerminalRegion,
        agent_pane: Entity,
        candidates: &[Self],
    ) -> Option<Entity> {
        Self::choose_reusable_terminal(region, agent_pane, candidates)
            .map(|c| c.pane)
            .or_else(|| region.run_pane.filter(|pane| *pane != agent_pane))
    }

    fn launch_matches_canonical_cwd(launch_cwd: &str, desired_cwd: &Path) -> bool {
        let Some(launch_cwd) = WorkspaceCwd::try_from(launch_cwd)
            .ok()
            .and_then(Option::<PathBuf>::from)
        else {
            return false;
        };
        let launch_cwd = launch_cwd.canonicalize().unwrap_or(launch_cwd);
        launch_cwd == desired_cwd
    }

    #[cfg(test)]
    pub(super) fn launch_matches_cwd(launch_cwd: &str, desired_cwd: &Path) -> bool {
        let desired_cwd = desired_cwd
            .canonicalize()
            .unwrap_or_else(|_| desired_cwd.to_path_buf());
        Self::launch_matches_canonical_cwd(launch_cwd, &desired_cwd)
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct RunTerminals<'w, 's> {
    candidates: Query<
        'w,
        's,
        (
            Entity,
            &'static ProcessId,
            &'static TerminalLaunch,
            Has<AgentRunTerminal>,
        ),
        LiveTerminal,
    >,
    terminals: Query<'w, 's, (Entity, &'static ProcessId), With<Terminal>>,
    launches: Query<'w, 's, &'static TerminalLaunch>,
}

impl RunTerminals<'_, '_> {
    pub(super) fn candidates(
        &self,
        agent_pane: Entity,
        panes: &AgentPanes,
        desired_cwd: &Path,
    ) -> Vec<RunTerminalCandidate> {
        let Some(agent_tab) = panes.tab(agent_pane) else {
            return Vec::new();
        };
        let desired_cwd = desired_cwd
            .canonicalize()
            .unwrap_or_else(|_| desired_cwd.to_path_buf());
        self.candidates
            .iter()
            .filter_map(|(terminal, pid, launch, agent_run)| {
                if !agent_run {
                    return None;
                }
                let stack = panes.parents.get(terminal).ok()?.get();
                let pane = panes.parents.get(stack).ok()?.get();
                if pane == agent_pane {
                    return None;
                }
                if panes.tab(pane) != Some(agent_tab) {
                    return None;
                }
                if !RunTerminalCandidate::launch_matches_canonical_cwd(&launch.cwd, &desired_cwd) {
                    return None;
                }
                Some(RunTerminalCandidate {
                    terminal,
                    pid: *pid,
                    stack,
                    pane,
                    pane_spawn_seq: panes.sequences.get(pane).map(|s| s.0).unwrap_or(0),
                })
            })
            .collect()
    }

    pub(super) fn pane(&self, process_id: ProcessId, panes: &AgentPanes) -> Option<Entity> {
        let (terminal, _) = self
            .terminals
            .iter()
            .find(|(_, candidate)| **candidate == process_id)?;
        let stack = panes.parents.get(terminal).ok()?.get();
        panes.parents.get(stack).ok().map(Relationship::get)
    }

    pub(super) fn same_tab_pane(
        &self,
        process_id: ProcessId,
        anchor_pane: Entity,
        panes: &AgentPanes,
    ) -> Option<Entity> {
        self.pane(process_id, panes)
            .filter(|target_pane| panes.tab(*target_pane) == panes.tab(anchor_pane))
    }

    pub(super) fn scoped_launch(
        &self,
        process_id: ProcessId,
        anchor_pane: Option<Entity>,
        panes: &AgentPanes,
    ) -> Result<TerminalLaunch, String> {
        if let Some(anchor_pane) = anchor_pane
            && self.same_tab_pane(process_id, anchor_pane, panes).is_none()
        {
            return Err(format!("run.terminal page not found: {process_id}"));
        }
        self.launch(process_id)
    }

    pub(super) fn launch(&self, process_id: ProcessId) -> Result<TerminalLaunch, String> {
        let Some(entity) = self
            .terminals
            .iter()
            .find_map(|(entity, candidate)| (*candidate == process_id).then_some(entity))
        else {
            return Err(format!("run.terminal page not found: {process_id}"));
        };
        self.launches
            .get(entity)
            .cloned()
            .map_err(|_| format!("run terminal launch not found: {process_id}"))
    }

    pub(super) fn cwd(&self, entity: Entity) -> Option<String> {
        self.launches
            .get(entity)
            .ok()
            .map(|launch| launch.cwd.clone())
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct AgentPanes<'w, 's> {
    pub(super) parents: Query<'w, 's, &'static ChildOf>,
    tabs: Query<'w, 's, (), With<Tab>>,
    children: Query<'w, 's, &'static Children>,
    pub(super) leaves: Query<'w, 's, Entity, (With<Pane>, Without<PaneSplit>)>,
    stacks: Query<'w, 's, (), With<Stack>>,
    metadata: Query<'w, 's, &'static PageMetadata, With<Stack>>,
    sequences: Query<'w, 's, &'static SpawnSeq>,
    manifests: Query<'w, 's, &'static vmux_ecs::page::PageManifest>,
}

impl AgentPanes<'_, '_> {
    pub(super) fn tab(&self, pane: Entity) -> Option<Entity> {
        let mut current = pane;
        for _ in 0..128 {
            if self.tabs.contains(current) {
                return Some(current);
            }
            current = self.parents.get(current).ok()?.parent();
        }
        None
    }

    pub(super) fn activation_entities(&self, candidate: RunTerminalCandidate) -> Vec<Entity> {
        let mut entities = vec![candidate.stack, candidate.pane];
        if let Some(tab) = self.tab(candidate.pane) {
            entities.push(tab);
        }
        entities
    }

    pub(super) fn bucket(&self, agent_pane: Entity, pane: Entity) -> bool {
        if agent_pane == pane
            || !self.leaves.contains(pane)
            || self.tab(pane) != self.tab(agent_pane)
        {
            return false;
        }
        let Ok(children) = self.children.get(pane) else {
            return false;
        };
        let mut found = false;
        for stack in children {
            if !self.stacks.contains(*stack) {
                continue;
            }
            found = true;
            let Ok(page) = self.metadata.get(*stack) else {
                return false;
            };
            if !vmux_ecs::page::PagePlacement::same_group(
                self.manifests.iter(),
                &page.url,
                crate::TerminalPlugin::url(),
            ) {
                return false;
            }
        }
        found
    }

    pub(super) fn newest_bucket(&self, agent_pane: Entity) -> Option<Entity> {
        let mut newest = None;
        for pane in &self.leaves {
            if !self.bucket(agent_pane, pane) {
                continue;
            }
            let sequence = self.sequences.get(pane).map_or(0, |sequence| sequence.0);
            if newest.is_none_or(|(_, old)| sequence > old) {
                newest = Some((pane, sequence));
            }
        }
        newest.map(|(pane, _)| pane)
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(in crate::host) struct AgentRunContext<'w, 's> {
    agent_terminals: Query<'w, 's, (Entity, &'static ProcessId, &'static ChildOf)>,
    pub(super) terminals: RunTerminals<'w, 's>,
    session_targets:
        Query<'w, 's, &'static vmux_ecs::EntityTarget<vmux_contract::session::Session>>,
    sessions: Query<'w, 's, &'static vmux_ecs::Cwd, With<vmux_contract::session::Session>>,
    pub(super) panes: AgentPanes<'w, 's>,
    tabs: Query<'w, 's, &'static Tab>,
    settings: Query<'w, 's, &'static vmux_feature::settings::SettingsDocument>,
}

impl AgentRunContext<'_, '_> {
    pub(super) fn allow_placement_override(&self) -> bool {
        self.settings
            .iter()
            .next()
            .and_then(|doc| doc.values.get("agent"))
            .and_then(|agent| agent.get("allow_run_placement_override"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    }

    pub(super) fn resolve_pane(&self, anchor: ProcessId) -> Option<(Entity, Entity)> {
        let (terminal, _, terminal_parent) = self
            .agent_terminals
            .iter()
            .find(|(_, process_id, _)| **process_id == anchor)?;
        let stack = terminal_parent.get();
        let pane = self.panes.parents.get(stack).ok()?.get();
        Some((terminal, pane))
    }

    pub(super) fn tab_cwd(&self, pane: Entity) -> Option<String> {
        let mut current = pane;
        loop {
            if let Ok(tab) = self.tabs.get(current) {
                return tab.startup_dir.clone();
            }
            current = self.panes.parents.get(current).ok()?.parent();
        }
    }

    pub(super) fn agent_cwd(&self, terminal: Entity) -> Option<String> {
        self.terminals.cwd(terminal).or_else(|| {
            let mut current = terminal;
            loop {
                if let Ok(target) = self.session_targets.get(current)
                    && let Ok(cwd) = self
                        .sessions
                        .get(vmux_ecs::EntityTargetOps(*target).entity())
                {
                    return Some(cwd.0.to_string_lossy().into_owned());
                }
                current = self.panes.parents.get(current).ok()?.parent();
            }
        })
    }

    pub(super) fn resolve_explicit_terminal(
        &self,
        origin: &vmux_contract::agent::CommandOrigin,
        anchor: Option<ProcessId>,
        process_id: ProcessId,
    ) -> Result<TerminalLaunch, String> {
        let anchor_pane = if matches!(origin, vmux_contract::agent::CommandOrigin::Agent { .. }) {
            let Some(anchor) = anchor else {
                return Err("self process not found".to_string());
            };
            let Some((_, pane)) = self.resolve_pane(anchor) else {
                return Err("self process not found".to_string());
            };
            Some(pane)
        } else {
            None
        };
        self.terminals
            .scoped_launch(process_id, anchor_pane, &self.panes)
    }

    pub(super) fn resolve_run_cwd(&self, owner: Entity, pane: Entity) -> Result<PathBuf, String> {
        WorkspaceCwd::resolve(
            self.tab_cwd(pane).as_deref(),
            self.agent_cwd(owner).as_deref(),
        )
        .map_err(|e| e.to_string())
    }
}

pub(super) struct TouchPaneSpawnSeq(pub(super) Entity);

impl Command for TouchPaneSpawnSeq {
    type Out = ();

    fn apply(self, world: &mut World) {
        let max_seq = world
            .query::<&SpawnSeq>()
            .iter(world)
            .map(|sequence| sequence.0)
            .max()
            .unwrap_or(0);
        let next = {
            let mut counters = world.query::<&mut SpawnCounter>();
            let Ok(mut counter) = counters.single_mut(world) else {
                return;
            };
            counter.0 = counter.0.max(max_seq) + 1;
            SpawnSeq(counter.0)
        };
        if let Ok(mut pane) = world.get_entity_mut(self.0) {
            pane.insert(next);
        }
    }
}
