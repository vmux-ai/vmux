use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_api::protocol::AgentCommandTool;
use vmux_contract::layout::LayoutContractPlugin;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::{Active, PageOpenRequest, PageOpenTarget};
use vmux_manifest::command::{CommandDefinition, CommandInvocation, CommandRuntimePlugin};
use vmux_manifest::manifest::FeatureManifest;

use crate::active_pane::{ActiveStack, FocusedStack, LocalActiveStackBundle, ProfileId};
use crate::host::command::LayoutRequestPlugin;
use crate::host::target::SiblingDirection;
use crate::pane::{Pane, PaneBundle, PaneSplit};
use crate::presentation::Retiring;
use crate::tab::{CloseTabRequest, Tab};

use super::super::focus::FocusPlugin;
use super::super::{
    ActiveTabParam, ComputeFocusSet, LayoutFocus, OpenCommandRequest, Stack, StackBundle,
    StackPlugin,
};
use super::{focused, test_settings};

struct StackNavigationFixture {
    app: App,
    tab: Entity,
    root: Entity,
}

impl StackNavigationFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_ecs::PrimitivesPlugin,
            CommandRuntimePlugin,
            LayoutContractPlugin,
            LayoutRequestPlugin,
            crate::space::SpaceLayoutPlugin,
            StackPlugin,
            crate::active_pane::ActivePanePlugin,
        ))
        .add_message::<CloseTabRequest>();
        app.world_mut().spawn(test_settings());
        let space = app
            .world_mut()
            .spawn((crate::space::Space, Active, LastActivatedAt(1)))
            .id();
        let tab = app
            .world_mut()
            .spawn((Tab::default(), Active, LastActivatedAt(1), ChildOf(space)))
            .id();
        let root = app
            .world_mut()
            .spawn((PaneBundle::default(), LastActivatedAt(1), ChildOf(tab)))
            .id();
        Self { app, tab, root }
    }

    fn pane(
        &mut self,
        parent: Entity,
        activated_at: i64,
        split: Option<crate::pane::PaneSplitDirection>,
    ) -> Entity {
        let pane = self
            .app
            .world_mut()
            .spawn((
                PaneBundle::default(),
                LastActivatedAt(activated_at),
                ChildOf(parent),
            ))
            .id();
        if let Some(direction) = split {
            self.app
                .world_mut()
                .entity_mut(pane)
                .insert(PaneSplit { direction });
        }
        pane
    }

    fn stack(&mut self, pane: Entity, activated_at: i64) -> Entity {
        self.app
            .world_mut()
            .spawn((
                StackBundle::default(),
                LastActivatedAt(activated_at),
                ChildOf(pane),
            ))
            .id()
    }

    fn navigate(&mut self, directions: &[SiblingDirection]) {
        for direction in directions {
            let command = match direction {
                SiblingDirection::Next => "stack_next",
                SiblingDirection::Previous => "stack_previous",
            };
            self.app
                .world_mut()
                .write_message(CommandInvocation::from((Entity::PLACEHOLDER, command)));
        }
        self.app.update();
    }

    fn selected(&mut self) -> ActiveStack {
        let mut profiles = self.app.world_mut().query::<(&ProfileId, &ActiveStack)>();
        for (profile, active) in profiles.iter(self.app.world()) {
            if profile.agent.is_none() {
                return *active;
            }
        }
        panic!("the production selection schedule creates the local profile");
    }
}

