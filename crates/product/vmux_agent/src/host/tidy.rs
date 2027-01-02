use std::collections::HashSet;
#[cfg(test)]
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_contract::ComputeFocusSet;
use vmux_contract::FileUiStateWrite;
use vmux_contract::event::{FILE_PAGE_URL, FileTidyRequest, FileTidyState, TidyChoice};
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::stack::{CloseStackReason, CloseStackRequest, Stack};
use vmux_contract::layout::tab::Tab;
use vmux_contract::notify::AgentAttention;
use vmux_contract::session::RunState;
use vmux_contract::team::Agent;
use vmux_ecs::page::{PageManifest, PagePlacement};
use vmux_ecs::{
    LastActivatedAt, PageMetadata, ProcessAnchor, ProcessId, UiEvent, UiIpcEventPlugin,
};
use vmux_manifest::settings::SettingsSaveRequest;
#[cfg(test)]
use vmux_path::FileUrl;

use super::attention::TurnEndedSet;
use crate::AgentSettings;

pub(super) struct TidyPlugin;

impl Plugin for TidyPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AgentAttention>()
            .add_message::<CloseStackRequest>()
            .add_message::<SettingsSaveRequest>()
            .add_message::<TidyAnchor>()
            .add_message::<TidyPaneCandidate>()
            .add_plugins(UiIpcEventPlugin::<(FileTidyRequest,)>::default())
            .add_observer(request)
            .add_systems(
                Update,
                attention
                    .in_set(TidySet)
                    .after(ComputeFocusSet)
                    .after(TurnEndedSet),
            )
            .add_systems(Update, idle.after(ComputeFocusSet))
            .add_systems(
                Update,
                (find_pane, close_unused)
                    .chain()
                    .in_set(TidySet)
                    .after(attention)
                    .after(idle),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TidySet;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct PendingTidy {
    closable: Vec<Entity>,
}

#[derive(Message, Clone, Copy)]
struct TidyAnchor(ProcessId);

#[derive(Message, Clone)]
struct TidyPaneCandidate {
    follow_pane: Entity,
    stacks: Vec<(Entity, Entity)>,
}

fn request(
    trigger: On<UiEvent<FileTidyRequest>>,
    child_of: Query<&ChildOf>,
    pending: Query<&PendingTidy>,
    mut settings: Query<&mut AgentSettings>,
    mut save: MessageWriter<SettingsSaveRequest>,
    mut close: MessageWriter<CloseStackRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    commands.trigger(FileUiStateWrite::from_event(
        webview,
        &FileTidyState::default(),
    ));
    let Some(mut settings) = settings.iter_mut().next() else {
        return;
    };
    let Ok(stack) = child_of.get(webview).map(Relationship::get) else {
        return;
    };
    let Ok(pane) = child_of.get(stack).map(Relationship::get) else {
        return;
    };
    let Ok(pending_tidy) = pending.get(pane) else {
        return;
    };
    let closable = pending_tidy.closable.clone();
    commands.entity(pane).remove::<PendingTidy>();
    match trigger.event().payload.choice {
        TidyChoice::Dismiss => {}
        TidyChoice::Always => {
            settings.tidy_files_auto = true;
            save.write(SettingsSaveRequest);
            for stack in closable {
                close.write(CloseStackRequest {
                    stack,
                    reason: CloseStackReason::Tidying,
                });
            }
        }
        TidyChoice::Tidy => {
            for stack in closable {
                close.write(CloseStackRequest {
                    stack,
                    reason: CloseStackReason::Tidying,
                });
            }
        }
    }
}

fn attention(
    mut reader: PopulatedMessageReader<AgentAttention>,
    settings: Query<&AgentSettings>,
    agents: Query<&ProcessId, With<Agent>>,
    mut anchors: MessageWriter<TidyAnchor>,
) {
    let Some(settings) = settings.iter().next() else {
        for _ in reader.read() {}
        return;
    };
    if !settings.tidy_files {
        for _ in reader.read() {}
        return;
    }
    for attention in reader.read() {
        if let Ok(process) = agents.get(attention.entity) {
            anchors.write(TidyAnchor(*process));
        }
    }
}

fn idle(
    settings: Query<&AgentSettings>,
    sessions: Populated<(&ProcessAnchor, &RunState), Changed<RunState>>,
    mut anchors: MessageWriter<TidyAnchor>,
) {
    let Some(settings) = settings.iter().next() else {
        return;
    };
    if !settings.tidy_files {
        return;
    }
    for (anchor, state) in &sessions {
        if matches!(state, RunState::Idle) {
            anchors.write(TidyAnchor(anchor.0));
        }
    }
}

fn find_pane(
    mut anchors: PopulatedMessageReader<TidyAnchor>,
    agent_terms: Query<(&ProcessId, &ChildOf)>,
    nodes: Query<(
        Option<&ChildOf>,
        Option<&Children>,
        Has<Pane>,
        Has<Stack>,
        Has<Tab>,
    )>,
    file_pages: Query<(Entity, &ChildOf, &PageMetadata)>,
    manifests: Query<&PageManifest>,
    mut candidates: MessageWriter<TidyPaneCandidate>,
) {
    let ancestor_tab = |mut current: Entity| {
        while let Ok((parent, _, _, _, is_tab)) = nodes.get(current) {
            if is_tab {
                return Some(current);
            }
            current = parent?.get();
        }
        None
    };
    let is_file = |url: &str| PagePlacement::same_group(manifests.iter(), url, FILE_PAGE_URL);
    for anchor in anchors.read() {
        let Some(agent_pane) = agent_terms
            .iter()
            .find(|(pid, _)| **pid == anchor.0)
            .and_then(|(_, term_co)| nodes.get(term_co.get()).ok())
            .and_then(|(parent, ..)| parent.map(Relationship::get))
        else {
            continue;
        };
        let Some(agent_tab) = ancestor_tab(agent_pane) else {
            continue;
        };
        let agent_parent = nodes
            .get(agent_pane)
            .ok()
            .and_then(|(parent, ..)| parent.map(Relationship::get));
        let mut panes = Vec::new();
        for (_, page_child, metadata) in &file_pages {
            if !is_file(&metadata.url) {
                continue;
            }
            let Ok((Some(pane_child), ..)) = nodes.get(page_child.get()) else {
                continue;
            };
            let pane = pane_child.get();
            if pane == agent_pane || ancestor_tab(pane) != Some(agent_tab) || panes.contains(&pane)
            {
                continue;
            }
            let Ok((_, Some(children), true, _, _)) = nodes.get(pane) else {
                continue;
            };
            let mut found = false;
            let mut only_files = true;
            for stack in children
                .iter()
                .filter(|s| nodes.get(*s).is_ok_and(|(_, _, _, is_stack, _)| is_stack))
            {
                found = true;
                if !file_pages
                    .iter()
                    .any(|(_, co, meta)| co.get() == stack && is_file(&meta.url))
                {
                    only_files = false;
                    break;
                }
            }
            if found && only_files {
                panes.push(pane);
            }
        }
        panes.sort_by_key(|pane| {
            nodes
                .get(*pane)
                .ok()
                .and_then(|(parent, ..)| parent.map(Relationship::get))
                != agent_parent
        });
        let Some(follow_pane) = panes.into_iter().next() else {
            continue;
        };
        let mut stacks = Vec::new();
        for (page, page_co, meta) in &file_pages {
            if !is_file(&meta.url) {
                continue;
            }
            let stack = page_co.get();
            if nodes
                .get(stack)
                .ok()
                .and_then(|(parent, ..)| parent.map(Relationship::get))
                == Some(follow_pane)
            {
                stacks.push((stack, page));
            }
        }
        candidates.write(TidyPaneCandidate {
            follow_pane,
            stacks,
        });
    }
}

fn close_unused(
    mut candidates: PopulatedMessageReader<TidyPaneCandidate>,
    settings: Query<&AgentSettings>,
    last_activated: Query<&LastActivatedAt>,
    file_git: Query<&vmux_git::FileGit>,
    diff_sources: Query<&vmux_git::DiffSource>,
    pending: Query<(), With<PendingTidy>>,
    mut close: MessageWriter<CloseStackRequest>,
    mut commands: Commands,
) {
    let Some(settings) = settings.iter().next() else {
        for _ in candidates.read() {}
        return;
    };
    let mut tidied_panes = HashSet::new();
    for candidate in candidates.read() {
        if pending.contains(candidate.follow_pane) || !tidied_panes.insert(candidate.follow_pane) {
            continue;
        }
        let mut rows = Vec::with_capacity(candidate.stacks.len());
        for (stack, page) in &candidate.stacks {
            let timestamp = last_activated
                .get(*stack)
                .map(|timestamp| timestamp.0)
                .unwrap_or(i64::MIN);
            let changed = diff_sources.get(*page).is_ok_and(|source| source.dirty)
                || file_git
                    .get(*page)
                    .ok()
                    .and_then(|file| file.status_applied.then_some(file.state.has_diff))
                    .unwrap_or(true);
            rows.push((*stack, timestamp, changed));
        }
        let mut closable = Vec::new();
        if rows.len() > settings.tidy_files_max {
            let active = rows
                .iter()
                .max_by_key(|(_, timestamp, _)| *timestamp)
                .map(|(stack, _, _)| *stack);
            for (stack, _, changed) in &rows {
                if Some(*stack) != active && !*changed {
                    closable.push(*stack);
                }
            }
        }
        if closable.is_empty() {
            continue;
        }
        if settings.tidy_files_auto {
            for stack in closable {
                close.write(CloseStackRequest {
                    stack,
                    reason: CloseStackReason::Tidying,
                });
            }
            continue;
        }
        let count = closable.len() as u32;
        let active_page = candidate
            .stacks
            .iter()
            .max_by_key(|(stack, _)| {
                last_activated
                    .get(*stack)
                    .map(|timestamp| timestamp.0)
                    .unwrap_or(i64::MIN)
            })
            .map(|(_, page)| *page);
        if let Some(page) = active_page {
            commands.trigger(FileUiStateWrite::from_event(
                page,
                &FileTidyState { count: Some(count) },
            ));
            commands
                .entity(candidate.follow_pane)
                .insert(PendingTidy { closable });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_file_urls() {
        assert_eq!(
            FileUrl::try_from("file:///a/b.rs#L3:1-4")
                .and_then(PathBuf::try_from)
                .ok(),
            Some(PathBuf::from("/a/b.rs"))
        );
        assert_eq!(
            FileUrl::try_from("file:///a/my%20file.rs")
                .and_then(PathBuf::try_from)
                .ok(),
            Some(PathBuf::from("/a/my file.rs"))
        );
        assert!(FileUrl::try_from("file:/rel#x").is_err());
        assert!(FileUrl::try_from("https://x/y").is_err());
        assert_eq!(
            FileUrl::try_from("file://")
                .and_then(PathBuf::try_from)
                .ok(),
            None
        );
    }

    fn run_tidy_case(rows: &[(i64, bool)], max: usize) -> Vec<usize> {
        let mut app = App::new();
        app.add_plugins(TidyPlugin);
        app.world_mut().spawn(AgentSettings {
            tidy_files: true,
            tidy_files_auto: true,
            tidy_files_max: max,
            ..Default::default()
        });
        let tab = app.world_mut().spawn(Tab::default()).id();
        let agent_pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
        let agent_stack = app
            .world_mut()
            .spawn((Stack::default(), ChildOf(agent_pane)))
            .id();
        let pid = ProcessId::default();
        let agent = app
            .world_mut()
            .spawn((Agent { sid: "s1".into() }, pid, ChildOf(agent_stack)))
            .id();
        let file_pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
        let mut stack_entities = Vec::new();
        for (idx, (timestamp, changed)) in rows.iter().enumerate() {
            let stack = app
                .world_mut()
                .spawn((
                    Stack::default(),
                    LastActivatedAt(*timestamp),
                    ChildOf(file_pane),
                ))
                .id();
            let mut file_git = vmux_git::FileGit::from((format!("/tmp/file-{idx}.rs"), idx as u64));
            file_git.status_applied = true;
            file_git.state.has_diff = *changed;
            app.world_mut().spawn((
                PageMetadata {
                    url: format!("{FILE_PAGE_URL}?path=/tmp/file-{idx}.rs"),
                    title: format!("file-{idx}.rs"),
                    bg_color: None,
                    icon: Default::default(),
                },
                file_git,
                ChildOf(stack),
            ));
            stack_entities.push(stack);
        }
        app.world_mut().write_message(AgentAttention {
            entity: agent,
            title: None,
            body: None,
        });
        app.update();
        let mut closed: Vec<usize> = app
            .world_mut()
            .resource_mut::<Messages<CloseStackRequest>>()
            .drain()
            .filter_map(|req| stack_entities.iter().position(|&e| e == req.stack))
            .collect();
        closed.sort();
        closed
    }

    #[test]
    fn decide_closable_below_threshold_is_empty() {
        assert!(run_tidy_case(&[(10, false), (20, false), (30, false)], 5).is_empty());
    }

    #[test]
    fn decide_closable_keeps_changed_and_active() {
        let got = run_tidy_case(
            &[
                (10, false),
                (20, true),
                (30, false),
                (40, true),
                (50, false),
                (60, false),
            ],
            5,
        );
        assert_eq!(got, vec![0, 2, 4]);
    }

    #[test]
    fn decide_closable_empty_when_all_changed() {
        let rows: Vec<(i64, bool)> = (0..6).map(|i| (i as i64, true)).collect();
        assert!(run_tidy_case(&rows, 5).is_empty());
    }
}
