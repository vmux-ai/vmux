use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::Commands;
use bevy_ecs::prelude::*;
use bevy_ecs::{relationship::Relationship, system::SystemParam};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::time::Clock;
use vmux_flex::prelude::*;

use crate::{
    host::{command::LayoutRequestSet, pane::ArrangementSet},
    pane::{FocusRequest, OpenRequest, PaneSize, PaneSplit, ToggleZoomRequest},
    stack::{ActiveTabParam, LayoutFocus},
    tab::Tab,
};

use super::{PaneZoomGap, PaneZoomTransition, PaneZoomWeight, Zoomed};

pub(super) struct ZoomCommandPlugin;

impl Plugin for ZoomCommandPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (toggle, unzoom_on_request)
                .chain()
                .in_set(LayoutRequestSet::Prepare)
                .before(ArrangementSet),
        );
    }
}

#[derive(SystemParam)]
struct ZoomLayout<'w, 's> {
    parents: Query<'w, 's, &'static ChildOf>,
    children: Query<'w, 's, &'static Children>,
    splits: Query<'w, 's, &'static PaneSplit>,
    pane_sizes: Query<'w, 's, &'static PaneSize>,
    nodes: Query<'w, 's, &'static mut Node>,
    settings: Query<'w, 's, &'static crate::settings::LayoutSettings>,
}

impl ZoomLayout<'_, '_> {
    fn tab_of(
        &self,
        leaf: Entity,
        tabs: &Query<
            (Option<&Zoomed>, Option<&PaneZoomTransition>),
            (With<Tab>, With<LastActivatedAt>),
        >,
    ) -> Option<Entity> {
        let mut current = leaf;
        loop {
            if tabs.contains(current) {
                return Some(current);
            }
            current = self.parents.get(current).ok()?.get();
        }
    }

    fn siblings_to_hide(&self, leaf: Entity, tab: Entity) -> Vec<Entity> {
        let mut hidden = Vec::new();
        let mut current = leaf;
        while current != tab {
            let Ok(parent) = self.parents.get(current).map(Relationship::get) else {
                break;
            };
            if self.splits.get(parent).is_ok()
                && let Ok(children) = self.children.get(parent)
            {
                for child in children.iter() {
                    if child != current {
                        hidden.push(child);
                    }
                }
            }
            current = parent;
        }
        hidden
    }

    fn transition(
        &mut self,
        leaf: Entity,
        hidden: Vec<Entity>,
        target_zoomed: bool,
        started: Instant,
    ) -> PaneZoomTransition {
        let mut weights = Vec::with_capacity(hidden.len());
        let mut split_entities = Vec::new();
        for &entity in &hidden {
            let restore = self
                .pane_sizes
                .get(entity)
                .map_or(1.0, |size| size.flex_grow);
            if let Ok(mut node) = self.nodes.get_mut(entity) {
                node.display = Display::Flex;
                weights.push(PaneZoomWeight {
                    entity,
                    start: node.flex_grow,
                    end: if target_zoomed { 0.0 } else { restore },
                });
            }
            if let Ok(parent) = self.parents.get(entity).map(Relationship::get)
                && self.splits.contains(parent)
                && !split_entities.contains(&parent)
            {
                split_entities.push(parent);
            }
        }
        let gap = self
            .settings
            .iter()
            .next()
            .map_or(crate::event::PANE_GAP_PX, |settings| settings.pane.gap);
        let gaps = split_entities
            .into_iter()
            .filter_map(|entity| {
                let direction = self.splits.get(entity).ok()?.direction;
                let node = self.nodes.get_mut(entity).ok()?;
                let start = match match direction {
                    crate::pane::PaneSplitDirection::Row => node.column_gap,
                    crate::pane::PaneSplitDirection::Column => node.row_gap,
                } {
                    Val::Px(value) => value,
                    _ => gap,
                };
                Some(PaneZoomGap {
                    entity,
                    direction,
                    start,
                    end: if target_zoomed { 0.0 } else { gap },
                })
            })
            .collect();
        PaneZoomTransition {
            leaf,
            hidden,
            weights,
            gaps,
            target_zoomed,
            elapsed: 0.0,
            started,
        }
    }
}

fn toggle(
    clock: Res<Clock>,
    mut toggle_requests: PopulatedMessageReader<ToggleZoomRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    tabs: Query<(Option<&Zoomed>, Option<&PaneZoomTransition>), (With<Tab>, With<LastActivatedAt>)>,
    mut layout: ZoomLayout,
    mut commands: Commands,
) {
    let toggle_count = toggle_requests.read().count();
    let (_, Some(active_pane), _) = focus.resolve(active_tab.get()) else {
        return;
    };
    let Some(tab) = layout.tab_of(active_pane, &tabs) else {
        return;
    };
    let Ok((existing_zoom, transition)) = tabs.get(tab) else {
        return;
    };
    let current_target = transition
        .map(|transition| transition.target_zoomed)
        .unwrap_or(existing_zoom.is_some());
    let target_zoomed = if toggle_count.is_multiple_of(2) {
        current_target
    } else {
        !current_target
    };
    if target_zoomed == current_target && transition.is_none() {
        return;
    }
    let (leaf, hidden) = transition
        .map(|transition| (transition.leaf, transition.hidden.clone()))
        .or_else(|| existing_zoom.map(|zoomed| (zoomed.leaf, zoomed.hidden.clone())))
        .unwrap_or_else(|| (active_pane, layout.siblings_to_hide(active_pane, tab)));
    if hidden.is_empty() {
        return;
    }
    let transition = layout.transition(leaf, hidden.clone(), target_zoomed, clock.now());
    let mut tab = commands.entity(tab);
    tab.insert(transition);
    if target_zoomed {
        tab.insert(Zoomed { leaf, hidden });
    } else {
        tab.remove::<Zoomed>();
    }
}

fn unzoom_on_request(
    clock: Res<Clock>,
    mut focus_requests: MessageReader<FocusRequest>,
    mut open_requests: MessageReader<OpenRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    tabs: Query<(Option<&Zoomed>, Option<&PaneZoomTransition>), (With<Tab>, With<LastActivatedAt>)>,
    mut layout: ZoomLayout,
    mut commands: Commands,
) {
    let has_focus = focus_requests.read().count() > 0;
    let has_open = open_requests.read().count() > 0;
    if !has_focus && !has_open {
        return;
    }
    let (_, Some(active_pane), _) = focus.resolve(active_tab.get()) else {
        return;
    };
    let Some(tab) = layout.tab_of(active_pane, &tabs) else {
        return;
    };
    let Ok((existing_zoom, transition)) = tabs.get(tab) else {
        return;
    };
    let Some((leaf, hidden)) = transition
        .map(|transition| (transition.leaf, transition.hidden.clone()))
        .or_else(|| existing_zoom.map(|zoomed| (zoomed.leaf, zoomed.hidden.clone())))
    else {
        return;
    };
    if hidden.is_empty() {
        return;
    }
    let transition = layout.transition(leaf, hidden, false, clock.now());
    commands.entity(tab).insert(transition).remove::<Zoomed>();
}
