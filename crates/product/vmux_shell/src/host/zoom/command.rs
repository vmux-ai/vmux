use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::Commands;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::time::Clock;
use vmux_flex::prelude::*;

use crate::event::PANE_GAP_PX;
use crate::host::command::LayoutRequestSet;
use crate::host::pane::ArrangementSet;
use crate::pane::{
    FocusRequest, OpenRequest, PaneSize, PaneSplit, PaneSplitDirection, ToggleZoomRequest,
};
use crate::settings::LayoutSettings;
use crate::stack::{ActiveTabParam, LayoutFocus};
use crate::tab::Tab;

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

struct ApplyZoomTransition {
    tab: Entity,
    leaf: Entity,
    hidden: Vec<Entity>,
    target_zoomed: bool,
    started: Instant,
}

impl Command for ApplyZoomTransition {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut weights = Vec::with_capacity(self.hidden.len());
        let mut split_entities = Vec::new();
        for &entity in &self.hidden {
            let restore = world
                .get::<PaneSize>(entity)
                .map_or(1.0, |size| size.flex_grow);
            if let Some(mut node) = world.get_mut::<Node>(entity) {
                node.display = Display::Flex;
                weights.push(PaneZoomWeight {
                    entity,
                    start: node.flex_grow,
                    end: if self.target_zoomed { 0.0 } else { restore },
                });
            }
            if let Some(parent) = world.get::<ChildOf>(entity).map(Relationship::get)
                && world.get::<PaneSplit>(parent).is_some()
                && !split_entities.contains(&parent)
            {
                split_entities.push(parent);
            }
        }
        let gap = world
            .query::<&LayoutSettings>()
            .iter(world)
            .next()
            .map_or(PANE_GAP_PX, |settings| settings.pane.gap);
        let gaps = split_entities
            .into_iter()
            .filter_map(|entity| {
                let direction = world.get::<PaneSplit>(entity)?.direction;
                let node = world.get::<Node>(entity)?;
                let start = match match direction {
                    PaneSplitDirection::Row => node.column_gap,
                    PaneSplitDirection::Column => node.row_gap,
                } {
                    Val::Px(value) => value,
                    _ => gap,
                };
                Some(PaneZoomGap {
                    entity,
                    direction,
                    start,
                    end: if self.target_zoomed { 0.0 } else { gap },
                })
            })
            .collect();
        let transition = PaneZoomTransition {
            leaf: self.leaf,
            hidden: self.hidden.clone(),
            weights,
            gaps,
            target_zoomed: self.target_zoomed,
            elapsed: 0.0,
            started: self.started,
        };
        if let Ok(mut tab) = world.get_entity_mut(self.tab) {
            tab.insert(transition);
            if self.target_zoomed {
                tab.insert(Zoomed {
                    leaf: self.leaf,
                    hidden: self.hidden,
                });
            } else {
                tab.remove::<Zoomed>();
            }
        }
    }
}

fn toggle(
    clock: Res<Clock>,
    mut toggle_requests: PopulatedMessageReader<ToggleZoomRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    tabs: Query<(Option<&Zoomed>, Option<&PaneZoomTransition>), (With<Tab>, With<LastActivatedAt>)>,
    tree: Query<(Option<&ChildOf>, Option<&Children>, Option<&PaneSplit>)>,
    mut commands: Commands,
) {
    let toggle_count = toggle_requests.read().count();
    let (_, Some(active_pane), _) = focus.resolve(active_tab.get()) else {
        return;
    };
    let mut cursor = active_pane;
    let tab = loop {
        if tabs.contains(cursor) {
            break Some(cursor);
        }
        let Some(parent) = tree.get(cursor).ok().and_then(|(parent, _, _)| parent) else {
            break None;
        };
        cursor = parent.get();
    };
    let Some(tab) = tab else {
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
        .unwrap_or_else(|| {
            let mut hidden = Vec::new();
            let mut current = active_pane;
            while current != tab {
                let Some(parent) = tree
                    .get(current)
                    .ok()
                    .and_then(|(parent, _, _)| parent)
                    .map(Relationship::get)
                else {
                    break;
                };
                if let Ok((_, Some(children), Some(_))) = tree.get(parent) {
                    for child in children.iter() {
                        if child != current {
                            hidden.push(child);
                        }
                    }
                }
                current = parent;
            }
            (active_pane, hidden)
        });
    if hidden.is_empty() {
        return;
    }
    commands.queue(ApplyZoomTransition {
        tab,
        leaf,
        hidden,
        target_zoomed,
        started: Instant::from(&*clock),
    });
}

fn unzoom_on_request(
    clock: Res<Clock>,
    mut focus_requests: MessageReader<FocusRequest>,
    mut open_requests: MessageReader<OpenRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    tabs: Query<(Option<&Zoomed>, Option<&PaneZoomTransition>), (With<Tab>, With<LastActivatedAt>)>,
    parents: Query<&ChildOf>,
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
    let mut cursor = active_pane;
    let tab = loop {
        if tabs.contains(cursor) {
            break Some(cursor);
        }
        let Ok(parent) = parents.get(cursor) else {
            break None;
        };
        cursor = parent.get();
    };
    let Some(tab) = tab else {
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
    commands.queue(ApplyZoomTransition {
        tab,
        leaf,
        hidden,
        target_zoomed: false,
        started: Instant::from(&*clock),
    });
}
