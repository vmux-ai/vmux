#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;

use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_api::protocol::ProcessId;
use vmux_contract::layout::pane::{Pane, PaneSplit, SpawnCounter, SpawnSeq};
use vmux_contract::layout::stack::Stack;
use vmux_contract::layout::tab::Tab;
use vmux_contract::space::WorkspaceCwd;
use vmux_ecs::page::{PageManifest, PagePlacement};
use vmux_ecs::{LastActivatedAt, PageMetadata};

use crate::launch::TerminalLaunch;
use crate::{AgentRunTerminal, LiveTerminal};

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

    #[cfg(test)]
    pub(super) fn launch_matches_cwd(launch_cwd: &str, desired_cwd: &Path) -> bool {
        let desired_cwd = desired_cwd
            .canonicalize()
            .unwrap_or_else(|_| desired_cwd.to_path_buf());
        let Some(launch_cwd) = WorkspaceCwd::try_from(launch_cwd)
            .ok()
            .and_then(Option::<PathBuf>::from)
        else {
            return false;
        };
        let launch_cwd = launch_cwd.canonicalize().unwrap_or(launch_cwd);
        launch_cwd == desired_cwd
    }
}

#[derive(Component)]
pub(super) struct RunCandidates(pub(super) Vec<RunTerminalCandidate>);

pub(super) struct CollectRunCandidates {
    pub(super) operation: Entity,
    pub(super) agent_pane: Entity,
    pub(super) desired_cwd: PathBuf,
}

impl Command for CollectRunCandidates {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut current = self.agent_pane;
        let mut agent_tab = None;
        for _ in 0..128 {
            if world.get::<Tab>(current).is_some() {
                agent_tab = Some(current);
                break;
            }
            let Some(parent) = world.get::<ChildOf>(current) else {
                break;
            };
            current = parent.parent();
        }
        let Some(agent_tab) = agent_tab else {
            if let Ok(mut entity) = world.get_entity_mut(self.operation) {
                entity.insert(RunCandidates(Vec::new()));
            }
            return;
        };
        let desired_cwd = self
            .desired_cwd
            .canonicalize()
            .unwrap_or_else(|_| self.desired_cwd.clone());
        let rows: Vec<(Entity, ProcessId, String)> = world
            .query_filtered::<(Entity, &ProcessId, &TerminalLaunch), (LiveTerminal, With<AgentRunTerminal>)>()
            .iter(world)
            .map(|(terminal, pid, launch)| (terminal, *pid, launch.cwd.clone()))
            .collect();
        let mut found = Vec::new();
        for (terminal, pid, launch_cwd) in rows {
            let Some(stack) = world.get::<ChildOf>(terminal).map(Relationship::get) else {
                continue;
            };
            let Some(pane) = world.get::<ChildOf>(stack).map(Relationship::get) else {
                continue;
            };
            if pane == self.agent_pane {
                continue;
            }
            let mut pane_cursor = pane;
            let mut pane_tab = None;
            for _ in 0..128 {
                if world.get::<Tab>(pane_cursor).is_some() {
                    pane_tab = Some(pane_cursor);
                    break;
                }
                let Some(parent) = world.get::<ChildOf>(pane_cursor) else {
                    break;
                };
                pane_cursor = parent.parent();
            }
            if pane_tab != Some(agent_tab) {
                continue;
            }
            let matches_cwd = WorkspaceCwd::try_from(launch_cwd.as_str())
                .ok()
                .and_then(Option::<PathBuf>::from)
                .is_some_and(|cwd| cwd.canonicalize().unwrap_or(cwd) == desired_cwd);
            if !matches_cwd {
                continue;
            }
            let pane_spawn_seq = world.get::<SpawnSeq>(pane).map_or(0, |s| s.0);
            found.push(RunTerminalCandidate {
                terminal,
                pid,
                stack,
                pane,
                pane_spawn_seq,
            });
        }
        if let Ok(mut entity) = world.get_entity_mut(self.operation) {
            entity.insert(RunCandidates(found));
        }
    }
}

