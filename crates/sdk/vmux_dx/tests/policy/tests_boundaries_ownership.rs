use super::*;
use std::collections::BTreeSet;

#[test]
fn test_only_implementations_cannot_establish_production_owner_references() {
    for attribute in ["#[cfg(test)]", "#[cfg_attr(not(test), cfg(test))]"] {
        let source = format!(
            "#[derive(Message)] struct Received; struct Child; impl Plugin for Child {{ fn build(&self, app: &mut App) {{ app.add_message::<Received>(); }} }} struct Root; {attribute} impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_plugins(Child); }} }}"
        );
        let inventory = Inventory::fixture(&source);
        let mut boundary = Boundary::fixture(&inventory, "struct:Root");
        boundary.input = format!("ECS: {}", inventory.key("struct:Received"));
        boundary.output = "external: installed production plugin graph".into();
        assert!(!boundary.references(&inventory), "{attribute}");
        let source = format!(
            "enum Mode {{ Active }} #[derive(Component)] struct State; {attribute} impl State {{ fn accept(&self, mode: Mode) {{}} }} fn read(states: Query<&State>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }}"
        );
        let inventory = Inventory::fixture(&source);
        let mut policy = Policy::default();
        policy.values.push(ValueOwner {
            key: inventory.key("enum:Mode"),
            owner: inventory.key("struct:State"),
            lifetime: "one production state operation".into(),
        });
        assert!(
            !inventory.canonical(
                &inventory.entries[&policy.values[0].key],
                &policy,
                &mut BTreeSet::new()
            ),
            "{attribute}"
        );
    }
    let inventory = Inventory::fixture(
        "enum Mode { Active } #[derive(Component)] struct State; #[cfg(test)] mod helpers { impl super::State { fn accept(&self, mode: super::Mode) {} } } fn read(states: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    );
    let mut policy = Policy::default();
    policy.values.push(ValueOwner {
        key: inventory.key("enum:Mode"),
        owner: inventory.key("struct:State"),
        lifetime: "one production state operation".into(),
    });
    assert!(!inventory.canonical(
        &inventory.entries[&policy.values[0].key],
        &policy,
        &mut BTreeSet::new()
    ));
}

#[test]
fn generic_plugin_arguments_do_not_install_their_phantom_parameters() {
    let inventory = Inventory::fixture(
        "#[derive(Message)] struct Received; struct Child; impl Plugin for Child { fn build(&self, app: &mut App) { app.add_message::<Received>(); } } struct Wrapper<T>(PhantomData<T>); impl<T> Plugin for Wrapper<T> { fn build(&self, app: &mut App) {} } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_plugins(Wrapper::<Child>(PhantomData)); } }",
    );
    let mut boundary = Boundary::fixture(&inventory, "struct:Root");
    boundary.input = format!("ECS: {}", inventory.key("struct:Received"));
    boundary.output = "external: installed production plugin graph".into();
    assert!(!boundary.references(&inventory));
}

#[test]
fn contract_macros_resolve_imports_after_all_local_shadows_are_known() {
    for source in [
        "mod vmux_macro { pub use other_macros::string_id; } use vmux_macro::string_id; #[string_id] struct Id { registry: Vec<String> }",
        "use vmux_macro::string_id; #[string_id] struct Id { registry: Vec<String> } mod vmux_macro { pub use other_macros::string_id; }",
        "#[vmux_macro::string_id] struct Id { registry: Vec<String> } mod vmux_macro { pub use other_macros::string_id; }",
    ] {
        let inventory = Inventory::fixture(source);
        assert!(!inventory.canonical(
            &inventory.entries[&inventory.key("struct:Id")],
            &Policy::default(),
            &mut BTreeSet::new()
        ));
    }
    let inventory = Inventory::fixture(
        "use vmux_macro::string_id as native_id; #[native_id] struct Id(String);",
    );
    assert!(inventory.canonical(
        &inventory.entries[&inventory.key("struct:Id")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn service_message_attributes_prove_only_registered_messages_with_owned_fields() {
    for (source, expected) in [
        (
            "#[vmux_api::service_message(Ready)] struct Received { value: u64 } fn receive(messages: MessageReader<Received>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_service_message::<Received>().add_systems(Update, receive); } }",
            true,
        ),
        (
            "use vmux_api::service_message as incoming; #[incoming(Ready)] struct Received { value: u64 } fn receive(messages: MessageReader<Received>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, receive); } }",
            true,
        ),
        (
            "#[vmux_api::service_message(Ready)] struct Received { value: u64 }",
            false,
        ),
        (
            "struct Domain { rows: Vec<String> } #[vmux_api::service_message(Ready)] struct Received { value: Domain } fn receive(messages: MessageReader<Received>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, receive); } }",
            false,
        ),
        (
            "mod vmux_api { pub use unrelated::service_message; } #[vmux_api::service_message(Ready)] struct Received { value: u64 } fn receive(messages: MessageReader<Received>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, receive); } }",
            false,
        ),
    ] {
        let inventory = Inventory::fixture(source);
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("struct:Received")],
                &Policy::default(),
                &mut BTreeSet::new(),
            ),
            expected,
            "{source}",
        );
    }
}

#[test]
fn query_aliases_borrow_exact_frozen_components_without_approving_plain_models() {
    for (target, expected) in [("LegacyState", true), ("Model", false), ("Copy", false)] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_ecs::prelude::*; struct Model {{ value: String }} #[derive(Component)] struct LegacyState {{ model: Model }} #[derive(Component)] struct Copy {{ model: Model }} type Borrowed<'w,'s> = Query<'w,'s,&'static {target}>; fn read(state: Borrowed) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }}"
        ));
        let mut policy = Policy {
            revision: FROZEN_REVISION.into(),
            ..Policy::default()
        };
        for name in ["struct:Model", "struct:LegacyState"] {
            let key = inventory.key(name);
            policy.legacy.push(Legacy {
                fingerprint: inventory.entries[&key].fingerprint.clone(),
                key,
                issue: "VMX-253".into(),
            });
        }
        let read = &inventory.entries[&inventory.key("fn:read")];
        assert_eq!(
            inventory.canonical(read, &policy, &mut BTreeSet::new()),
            expected,
            "{target}"
        );
        policy.legacy[1].fingerprint = "0000000000000000".into();
        assert!(!inventory.canonical(read, &policy, &mut BTreeSet::new()));
    }
}

