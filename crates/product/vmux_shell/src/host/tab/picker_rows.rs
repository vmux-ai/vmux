use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_api::command_bar::{CommandBarPicker, CommandBarResultItem};
use vmux_contract::CommandBarContribution;
use vmux_ecs::{Active, Cwd, Order, PageIdentity, PageMetadata};

use crate::cef::Browser;
use crate::hosted_page::StackSurface;
use crate::presentation::Retiring;
use crate::space::{Space, SpaceId};
use crate::stack::{LayoutFocus, Stack};
use crate::state_source::PagePresentation;

use super::Tab;
use super::picker::TreeJumpContribution;

pub(super) struct TabPickerRowsPlugin;

impl Plugin for TabPickerRowsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(collect_candidates)
            .add_observer(resolve_pane_candidates)
            .add_observer(emit_candidates);
    }
}

#[derive(Event)]
pub(super) struct PopulatePicker {
    pub(super) target: Entity,
    pub(super) picker: Option<CommandBarPicker>,
    pub(super) is_tree: bool,
    pub(super) needle: String,
}

#[derive(Event)]
struct ResolvePaneCandidates {
    target: Entity,
    picker: Option<CommandBarPicker>,
    is_tree: bool,
    needle: String,
}

#[derive(Event)]
struct EmitPickerCandidates {
    target: Entity,
    picker: Option<CommandBarPicker>,
    is_tree: bool,
    needle: String,
}

#[derive(Component)]
struct PickerCandidate {
    space: Entity,
    space_name: String,
    space_active: bool,
    tab: Option<Entity>,
    tab_label: String,
    tab_dir: String,
    tab_active: bool,
    pane: Option<Entity>,
    child_count: usize,
}

#[derive(Component)]
struct PaneSummary {
    title: String,
    url: String,
    cwd: String,
    active: bool,
}

#[derive(QueryData)]
struct PickerNodeData {
    active: Has<Active>,
    stack: Has<Stack>,
    browser: Has<Browser>,
    metadata: Option<&'static PageMetadata>,
    identity: Option<&'static PageIdentity>,
    cwd: Option<&'static Cwd>,
    parent: Option<&'static ChildOf>,
}

struct SpawnPickerJump {
    target: Entity,
    picker: Option<CommandBarPicker>,
    rank: i32,
    row: CommandBarResultItem,
    preferred: bool,
    jump: TreeJumpContribution,
}

impl Command for SpawnPickerJump {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.spawn((
            Name::new(format!("Picker row: {}", self.row.key)),
            CommandBarContribution {
                row: self.row,
                rank: self.rank,
                close: false,
                picker: self.picker,
                preferred: self.preferred,
                pre_filtered: true,
                ..Default::default()
            },
            self.jump,
            ChildOf(self.target),
        ));
    }
}

fn collect_candidates(
    trigger: On<PopulatePicker>,
    spaces_q: Query<(Entity, &SpaceId, Has<Active>), With<Space>>,
    tabs_q: Query<(Entity, &Tab, &ChildOf, Has<Active>), Without<Retiring>>,
    focus: LayoutFocus,
    mut commands: Commands,
) {
    let request = trigger.event();
    let mut spaces: Vec<(Entity, String, bool)> = spaces_q
        .iter()
        .map(|(e, id, active)| (e, id.0.clone(), active))
        .collect();
    spaces.sort_by(|a, b| a.1.cmp(&b.1));
    let mut seq = 0u32;
    for (space, space_name, space_active) in spaces {
        let mut space_tabs: Vec<(Entity, String, String, bool)> = tabs_q
            .iter()
            .filter(|(_, _, parent, _)| parent.parent() == space)
            .map(|(entity, tab, _, tab_active)| {
                let label = if tab.name.is_empty() {
                    "Tab".to_string()
                } else {
                    tab.name.clone()
                };
                (
                    entity,
                    label,
                    tab.startup_dir.clone().unwrap_or_default(),
                    tab_active,
                )
            })
            .collect();
        space_tabs.sort_by_key(|(e, _, _, _)| e.to_bits());
        if request.is_tree {
            commands.spawn((
                Order(seq),
                PickerCandidate {
                    space,
                    space_name: space_name.clone(),
                    space_active,
                    tab: None,
                    tab_label: String::new(),
                    tab_dir: String::new(),
                    tab_active: false,
                    pane: None,
                    child_count: space_tabs.len(),
                },
                ChildOf(request.target),
            ));
            seq = seq.saturating_add(1);
        }
        for (tab, tab_label, tab_dir, tab_active) in space_tabs {
            let leaves = focus.leaves(tab);
            if request.is_tree {
                commands.spawn((
                    Order(seq),
                    PickerCandidate {
                        space,
                        space_name: space_name.clone(),
                        space_active,
                        tab: Some(tab),
                        tab_label: tab_label.clone(),
                        tab_dir: tab_dir.clone(),
                        tab_active,
                        pane: None,
                        child_count: leaves.len(),
                    },
                    ChildOf(request.target),
                ));
                seq = seq.saturating_add(1);
            }
            for leaf in leaves {
                commands.spawn((
                    Order(seq),
                    PickerCandidate {
                        space,
                        space_name: space_name.clone(),
                        space_active,
                        tab: Some(tab),
                        tab_label: tab_label.clone(),
                        tab_dir: tab_dir.clone(),
                        tab_active,
                        pane: Some(leaf),
                        child_count: 0,
                    },
                    ChildOf(request.target),
                ));
                seq = seq.saturating_add(1);
            }
        }
    }
    commands.trigger(ResolvePaneCandidates {
        target: request.target,
        picker: request.picker.clone(),
        is_tree: request.is_tree,
        needle: request.needle.clone(),
    });
}

