use std::cmp::Reverse;
use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

pub struct NavigationPlugin<R: Route>(PhantomData<fn() -> R>);

impl<R: Route> Default for NavigationPlugin<R> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<R: Route> Plugin for NavigationPlugin<R> {
    fn build(&self, app: &mut App) {
        app.init_resource::<NavigationSnapshot<R>>()
            .add_message::<DeclareTab<R>>()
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
            .add_systems(
                Update,
                (
                    declare_tabs::<R>,
                    select_tab,
                    push_route::<R>,
                    go_back::<R>,
                    pop_to_root::<R>,
                    present_route::<R>,
                    dismiss_modal::<R>,
                )
                    .chain()
                    .in_set(NavigationSet::Apply),
            )
            .add_systems(Update, project_snapshot::<R>.in_set(NavigationSet::Project));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NavigationSet {
    Apply,
    Project,
}

pub trait Route: Clone + PartialEq + Hash + Send + Sync + 'static {
    fn title(&self) -> String;

    fn key(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish()
    }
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

impl Presentation {
    pub fn pushes(self) -> bool {
        matches!(self, Self::Card)
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct NavTab {
    pub id: String,
    pub order: u32,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectedTab;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresentedModal;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct NavDepth(pub usize);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Shows<R: Route>(pub R);

#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct NavigationSnapshot<R: Route> {
    pub active_tab: Option<String>,
    pub current: Option<R>,
    pub trail: Vec<R>,
    pub depth: usize,
    pub modal: Option<R>,
    pub modal_presentation: Option<Presentation>,
}

impl<R: Route> Default for NavigationSnapshot<R> {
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
pub struct DeclareTab<R: Route> {
    pub id: String,
    pub order: u32,
    pub root: R,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SelectTab {
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PushRoute<R: Route> {
    pub route: R,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GoBack;

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PopToRoot;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PresentRoute<R: Route> {
    pub route: R,
    pub presentation: Presentation,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DismissModal;

fn declare_tabs<R: Route>(
    mut requests: MessageReader<DeclareTab<R>>,
    existing: Query<(&NavTab, Option<&SelectedTab>)>,
    mut commands: Commands,
) {
    let mut has_selected = existing.iter().any(|(_, selected)| selected.is_some());
    let mut known: HashSet<String> = existing.iter().map(|(tab, _)| tab.id.clone()).collect();
    for request in requests.read() {
        if !known.insert(request.id.clone()) {
            continue;
        }
        let tab = NavTab {
            id: request.id.clone(),
            order: request.order,
        };
        let tab_entity = if has_selected {
            commands.spawn(tab).id()
        } else {
            has_selected = true;
            commands.spawn((tab, SelectedTab)).id()
        };
        commands.spawn((
            ChildOf(tab_entity),
            NavDepth(0),
            Shows(request.root.clone()),
        ));
    }
}

fn select_tab(
    mut requests: MessageReader<SelectTab>,
    tabs: Query<(Entity, &NavTab, Option<&SelectedTab>)>,
    mut commands: Commands,
) {
    let mut target = None;
    for request in requests.read() {
        for (entity, tab, _) in &tabs {
            if tab.id == request.id {
                target = Some(entity);
                break;
            }
        }
    }
    let Some(target) = target else {
        return;
    };
    for (entity, _, selected) in &tabs {
        if entity == target && selected.is_none() {
            commands.entity(entity).insert(SelectedTab);
        } else if entity != target && selected.is_some() {
            commands.entity(entity).remove::<SelectedTab>();
        }
    }
}

#[allow(clippy::type_complexity)]
fn push_route<R: Route>(
    mut requests: MessageReader<PushRoute<R>>,
    selected_tab: Query<Entity, (With<NavTab>, With<SelectedTab>)>,
    screens: Query<(&ChildOf, &NavDepth), (With<Shows<R>>, Without<PresentedModal>)>,
    mut commands: Commands,
) {
    let Ok(tab_entity) = selected_tab.single() else {
        for _ in requests.read() {}
        return;
    };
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
    for request in requests.read() {
        let next_depth = match max_depth {
            Some(current) => current + 1,
            None => 0,
        };
        commands.spawn((
            ChildOf(tab_entity),
            NavDepth(next_depth),
            Shows(request.route.clone()),
        ));
        max_depth = Some(next_depth);
    }
}

#[allow(clippy::type_complexity)]
fn go_back<R: Route>(
    mut requests: MessageReader<GoBack>,
    selected_tab: Query<Entity, (With<NavTab>, With<SelectedTab>)>,
    screens: Query<(Entity, &ChildOf, &NavDepth), (With<Shows<R>>, Without<PresentedModal>)>,
    mut commands: Commands,
) {
    let pops = requests.read().count();
    if pops == 0 {
        return;
    }
    let Ok(tab_entity) = selected_tab.single() else {
        return;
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

#[allow(clippy::type_complexity)]
fn pop_to_root<R: Route>(
    mut requests: MessageReader<PopToRoot>,
    selected_tab: Query<Entity, (With<NavTab>, With<SelectedTab>)>,
    screens: Query<(Entity, &ChildOf, &NavDepth), (With<Shows<R>>, Without<PresentedModal>)>,
    mut commands: Commands,
) {
    if requests.read().next().is_none() {
        return;
    }
    let Ok(tab_entity) = selected_tab.single() else {
        return;
    };
    for (entity, child_of, depth) in &screens {
        if child_of.parent() == tab_entity && depth.0 > 0 {
            commands.entity(entity).despawn();
        }
    }
}

fn present_route<R: Route>(
    mut requests: MessageReader<PresentRoute<R>>,
    modals: Query<&NavDepth, (With<PresentedModal>, With<Shows<R>>)>,
    mut commands: Commands,
) {
    let mut max_depth = None;
    for depth in &modals {
        max_depth = Some(match max_depth {
            Some(current) if current > depth.0 => current,
            _ => depth.0,
        });
    }
    for request in requests.read() {
        let next_depth = match max_depth {
            Some(current) => current + 1,
            None => 0,
        };
        commands.spawn((
            PresentedModal,
            NavDepth(next_depth),
            Shows(request.route.clone()),
            request.presentation,
        ));
        max_depth = Some(next_depth);
    }
}

#[allow(clippy::type_complexity)]
fn dismiss_modal<R: Route>(
    mut requests: MessageReader<DismissModal>,
    modals: Query<(Entity, &NavDepth), (With<PresentedModal>, With<Shows<R>>)>,
    mut commands: Commands,
) {
    let pops = requests.read().count();
    if pops == 0 {
        return;
    }
    let mut stack = Vec::new();
    for (entity, depth) in &modals {
        stack.push((depth.0, entity));
    }
    stack.sort_by_key(|entry| Reverse(entry.0));
    for (_, entity) in stack.into_iter().take(pops) {
        commands.entity(entity).despawn();
    }
}

fn project_snapshot<R: Route>(
    selected_tab: Query<(Entity, &NavTab), With<SelectedTab>>,
    screens: Query<(&ChildOf, &NavDepth, &Shows<R>), Without<PresentedModal>>,
    modals: Query<(&NavDepth, &Shows<R>, &Presentation), With<PresentedModal>>,
    mut snapshot: ResMut<NavigationSnapshot<R>>,
) {
    let mut next = NavigationSnapshot::default();
    if let Ok((tab_entity, tab)) = selected_tab.single() {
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
    for (depth, shows, presentation) in &modals {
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

#[cfg(test)]
mod tests {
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

    impl Route for TestRoute {
        fn title(&self) -> String {
            match self {
                Self::Home => "Home".into(),
                Self::Feed => "Feed".into(),
                Self::Settings => "Settings".into(),
                Self::Detail(id) => format!("Detail {id}"),
                Self::Composer => "Composer".into(),
                Self::Picker => "Picker".into(),
                Self::Preview => "Preview".into(),
            }
        }
    }

    fn nav_app() -> App {
        let mut app = App::new();
        app.add_plugins(NavigationPlugin::<TestRoute>::default());
        app
    }

    fn send<M: Message>(app: &mut App, message: M) {
        app.world_mut().resource_mut::<Messages<M>>().write(message);
    }

    fn declare(app: &mut App, id: &str, order: u32, root: TestRoute) {
        send(
            app,
            DeclareTab {
                id: id.into(),
                order,
                root,
            },
        );
    }

    fn select(app: &mut App, id: &str) {
        send(app, SelectTab { id: id.into() });
    }

    fn push(app: &mut App, route: TestRoute) {
        send(app, PushRoute { route });
    }

    fn present(app: &mut App, route: TestRoute, presentation: Presentation) {
        send(
            app,
            PresentRoute {
                route,
                presentation,
            },
        );
    }

    fn snapshot(app: &App) -> &NavigationSnapshot<TestRoute> {
        app.world().resource::<NavigationSnapshot<TestRoute>>()
    }

    #[test]
    fn declaring_multiple_tabs_auto_selects_first_and_ignores_duplicates() {
        let mut app = nav_app();
        declare(&mut app, "home", 0, TestRoute::Home);
        declare(&mut app, "feed", 1, TestRoute::Feed);
        declare(&mut app, "home", 99, TestRoute::Settings);
        app.update();

        let state = snapshot(&app);
        assert_eq!(state.active_tab.as_deref(), Some("home"));
        assert_eq!(state.current, Some(TestRoute::Home));
        assert_eq!(state.trail, vec![TestRoute::Home]);
        assert_eq!(state.depth, 0);
        assert_eq!(state.modal, None);
        assert_eq!(state.modal_presentation, None);
        assert_ne!(TestRoute::Home.key(), TestRoute::Feed.key());
        assert!(Presentation::Card.pushes());
        assert!(!Presentation::Modal.pushes());

        let tab_count = app.world_mut().query::<&NavTab>().iter(app.world()).count();
        assert_eq!(tab_count, 2);
    }

    #[test]
    fn pushing_and_popping_cards_updates_snapshot_and_preserves_root() {
        let mut app = nav_app();
        declare(&mut app, "home", 0, TestRoute::Home);
        push(&mut app, TestRoute::Detail(1));
        push(&mut app, TestRoute::Detail(2));
        app.update();

        let state = snapshot(&app);
        assert_eq!(state.depth, 2);
        assert_eq!(state.current, Some(TestRoute::Detail(2)));
        assert_eq!(
            state.trail,
            vec![TestRoute::Home, TestRoute::Detail(1), TestRoute::Detail(2)]
        );

        send(&mut app, GoBack);
        app.update();
        let state = snapshot(&app);
        assert_eq!(state.depth, 1);
        assert_eq!(state.current, Some(TestRoute::Detail(1)));
        assert_eq!(state.trail, vec![TestRoute::Home, TestRoute::Detail(1)]);

        send(&mut app, GoBack);
        send(&mut app, GoBack);
        app.update();
        let state = snapshot(&app);
        assert_eq!(state.depth, 0);
        assert_eq!(state.current, Some(TestRoute::Home));
        assert_eq!(state.trail, vec![TestRoute::Home]);
    }

    #[test]
    fn switching_tabs_preserves_independent_stacks() {
        let mut app = nav_app();
        declare(&mut app, "home", 0, TestRoute::Home);
        declare(&mut app, "settings", 1, TestRoute::Settings);
        push(&mut app, TestRoute::Detail(10));
        app.update();

        select(&mut app, "settings");
        push(&mut app, TestRoute::Detail(20));
        push(&mut app, TestRoute::Detail(21));
        app.update();

        let state = snapshot(&app);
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
        assert_eq!(snapshot(&app).active_tab.as_deref(), Some("settings"));

        select(&mut app, "home");
        app.update();
        let state = snapshot(&app);
        assert_eq!(state.active_tab.as_deref(), Some("home"));
        assert_eq!(state.depth, 1);
        assert_eq!(state.current, Some(TestRoute::Detail(10)));
        assert_eq!(state.trail, vec![TestRoute::Home, TestRoute::Detail(10)]);
    }

    #[test]
    fn pop_to_root_clears_pushed_cards_without_despawning_tab_root() {
        let mut app = nav_app();
        declare(&mut app, "feed", 0, TestRoute::Feed);
        push(&mut app, TestRoute::Detail(1));
        push(&mut app, TestRoute::Detail(2));
        app.update();
        assert_eq!(snapshot(&app).depth, 2);

        send(&mut app, PopToRoot);
        app.update();
        let state = snapshot(&app);
        assert_eq!(state.depth, 0);
        assert_eq!(state.current, Some(TestRoute::Feed));
        assert_eq!(state.trail, vec![TestRoute::Feed]);

        push(&mut app, TestRoute::Detail(3));
        app.update();
        let state = snapshot(&app);
        assert_eq!(state.depth, 1);
        assert_eq!(state.trail, vec![TestRoute::Feed, TestRoute::Detail(3)]);
    }

    #[test]
    fn stacked_modals_present_and_dismiss_without_disturbing_tab_stack() {
        let mut app = nav_app();
        declare(&mut app, "home", 0, TestRoute::Home);
        push(&mut app, TestRoute::Detail(7));
        present(&mut app, TestRoute::Composer, Presentation::Modal);
        present(&mut app, TestRoute::Picker, Presentation::FormSheet);
        present(&mut app, TestRoute::Preview, Presentation::FullScreenModal);
        app.update();

        let state = snapshot(&app);
        assert_eq!(state.current, Some(TestRoute::Detail(7)));
        assert_eq!(state.depth, 1);
        assert_eq!(state.trail, vec![TestRoute::Home, TestRoute::Detail(7)]);
        assert_eq!(state.modal, Some(TestRoute::Preview));
        assert_eq!(
            state.modal_presentation,
            Some(Presentation::FullScreenModal)
        );

        send(&mut app, DismissModal);
        app.update();
        let state = snapshot(&app);
        assert_eq!(state.modal, Some(TestRoute::Picker));
        assert_eq!(state.modal_presentation, Some(Presentation::FormSheet));
        assert_eq!(state.current, Some(TestRoute::Detail(7)));

        send(&mut app, DismissModal);
        app.update();
        let state = snapshot(&app);
        assert_eq!(state.modal, Some(TestRoute::Composer));
        assert_eq!(state.modal_presentation, Some(Presentation::Modal));

        send(&mut app, DismissModal);
        app.update();
        let state = snapshot(&app);
        assert_eq!(state.modal, None);
        assert_eq!(state.modal_presentation, None);
        assert_eq!(state.depth, 1);
        assert_eq!(state.current, Some(TestRoute::Detail(7)));
        assert_eq!(state.trail, vec![TestRoute::Home, TestRoute::Detail(7)]);
    }
}