#[derive(Component)]
pub(super) struct RunBucketPanes {
    pub(super) panes: Vec<Entity>,
    pub(super) newest: Option<Entity>,
}

pub(super) struct CollectBucketPanes {
    pub(super) operation: Entity,
    pub(super) agent_pane: Entity,
}

impl Command for CollectBucketPanes {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut current = self.agent_pane;
        let mut agent_tab = None;
        for _ in 0..128 {
            if world.get::<Tab>(current).is_some() {
                agent_tab = Some(current);
                break;
            }
            let Some(parent) = world.get::<ChildOf>(current) else {
                break;
            };
            current = parent.parent();
        }
        let Some(agent_tab) = agent_tab else {
            if let Ok(mut entity) = world.get_entity_mut(self.operation) {
                entity.insert(RunBucketPanes {
                    panes: Vec::new(),
                    newest: None,
                });
            }
            return;
        };
        let manifests: Vec<PageManifest> = world
            .query::<&PageManifest>()
            .iter(world)
            .cloned()
            .collect();
        let leaves: Vec<(Entity, u64)> = world
            .query_filtered::<(Entity, Option<&SpawnSeq>), (With<Pane>, Without<PaneSplit>)>()
            .iter(world)
            .map(|(pane, seq)| (pane, seq.map_or(0, |s| s.0)))
            .collect();
        let mut panes = Vec::new();
        let mut newest: Option<(Entity, u64)> = None;
        for (pane, sequence) in leaves {
            if pane == self.agent_pane {
                continue;
            }
            let mut pane_cursor = pane;
            let mut pane_tab = None;
            for _ in 0..128 {
                if world.get::<Tab>(pane_cursor).is_some() {
                    pane_tab = Some(pane_cursor);
                    break;
                }
                let Some(parent) = world.get::<ChildOf>(pane_cursor) else {
                    break;
                };
                pane_cursor = parent.parent();
            }
            if pane_tab != Some(agent_tab) {
                continue;
            }
            let Some(children) = world.get::<Children>(pane) else {
                continue;
            };
            let mut has_stack = false;
            let mut all_terminal = true;
            for stack in children.iter() {
                if world.get::<Stack>(stack).is_none() {
                    continue;
                }
                has_stack = true;
                let Some(page) = world.get::<PageMetadata>(stack) else {
                    all_terminal = false;
                    break;
                };
                if !PagePlacement::same_group(
                    manifests.iter(),
                    &page.url,
                    crate::TerminalPlugin::url(),
                ) {
                    all_terminal = false;
                    break;
                }
            }
            if has_stack && all_terminal {
                panes.push(pane);
                if newest.is_none_or(|(_, old)| sequence > old) {
                    newest = Some((pane, sequence));
                }
            }
        }
        if let Ok(mut entity) = world.get_entity_mut(self.operation) {
            entity.insert(RunBucketPanes {
                panes,
                newest: newest.map(|(pane, _)| pane),
            });
        }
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

pub(super) struct ActivateRunCandidate(pub(super) RunTerminalCandidate);

impl Command for ActivateRunCandidate {
    type Out = ();

    fn apply(self, world: &mut World) {
        let now = LastActivatedAt::now();
        let mut current = self.0.pane;
        let mut tab = None;
        for _ in 0..128 {
            if world.get::<Tab>(current).is_some() {
                tab = Some(current);
                break;
            }
            let Some(parent) = world.get::<ChildOf>(current) else {
                break;
            };
            current = parent.parent();
        }
        for entity in [Some(self.0.stack), Some(self.0.pane), tab]
            .into_iter()
            .flatten()
        {
            if let Ok(mut target) = world.get_entity_mut(entity) {
                target.insert(now);
            }
        }
    }
}
