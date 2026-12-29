use bevy_app::prelude::*;
use bevy_ecs::prelude::Changed;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_ecs::PageMetadata;

use crate::cef::LayoutCef;
use crate::event::{HeaderState, TabListState, TabStripRow, TabStripState};
use crate::state::LayoutUiState;

use super::LayoutUiProjectionSet;
use super::header::HeaderProjection;

pub(super) struct TabStripPlugin;

impl Plugin for TabStripPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(capture_tab_list)
            .add_systems(PostUpdate, project.in_set(LayoutUiProjectionSet::Derive))
            .add_systems(PostUpdate, publish.in_set(LayoutUiProjectionSet::Publish));
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub(super) struct TabListProjection(pub(super) TabListState);

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub(super) struct TabStripProjection(pub(super) TabStripState);

impl From<(&TabListState, Option<&HeaderState>)> for TabStripProjection {
    fn from((tabs, header): (&TabListState, Option<&HeaderState>)) -> Self {
        let active_bg_color = header
            .and_then(|header| header.active.as_ref())
            .and_then(|active| active.bg_color.as_ref());
        let mut rows = Vec::with_capacity(tabs.tabs.len());
        let mut order = Vec::with_capacity(tabs.tabs.len());
        for source in &tabs.tabs {
            let mut tab = source.clone();
            if tab.is_active && active_bg_color.is_some() {
                tab.bg_color = active_bg_color.cloned();
            }
            let display_title = if !tab.title.is_empty() {
                tab.title.clone()
            } else {
                tab.name.clone()
            };
            let metadata = PageMetadata {
                title: display_title.clone(),
                url: tab.url.clone(),
                icon: tab.icon.clone(),
                bg_color: tab.bg_color.clone(),
            };
            order.push(tab.id.clone());
            rows.push(TabStripRow {
                tab,
                display_title,
                metadata,
            });
        }
        Self(TabStripState {
            drag_region_revision: order.join(":"),
            tabs: rows,
            order,
        })
    }
}

#[cfg(test)]
impl TabStripProjection {
    pub(super) fn from_sources(tabs: &TabListState, header: Option<&HeaderState>) -> Self {
        Self::from((tabs, header))
    }
}

fn capture_tab_list(trigger: On<vmux_ecs::UiStateWrite<LayoutUiState>>, mut commands: Commands) {
    let Some(tabs) = &trigger.event().update.tabs else {
        return;
    };
    commands
        .entity(trigger.event().webview)
        .insert(TabListProjection(tabs.clone()));
}

fn project(
    layouts: Populated<
        (
            Entity,
            &TabListProjection,
            Option<&HeaderProjection>,
            Option<&TabStripProjection>,
        ),
        (
            With<LayoutCef>,
            Or<(
                Added<LayoutCef>,
                Changed<TabListProjection>,
                Changed<HeaderProjection>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, tabs, header, current) in &layouts {
        let next = TabStripProjection::from((&tabs.0, header.map(|header| &header.0)));
        if current == Some(&next) {
            continue;
        }
        commands.entity(entity).insert(next);
    }
}

fn publish(
    projections: Populated<(Entity, &TabStripProjection), Changed<TabStripProjection>>,
    mut commands: Commands,
) {
    for (entity, projection) in &projections {
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity,
            &projection.0,
        ));
    }
}
