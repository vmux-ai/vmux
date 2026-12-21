use std::collections::{HashMap, HashSet};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::notify::{AgentDoneUnseen, TerminalAlertUnseen};
use vmux_ecs::{PageIdentity, PageMetadata, UiStateWrite};

use crate::cef::Browser;
use crate::event::{TabListState, TabRow};
use crate::hosted_page::StackSurface;
use crate::presentation::Retiring;
use crate::projection::LayoutUiProjectionSet;
use crate::stack::{ActiveTabParam, LayoutFocus, Stack};
use crate::state::LayoutUiState;
use crate::tab::{Tab, TabCustomName, TabHierarchy};

use super::{LayoutProjection, PagePresentation};

pub(super) struct TabsPlugin;

impl Plugin for TabsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, push.in_set(LayoutUiProjectionSet::Source));
    }
}

#[derive(SystemParam)]
pub struct TabProjectionData<'w, 's> {
    tabs: Query<
        'w,
        's,
        (
            Entity,
            &'static Tab,
            &'static LastActivatedAt,
            Has<TabCustomName>,
        ),
        Without<Retiring>,
    >,
    hierarchy: TabHierarchy<'w, 's>,
    active_tab: ActiveTabParam<'w, 's>,
    focus: LayoutFocus<'w, 's>,
    stack_timestamps:
        Query<'w, 's, (Entity, &'static LastActivatedAt), (With<Stack>, Without<Retiring>)>,
    surfaces: StackSurface<'w, 's>,
    stack_metadata: Query<'w, 's, &'static PageMetadata, With<Stack>>,
    browser_metadata: Query<
        'w,
        's,
        (
            &'static PageMetadata,
            Option<&'static PageIdentity>,
            &'static ChildOf,
        ),
        With<Browser>,
    >,
    done_agents: Query<'w, 's, Entity, With<AgentDoneUnseen>>,
    terminal_alerts: Query<'w, 's, (Entity, &'static TerminalAlertUnseen)>,
}

impl TabProjectionData<'_, '_> {
    fn active_stack(&self, tab: Entity) -> Option<Entity> {
        let mut selected: Option<(Entity, i64)> = None;
        for pane in self.focus.leaves(tab) {
            let Some(stack) = self.focus.stack(pane) else {
                continue;
            };
            let Ok((entity, timestamp)) = self.stack_timestamps.get(stack) else {
                continue;
            };
            if selected.is_none_or(|(_, previous)| timestamp.0 >= previous) {
                selected = Some((entity, timestamp.0));
            }
        }
        selected.map(|(entity, _)| entity)
    }

    fn page(&self, stack: Entity) -> Option<(PageMetadata, Option<&PageIdentity>)> {
        let presented = self
            .surfaces
            .current(stack)
            .and_then(|surface| self.browser_metadata.get(surface).ok())
            .filter(|(_, _, parent)| parent.parent() == stack);
        let pending = self.stack_metadata.get(stack).ok();
        let metadata =
            PagePresentation::metadata(pending, presented.map(|(metadata, _, _)| metadata))?;
        let identity = PagePresentation::identity(
            metadata,
            presented.map(|(metadata, _, _)| metadata),
            presented.and_then(|(_, identity, _)| identity),
        );
        Some((metadata.clone(), identity))
    }

    pub fn rows(&self) -> Vec<TabRow> {
        let active_tab = self.active_tab.get();
        let done_tabs = self
            .done_agents
            .iter()
            .filter_map(|agent| self.hierarchy.entity(agent))
            .collect::<HashSet<_>>();
        let mut alert_tabs: HashMap<Entity, TerminalAlertUnseen> = HashMap::new();
        for (entity, alert) in &self.terminal_alerts {
            if let Some(tab_entity) = self.hierarchy.entity(entity) {
                let entry = alert_tabs.entry(tab_entity).or_default();
                entry.activity |= alert.activity;
                entry.silence |= alert.silence;
                entry.bell |= alert.bell;
            }
        }
        let ordered = match active_tab {
            Some(anchor) => self.hierarchy.siblings(anchor),
            None => Vec::new(),
        };
        let mut rows = Vec::new();
        for entity in ordered {
            let Ok((entity, tab, _, custom_name)) = self.tabs.get(entity) else {
                continue;
            };
            let page = self.active_stack(entity).and_then(|stack| self.page(stack));
            let (page_title, url, icon, bg_color) = match page {
                Some((metadata, identity)) => (
                    PagePresentation::title(&metadata, identity),
                    metadata.url,
                    metadata.icon,
                    metadata.bg_color,
                ),
                None => Default::default(),
            };
            let title = if custom_name && !tab.name.is_empty() {
                tab.name.clone()
            } else {
                page_title
            };
            let alerts = alert_tabs.get(&entity).copied().unwrap_or_default();
            rows.push(TabRow {
                id: entity.to_bits().to_string(),
                name: if tab.name.is_empty() {
                    "Tab".to_string()
                } else {
                    tab.name.clone()
                },
                is_active: Some(entity) == active_tab,
                bg_color,
                title,
                url,
                icon,
                is_done_unseen: done_tabs.contains(&entity),
                has_activity_unseen: alerts.activity,
                has_silence_unseen: alerts.silence,
                has_bell_unseen: alerts.bell,
            });
        }
        rows
    }
}

fn push(mut projection: LayoutProjection<TabListState>, tabs: TabProjectionData) {
    let Some(target) = projection.target() else {
        return;
    };
    let cef_e = target.entity;
    let payload = TabListState { tabs: tabs.rows() };
    let body = ron::ser::to_string(&payload).unwrap_or_default();
    if !projection.should_emit(target, body) {
        return;
    }
    projection
        .commands
        .trigger(UiStateWrite::<LayoutUiState>::from_event(cef_e, &payload));
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    use crate::pane::Pane;

    #[test]
    fn retiring_tabs_and_stacks_leave_navigation_immediately() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        let space = app.world_mut().spawn_empty().id();
        let tab = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt(2), ChildOf(space)))
            .id();
        let retiring_tab = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt(3), Retiring, ChildOf(space)))
            .id();
        let pane = app
            .world_mut()
            .spawn((Pane, LastActivatedAt(2), ChildOf(tab)))
            .id();
        let stack = app
            .world_mut()
            .spawn((Stack::default(), LastActivatedAt(2), ChildOf(pane)))
            .id();
        app.world_mut().spawn((
            Stack::default(),
            LastActivatedAt(3),
            Retiring,
            ChildOf(pane),
        ));

        let (active_tab, active_stack, rows) = app
            .world_mut()
            .run_system_once(move |projection: TabProjectionData| {
                (
                    projection.active_tab.get(),
                    projection.active_stack(tab),
                    projection.rows(),
                )
            })
            .unwrap();

        assert_eq!(active_tab, Some(tab));
        assert_eq!(active_stack, Some(stack));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, tab.to_bits().to_string());
        assert!(rows[0].is_active);
        assert_ne!(rows[0].id, retiring_tab.to_bits().to_string());
    }
}
