use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Selected;

#[cfg(feature = "dioxus")]
pub use components::{NavLink, Outlet};
pub use pattern::{RouteMatch, RouteMatchError, RouteMatchInput, RoutePattern, RouteSegment};
pub use router::{
    NavRouteState, NavigateBackRequest, NavigateForwardRequest, NavigateRequest, RouteChanged,
    RouteOutletStatus, RoutePreloadRequest, RoutePreloaded, RouterPlugin, RouterSet,
};

#[cfg(feature = "dioxus")]
pub mod components;
pub mod pattern;
pub mod router;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ApplyPhase {
    Tabs,
    Stack,
    Modal,
}

#[vmux_ecs::phantom_default]
pub struct NavigationPlugin<R>(PhantomData<fn() -> R>);

impl<R: Clone + PartialEq + Send + Sync + 'static> Plugin for NavigationPlugin<R> {
    fn build(&self, app: &mut App) {
        app.add_message::<DeclareTab<R>>()
            .add_message::<SelectTab>()
            .add_message::<PushRoute<R>>()
            .add_message::<GoBack>()
            .add_message::<PopToRoot>()
            .add_message::<PresentRoute<R>>()
            .add_message::<DismissModal>()
            .configure_sets(
                Update,
                (NavigationSet::Apply, NavigationSet::Project).chain(),
            )
            .configure_sets(
                Update,
                (ApplyPhase::Tabs, ApplyPhase::Stack, ApplyPhase::Modal)
                    .chain()
                    .in_set(NavigationSet::Apply),
            )
            .add_systems(
                Update,
                (declare_tabs::<R>, select_tab::<R>)
                    .chain()
                    .in_set(ApplyPhase::Tabs),
            )
            .add_systems(
                Update,
                (push_route::<R>, go_back::<R>, pop_to_root::<R>)
                    .chain()
                    .in_set(ApplyPhase::Stack),
            )
            .add_systems(
                Update,
                (present_route::<R>, dismiss_modal::<R>)
                    .chain()
                    .in_set(ApplyPhase::Modal),
            )
            .add_systems(Update, project_snapshot::<R>.in_set(NavigationSet::Project));
    }
}

