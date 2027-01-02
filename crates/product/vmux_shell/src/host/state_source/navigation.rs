use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::relationship::Relationship;
use ron::ser;
use vmux_api::VmuxRoute;
use vmux_contract::notify::{AgentDoneUnseen, TerminalAlertUnseen};
use vmux_ecs::page::HostHistory;
use vmux_ecs::{LastActivatedAt, PageIdentity, PageMetadata, UiStateWrite};
use vmux_git::{RepoInfoCache, RepoInfoSnapshot};

use crate::NavigationState;
use crate::cef::Browser;
use crate::event::{AddressParts, StackNavigationState, StackRow, TabListState, TabRow};
use crate::hosted_page::StackSurface;
use crate::pane::Zoomed;
use crate::presentation::Retiring;
use crate::projection::{LayoutUiProjectionSet, StackProjection};
use crate::stack::{ActiveTabParam, FocusedStack, LayoutFocus, LiveStack, Stack};
use crate::state::LayoutUiState;
use crate::tab::{Tab, TabCustomName, TabHierarchy};

use super::{LayoutProjection, PagePresentation};

pub(super) struct NavigationSourcePlugin;

impl Plugin for NavigationSourcePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (push_stacks, push_tabs).in_set(LayoutUiProjectionSet::Source),
        );
    }
}

#[derive(QueryData)]
struct BrowserNavData {
    entity: Entity,
    metadata: &'static PageMetadata,
    parent: &'static ChildOf,
    navigation: Option<&'static NavigationState>,
    history: Option<&'static HostHistory>,
    identity: Option<&'static PageIdentity>,
}

#[derive(QueryData)]
struct TabEntityData {
    tab: Option<&'static Tab>,
    custom_name: Has<TabCustomName>,
    is_stack: Has<Stack>,
    is_retiring: Has<Retiring>,
    is_browser: Has<Browser>,
    activated: Option<&'static LastActivatedAt>,
    metadata: Option<&'static PageMetadata>,
    identity: Option<&'static PageIdentity>,
    parent: Option<&'static ChildOf>,
}

impl
    From<(
        PageMetadata,
        Option<&PageIdentity>,
        bool,
        Option<&mut RepoInfoCache>,
    )> for StackRow
{
    fn from(
        (metadata, identity, is_active, mut repos): (
            PageMetadata,
            Option<&PageIdentity>,
            bool,
            Option<&mut RepoInfoCache>,
        ),
    ) -> Self {
        let title = PagePresentation::from((&metadata, identity)).title;
        let address = match vmux_path::FileUrl::try_from(&metadata.url)
            .and_then(PathBuf::try_from)
            .ok()
        {
            None if VmuxRoute::try_from(metadata.url.as_str()).is_ok() => {
                AddressParts::from(metadata.url.as_str())
            }
            None => AddressParts::from((metadata.url.as_str(), title.as_str())),
            Some(path) => {
                let dir = path
                    .is_dir()
                    .then_some(path.as_path())
                    .or_else(|| path.parent());
                if let Some(info) =
                    dir.and_then(|d| RepoInfoSnapshot::from((&mut repos.as_mut()?.store, d)).0)
                {
                    AddressParts::from((
                        path.as_path(),
                        info.repo_root.as_path(),
                        info.name.as_str(),
                        info.branch.as_str(),
                    ))
                } else {
                    let home = vmux_path::UserHome::try_from(())
                        .ok()
                        .map(PathBuf::from)
                        .unwrap_or_default();
                    AddressParts::from((path.as_path(), home.as_path()))
                }
            }
        };
        Self {
            address,
            title,
            url: metadata.url,
            icon: metadata.icon,
            is_active,
            bg_color: metadata.bg_color,
        }
    }
}