fn resolve_pane_candidates(
    trigger: On<ResolvePaneCandidates>,
    candidates: Query<(Entity, &PickerCandidate, &ChildOf)>,
    focus: LayoutFocus,
    surfaces: StackSurface,
    nodes: Query<PickerNodeData>,
    mut commands: Commands,
) {
    let request = trigger.event();
    for (entity, candidate, parent) in &candidates {
        if parent.parent() != request.target {
            continue;
        }
        let Some(leaf) = candidate.pane else {
            continue;
        };
        let fallback = focus
            .pane_children
            .get(leaf)
            .ok()
            .and_then(|kids| kids.iter().find(|&e| nodes.get(e).is_ok_and(|n| n.stack)));
        let (title, url, cwd) = match focus.stack(leaf).or(fallback) {
            None => ("Pane".to_string(), String::new(), String::new()),
            Some(stack) => {
                let pres = surfaces
                    .current(stack)
                    .and_then(|s| nodes.get(s).ok())
                    .filter(|n| {
                        n.browser
                            && n.metadata.is_some()
                            && n.parent.is_some_and(|p| p.parent() == stack)
                    });
                let pending = nodes
                    .get(stack)
                    .ok()
                    .filter(|n| n.stack)
                    .and_then(|n| n.metadata);
                let cwd = pres
                    .as_ref()
                    .and_then(|n| n.cwd)
                    .map(|d| d.0.to_string_lossy().into_owned())
                    .unwrap_or_default();
                match PagePresentation::try_from((
                    pending,
                    pres.as_ref().and_then(|n| n.metadata),
                    pres.as_ref().and_then(|n| n.identity),
                )) {
                    Ok(p) => (
                        if p.title.is_empty() {
                            "Pane".into()
                        } else {
                            p.title
                        },
                        p.metadata.url.clone(),
                        cwd,
                    ),
                    Err(()) => ("Pane".to_string(), String::new(), cwd),
                }
            }
        };
        commands.entity(entity).insert(PaneSummary {
            title,
            url,
            cwd,
            active: nodes.get(leaf).is_ok_and(|n| n.active),
        });
    }
    commands.trigger(EmitPickerCandidates {
        target: request.target,
        picker: request.picker.clone(),
        is_tree: request.is_tree,
        needle: request.needle.clone(),
    });
}

fn emit_candidates(
    trigger: On<EmitPickerCandidates>,
    candidates: Query<(
        Entity,
        &Order,
        &PickerCandidate,
        Option<&PaneSummary>,
        &ChildOf,
    )>,
    mut commands: Commands,
) {
    let request = trigger.event();
    let mut ordered: Vec<(u32, Entity, &PickerCandidate, Option<&PaneSummary>)> = candidates
        .iter()
        .filter(|(_, _, _, _, parent)| parent.parent() == request.target)
        .map(|(entity, order, candidate, summary, _)| (order.0, entity, candidate, summary))
        .collect();
    ordered.sort_by_key(|(order, _, _, _)| *order);
    let mut rank = 0i32;
    for (_, candidate_entity, c, summary) in ordered {
        commands.entity(candidate_entity).despawn();
        let (row, preferred) = match (c.tab, c.pane) {
            (None, None) => {
                if !request.needle.is_empty()
                    && !c.space_name.to_ascii_lowercase().contains(&request.needle)
                {
                    continue;
                }
                (
                    CommandBarResultItem {
                        key: format!("tree:space:{}", c.space.to_bits()),
                        title: c.space_name.clone(),
                        subtitle: format!("{} tabs", c.child_count),
                        active: c.space_active,
                        ..Default::default()
                    },
                    c.space_active && request.needle.is_empty(),
                )
            }
            (Some(tab), None) => {
                if !request.needle.is_empty()
                    && !c.tab_label.to_ascii_lowercase().contains(&request.needle)
                    && !c.space_name.to_ascii_lowercase().contains(&request.needle)
                {
                    continue;
                }
                (
                    CommandBarResultItem {
                        key: format!("tree:tab:{}", tab.to_bits()),
                        title: format!("  {}", c.tab_label),
                        subtitle: format!("{} · {} panes", c.space_name, c.child_count),
                        active: c.space_active && c.tab_active,
                        ..Default::default()
                    },
                    false,
                )
            }
            (Some(_), Some(leaf)) => {
                let Some(s) = summary else {
                    continue;
                };
                let hay = format!(
                    "{} {} {} {} {} {}",
                    c.space_name, c.tab_label, s.title, s.url, s.cwd, c.tab_dir
                )
                .to_ascii_lowercase();
                if !request.needle.is_empty() && !hay.contains(&request.needle) {
                    continue;
                }
                let detail = if s.cwd.is_empty() { &s.url } else { &s.cwd };
                (
                    CommandBarResultItem {
                        key: format!("tree:pane:{}", leaf.to_bits()),
                        title: if request.is_tree {
                            format!("    {}", s.title)
                        } else {
                            s.title.clone()
                        },
                        subtitle: if detail.is_empty() {
                            format!("{} › {}", c.space_name, c.tab_label)
                        } else {
                            format!("{} › {} · {detail}", c.space_name, c.tab_label)
                        },
                        active: c.space_active && c.tab_active && s.active,
                        ..Default::default()
                    },
                    !request.is_tree && rank == 0,
                )
            }
            (None, Some(_)) => continue,
        };
        commands.queue(SpawnPickerJump {
            target: request.target,
            picker: request.picker.clone(),
            rank,
            row,
            preferred,
            jump: TreeJumpContribution {
                space: Some(c.space),
                tab: c.tab,
                pane: c.pane,
            },
        });
        rank += 1;
    }
}
