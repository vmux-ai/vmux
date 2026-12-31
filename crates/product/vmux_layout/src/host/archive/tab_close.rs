use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_window::PrimaryWindow;
use vmux_contract::TabCommandSet;
use vmux_ecs::{Active, LastActivatedAt};

use super::tab_capture::TabCapture;
use crate::host::command::LayoutRequestSet;
use crate::presentation::{Retiring, Transition};
use crate::stack::{ActiveTabParam, CloseStackSet, StackCommandSet};
use crate::tab::{CloseTabRequest, Tab, TabClosed, TabHierarchy};
use crate::window::WindowHierarchy;
use crate::{TabLayoutSpawnContent, TabLayoutSpawnRequest};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ClosePhase {
    Admit,
    Replace,
    Sibling,
}

pub(super) struct TabClosePlugin;

impl Plugin for TabClosePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (ClosePhase::Admit, ClosePhase::Replace, ClosePhase::Sibling)
                .chain()
                .after(TabCommandSet)
                .after(StackCommandSet)
                .after(CloseStackSet)
                .in_set(LayoutRequestSet::Handle),
        )
        .add_systems(
            Update,
            (admit_closes, ApplyDeferred)
                .chain()
                .in_set(ClosePhase::Admit),
        )
        .add_systems(
            Update,
            (schedule_replacements, ApplyDeferred)
                .chain()
                .in_set(ClosePhase::Replace),
        )
        .add_systems(Update, schedule_siblings.in_set(ClosePhase::Sibling))
        .add_systems(
            Update,
            (capture, finish_tabs)
                .chain()
                .in_set(super::CaptureLateSet)
                .after(ClosePhase::Sibling)
                .in_set(LayoutRequestSet::Handle),
        );
    }
}

#[derive(Component)]
struct ClosingTab(usize);

#[derive(Component)]
struct PendingTabClose {
    retire: bool,
}

#[derive(Component)]
struct TabCaptureIntent {
    tab: Entity,
}

#[derive(QueryData)]
struct CloseNodeData {
    retiring: Has<Retiring>,
    is_browser: Has<crate::Browser>,
    pending_close: Has<PendingTabClose>,
    child_of: Option<&'static ChildOf>,
    children: Option<&'static Children>,
    transition: Option<&'static Transition>,
}

fn admit_closes(
    mut reader: PopulatedMessageReader<CloseTabRequest>,
    tabs: Query<(), (With<Tab>, Without<Retiring>)>,
    transitions: Query<(Entity, &Transition, Has<Active>)>,
    mut commands: Commands,
) {
    let mut seen = HashSet::new();
    let requests: Vec<Entity> = reader
        .read()
        .filter_map(|request| seen.insert(request.tab).then_some(request.tab))
        .filter(|tab| tabs.contains(*tab))
        .collect();
    for (order, tab) in requests.into_iter().enumerate() {
        let mut retaining = None;
        for (incoming, transition, active) in &transitions {
            if !active || incoming == tab {
                continue;
            }
            let mut current = incoming;
            let mut visited = Vec::new();
            for _ in 0..32 {
                if visited.contains(&current) {
                    break;
                }
                visited.push(current);
                let Ok((_, step, _)) = transitions.get(current) else {
                    break;
                };
                if step.outgoing == tab {
                    retaining = Some((incoming, transition.clone()));
                    break;
                }
                current = step.outgoing;
            }
            if retaining.is_some() {
                break;
            }
        }
        if let Some((incoming, transition)) = retaining {
            let transition = Transition::from((transition, tab));
            commands.spawn((
                vmux_ecs::OperationBundle::named("archive.capture-tab"),
                vmux_ecs::OperationRetained,
                TabCaptureIntent { tab },
            ));
            commands.trigger(TabClosed);
            commands
                .entity(tab)
                .insert(PendingTabClose { retire: true });
            commands.entity(incoming).insert(transition);
        } else {
            commands.entity(tab).insert(ClosingTab(order));
        }
    }
}