#[test]
fn stack_mcp_definitions_are_the_dispatchable_command_set() {
    let manifest: &'static FeatureManifest = crate::Feature::MANIFEST.into();
    let definitions = manifest
        .commands
        .iter()
        .cloned()
        .map(CommandDefinition::from)
        .collect::<Vec<_>>();
    let tools = definitions
        .iter()
        .filter_map(|definition| AgentCommandTool::try_from(definition).ok())
        .filter(|tool| {
            let invocation = CommandInvocation::from((Entity::PLACEHOLDER, &tool.name));
            OpenCommandRequest::try_from(&invocation).is_ok()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>(),
        ["open_in_new_stack"],
    );
    for tool in tools {
        let invocation = CommandInvocation::from((Entity::PLACEHOLDER, tool.name));
        assert!(OpenCommandRequest::try_from(&invocation).is_ok());
    }
}

#[test]
fn a_replacement_startup_page_is_selected_and_activated_in_the_creation_frame() {
    let mut fixture = StackNavigationFixture::new();
    let original = fixture.stack(fixture.root, 1);
    fixture.app.update();
    fixture.app.world_mut().entity_mut(original).despawn();
    fixture.app.update();
    let active = focused(&mut fixture.app);
    let stack = active
        .stack
        .expect("the empty pane selects its replacement page immediately");
    assert_eq!(active.tab, Some(fixture.tab));
    assert_eq!(active.pane, Some(fixture.root));
    assert_ne!(stack, original);
    assert!(fixture.app.world().get::<Active>(stack).is_some());
    let opened: Vec<_> = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect();
    assert!(opened.iter().any(
        |request| matches!(&request.target, PageOpenTarget::Stack(target) if *target == stack)
    ));
}

#[test]
fn stack_navigation_applies_every_request_in_a_single_frame() {
    let mut fixture = StackNavigationFixture::new();
    let first = fixture.stack(fixture.root, 3);
    let second = fixture.stack(fixture.root, 2);
    let third = fixture.stack(fixture.root, 1);
    fixture.app.update();
    assert_eq!(fixture.selected().stack, Some(first));

    fixture.navigate(&[SiblingDirection::Next, SiblingDirection::Next]);

    assert_eq!(fixture.selected().stack, Some(third));
    assert!(fixture.app.world().get::<Active>(third).is_some());
    assert!(fixture.app.world().get::<Active>(first).is_none());
    assert!(fixture.app.world().get::<Active>(second).is_none());

    fixture.navigate(&[SiblingDirection::Previous, SiblingDirection::Previous]);

    assert_eq!(fixture.selected().stack, Some(first));
}

#[test]
fn stack_navigation_skips_retiring_siblings() {
    let mut fixture = StackNavigationFixture::new();
    let first = fixture.stack(fixture.root, 3);
    let retiring = fixture.stack(fixture.root, 1);
    let next = fixture.stack(fixture.root, 2);
    fixture
        .app
        .world_mut()
        .entity_mut(retiring)
        .insert(Retiring);
    fixture.app.update();
    assert_eq!(fixture.selected().stack, Some(first));

    fixture.navigate(&[SiblingDirection::Next]);

    assert_eq!(fixture.selected().stack, Some(next));
    assert!(fixture.app.world().get::<Active>(next).is_some());
    assert!(fixture.app.world().get::<Active>(retiring).is_none());
}

#[test]
fn stack_navigation_activates_every_branch_of_a_nested_target_pane() {
    let mut fixture = StackNavigationFixture::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.root)
        .insert(PaneSplit {
            direction: crate::pane::PaneSplitDirection::Row,
        });
    let previous_pane = fixture.pane(fixture.root, 2, None);
    let branch = fixture.pane(
        fixture.root,
        1,
        Some(crate::pane::PaneSplitDirection::Column),
    );
    let target_pane = fixture.pane(branch, 2, None);
    let other_pane = fixture.pane(branch, 1, None);
    let previous = fixture.stack(previous_pane, 3);
    let target = fixture.stack(target_pane, 2);
    fixture.stack(other_pane, 1);
    fixture.app.update();
    assert_eq!(fixture.selected().stack, Some(previous));
    assert!(fixture.app.world().get::<Active>(branch).is_none());

    fixture.navigate(&[SiblingDirection::Next]);

    assert_eq!(
        fixture.selected(),
        ActiveStack {
            tab: Some(fixture.tab),
            pane: Some(target_pane),
            stack: Some(target),
        }
    );
    assert!(fixture.app.world().get::<Active>(branch).is_some());
    assert!(fixture.app.world().get::<Active>(target_pane).is_some());
    assert!(fixture.app.world().get::<Active>(previous_pane).is_none());
}

#[test]
fn every_stack_has_an_activation_timestamp() {
    let mut world = World::new();
    let stack = world.spawn(Stack::default()).id();

    assert!(world.get::<LastActivatedAt>(stack).is_some());
}