#[test]
fn timezone_values_do_not_masquerade_as_local_system_state() {
    let inventory = Inventory::fixture(
        "#[derive(Component)] struct State; impl State { fn timestamp(&self) { let timezone = &external_tz::Local; } } fn read(state: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    );
    assert!(inventory.canonical(
        &inventory.entries[&inventory.key("impl:State")],
        &Policy::default(),
        &mut BTreeSet::new(),
    ));
    let local = Inventory::fixture(
        "fn read(state: Local<u64>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    );
    assert!(!local.canonical(
        &local.entries[&local.key("fn:read")],
        &Policy::default(),
        &mut BTreeSet::new(),
    ));
}

#[test]
fn system_state_constructors_require_the_bevy_binding() {
    for (source, expected) in [
        (
            "use bevy_ecs::system::SystemState as Capture; #[derive(Component)] struct State; #[derive(SystemParam)] struct Params { state: Query<&State> } fn read(world: &mut World) { let mut state = Capture::<Params>::new(world); state.get_mut(world); } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            true,
        ),
        (
            "struct SystemState<T>(PhantomData<T>); #[derive(Component)] struct State; #[derive(SystemParam)] struct Params { state: Query<&State> } fn read(world: &mut World) { let mut state = SystemState::<Params>::new(world); state.get_mut(world); } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            false,
        ),
    ] {
        let inventory = Inventory::fixture(source);
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("struct:State")],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected
        );
    }
}