impl
    From<(
        Entity,
        &Tab,
        bool,
        bool,
        Option<(PageMetadata, Option<&PageIdentity>)>,
        bool,
        TerminalAlertUnseen,
    )> for TabRow
{
    fn from(
        (entity, tab, custom_name, is_active, page, is_done_unseen, alerts): (
            Entity,
            &Tab,
            bool,
            bool,
            Option<(PageMetadata, Option<&PageIdentity>)>,
            bool,
            TerminalAlertUnseen,
        ),
    ) -> Self {
        let (page_title, url, icon, bg_color) = match page {
            Some((metadata, identity)) => (
                PagePresentation::from((&metadata, identity)).title,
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
        Self {
            id: entity.to_bits().to_string(),
            name: if tab.name.is_empty() {
                "Tab".to_string()
            } else {
                tab.name.clone()
            },
            is_active,
            bg_color,
            title,
            url,
            icon,
            is_done_unseen,
            has_activity_unseen: alerts.activity,
            has_silence_unseen: alerts.silence,
            has_bell_unseen: alerts.bell,
        }
    }
}

fn push_stacks(
    mut projection: LayoutProjection<StackNavigationState>,
    focus: FocusedStack,
    surfaces: StackSurface,
    browsers: Query<BrowserNavData, With<Browser>>,
    stacks: Query<(&PageMetadata, Option<&HostHistory>), LiveStack>,
    nodes: Query<(Has<Zoomed>, Has<Retiring>, Option<&ChildOf>)>,
    mut repos: Option<Single<&mut RepoInfoCache>>,
) {
    let Some(target) = projection.target() else {
        return;
    };
    let (mut rows, mut can_go_back, mut can_go_forward, mut found) =
        (Vec::new(), false, false, false);
    if let Some(active_stack) = focus.live_stack() {
        let mut pending_rows = Vec::new();
        for browser in &browsers {
            let stack = browser.parent.get();
            let stack_node = nodes.get(stack).ok();
            if stack_node.is_some_and(|(_, retiring, _)| retiring)
                || !surfaces.is_current(stack, browser.entity)
                || stack_node
                    .and_then(|(_, _, parent)| parent)
                    .map(Relationship::get)
                    != focus.pane
            {
                continue;
            }
            let is_active = stack == active_stack;
            let stack_entry = is_active.then(|| stacks.get(stack).ok()).flatten();
            if is_active {
                found = true;
                let route_h =
                    stack_entry.and_then(|(m, h)| VmuxRoute::try_from(m.url.as_str()).ok().and(h));
                if let Some(history) = route_h.or(browser.history) {
                    can_go_back = history.cursor > 0;
                    can_go_forward = history.cursor + 1 < history.entries.len();
                } else if let Some(nav) = browser.navigation {
                    (can_go_back, can_go_forward) = (nav.can_go_back, nav.can_go_forward);
                }
            }
            let pending = stack_entry.map(|(m, _)| m);
            let page =
                PagePresentation::try_from((pending, Some(browser.metadata), browser.identity))
                    .unwrap_or_else(|()| {
                        PagePresentation::from((browser.metadata, browser.identity))
                    });
            pending_rows.push((page.metadata.clone(), page.identity.cloned(), is_active));
        }
        if !found
            && let Ok((metadata, history)) = stacks.get(active_stack)
            && !metadata.url.is_empty()
        {
            if let Some(h) = VmuxRoute::try_from(metadata.url.as_str()).ok().and(history) {
                (can_go_back, can_go_forward) = (h.cursor > 0, h.cursor + 1 < h.entries.len());
            }
            pending_rows.push((metadata.clone(), None, true));
        }
        for (metadata, identity, is_active) in pending_rows {
            let repo_cache = repos.as_mut().map(|cache| cache.bypass_change_detection());
            rows.push(StackRow::from((
                metadata,
                identity.as_ref(),
                is_active,
                repo_cache,
            )));
        }
    }
    let payload = StackNavigationState {
        stacks: rows,
        can_go_back,
        can_go_forward,
        is_zoomed: focus
            .tab
            .is_some_and(|tab| nodes.get(tab).is_ok_and(|(zoomed, _, _)| zoomed)),
    };
    let body = ser::to_string(&payload).unwrap_or_default();
    if !projection.should_emit(target, body) {
        return;
    }
    projection
        .commands
        .entity(target.entity)
        .insert(StackProjection(payload.clone()));
    projection
        .commands
        .trigger(UiStateWrite::<LayoutUiState>::from_event(
            target.entity,
            &payload,
        ));
}

fn push_tabs(
    mut projection: LayoutProjection<TabListState>,
    hierarchy: TabHierarchy,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    surfaces: StackSurface,
    entities: Query<TabEntityData>,
    alerts: Query<
        (Entity, Has<AgentDoneUnseen>, Option<&TerminalAlertUnseen>),
        Or<(With<AgentDoneUnseen>, With<TerminalAlertUnseen>)>,
    >,
) {
    let Some(target) = projection.target() else {
        return;
    };
    let active_tab = active_tab.get();
    let mut done_tabs = HashSet::new();
    let mut alert_tabs: HashMap<Entity, TerminalAlertUnseen> = HashMap::new();
    for (entity, done_unseen, terminal_alert) in &alerts {
        let Some(tab_entity) = hierarchy.entity(entity) else {
            continue;
        };
        if done_unseen {
            done_tabs.insert(tab_entity);
        }
        if let Some(alert) = terminal_alert {
            let entry = alert_tabs.entry(tab_entity).or_default();
            entry.activity |= alert.activity;
            entry.silence |= alert.silence;
            entry.bell |= alert.bell;
        }
    }
    let ordered = active_tab
        .map(|anchor| hierarchy.siblings(anchor))
        .unwrap_or_default();
    let mut rows = Vec::new();
    for entity in ordered {
        let Ok(tab_row) = entities.get(entity) else {
            continue;
        };
        let (Some(tab), false) = (tab_row.tab, tab_row.is_retiring) else {
            continue;
        };
        let mut selected: Option<(Entity, i64)> = None;
        for pane in focus.leaves(entity) {
            let Some(stack) = focus.stack(pane) else {
                continue;
            };
            let Ok(stack_row) = entities.get(stack) else {
                continue;
            };
            let (true, false, Some(timestamp)) = (
                stack_row.is_stack,
                stack_row.is_retiring,
                stack_row.activated,
            ) else {
                continue;
            };
            if selected.is_none_or(|(_, previous)| timestamp.0 >= previous) {
                selected = Some((stack, timestamp.0));
            }
        }
        let page = selected.and_then(|(stack, _)| {
            let presented = surfaces
                .current(stack)
                .and_then(|surface| entities.get(surface).ok())
                .filter(|row| {
                    row.is_browser && row.parent.is_some_and(|parent| parent.parent() == stack)
                });
            let pending = entities
                .get(stack)
                .ok()
                .filter(|row| row.is_stack)
                .and_then(|row| row.metadata);
            let presentation = PagePresentation::try_from((
                pending,
                presented.as_ref().and_then(|row| row.metadata),
                presented.as_ref().and_then(|row| row.identity),
            ))
            .ok()?;
            Some((presentation.metadata.clone(), presentation.identity))
        });
        rows.push(TabRow::from((
            entity,
            tab,
            tab_row.custom_name,
            Some(entity) == active_tab,
            page,
            done_tabs.contains(&entity),
            alert_tabs.get(&entity).copied().unwrap_or_default(),
        )));
    }
    let payload = TabListState { tabs: rows };
    let body = ser::to_string(&payload).unwrap_or_default();
    if !projection.should_emit(target, body) {
        return;
    }
    projection
        .commands
        .trigger(UiStateWrite::<LayoutUiState>::from_event(
            target.entity,
            &payload,
        ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::prelude::App;
    use bevy_window::prelude::Window;
    use vmux_cef::prelude::HostWindow;
    use vmux_ecs::Active;
    use vmux_ecs::page::PageReady;
    use vmux_ecs::ui::UiIpcReady;

    use crate::cef::LayoutCef;
    use crate::pane::Pane;
    use crate::state_source::LayoutStateSourcePlugin;

    #[test]
    fn retiring_tabs_and_stacks_leave_navigation_immediately() {
        #[derive(Resource, Default)]
        struct SeenTabs(Vec<TabRow>);

        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            LayoutStateSourcePlugin,
        ))
        .init_resource::<SeenTabs>()
        .add_observer(
            |write: On<UiStateWrite<LayoutUiState>>, mut seen: ResMut<SeenTabs>| {
                if let Some(tabs) = &write.update.tabs {
                    seen.0 = tabs.tabs.clone();
                }
            },
        );
        let window = app.world_mut().spawn((Window::default(), Active)).id();
        let root = app
            .world_mut()
            .spawn((HostWindow(window), crate::window::WindowHost(window)))
            .id();
        app.world_mut()
            .spawn((LayoutCef, PageReady {}, UiIpcReady, ChildOf(root)));
        let tab = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt(2), ChildOf(root)))
            .id();
        let retiring_tab = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt(3), Retiring, ChildOf(root)))
            .id();
        let pane = app
            .world_mut()
            .spawn((Pane, LastActivatedAt(2), ChildOf(tab)))
            .id();
        app.world_mut().spawn((
            Stack::default(),
            LastActivatedAt(2),
            ChildOf(pane),
            PageMetadata {
                title: "Live".into(),
                url: "vmux://live/".into(),
                ..Default::default()
            },
        ));
        app.world_mut().spawn((
            Stack::default(),
            LastActivatedAt(3),
            Retiring,
            ChildOf(pane),
            PageMetadata {
                title: "Retiring".into(),
                url: "vmux://retiring/".into(),
                ..Default::default()
            },
        ));

        app.update();

        let rows = &app.world().resource::<SeenTabs>().0;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, tab.to_bits().to_string());
        assert!(rows[0].is_active);
        assert_eq!(rows[0].title, "Live");
        assert_ne!(rows[0].id, retiring_tab.to_bits().to_string());
    }
}