#[test]
fn focused_stack_not_rewritten_when_focus_is_stable() {
    #[derive(Resource, Default)]
    struct ChangeLog(Vec<bool>);

    fn probe(focused: FocusedStack, mut log: ResMut<ChangeLog>) {
        log.0.push(focused.is_changed());
    }

    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        FocusPlugin,
    ))
    .init_resource::<ChangeLog>()
    .add_systems(Update, probe.after(ComputeFocusSet));
    app.world_mut()
        .spawn(LocalActiveStackBundle::from(ActiveStack::default()));

    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(pane),
        ))
        .id();

    app.update();
    app.update();
    app.update();

    assert_eq!(
        focused(&mut app).stack,
        Some(stack),
        "focus should resolve to the only stack"
    );
    let log = &app.world().resource::<ChangeLog>().0;
    assert_eq!(
        log.last(),
        Some(&false),
        "FocusedStack rewritten on a stable frame; log={log:?}"
    );
}

#[test]
fn active_tab_param_picks_active_space_tab_not_global_max() {
    let mut app = App::new();
    let main = app.world_mut().spawn(crate::window::Main).id();
    let space_a = app
        .world_mut()
        .spawn((crate::space::Space, ChildOf(main)))
        .id();
    let _tab_a = app
        .world_mut()
        .spawn((
            Tab::default(),
            Active,
            LastActivatedAt(100),
            ChildOf(space_a),
        ))
        .id();
    let space_b = app
        .world_mut()
        .spawn((crate::space::Space, Active, ChildOf(main)))
        .id();
    let tab_b = app
        .world_mut()
        .spawn((Tab::default(), Active, LastActivatedAt(1), ChildOf(space_b)))
        .id();
    app.world_mut()
        .entity_mut(space_b)
        .insert(crate::space::CurrentSpace);

    let got = app
        .world_mut()
        .run_system_once(|param: ActiveTabParam| param.get())
        .unwrap();

    assert_eq!(got, Some(tab_b));
}

#[test]
fn active_tab_param_repairs_within_current_space() {
    let mut app = App::new();
    let main = app.world_mut().spawn(crate::window::Main).id();
    let space = app
        .world_mut()
        .spawn((
            crate::space::Space,
            crate::space::CurrentSpace,
            Active,
            ChildOf(main),
        ))
        .id();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(5), ChildOf(space)))
        .id();

    let got = app
        .world_mut()
        .run_system_once(|param: ActiveTabParam| param.get())
        .unwrap();

    assert_eq!(got, Some(tab));
}

#[test]
fn active_tab_param_never_falls_back_to_another_space() {
    let mut app = App::new();
    let main = app.world_mut().spawn(crate::window::Main).id();
    app.world_mut().spawn((
        crate::space::Space,
        crate::space::CurrentSpace,
        ChildOf(main),
    ));
    let other = app
        .world_mut()
        .spawn((crate::space::Space, ChildOf(main)))
        .id();
    app.world_mut()
        .spawn((Tab::default(), LastActivatedAt(100), ChildOf(other)));

    let got = app
        .world_mut()
        .run_system_once(|param: ActiveTabParam| param.get())
        .unwrap();

    assert_eq!(got, None);
}

#[test]
fn layout_focus_prefers_the_active_stack_over_newer_mru() {
    let mut app = App::new();
    let pane = app.world_mut().spawn(Pane).id();
    let active = app
        .world_mut()
        .spawn((Stack::default(), Active, LastActivatedAt(1), ChildOf(pane)))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt(100), ChildOf(pane)));

    let focused = app
        .world_mut()
        .run_system_once(move |focus: LayoutFocus| focus.stack(pane))
        .unwrap();

    assert_eq!(focused, Some(active));
}

#[test]
fn layout_focus_walks_the_active_pane_branch() {
    let mut app = App::new();
    let tab = app.world_mut().spawn(Tab::default()).id();
    let root = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: Default::default(),
            },
            ChildOf(tab),
        ))
        .id();
    let active = app
        .world_mut()
        .spawn((Pane, Active, LastActivatedAt(1), ChildOf(root)))
        .id();
    app.world_mut()
        .spawn((Pane, LastActivatedAt(100), ChildOf(root)));

    let focused = app
        .world_mut()
        .run_system_once(move |focus: LayoutFocus| focus.pane(tab))
        .unwrap();

    assert_eq!(focused, Some(active));
}