#[test]
fn cached_exclusive_system_parameters_require_registered_bevy_ownership() {
    for (binding, registration, expected) in [
        (
            "use bevy_ecs::system::SystemState;",
            "app.add_systems(Update, read);",
            true,
        ),
        (
            "use bevy_ecs::system::SystemState as Cached;",
            "app.add_systems(Update, read);",
            true,
        ),
        (
            "struct SystemState<T>(PhantomData<T>);",
            "app.add_systems(Update, read);",
            false,
        ),
        ("use bevy_ecs::system::SystemState;", "", false),
    ] {
        let parameter = if binding.contains("as Cached") {
            "Cached"
        } else {
            "SystemState"
        };
        let inventory = Inventory::fixture(&format!(
            "use bevy_ecs::prelude::*; {binding} #[derive(Component)] struct State; #[derive(Resource)] struct Settings; fn read(world: &mut World, cached: &mut {parameter}<(Query<&State>, Res<Settings>)>) {{ let _ = cached.get(world); }} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ {registration} }} }}"
        ));
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("fn:read")],
                &Policy::default(),
                &mut BTreeSet::new(),
            ),
            expected,
            "{binding} {registration}"
        );
    }
}

#[test]
fn production_configuration_keeps_unknown_platform_and_feature_branches() {
    for (condition, expected) in [
        ("not(feature = \"host\")", true),
        ("not(target_os = \"ios\")", true),
        ("any(test, feature = \"host\")", true),
        ("all(test, feature = \"host\")", false),
        ("not(not(test))", false),
        ("any()", false),
        ("all()", true),
    ] {
        let source = format!(
            "#[derive(Component)] struct State; #[cfg({condition})] fn read(state: Query<&State>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }}"
        );
        let inventory = Inventory::fixture(&source);
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("struct:State")],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected,
            "{condition}"
        );
    }
}