fn schedule_replacements(
    closing_tabs: Populated<(Entity, &ClosingTab)>,
    active_tab: ActiveTabParam,
    hierarchy: TabHierarchy,
    window_hierarchy: WindowHierarchy,
    nodes: Query<CloseNodeData>,
    primary_window: Query<Entity, With<PrimaryWindow>>,
    mut commands: Commands,
) {
    let mut ordered: Vec<(usize, Entity)> = closing_tabs
        .iter()
        .map(|(tab, closing)| (closing.0, tab))
        .collect();
    ordered.sort_by_key(|(order, _)| *order);
    let closing: HashSet<Entity> = ordered.iter().map(|(_, tab)| *tab).collect();
    let mut replacement_spaces = HashSet::new();
    for (_, tab) in ordered {
        let siblings = hierarchy.siblings(tab);
        let is_closing = |entity: Entity| {
            closing.contains(&entity)
                || nodes
                    .get(entity)
                    .is_ok_and(|node| node.pending_close || node.retiring)
        };
        if siblings.iter().any(|sibling| !is_closing(*sibling)) {
            continue;
        }
        let Some(tab_space) = nodes
            .get(tab)
            .ok()
            .and_then(|node| node.child_of)
            .map(ChildOf::parent)
        else {
            commands.entity(tab).remove::<ClosingTab>();
            continue;
        };
        let preferred_source = active_tab
            .get()
            .filter(|active| siblings.contains(active) && is_closing(*active))
            .unwrap_or(tab);
        let mut deferred = false;
        if tab == preferred_source && !replacement_spaces.contains(&tab_space) {
            let Some(window) = window_hierarchy
                .get(tab)
                .or_else(|| primary_window.single().ok())
            else {
                commands.entity(tab).remove::<ClosingTab>();
                continue;
            };
            let mut stack = vec![tab];
            while let Some(current) = stack.pop() {
                if let Ok(node) = nodes.get(current) {
                    if node.is_browser {
                        deferred = true;
                        break;
                    }
                    if let Some(children) = node.children {
                        stack.extend(children.iter());
                    }
                }
            }
            commands.write_message(TabLayoutSpawnRequest {
                space: tab_space,
                primary_window: window,
                name: Some("Tab 1".to_string()),
                startup_dir: None,
                content: TabLayoutSpawnContent::default(),
                clear_pending_stack: true,
                focus: true,
                retire_tab: deferred.then_some(tab),
            });
            replacement_spaces.insert(tab_space);
        }
        commands.spawn((
            vmux_ecs::OperationBundle::named("archive.capture-tab"),
            vmux_ecs::OperationRetained,
            TabCaptureIntent { tab },
        ));
        commands.trigger(TabClosed);
        commands
            .entity(tab)
            .remove::<ClosingTab>()
            .insert(PendingTabClose { retire: deferred });
    }
}

fn schedule_siblings(
    closing_tabs: Populated<(Entity, &ClosingTab)>,
    active_tab: ActiveTabParam,
    hierarchy: TabHierarchy,
    nodes: Query<CloseNodeData>,
    mut commands: Commands,
) {
    let mut ordered: Vec<(usize, Entity)> = closing_tabs
        .iter()
        .map(|(tab, closing)| (closing.0, tab))
        .collect();
    ordered.sort_by_key(|(order, _)| *order);
    let closing: HashSet<Entity> = ordered.iter().map(|(_, tab)| *tab).collect();
    for (_, tab) in ordered {
        let mut deferred = false;
        if active_tab.get() == Some(tab) {
            let siblings = hierarchy.siblings(tab);
            let eligible: Vec<Entity> = siblings
                .iter()
                .copied()
                .filter(|sibling| {
                    *sibling == tab
                        || !closing.contains(sibling)
                            && !nodes
                                .get(*sibling)
                                .is_ok_and(|node| node.pending_close || node.retiring)
                })
                .collect();
            let next = (eligible.len() > 1)
                .then(|| {
                    eligible
                        .iter()
                        .position(|entity| *entity == tab)
                        .map(|idx| {
                            if idx + 1 < eligible.len() {
                                eligible[idx + 1]
                            } else {
                                eligible[idx - 1]
                            }
                        })
                })
                .flatten()
                .filter(|next| *next != tab);
            if let Some(next) = next {
                let mut stack = vec![tab];
                while let Some(current) = stack.pop() {
                    if let Ok(node) = nodes.get(current) {
                        if node.is_browser {
                            deferred = true;
                            break;
                        }
                        if let Some(children) = node.children {
                            stack.extend(children.iter());
                        }
                    }
                }
                if deferred {
                    let pending = nodes.get(tab).ok().and_then(|node| node.transition);
                    let mut current = tab;
                    let mut visible = tab;
                    let mut visited = Vec::new();
                    for _ in 0..32 {
                        if visited.contains(&current) {
                            break;
                        }
                        visited.push(current);
                        let Some(transition) =
                            nodes.get(current).ok().and_then(|node| node.transition)
                        else {
                            break;
                        };
                        visible = transition.outgoing;
                        current = transition.outgoing;
                    }
                    commands.entity(next).insert((
                        LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                        Transition::from((visible, tab, pending)),
                    ));
                } else {
                    commands
                        .entity(next)
                        .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
                }
            }
        }
        commands.spawn((
            vmux_ecs::OperationBundle::named("archive.capture-tab"),
            vmux_ecs::OperationRetained,
            TabCaptureIntent { tab },
        ));
        commands.trigger(TabClosed);
        commands
            .entity(tab)
            .remove::<ClosingTab>()
            .insert(PendingTabClose { retire: deferred });
    }
}

fn capture(world: &mut World, tabs: &mut QueryState<(Entity, &TabCaptureIntent)>) {
    let pending = tabs
        .iter(world)
        .map(|(operation, intent)| (operation, intent.tab))
        .collect::<Vec<_>>();
    for (operation, tab) in pending {
        TabCapture { tab }.apply(world);
        world.despawn(operation);
        world.flush();
    }
}

fn finish_tabs(pending: Populated<(Entity, &PendingTabClose)>, mut commands: Commands) {
    for (tab, pending) in &pending {
        if pending.retire {
            commands
                .entity(tab)
                .insert(Retiring)
                .remove::<PendingTabClose>();
        } else {
            commands.entity(tab).despawn();
        }
    }
}
