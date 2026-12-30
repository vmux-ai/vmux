use bevy_app::prelude::*;
use bevy_ecs::prelude::Changed;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_contract::event::space::SpacesListEvent;

use crate::cef::LayoutCef;
use crate::event::{PaneTreeState, SideSheetPane, SideSheetState, StackRevealTarget};
use crate::state::LayoutUiState;

use super::{LayoutUiProjectionSet, PaneTreeProjection, SpacesProjection};

pub(super) struct SideSheetPlugin;

impl Plugin for SideSheetPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, project.in_set(LayoutUiProjectionSet::Derive))
            .add_systems(PostUpdate, publish.in_set(LayoutUiProjectionSet::Publish));
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub(super) struct SideSheetProjection {
    pub(super) state: SideSheetState,
    reveal_revision: u64,
}

impl
    From<(
        &PaneTreeState,
        &SpacesListEvent,
        Option<&SideSheetProjection>,
    )> for SideSheetProjection
{
    fn from(
        (panes, spaces, current): (
            &PaneTreeState,
            &SpacesListEvent,
            Option<&SideSheetProjection>,
        ),
    ) -> Self {
        let active_space = spaces.spaces.iter().find(|space| space.is_active).cloned();
        let mut side_sheet_panes = Vec::with_capacity(panes.panes.len());
        for pane in &panes.panes {
            let stacks: Vec<_> = pane
                .stacks
                .iter()
                .filter(|stack| !(stack.url.is_empty() && stack.title == "New Stack"))
                .cloned()
                .collect();
            let collapsed_stack = stacks
                .iter()
                .find(|stack| stack.is_active)
                .or_else(|| stacks.first())
                .cloned();
            side_sheet_panes.push(SideSheetPane {
                id: pane.id,
                is_active: pane.is_active,
                collapsed: pane.collapsed,
                bookmarks_expanded: pane.bookmarks_expanded,
                any_loading: stacks
                    .iter()
                    .any(|stack| stack.is_active && stack.is_loading),
                collapsed_stack,
                stacks,
            });
        }
        let active_pane = side_sheet_panes
            .iter()
            .find(|pane| pane.is_active)
            .or_else(|| side_sheet_panes.first())
            .cloned();
        let active_page = active_pane
            .as_ref()
            .and_then(|pane| {
                pane.stacks
                    .iter()
                    .find(|stack| stack.is_active && !stack.url.is_empty())
                    .cloned()
            })
            .or_else(|| {
                let previous = current?.state.active_page.as_ref()?;
                side_sheet_panes
                    .iter()
                    .flat_map(|pane| pane.stacks.iter())
                    .find(|stack| stack.id == previous.id)
                    .cloned()
            });
        let reveal_location = active_pane
            .as_ref()
            .and_then(|pane| {
                pane.stacks
                    .iter()
                    .find(|stack| stack.is_active)
                    .map(|stack| (pane.id, stack.id))
            })
            .or_else(|| {
                side_sheet_panes.iter().find_map(|pane| {
                    pane.stacks
                        .iter()
                        .find(|stack| stack.is_active)
                        .map(|stack| (pane.id, stack.id))
                })
            });
        let previous_reveal = current.and_then(|projection| projection.state.reveal.as_ref());
        let mut reveal_revision = current
            .map(|projection| projection.reveal_revision)
            .unwrap_or_default();
        let reveal = reveal_location.map(|(pane_id, stack_id)| {
            if !previous_reveal
                .is_some_and(|prev| prev.pane_id == pane_id && prev.stack_id == stack_id)
            {
                reveal_revision = reveal_revision.wrapping_add(1).max(1);
            }
            StackRevealTarget {
                pane_id,
                stack_id,
                revision: reveal_revision,
            }
        });
        Self {
            state: SideSheetState {
                active_space,
                active_pane,
                active_page,
                reveal,
                panes: side_sheet_panes,
            },
            reveal_revision,
        }
    }
}

fn project(
    layouts: Populated<
        (
            Entity,
            &PaneTreeProjection,
            &SpacesProjection,
            Option<&SideSheetProjection>,
        ),
        (
            With<LayoutCef>,
            Or<(
                Added<LayoutCef>,
                Changed<PaneTreeProjection>,
                Changed<SpacesProjection>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, panes, spaces, current) in &layouts {
        let next = SideSheetProjection::from((&panes.0, &spaces.0, current));
        if current == Some(&next) {
            continue;
        }
        commands.entity(entity).insert(next);
    }
}

fn publish(
    projections: Populated<(Entity, &SideSheetProjection), Changed<SideSheetProjection>>,
    mut commands: Commands,
) {
    for (entity, projection) in &projections {
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity,
            &projection.state,
        ));
    }
}