#[test]
fn opaque_owned_modules_cannot_be_reclassified_as_foreign_types() {
    let mut inventory = Inventory::default();
    inventory.source("crates/sample/src/lib.rs", "#[path=\"elsewhere.rs\"] mod adapter; mod unrelated { struct Commands; } #[derive(Component)] struct State { commands: adapter::Commands } fn read(states: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }");
    inventory.source(
        "crates/sample/src/elsewhere.rs",
        "pub struct Commands { registry: Vec<String> }",
    );
    inventory.resolve_usage();
    assert!(!inventory.canonical(
        &inventory.entries[&inventory.key("struct:State")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn foreign_framework_names_do_not_borrow_unrelated_local_declarations() {
    for (source, expected) in [
        (
            "use bevy_ecs::prelude::*; mod other { pub struct Commands { registry: Vec<String> } } #[derive(Component)] struct State; fn read(commands: Commands, states: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            true,
        ),
        (
            "use bevy_ecs::prelude::*; struct Commands { registry: Vec<String> } #[derive(Component)] struct State; fn read(commands: Commands, states: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            false,
        ),
        (
            "use bevy_ecs::prelude::*; use crate::one::*; use crate::two::*; mod one { pub struct Commands { registry: Vec<String> } } mod two { pub struct Commands { registry: Vec<String> } } #[derive(Component)] struct State; fn read(commands: Commands, states: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            false,
        ),
    ] {
        let inventory = Inventory::fixture(source);
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("fn:read")],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected
        );
    }
}

#[test]
fn component_constructors_and_schedule_sets_require_production_registration() {
    let inventory = Inventory::fixture(
        "#[derive(Component)] struct State; #[derive(SystemSet)] struct Ready; fn start(mut commands: Commands) { commands.spawn(State::new()); } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.configure_sets(Update, Ready); app.add_systems(Update, start); } }",
    );
    for name in ["struct:State", "struct:Ready"] {
        assert!(inventory.canonical(
            &inventory.entries[&inventory.key(name)],
            &Policy::default(),
            &mut BTreeSet::new()
        ));
    }
    let inventory = Inventory::fixture(
        "#[derive(Component)] struct State; #[derive(SystemSet)] struct Ready; fn start(mut commands: Commands) { commands.spawn(State::new()); } fn install(app: &mut App) { app.configure_sets(Update, Ready); app.add_systems(Update, start); }",
    );
    for name in ["struct:State", "struct:Ready"] {
        assert!(!inventory.canonical(
            &inventory.entries[&inventory.key(name)],
            &Policy::default(),
            &mut BTreeSet::new()
        ));
    }
}

#[test]
fn adapter_helpers_require_a_current_connected_parent_boundary() {
    let inventory = Inventory::fixture(
        "#[derive(Message)] struct Received; struct Decoder; impl Decoder { fn decode(&self) -> Received { Frame::read(); Received } } struct Frame; impl Frame { fn read() { Decoder::decode(); } } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Received>(); } }",
    );
    let mut parent = Boundary::fixture(&inventory, "struct:Decoder");
    parent.input = "external: bounded native byte stream".into();
    parent.output = format!("ECS: {}", inventory.key("struct:Received"));
    let mut helper = Boundary::fixture(&inventory, "struct:Frame");
    helper.input = parent.input.clone();
    helper.output = parent.output.clone();
    helper.owner = Some(parent.key.clone());
    let mut policy = Policy::default();
    assert!(!helper.references_from(&inventory, &policy, &mut BTreeSet::new()));
    policy.boundaries.push(parent.clone());
    assert!(helper.references_from(&inventory, &policy, &mut BTreeSet::new()));
    policy.boundaries[0].fingerprint = "stale".into();
    assert!(!helper.references_from(&inventory, &policy, &mut BTreeSet::new()));
    policy.boundaries[0] = parent;
    policy.boundaries[0].owner = Some(helper.key.clone());
    policy.boundaries.push(helper.clone());
    assert!(!helper.references_from(&inventory, &policy, &mut BTreeSet::new()));
}

#[test]
fn plugin_boundaries_follow_only_production_composition_to_canonical_endpoints() {
    for (body, expected) in [
        ("app.add_plugins(Child);", true),
        ("app.add_plugins(Child::default());", true),
        ("let child = PhantomData::<Child>;", false),
        ("#[cfg(test)] { app.add_plugins(Child); }", false),
    ] {
        let source = format!(
            "#[derive(Message)] struct Received; struct Child; impl Plugin for Child {{ fn build(&self, app: &mut App) {{ app.add_message::<Received>(); }} }} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ {body} }} }}"
        );
        let inventory = Inventory::fixture(&source);
        let mut boundary = Boundary::fixture(&inventory, "struct:Root");
        boundary.input = format!("ECS: {}", inventory.key("struct:Received"));
        boundary.output = "external: installed production plugin graph".into();
        assert_eq!(boundary.references(&inventory), expected);
    }
    let inventory = Inventory::fixture(
        "#[derive(Message)] struct Received; struct First; impl Plugin for First { fn build(&self, app: &mut App) { app.add_plugins(Second); } } struct Second; impl Plugin for Second { fn build(&self, app: &mut App) { app.add_plugins(First); } }",
    );
    let mut boundary = Boundary::fixture(&inventory, "struct:First");
    boundary.input = format!("ECS: {}", inventory.key("struct:Received"));
    boundary.output = "external: installed production plugin graph".into();
    assert!(!boundary.references(&inventory));
}

#[test]
fn boundary_inputs_follow_only_their_plugins_actual_production_registrations() {
    let prefix = "use bevy_ecs::prelude::*; use bevy_app::{App, Plugin}; #[derive(Component)] struct State; fn render(states: Query<&State>) {} struct Root;";
    for (body, expected) in [
        ("app.add_systems(Update, render);", true),
        ("app.add_systems(Update, (render,).chain());", true),
        ("let unused = render;", false),
        ("app.add_systems(Update, other.after(render));", false),
        ("app.add_systems(Update, other.run_if(render));", false),
        ("#[cfg(test)] app.add_systems(Update, render);", false),
        ("#[cfg(any())] app.add_systems(Update, render);", false),
        (
            "let unused = || { app.add_systems(Update, render); };",
            false,
        ),
        (
            "let unused = async { app.add_systems(Update, render); };",
            false,
        ),
        ("let unused = install;", false),
        ("if false { app.add_systems(Update, render); }", false),
        (
            "let mut fake = FakeApp; fake.add_systems(Update, render);",
            false,
        ),
    ] {
        let source = format!(
            "{prefix} fn other() {{}} fn install(app: &mut App) {{ app.add_systems(Update, render); }} struct Other; impl Plugin for Other {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, render); }} }} struct FakeApp; impl FakeApp {{ fn add_systems<T, S>(&mut self, schedule: T, system: S) {{}} }} impl Plugin for Root {{ fn build(&self, app: &mut App) {{ {body} }} }}"
        );
        let inventory = Inventory::fixture(&source);
        let key = inventory.key("struct:Root");
        let mut boundary = Boundary::fixture(&inventory, &key);
        boundary.input = format!("ECS: {}", inventory.key("struct:State"));
        boundary.output = "external: registered renderer".into();
        assert_eq!(boundary.references(&inventory), expected, "{body}");
    }
}

#[test]
fn boundary_inputs_reach_typed_queries_without_traversing_owned_models() {
    let prefix = "use bevy_ecs::prelude::*; use bevy_app::{App, Plugin}; #[derive(Component)] struct State; #[derive(Component)] struct OtherState;";
    for (definition, expected) in [
        (
            "type Rows<'w, 's> = Query<'w, 's, &'static State>; #[derive(SystemParam)] struct Inner<'w, 's> { rows: Rows<'w, 's> } #[derive(SystemParam)] struct Params<'w, 's> { inner: Inner<'w, 's> }",
            true,
        ),
        (
            "#[derive(SystemParam)] struct Params<'w, 's> { rows: Query<'w, 's, Entity, With<State>> }",
            true,
        ),
        (
            "#[derive(SystemParam)] struct Params<'w, 's> { rows: Query<'w, 's, Ref<'static, State>> }",
            true,
        ),
        (
            "#[derive(Resource)] struct Holder { owned: State } #[derive(SystemParam)] struct Params<'w> { holder: Res<'w, Holder> }",
            false,
        ),
        (
            "#[derive(SystemParam)] struct Params<'s> { owned: Local<'s, State> }",
            false,
        ),
        (
            "mod fake { pub struct Query<T>(std::marker::PhantomData<T>); } type Rows = fake::Query<State>; #[derive(SystemParam)] struct Params { rows: Rows }",
            false,
        ),
        (
            "struct Plain { owned: State } #[derive(SystemParam)] struct Params { owned: Plain }",
            false,
        ),
        (
            "#[derive(SystemParam)] struct Params<'w, 's> { rows: Query<'w, 's, &'static OtherState>, owned: State }",
            false,
        ),
        (
            "#[derive(SystemParam)] struct Params<'w, 's> { rows: Query<'w, 's, State> }",
            false,
        ),
        (
            "type Owned = (State,); #[derive(SystemParam)] struct Params<'w, 's> { rows: Query<'w, 's, Owned> }",
            false,
        ),
        (
            "#[derive(SystemParam)] struct Params<'w, 's> { #[cfg(test)] rows: Query<'w, 's, &'static State>, other: Query<'w, 's, &'static OtherState> }",
            false,
        ),
        (
            "#[derive(SystemParam)] struct Params<'w, 's> { #[cfg(any())] rows: Query<'w, 's, &'static State>, other: Query<'w, 's, &'static OtherState> }",
            false,
        ),
    ] {
        let source = format!(
            "{prefix} {definition} fn render(params: Params) {{}} fn prove(states: Query<&State>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, (render, prove)); }} }}"
        );
        let inventory = Inventory::fixture(&source);
        let key = inventory.key("fn:render");
        let mut boundary = Boundary::fixture(&inventory, &key);
        boundary.input = format!("ECS: {}", inventory.key("struct:State"));
        boundary.output = "external: one-way renderer output".into();
        assert_eq!(boundary.references(&inventory), expected, "{definition}");
    }
}

#[test]
fn boundary_inputs_follow_production_system_state_and_actual_observer_registration() {
    let source = "use bevy_ecs::prelude::*; use bevy_app::{App, Plugin}; use bevy_ecs::system::SystemState; #[derive(Component)] struct State; #[derive(EntityEvent)] struct Changed { #[event_target] entity: Entity } #[derive(SystemParam)] struct Params<'w, 's> { states: Query<'w, 's, &'static State> } fn render(world: &mut World) { let mut state = SystemState::<Params>::new(world); state.get_mut(world); } fn observe(event: On<Changed>, states: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, render).add_observer(observe); } }";
    let inventory = Inventory::fixture(source);
    for suffix in ["fn:render", "struct:Root"] {
        let key = inventory.key(suffix);
        let mut boundary = Boundary::fixture(&inventory, &key);
        boundary.input = format!("ECS: {}", inventory.key("struct:State"));
        boundary.output = "external: registered one-way render effect".into();
        assert!(boundary.references(&inventory), "{suffix}");
    }
}

#[test]
fn registered_exclusive_systems_reach_nested_query_parameters() {
    for source in [
        "use bevy_ecs::system::SystemState; #[derive(Component)] struct State { value: u32 } #[derive(SystemParam)] struct Inner { states: Query<&State> } #[derive(SystemParam)] struct Outer { inner: Inner } fn read(world: &mut World) { let mut state = SystemState::<Outer>::new(world); state.get_mut(world); } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
        "#[derive(Component)] struct State { value: u32 } #[derive(SystemParam)] struct Inner { states: Query<&State> } #[derive(SystemParam)] struct Outer { inner: Inner } fn read(outer: Outer) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    ] {
        let inventory = Inventory::fixture(source);
        for name in ["struct:State", "struct:Inner", "struct:Outer", "fn:read"] {
            assert!(
                inventory.canonical(
                    &inventory.entries[&inventory.key(name)],
                    &Policy::default(),
                    &mut BTreeSet::new()
                ),
                "{name}"
            );
        }
    }
    for source in [
        "#[derive(Component)] struct State { value: u32 } #[derive(SystemParam)] struct Inner { states: Query<&State> } fn read(world: &mut World) { let state = SystemState::<Inner>::new(world); }",
        "#[derive(Component)] struct State { value: u32 } #[derive(SystemParam)] struct Inner { states: Query<&State> } #[cfg(test)] fn read(world: &mut World) { let state = SystemState::<Inner>::new(world); } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
        "#[derive(Component)] struct State { value: u32 } #[derive(Component)] struct Wrapper { state: State } fn read(wrappers: Query<&Wrapper>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    ] {
        let inventory = Inventory::fixture(source);
        assert!(!inventory.canonical(
            &inventory.entries[&inventory.key("struct:State")],
            &Policy::default(),
            &mut BTreeSet::new()
        ));
    }
}

#[test]
fn production_conditional_derives_and_imported_contracts_preserve_type_ownership() {
    let inventory = Inventory::fixture(
        "#[cfg_attr(feature = \"bevy\", derive(Component))] struct Id(String); fn read(ids: Query<&Id>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    );
    assert!(inventory.canonical(
        &inventory.entries[&inventory.key("struct:Id")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    let inventory = Inventory::fixture(
        "#[cfg_attr(test, derive(Component))] struct Id(String); fn read(ids: Query<&Id>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    );
    assert!(!inventory.canonical(
        &inventory.entries[&inventory.key("struct:Id")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    for (source, expected) in [
        (
            "use vmux_macro::string_id; #[string_id] struct Id(String);",
            true,
        ),
        (
            "use local::string_id; #[string_id] struct Id(String);",
            false,
        ),
    ] {
        let inventory = Inventory::fixture(source);
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("struct:Id")],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected
        );
    }
}

#[test]
fn method_owned_values_compare_qualified_declaration_identity() {
    let inventory = Inventory::fixture(
        "mod one { pub enum Mode { Active } } mod two { pub enum Mode { Active } } #[derive(Component)] struct Marker; #[derive(SystemParam)] struct State { markers: Query<&Marker> } impl State { fn accept(&self, mode: one::Mode) {} } fn read(state: State) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    );
    let mut policy = Policy::default();
    policy.values.push(ValueOwner {
        key: inventory.key("one|enum:Mode"),
        owner: inventory.key("struct:State"),
        lifetime: "one synchronous canonical capability operation".into(),
    });
    assert!(inventory.canonical(
        &inventory.entries[&policy.values[0].key],
        &policy,
        &mut BTreeSet::new()
    ));
    policy.values[0].key = inventory.key("two|enum:Mode");
    assert!(!inventory.canonical(
        &inventory.entries[&policy.values[0].key],
        &policy,
        &mut BTreeSet::new()
    ));
}

#[test]
fn owned_values_require_an_actual_canonical_field_or_operation_reference() {
    let inventory = Inventory::fixture(
        "#[derive(Component)] struct State { mode: Mode } enum Mode { Active, Idle } fn read(states: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    );
    let mut policy = Policy::default();
    for key in ["struct:Root", "impl:Plugin for Root"] {
        policy.boundaries.push(Boundary::fixture(&inventory, key));
    }
    policy.values.push(ValueOwner {
        key: inventory.key("enum:Mode"),
        owner: inventory.key("struct:State"),
        lifetime: "value of the State component".into(),
    });
    assert!(policy.audit(&inventory).is_empty());
    policy.values[0].owner = inventory.key("struct:Root");
    assert!(!policy.audit(&inventory).is_empty());
}

#[test]
fn deleted_or_modified_legacy_entries_cannot_silently_remain() {
    let inventory = Inventory::fixture("struct Record { id: String }");
    let mut policy = Policy::default();
    policy.legacy.push(Legacy {
        key: inventory.key("struct:Record"),
        fingerprint: inventory
            .entries
            .values()
            .next()
            .unwrap()
            .fingerprint
            .clone(),
        issue: "VMX-253".into(),
    });
    assert!(policy.audit(&inventory).is_empty());
    assert!(
        !policy
            .audit(&Inventory::fixture("struct Record { id: u64 }"))
            .is_empty()
    );
    assert!(!policy.audit(&Inventory::fixture("")).is_empty());
}

#[test]
fn dom_fixture_callers_require_the_real_constructor_and_a_production_renderer() {
    for (import, fixture, call, attributes, expected) in [
        (
            "use dioxus::core::VirtualDom;",
            "#[component] fn Fixture() -> Element { rsx! { View {} } }",
            "VirtualDom::new(Fixture)",
            "#[test]",
            true,
        ),
        (
            "struct VirtualDom;",
            "#[component] fn Fixture() -> Element { rsx! { View {} } }",
            "VirtualDom::new(Fixture)",
            "#[test]",
            false,
        ),
        (
            "use dioxus::core::VirtualDom;",
            "fn Fixture() {}",
            "VirtualDom::new(Fixture)",
            "#[test]",
            false,
        ),
        (
            "use dioxus::core::VirtualDom;",
            "#[component] fn Fixture() -> Element { rsx! { div {} } }",
            "VirtualDom::new(Fixture)",
            "#[test]",
            false,
        ),
        (
            "use dioxus::core::VirtualDom;",
            "#[component] fn Fixture() -> Element { rsx! { View {} } }",
            "\"VirtualDom::new(Fixture)\"",
            "#[test]",
            false,
        ),
        (
            "use dioxus::core::VirtualDom;",
            "#[component] fn Fixture() -> Element { rsx! { View {} } }",
            "VirtualDom::new(Fixture)",
            "",
            false,
        ),
    ] {
        let mut inventory = Inventory::default();
        inventory.source(
            "crates/feature/example/src/lib.rs",
            &format!("#[component] fn View() -> Element {{ rsx! {{ div {{}} }} }} #[cfg(test)] mod tests {{ use super::View; {import} {fixture} {attributes} fn mount() {{ {call}; }} }}"),
        );
        inventory.resolve_usage();
        let mut boundary = Boundary::fixture(&inventory, "tests|fn:mount");
        boundary.interface = "Dioxus VirtualDom fixture".into();
        assert_eq!(
            boundary.references(&inventory),
            expected,
            "{import}; {fixture}; {call}; {attributes}"
        );
    }
}

#[test]
fn plugin_adapter_helpers_follow_only_the_owners_registered_systems() {
    for (system, body, expected) in [
        ("read", "Reader::bytes();", true),
        ("unrelated", "Reader::bytes();", false),
        ("read", "", false),
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_ecs::prelude::*; use bevy_app::{{App, Plugin}}; #[derive(Component)] struct State; struct Reader; fn read(state: Query<&State>) {{ {body} }} fn unrelated(state: Query<&State>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, {system}); }} }}"
        ));
        let mut parent = Boundary::fixture(&inventory, "impl:Plugin for Root");
        parent.input = format!("ECS: {}", inventory.key("struct:State"));
        parent.output = "external: installed native adapter systems".into();
        let child = Boundary {
            key: inventory.key("struct:Reader"),
            owner: Some(parent.key.clone()),
            fingerprint: inventory.entries[&inventory.key("struct:Reader")]
                .fingerprint
                .clone(),
            ..parent.clone()
        };
        let mut policy = Policy::default();
        policy.boundaries.push(parent);
        policy.boundaries.push(child.clone());
        assert_eq!(
            child.references_from(&inventory, &policy, &mut BTreeSet::new()),
            expected,
            "{system}; {body}",
        );
    }
}

#[test]
fn page_metadata_requires_the_actual_attribute_macro_and_a_typed_input() {
    for (macro_attribute, local_macro, input, expected) in [
        ("#[proc_macro_attribute]", "", "Metadata", true),
        ("", "", "Metadata", false),
        (
            "#[proc_macro_attribute]",
            "mod vmux_page { pub fn page() {} }",
            "Metadata",
            false,
        ),
        ("#[proc_macro_attribute]", "", "\"Metadata\"", false),
        ("#[proc_macro_attribute]", "", "Other", false),
    ] {
        let mut inventory = Inventory::default();
        inventory.source(
            "crates/sdk/vmux_macro/src/lib.rs",
            &format!("pub struct MacroPackage; {macro_attribute} pub fn page() {{}}"),
        );
        inventory.source(
            "crates/sdk/vmux_page/src/lib.rs",
            "pub struct Page; pub use vmux_macro::page;",
        );
        inventory.source(
            "crates/feature/example/src/lib.rs",
            &format!("{local_macro} #[vmux_api::ui_state] struct Metadata {{ id: u64 }} struct Other; #[vmux_page::page(component = Root, states = [], takes = {input})] struct Entry;"),
        );
        inventory.resolve_usage();
        assert_eq!(
            inventory.owner_references(
                &inventory.entries["crates/feature/example/src/lib.rs||struct:Entry"],
                &inventory.entries["crates/feature/example/src/lib.rs||struct:Metadata"],
            ),
            expected,
            "{macro_attribute}; {local_macro}; {input}",
        );
    }
}