#[vmux_ecs::system_set]
pub enum NavigationSet {
    Apply,
    Project,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Presentation {
    #[default]
    Card,
    Modal,
    FormSheet,
    FullScreenModal,
    TransparentModal,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct NavTab {
    pub id: String,
    pub order: u32,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresentedModal;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct NavDepth(pub usize);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Shows<R>(pub R);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct NavigationSnapshot<R> {
    pub active_tab: Option<String>,
    pub current: Option<R>,
    pub trail: Vec<R>,
    pub depth: usize,
    pub modal: Option<R>,
    pub modal_presentation: Option<Presentation>,
}

impl<R> Default for NavigationSnapshot<R> {
    fn default() -> Self {
        Self {
            active_tab: None,
            current: None,
            trail: Vec::new(),
            depth: 0,
            modal: None,
            modal_presentation: None,
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DeclareTab<R> {
    pub host: Option<Entity>,
    pub id: String,
    pub order: u32,
    pub root: R,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SelectTab {
    pub host: Option<Entity>,
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PushRoute<R> {
    pub host: Option<Entity>,
    pub route: R,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GoBack(pub Option<Entity>);

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PopToRoot(pub Option<Entity>);

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PresentRoute<R> {
    pub host: Option<Entity>,
    pub route: R,
    pub presentation: Presentation,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DismissModal(pub Option<Entity>);

fn declare_tabs<R: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<DeclareTab<R>>,
    hosts: Query<Entity, With<NavigationSnapshot<R>>>,
    existing: Query<(&ChildOf, &NavTab, Option<&Selected<NavTab>>)>,
    mut commands: Commands,
) {
    let mut selected_hosts: HashSet<Entity> = existing
        .iter()
        .filter_map(|(parent, _, selected)| selected.map(|_| parent.parent()))
        .collect();
    let mut known: HashSet<(Entity, String)> = existing
        .iter()
        .map(|(parent, tab, _)| (parent.parent(), tab.id.clone()))
        .collect();
    for request in requests.read() {
        let Some(host) = (match request.host {
            Some(entity) => hosts.contains(entity).then_some(entity),
            None => hosts.single().ok(),
        }) else {
            continue;
        };
        if !known.insert((host, request.id.clone())) {
            continue;
        }
        let tab = NavTab {
            id: request.id.clone(),
            order: request.order,
        };
        let tab_entity = if selected_hosts.insert(host) {
            commands
                .spawn((ChildOf(host), tab, Selected::<NavTab>::default()))
                .id()
        } else {
            commands.spawn((ChildOf(host), tab)).id()
        };
        commands.spawn((
            ChildOf(tab_entity),
            NavDepth(0),
            Shows(request.root.clone()),
        ));
    }
}

fn select_tab<R: Send + Sync + 'static>(
    mut requests: MessageReader<SelectTab>,
    hosts: Query<Entity, With<NavigationSnapshot<R>>>,
    tabs: Query<(Entity, &ChildOf, &NavTab, Option<&Selected<NavTab>>)>,
    mut commands: Commands,
) {
    let mut targets = HashMap::<Entity, Entity>::new();
    for request in requests.read() {
        let Some(host) = (match request.host {
            Some(entity) => hosts.contains(entity).then_some(entity),
            None => hosts.single().ok(),
        }) else {
            continue;
        };
        for (entity, parent, tab, _) in &tabs {
            if parent.parent() == host && tab.id == request.id {
                targets.insert(host, entity);
                break;
            }
        }
    }
    for (host, target) in targets {
        for (entity, parent, _, selected) in &tabs {
            if parent.parent() != host {
                continue;
            }
            if entity == target && selected.is_none() {
                commands
                    .entity(entity)
                    .insert(Selected::<NavTab>::default());
            } else if entity != target && selected.is_some() {
                commands.entity(entity).remove::<Selected<NavTab>>();
            }
        }
    }
}

fn push_route<R: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<PushRoute<R>>,
    hosts: Query<Entity, With<NavigationSnapshot<R>>>,
    selected_tabs: Query<(Entity, &ChildOf), (With<NavTab>, With<Selected<NavTab>>)>,
    screens: Query<(&ChildOf, &NavDepth), (With<Shows<R>>, Without<PresentedModal>)>,
    mut commands: Commands,
) {
    let mut max_depths = HashMap::<Entity, usize>::new();
    for request in requests.read() {
        let Some(host) = (match request.host {
            Some(entity) => hosts.contains(entity).then_some(entity),
            None => hosts.single().ok(),
        }) else {
            continue;
        };
        let Some((tab_entity, _)) = selected_tabs
            .iter()
            .find(|(_, parent)| parent.parent() == host)
        else {
            continue;
        };
        let next_depth = match max_depths.get(&tab_entity).copied() {
            Some(current) => current + 1,
            None => {
                let mut max_depth = None;
                for (child_of, depth) in &screens {
                    if child_of.parent() != tab_entity {
                        continue;
                    }
                    max_depth = Some(match max_depth {
                        Some(current) if current > depth.0 => current,
                        _ => depth.0,
                    });
                }
                match max_depth {
                    Some(current) => current + 1,
                    None => 0,
                }
            }
        };
        commands.spawn((
            ChildOf(tab_entity),
            NavDepth(next_depth),
            Shows(request.route.clone()),
        ));
        max_depths.insert(tab_entity, next_depth);
    }
}

fn go_back<R: Send + Sync + 'static>(
    mut requests: MessageReader<GoBack>,
    hosts: Query<Entity, With<NavigationSnapshot<R>>>,
    selected_tabs: Query<(Entity, &ChildOf), (With<NavTab>, With<Selected<NavTab>>)>,
    screens: Query<(Entity, &ChildOf, &NavDepth), (With<Shows<R>>, Without<PresentedModal>)>,
    mut commands: Commands,
) {
    let mut pops_by_host = HashMap::<Entity, usize>::new();
    for request in requests.read() {
        let host = match request.0 {
            Some(entity) => hosts.contains(entity).then_some(entity),
            None => hosts.single().ok(),
        };
        if let Some(host) = host {
            *pops_by_host.entry(host).or_default() += 1;
        }
    }
    for (host, pops) in pops_by_host {
        let Some((tab_entity, _)) = selected_tabs
            .iter()
            .find(|(_, parent)| parent.parent() == host)
        else {
            continue;
        };
        let mut stack = Vec::new();
        for (entity, child_of, depth) in &screens {
            if child_of.parent() == tab_entity && depth.0 > 0 {
                stack.push((depth.0, entity));
            }
        }
        stack.sort_by_key(|entry| Reverse(entry.0));
        for (_, entity) in stack.into_iter().take(pops) {
            commands.entity(entity).despawn();
        }
    }
}

fn pop_to_root<R: Send + Sync + 'static>(
    mut requests: MessageReader<PopToRoot>,
    hosts: Query<Entity, With<NavigationSnapshot<R>>>,
    selected_tabs: Query<(Entity, &ChildOf), (With<NavTab>, With<Selected<NavTab>>)>,
    screens: Query<(Entity, &ChildOf, &NavDepth), (With<Shows<R>>, Without<PresentedModal>)>,
    mut commands: Commands,
) {
    let mut target_hosts = HashSet::new();
    for request in requests.read() {
        let host = match request.0 {
            Some(entity) => hosts.contains(entity).then_some(entity),
            None => hosts.single().ok(),
        };
        if let Some(host) = host {
            target_hosts.insert(host);
        }
    }
    for host in target_hosts {
        let Some((tab_entity, _)) = selected_tabs
            .iter()
            .find(|(_, parent)| parent.parent() == host)
        else {
            continue;
        };
        for (entity, child_of, depth) in &screens {
            if child_of.parent() == tab_entity && depth.0 > 0 {
                commands.entity(entity).despawn();
            }
        }
    }
}

fn present_route<R: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<PresentRoute<R>>,
    hosts: Query<Entity, With<NavigationSnapshot<R>>>,
    modals: Query<(&ChildOf, &NavDepth), (With<PresentedModal>, With<Shows<R>>)>,
    mut commands: Commands,
) {
    let mut max_depths = HashMap::<Entity, usize>::new();
    for request in requests.read() {
        let Some(host) = (match request.host {
            Some(entity) => hosts.contains(entity).then_some(entity),
            None => hosts.single().ok(),
        }) else {
            continue;
        };
        let next_depth = match max_depths.get(&host).copied() {
            Some(current) => current + 1,
            None => {
                let mut max_depth = None;
                for (parent, depth) in &modals {
                    if parent.parent() != host {
                        continue;
                    }
                    max_depth = Some(match max_depth {
                        Some(current) if current > depth.0 => current,
                        _ => depth.0,
                    });
                }
                match max_depth {
                    Some(current) => current + 1,
                    None => 0,
                }
            }
        };
        commands.spawn((
            ChildOf(host),
            PresentedModal,
            NavDepth(next_depth),
            Shows(request.route.clone()),
            request.presentation,
        ));
        max_depths.insert(host, next_depth);
    }
}

fn dismiss_modal<R: Send + Sync + 'static>(
    mut requests: MessageReader<DismissModal>,
    hosts: Query<Entity, With<NavigationSnapshot<R>>>,
    modals: Query<(Entity, &ChildOf, &NavDepth), (With<PresentedModal>, With<Shows<R>>)>,
    mut commands: Commands,
) {
    let mut pops_by_host = HashMap::<Entity, usize>::new();
    for request in requests.read() {
        let host = match request.0 {
            Some(entity) => hosts.contains(entity).then_some(entity),
            None => hosts.single().ok(),
        };
        if let Some(host) = host {
            *pops_by_host.entry(host).or_default() += 1;
        }
    }
    for (host, pops) in pops_by_host {
        let mut stack = Vec::new();
        for (entity, parent, depth) in &modals {
            if parent.parent() == host {
                stack.push((depth.0, entity));
            }
        }
        stack.sort_by_key(|entry| Reverse(entry.0));
        for (_, entity) in stack.into_iter().take(pops) {
            commands.entity(entity).despawn();
        }
    }
}

fn project_snapshot<R: Clone + PartialEq + Send + Sync + 'static>(
    mut hosts: Query<(Entity, &mut NavigationSnapshot<R>)>,
    selected_tabs: Query<(Entity, &ChildOf, &NavTab), With<Selected<NavTab>>>,
    screens: Query<(&ChildOf, &NavDepth, &Shows<R>), Without<PresentedModal>>,
    modals: Query<(&ChildOf, &NavDepth, &Shows<R>, &Presentation), With<PresentedModal>>,
) {
    for (host, mut snapshot) in &mut hosts {
        let mut next = NavigationSnapshot::default();
        if let Some((tab_entity, _, tab)) = selected_tabs
            .iter()
            .find(|(_, parent, _)| parent.parent() == host)
        {
            next.active_tab = Some(tab.id.clone());
            let mut entries = Vec::new();
            for (child_of, depth, shows) in &screens {
                if child_of.parent() == tab_entity {
                    entries.push((depth.0, shows.0.clone()));
                }
            }
            entries.sort_by_key(|(depth, _)| *depth);
            if let Some((depth, current)) = entries.last() {
                next.depth = *depth;
                next.current = Some(current.clone());
            }
            next.trail = entries.into_iter().map(|(_, route)| route).collect();
        }
        let mut top_modal: Option<(usize, R, Presentation)> = None;
        for (parent, depth, shows, presentation) in &modals {
            if parent.parent() != host {
                continue;
            }
            let replace = match &top_modal {
                Some((current_depth, _, _)) => depth.0 >= *current_depth,
                None => true,
            };
            if replace {
                top_modal = Some((depth.0, shows.0.clone(), *presentation));
            }
        }
        if let Some((_, route, presentation)) = top_modal {
            next.modal = Some(route);
            next.modal_presentation = Some(presentation);
        }
        if *snapshot != next {
            *snapshot = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fmt;

    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    enum TestRoute {
        Home,
        Feed,
        Settings,
        Detail(u32),
        Composer,
        Picker,
        Preview,
    }

    impl fmt::Display for TestRoute {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::Home => f.write_str("Home"),
                Self::Feed => f.write_str("Feed"),
                Self::Settings => f.write_str("Settings"),
                Self::Detail(id) => write!(f, "Detail {id}"),
                Self::Composer => f.write_str("Composer"),
                Self::Picker => f.write_str("Picker"),
                Self::Preview => f.write_str("Preview"),
            }
        }
    }

    fn nav_app() -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins(NavigationPlugin::<TestRoute>::default());
        let host = app
            .world_mut()
            .spawn(NavigationSnapshot::<TestRoute>::default())
            .id();
        (app, host)
    }

    fn send<M: Message>(app: &mut App, message: M) {
        app.world_mut().resource_mut::<Messages<M>>().write(message);
    }

    fn declare(app: &mut App, id: &str, order: u32, root: TestRoute) {
        send(
            app,
            DeclareTab {
                host: None,
                id: id.into(),
                order,
                root,
            },
        );
    }

    fn select(app: &mut App, id: &str) {
        send(
            app,
            SelectTab {
                host: None,
                id: id.into(),
            },
        );
    }

    fn push(app: &mut App, route: TestRoute) {
        send(app, PushRoute { host: None, route });
    }

    fn present(app: &mut App, route: TestRoute, presentation: Presentation) {
        send(
            app,
            PresentRoute {
                host: None,
                route,
                presentation,
            },
        );
    }

    fn snapshot(app: &App, host: Entity) -> &NavigationSnapshot<TestRoute> {
        app.world()
            .get::<NavigationSnapshot<TestRoute>>(host)
            .unwrap()
    }

    #[test]
    fn declaring_multiple_tabs_auto_selects_first_and_ignores_duplicates() {
        let (mut app, host) = nav_app();
        declare(&mut app, "home", 0, TestRoute::Home);
        declare(&mut app, "feed", 1, TestRoute::Feed);
        declare(&mut app, "home", 99, TestRoute::Settings);
        app.update();

        let state = snapshot(&app, host);
        assert_eq!(state.active_tab.as_deref(), Some("home"));
        assert_eq!(state.current, Some(TestRoute::Home));
        assert_eq!(state.trail, vec![TestRoute::Home]);
        assert_eq!(state.depth, 0);
        assert_eq!(state.modal, None);
        assert_eq!(state.modal_presentation, None);
        assert_ne!(TestRoute::Home.to_string(), TestRoute::Feed.to_string());
        assert_eq!(Presentation::default(), Presentation::Card);

        let tab_count = app.world_mut().query::<&NavTab>().iter(app.world()).count();
        assert_eq!(tab_count, 2);
    }

    #[test]
    fn pushing_and_popping_cards_updates_snapshot_and_preserves_root() {
        let (mut app, host) = nav_app();
        declare(&mut app, "home", 0, TestRoute::Home);
        push(&mut app, TestRoute::Detail(1));
        push(&mut app, TestRoute::Detail(2));
        app.update();

        let state = snapshot(&app, host);
        assert_eq!(state.depth, 2);
        assert_eq!(state.current, Some(TestRoute::Detail(2)));
        assert_eq!(
            state.trail,
            vec![TestRoute::Home, TestRoute::Detail(1), TestRoute::Detail(2)]
        );

        send(&mut app, GoBack::default());
        app.update();
        let state = snapshot(&app, host);
        assert_eq!(state.depth, 1);
        assert_eq!(state.current, Some(TestRoute::Detail(1)));
        assert_eq!(state.trail, vec![TestRoute::Home, TestRoute::Detail(1)]);

        send(&mut app, GoBack::default());
        send(&mut app, GoBack::default());
        app.update();
        let state = snapshot(&app, host);
        assert_eq!(state.depth, 0);
        assert_eq!(state.current, Some(TestRoute::Home));
        assert_eq!(state.trail, vec![TestRoute::Home]);
    }

    #[test]
    fn switching_tabs_preserves_independent_stacks() {
        let (mut app, host) = nav_app();
        declare(&mut app, "home", 0, TestRoute::Home);
        declare(&mut app, "settings", 1, TestRoute::Settings);
        push(&mut app, TestRoute::Detail(10));
        app.update();

        select(&mut app, "settings");
        push(&mut app, TestRoute::Detail(20));
        push(&mut app, TestRoute::Detail(21));
        app.update();

        let state = snapshot(&app, host);
        assert_eq!(state.active_tab.as_deref(), Some("settings"));
        assert_eq!(state.depth, 2);
        assert_eq!(state.current, Some(TestRoute::Detail(21)));
        assert_eq!(
            state.trail,
            vec![
                TestRoute::Settings,
                TestRoute::Detail(20),
                TestRoute::Detail(21),
            ]
        );

        select(&mut app, "unknown");
        app.update();
        assert_eq!(snapshot(&app, host).active_tab.as_deref(), Some("settings"));

        select(&mut app, "home");
        app.update();
        let state = snapshot(&app, host);
        assert_eq!(state.active_tab.as_deref(), Some("home"));
        assert_eq!(state.depth, 1);
        assert_eq!(state.current, Some(TestRoute::Detail(10)));
        assert_eq!(state.trail, vec![TestRoute::Home, TestRoute::Detail(10)]);
    }

    #[test]
    fn pop_to_root_clears_pushed_cards_without_despawning_tab_root() {
        let (mut app, host) = nav_app();
        declare(&mut app, "feed", 0, TestRoute::Feed);
        push(&mut app, TestRoute::Detail(1));
        push(&mut app, TestRoute::Detail(2));
        app.update();
        assert_eq!(snapshot(&app, host).depth, 2);

        send(&mut app, PopToRoot::default());
        app.update();
        let state = snapshot(&app, host);
        assert_eq!(state.depth, 0);
        assert_eq!(state.current, Some(TestRoute::Feed));
        assert_eq!(state.trail, vec![TestRoute::Feed]);

        push(&mut app, TestRoute::Detail(3));
        app.update();
        let state = snapshot(&app, host);
        assert_eq!(state.depth, 1);
        assert_eq!(state.trail, vec![TestRoute::Feed, TestRoute::Detail(3)]);
    }

    #[test]
    fn stacked_modals_present_and_dismiss_without_disturbing_tab_stack() {
        let (mut app, host) = nav_app();
        declare(&mut app, "home", 0, TestRoute::Home);
        push(&mut app, TestRoute::Detail(7));
        present(&mut app, TestRoute::Composer, Presentation::Modal);
        present(&mut app, TestRoute::Picker, Presentation::FormSheet);
        present(&mut app, TestRoute::Preview, Presentation::FullScreenModal);
        app.update();

        let state = snapshot(&app, host);
        assert_eq!(state.current, Some(TestRoute::Detail(7)));
        assert_eq!(state.depth, 1);
        assert_eq!(state.trail, vec![TestRoute::Home, TestRoute::Detail(7)]);
        assert_eq!(state.modal, Some(TestRoute::Preview));
        assert_eq!(
            state.modal_presentation,
            Some(Presentation::FullScreenModal)
        );

        send(&mut app, DismissModal::default());
        app.update();
        let state = snapshot(&app, host);
        assert_eq!(state.modal, Some(TestRoute::Picker));
        assert_eq!(state.modal_presentation, Some(Presentation::FormSheet));
        assert_eq!(state.current, Some(TestRoute::Detail(7)));

        send(&mut app, DismissModal::default());
        app.update();
        let state = snapshot(&app, host);
        assert_eq!(state.modal, Some(TestRoute::Composer));
        assert_eq!(state.modal_presentation, Some(Presentation::Modal));

        send(&mut app, DismissModal::default());
        app.update();
        let state = snapshot(&app, host);
        assert_eq!(state.modal, None);
        assert_eq!(state.modal_presentation, None);
        assert_eq!(state.depth, 1);
        assert_eq!(state.current, Some(TestRoute::Detail(7)));
        assert_eq!(state.trail, vec![TestRoute::Home, TestRoute::Detail(7)]);
    }

    #[test]
    fn multiple_navigation_hosts_keep_independent_snapshots() {
        let mut app = App::new();
        app.add_plugins(NavigationPlugin::<TestRoute>::default());
        let first = app
            .world_mut()
            .spawn(NavigationSnapshot::<TestRoute>::default())
            .id();
        let second = app
            .world_mut()
            .spawn(NavigationSnapshot::<TestRoute>::default())
            .id();
        send(
            &mut app,
            DeclareTab {
                host: Some(first),
                id: "home".into(),
                order: 0,
                root: TestRoute::Home,
            },
        );
        send(
            &mut app,
            DeclareTab {
                host: Some(second),
                id: "feed".into(),
                order: 0,
                root: TestRoute::Feed,
            },
        );
        send(
            &mut app,
            PushRoute {
                host: Some(first),
                route: TestRoute::Detail(1),
            },
        );
        app.update();

        assert_eq!(snapshot(&app, first).current, Some(TestRoute::Detail(1)));
        assert_eq!(snapshot(&app, first).depth, 1);
        assert_eq!(snapshot(&app, second).current, Some(TestRoute::Feed));
        assert_eq!(snapshot(&app, second).depth, 0);
    }
}
