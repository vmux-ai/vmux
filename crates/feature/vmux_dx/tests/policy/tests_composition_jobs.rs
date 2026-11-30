use super::*;
use std::collections::BTreeSet;

#[test]
fn system_set_factories_require_real_derive_and_type_identity_construction() {
    for (binding, fields, derive, body, expected) in [
        (
            "use std::any::TypeId;",
            "(TypeId)",
            "SystemSet",
            "Self(TypeId::of::<T>())",
            true,
        ),
        (
            "use std::any::TypeId;",
            "(TypeId)",
            "SystemSet",
            "return Self(TypeId::of::<T>());",
            true,
        ),
        (
            "use std::any::TypeId as Key;",
            "(Key)",
            "bevy_ecs::schedule::SystemSet",
            "Self(Key::of::<T>())",
            true,
        ),
        (
            "use std::any::TypeId;",
            "(TypeId)",
            "",
            "Self(TypeId::of::<T>())",
            false,
        ),
        (
            "struct TypeId;",
            "(TypeId)",
            "SystemSet",
            "Self(TypeId::of::<T>())",
            false,
        ),
        (
            "use std::any::TypeId; struct SystemSet;",
            "(TypeId)",
            "SystemSet",
            "Self(TypeId::of::<T>())",
            false,
        ),
        (
            "use std::any::TypeId;",
            "(TypeId)",
            "SystemSet",
            "workflow(); Self(TypeId::of::<T>())",
            false,
        ),
        (
            "use std::any::TypeId;",
            "(TypeId)",
            "SystemSet",
            "Self(TypeId::of::<u32>())",
            false,
        ),
        (
            "use std::any::TypeId;",
            "(TypeId)",
            "SystemSet",
            "Self(TypeId::of::<T>());",
            false,
        ),
        (
            "use std::any::TypeId;",
            "(TypeId<u32>)",
            "SystemSet",
            "Self(TypeId::of::<T>())",
            false,
        ),
        (
            "use std::any::TypeId;",
            "(TypeId)",
            "SystemSet",
            "Self(TypeId::<u32>::of::<T>())",
            false,
        ),
        (
            "use std::any::TypeId;",
            "(TypeId, u32)",
            "SystemSet",
            "Self(TypeId::of::<T>(), 0)",
            false,
        ),
    ] {
        let derive = if derive.is_empty() {
            String::new()
        } else {
            format!("#[derive({derive})]")
        };
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; {binding} #[derive(Component)] struct State; fn read(state:Query<&State>) {{}} {derive} struct Ready{fields}; impl Ready {{ fn of<T:'static>()->Self {{ {body} }} }} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self,app:&mut App) {{ app.configure_sets(Update,Ready::of::<State>().after(read)).add_systems(Update,read); }} }}"
        ));
        let entry = &inventory.entries[&inventory.key("impl:Plugin for RootPlugin")];
        assert_eq!(
            inventory.framework_bootstrap(entry),
            expected,
            "{binding} {fields} {body}"
        );
    }
}

#[test]
fn deferred_flush_registration_requires_the_real_bevy_system() {
    for (binding, callback, expected) in [
        ("", "bevy_ecs::schedule::ApplyDeferred", true),
        (
            "use bevy_ecs::schedule::ApplyDeferred as Flush;",
            "Flush",
            true,
        ),
        ("struct ApplyDeferred;", "ApplyDeferred", false),
        (
            "mod bevy_ecs { pub mod schedule { pub struct ApplyDeferred; } }",
            "bevy_ecs::schedule::ApplyDeferred",
            false,
        ),
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; {binding} #[derive(Component)] struct State; fn read(state:Query<&State>) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self,app:&mut App) {{ app.add_systems(Update,(read,{callback}).chain()); }} }}"
        ));
        let entry = &inventory.entries[&inventory.key("impl:Plugin for RootPlugin")];
        assert_eq!(
            inventory.framework_bootstrap(entry),
            expected,
            "{binding} {callback}"
        );
    }
}

#[test]
fn stateless_framework_bootstraps_do_not_approve_other_implementations_or_test_only_builds() {
    let inventory = Inventory::fixture(
        "use bevy_app::{App, Plugin}; use bevy_ecs::prelude::*; #[derive(Component)] struct State; fn read(state: Query<&State>) {} struct RootPlugin; impl Plugin for RootPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } } impl RootPlugin { fn workflow(&self) { loop {} } }",
    );
    let key = inventory.key("impl:RootPlugin");
    assert!(!inventory.canonical(
        &inventory.entries[&key],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    let inventory = Inventory::fixture(
        "use bevy_app::{App, Plugin}; use bevy_ecs::prelude::*; #[derive(Component)] struct State; fn read(state: Query<&State>) {} struct RootPlugin; #[cfg(test)] impl Plugin for RootPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    );
    let key = inventory.key("struct:RootPlugin");
    assert!(!inventory.canonical(
        &inventory.entries[&key],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn child_only_framework_composition_requires_actual_interfaces_and_bounded_installation() {
    for (binding, child, body, expected) in [
        (
            "use bevy_app::{App, Plugin};",
            "impl Plugin for ChildPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            "app.add_plugins(ChildPlugin);",
            true,
        ),
        (
            "use bevy_app::{App, Plugin};",
            "impl Plugin for ChildPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            "if !app.is_plugin_added::<ChildPlugin>() { app.add_plugins(ChildPlugin); }",
            true,
        ),
        (
            "use bevy_app::{App, Plugin};",
            "",
            "app.add_plugins(ChildPlugin);",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            "#[cfg(test)] impl Plugin for ChildPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            "app.add_plugins(ChildPlugin);",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            "struct FakeApp; impl Plugin for ChildPlugin { fn build(&self, app: &mut FakeApp) { app.add_systems(Update, read); } }",
            "app.add_plugins(ChildPlugin);",
            false,
        ),
        (
            "use bevy_app::Plugin; struct App;",
            "impl Plugin for ChildPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            "app.add_plugins(ChildPlugin);",
            false,
        ),
        (
            "use bevy_app::App; trait Plugin {}",
            "impl Plugin for ChildPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            "app.add_plugins(ChildPlugin);",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            "impl Plugin for ChildPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            "app.add_plugins(ChildPlugin::default());",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            "impl Plugin for ChildPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            "app.add_plugins(factory());",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            "impl Plugin for ChildPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            "loop { app.add_plugins(ChildPlugin); }",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            "impl Plugin for ChildPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            "app.world_mut(); app.add_plugins(ChildPlugin);",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            "impl Plugin for ChildPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            "if false { app.add_plugins(ChildPlugin); }",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            "impl Plugin for ChildPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
            "",
            false,
        ),
    ] {
        let inventory = Inventory::fixture(&format!(
            "{binding} use bevy_ecs::prelude::*; #[derive(Component)] struct State; fn read(state: Query<&State>) {{}} struct ChildPlugin; {child} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self, app: &mut App) {{ {body} }} }} impl RootPlugin {{ fn workflow(&self) {{ loop {{}} }} }}"
        ));
        for key in ["struct:RootPlugin", "impl:Plugin for RootPlugin"] {
            assert_eq!(
                inventory.canonical(
                    &inventory.entries[&inventory.key(key)],
                    &Policy::default(),
                    &mut BTreeSet::new()
                ),
                expected,
                "{binding}; {child}; {body}; {key}"
            );
        }
        assert!(!inventory.canonical(
            &inventory.entries[&inventory.key("impl:RootPlugin")],
            &Policy::default(),
            &mut BTreeSet::new()
        ));
    }
}

#[test]
fn child_only_composition_preserves_registered_endpoints_and_child_workflow_audits() {
    let inventory = Inventory::fixture(
        "use bevy_app::{App, Plugin}; use bevy_ecs::prelude::*; #[derive(Component)] struct State; #[derive(Component)] struct Unrelated; fn read(state: Query<&State>) {} struct LeafPlugin; impl Plugin for LeafPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); app.world_mut(); } } impl LeafPlugin { fn workflow(&self) { loop {} } } struct ChildPlugin; impl Plugin for ChildPlugin { fn build(&self, app: &mut App) { app.add_plugins(LeafPlugin); } } struct RootPlugin; impl Plugin for RootPlugin { fn build(&self, app: &mut App) { app.add_plugins(ChildPlugin); } }",
    );
    let root = &inventory.entries[&inventory.key("struct:RootPlugin")];
    assert!(inventory.canonical(root, &Policy::default(), &mut BTreeSet::new()));
    for (name, expected) in [("State", true), ("Unrelated", false)] {
        assert_eq!(
            inventory.boundary_references(
                root,
                &inventory.entries[&inventory.key(&format!("struct:{name}"))],
                &mut BTreeSet::new()
            ),
            expected
        );
    }
    assert!(!inventory.canonical(
        &inventory.entries[&inventory.key("impl:LeafPlugin")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    assert!(!inventory.canonical(
        &inventory.entries[&inventory.key("impl:Plugin for LeafPlugin")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn child_only_composition_refuses_cycles_without_rejecting_shared_registered_children() {
    for (composition, expected) in [
        (
            "struct FirstPlugin; impl Plugin for FirstPlugin { fn build(&self, app: &mut App) { app.add_plugins(SecondPlugin); } } struct SecondPlugin; impl Plugin for SecondPlugin { fn build(&self, app: &mut App) { app.add_plugins(FirstPlugin); } }",
            false,
        ),
        (
            "struct FirstPlugin; impl Plugin for FirstPlugin { fn build(&self, app: &mut App) { app.add_plugins(LeafPlugin); } } struct SecondPlugin; impl Plugin for SecondPlugin { fn build(&self, app: &mut App) { app.add_plugins(LeafPlugin); } }",
            true,
        ),
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App, Plugin}}; use bevy_ecs::prelude::*; #[derive(Component)] struct State; fn read(state: Query<&State>) {{}} struct LeafPlugin; impl Plugin for LeafPlugin {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }} {composition} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self, app: &mut App) {{ app.add_plugins((FirstPlugin, SecondPlugin)); }} }}"
        ));
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("struct:RootPlugin")],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected
        );
    }
}

#[test]
fn child_only_composition_checks_the_installed_value_without_parent_type_fallback() {
    for (binding, child, expected) in [
        ("", "bevy_cef::prelude::UiEventPlugin", [true, true]),
        (
            "mod bevy_cef { pub mod prelude { pub struct UiEventPlugin; } }",
            "bevy_cef::prelude::UiEventPlugin",
            [false, false],
        ),
        (
            "struct FactoryPlugin; impl Plugin for FactoryPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } } impl FactoryPlugin { fn make() -> RootPlugin { RootPlugin } }",
            "FactoryPlugin::make()",
            [false, false],
        ),
        (
            "struct FactoryPlugin; impl Plugin for FactoryPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } } impl Default for FactoryPlugin { fn default() -> Self { Self } }",
            "FactoryPlugin::default()",
            [true, true],
        ),
        (
            "struct FactoryPlugin; impl Plugin for FactoryPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } } impl Default for FactoryPlugin { fn default() -> Self { work(); Self } }",
            "FactoryPlugin::default()",
            [false, false],
        ),
        (
            "struct FactoryPlugin; impl Plugin for FactoryPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } } impl Default for FactoryPlugin { fn default() -> Self { Self } } impl FactoryPlugin { fn default() -> RootPlugin { RootPlugin } }",
            "FactoryPlugin::default()",
            [false, false],
        ),
        (
            "struct FactoryPlugin; impl Plugin for FactoryPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } } impl FactoryPlugin { fn make() -> Self { Self } }",
            "FactoryPlugin::make()",
            [false, false],
        ),
    ] {
        for nested in [false, true] {
            let installed = if nested { "ChildPlugin" } else { child };
            let inventory = Inventory::fixture(&format!(
                "use bevy_app::{{App, Plugin}}; use bevy_ecs::prelude::*; #[derive(Component)] struct State; fn read(state: Query<&State>) {{}} {binding} struct ChildPlugin; impl Plugin for ChildPlugin {{ fn build(&self, app: &mut App) {{ app.add_plugins({child}); }} }} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self, app: &mut App) {{ app.add_plugins({installed}); }} }}"
            ));
            for key in ["struct:RootPlugin", "impl:Plugin for RootPlugin"] {
                assert_eq!(
                    inventory.canonical(
                        &inventory.entries[&inventory.key(key)],
                        &Policy::default(),
                        &mut BTreeSet::new()
                    ),
                    expected[usize::from(nested)],
                    "{binding}; {child}; nested={nested}; {key}"
                );
            }
        }
    }
}

#[test]
fn generic_plugin_implementations_match_concrete_repeated_nested_and_const_patterns() {
    for (patterns, installed, expected) in [
        ("MarkerA,T", "MarkerB,State", false),
        ("MarkerA,T", "MarkerA,State", true),
        ("T,T", "Other,State", false),
        ("T,T", "State,State", true),
        ("Option<T>,Other", "Option<State>,Other", true),
        ("1,T", "2,State", false),
        ("1,T", "1,State", true),
    ] {
        let definition = if patterns.starts_with('1') {
            "struct Bridge<const N:u8,T>(std::marker::PhantomData<T>);"
        } else {
            "struct Bridge<A,B>(std::marker::PhantomData<(A,B)>);"
        };
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin}}; use bevy_ecs::prelude::*; #[derive(Component)] struct State; #[derive(Component)] struct Other; struct MarkerA; struct MarkerB; {definition} impl<T> Plugin for Bridge<{patterns}> {{ fn build(&self,app:&mut App) {{ app.add_observer(receive::<T>); }} }} fn receive<T>(event:On<Add,T>) {{}} struct Root; impl Plugin for Root {{ fn build(&self,app:&mut App) {{ app.add_plugins(Bridge::<{installed}>::default()); }} }}"
        ));
        assert_eq!(
            inventory.used(&inventory.entries[&inventory.key("struct:State")]),
            expected,
            "{patterns}: {installed}"
        );
    }
}

#[test]
fn generic_jobs_keep_shared_lifecycle_component_boundaries() {
    for (declaration, parameter, expected) in [
        ("#[derive(Component)] struct Ready;", "Query<&Ready>", true),
        (
            "#[derive(Message)] struct Ready<T>(std::marker::PhantomData<T>);",
            "MessageWriter<Ready<T>>",
            true,
        ),
        (
            "#[derive(Message)] struct Ready<T>(std::marker::PhantomData<T>);",
            "MessageReader<Ready<T>>",
            true,
        ),
        (
            "#[derive(Message)] struct Ready<T>(std::marker::PhantomData<T>);",
            "MessageMutator<Ready<T>>",
            true,
        ),
        (
            "#[derive(Message)] struct Ready<T>(std::marker::PhantomData<T>); struct MessageWriter<T>(T);",
            "MessageWriter<Ready<T>>",
            false,
        ),
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin}}; use bevy_ecs::prelude::*; {declaration} struct Job; struct Bridge<T>(std::marker::PhantomData<T>); impl<T> Plugin for Bridge<T> {{ fn build(&self,app:&mut App) {{ app.add_systems(Update,receive::<T>); }} }} type Inputs<T> = {parameter}; fn receive<T>(inputs:Inputs<T>) {{}} struct Root; impl Plugin for Root {{ fn build(&self,app:&mut App) {{ app.add_plugins(Bridge::<Job>::default()); }} }}"
        ));
        let owner = &inventory.entries[&inventory.key("struct:Root")];
        let ready = &inventory.entries[&inventory.key("struct:Ready")];
        assert_eq!(
            inventory.boundary_references(owner, ready, &mut BTreeSet::new()),
            expected,
            "{parameter}"
        );
        assert!(!inventory.used(&inventory.entries[&inventory.key("struct:Job")]));
    }
}

#[test]
fn job_result_components_follow_registered_receivers_and_actual_associated_outputs() {
    for (parameter, registered, expected) in [
        ("Query<&JobResult<Input>>", true, true),
        ("Inputs<Input>", true, true),
        ("Query<&JobResult<Input>>", false, false),
        ("Query<&OtherResult<Input>>", true, false),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/util/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job { type Output; } #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
        let installation = if registered {
            "app.add_systems(Update, receive);"
        } else {
            ""
        };
        inventory.source("crates/feature/receiver/src/lib.rs", &format!(
            "use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use vmux_ecs::jobs::{{Job,JobResult}}; struct Input; #[derive(Component)] struct Bytes(Vec<u8>); impl Job for Input {{ type Output=Result<Option<Bytes>,String>; }} type Inputs<T> = Query<&'static JobResult<T>>; #[derive(Component)] struct OtherResult<T>(std::marker::PhantomData<T>); fn receive(input:{parameter}) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self,app:&mut App) {{ {installation} }} }}"
        ));
        inventory.resolve_usage();
        let output = inventory
            .entries
            .values()
            .find(|entry| {
                entry.path == "crates/feature/receiver/src/lib.rs" && entry.name == "Bytes"
            })
            .unwrap();
        assert_eq!(
            inventory.used(output),
            expected,
            "{parameter}, registered={registered}"
        );
        assert!(
            !inventory.canonical(
                inventory
                    .entries
                    .values()
                    .find(|entry| entry.path == "crates/feature/receiver/src/lib.rs"
                        && entry.name == "Input")
                    .unwrap(),
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            "output ownership cannot approve a plain Job input or its native workflow"
        );
    }
}

#[test]
fn job_output_inference_refuses_shadowed_queries_traits_and_result_envelopes() {
    for (shadow, imports, expected) in [
        (
            "",
            "use bevy_ecs::prelude::Query; use vmux_ecs::jobs::{Job,JobResult};",
            true,
        ),
        (
            "struct Query<T>(T);",
            "use vmux_ecs::jobs::{Job,JobResult};",
            false,
        ),
        (
            "struct JobResult<T>(T);",
            "use bevy_ecs::prelude::Query; use vmux_ecs::jobs::Job;",
            false,
        ),
        (
            "trait Job { type Output; }",
            "use bevy_ecs::prelude::Query; use vmux_ecs::jobs::JobResult;",
            false,
        ),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/util/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job { type Output; } #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
        inventory.source("crates/feature/receiver/src/lib.rs", &format!(
            "use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::Component; {imports} {shadow} struct Input; #[derive(Component)] struct Bytes(Vec<u8>); impl Job for Input {{ type Output=Bytes; }} fn receive(input:Query<&JobResult<Input>>) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self,app:&mut App) {{ app.add_systems(Update,receive); }} }}"
        ));
        inventory.resolve_usage();
        let output = inventory
            .entries
            .values()
            .find(|entry| {
                entry.path == "crates/feature/receiver/src/lib.rs" && entry.name == "Bytes"
            })
            .unwrap();
        assert_eq!(inventory.used(output), expected, "{shadow}");
    }
}

#[test]
fn job_outputs_require_their_own_bevy_borrow_within_mixed_parameters() {
    for parameter in [
        "Query<(&JobResult<Input>, &PhantomData<JobResult<Other>>)>",
        "ParamSet<(Query<&JobResult<Input>>, Query<&PhantomData<JobResult<Other>>>)>",
        "Mixed<'_, '_>",
        "ParamSet<(Inputs<Input>, Query<&PhantomData<JobResult<Other>>>)>",
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/util/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job { type Output; } #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
        inventory.source("crates/feature/receiver/src/lib.rs", &format!("use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use bevy_ecs::system::SystemParam; use std::marker::PhantomData; use vmux_ecs::jobs::{{Job,JobResult}}; struct Input; struct Other; #[derive(Component)] struct Bytes(Vec<u8>); #[derive(Component)] struct Unborrowed(Vec<u8>); impl Job for Input {{ type Output=Bytes; }} impl Job for Other {{ type Output=Unborrowed; }} type Inputs<T> = Query<&'static JobResult<T>>; #[derive(SystemParam)] struct Mixed<'w,'s> {{ input:Query<'w,'s,&'static JobResult<Input>>, ignored:Query<'w,'s,&'static PhantomData<JobResult<Other>>> }} fn receive(input:{parameter}) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self,app:&mut App) {{ app.add_systems(Update,receive); }} }}"));
        inventory.resolve_usage();
        for (name, expected) in [("Bytes", true), ("Unborrowed", false)] {
            let output = inventory
                .entries
                .values()
                .find(|entry| {
                    entry.path == "crates/feature/receiver/src/lib.rs" && entry.name == name
                })
                .unwrap();
            assert_eq!(inventory.used(output), expected, "{parameter}: {name}");
        }
    }
}

#[test]
fn job_result_consumers_audit_the_payload_without_approving_the_indexed_input() {
    for (parameter, output, expected) in [
        ("Query<&JobResult<Input>>", "Bytes", true),
        ("Query<Ref<JobResult<Input>>>", "()", true),
        ("Query<Ref<JobResult<Input>>>", "Bytes", true),
        ("Query<Ref<JobResult<Input>>>", "Unowned", false),
        ("Query<Ref<JobResult<Input>>>", "Self", false),
        ("Query<(Ref<JobResult<Input>>,&Input)>", "()", false),
        ("Query<&JobResult<Input>>", "Result<Bytes,String>", true),
        ("Query<&JobResult<Input>>", "OutputAlias", true),
        ("Query<&JobResult<Input>>", "Callback", false),
        ("Query<&JobResult<Input>>", "Self", false),
        ("Query<&JobResult<Input>>", "()", true),
        ("Query<&JobResult<Input>>", "Unowned", false),
        ("Query<(&JobResult<Input>,&Input)>", "Bytes", false),
        ("Query<&JobRequest<Input>>", "Bytes", false),
        ("Query<&OtherResult<Input>>", "Bytes", false),
        ("Query<Entity,With<JobResult<Input>>>", "Bytes", false),
        ("Args<Input>", "Bytes", true),
        ("Mixed<Input>", "Bytes", false),
        ("Params<Input>", "Bytes", true),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/util/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job { type Output; } #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>); #[derive(Component)] pub struct JobRequest<J:Job>(pub J);");
        inventory.source("crates/feature/receiver/src/lib.rs", &format!("use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use bevy_ecs::system::SystemParam; use vmux_ecs::jobs::{{Job,JobResult,JobRequest}}; struct Input; struct Unowned; #[derive(Component)] struct Bytes(Vec<u8>); #[derive(Component)] struct OtherResult<T>(T); type OutputAlias=Result<Bytes,String>; type Callback=fn(); type Args<T>=Query<&'static JobResult<T>>; type Mixed<T>=Query<(&'static JobResult<T>,&'static T)>; #[derive(SystemParam)] struct Params<'w,'s,T:Job>{{ values:Query<'w,'s,&'static JobResult<T>> }} impl Job for Input{{ type Output={output}; }} fn receive(input:{parameter}){{}} struct RootPlugin; impl Plugin for RootPlugin{{ fn build(&self,app:&mut App){{app.add_systems(Update,receive);}} }}"));
        inventory.resolve_usage();
        let policy = Policy::default();
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("fn:receive")],
                &policy,
                &mut BTreeSet::new(),
            ),
            expected,
            "{parameter}: {output}"
        );
        for key in ["struct:Input", "impl:Job for Input"] {
            assert!(
                !inventory.canonical(
                    &inventory.entries[&inventory.key(key)],
                    &policy,
                    &mut BTreeSet::new(),
                ),
                "{parameter}: {key}"
            );
        }
    }
}

#[test]
fn indexed_result_evidence_requires_an_output_projection_and_preserves_concrete_borrows() {
    for (fields, parameter, expected) in [
        ("Result<J::Output,String>", "Query<&JobResult<Input>>", true),
        (
            "Result<J::Output,String>,J",
            "Query<&JobResult<Input>>",
            false,
        ),
        ("J", "Query<&JobResult<Input>>", false),
        ("Result<J::Output,J>", "Query<&JobResult<Input>>", false),
        (
            "std::marker::PhantomData<J>",
            "Query<&JobResult<Input>>",
            false,
        ),
        ("Result<J::Output,String>", "Mixed<Input>", false),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/util/vmux_ecs/src/jobs.rs", &format!("use bevy_ecs::prelude::*; pub trait Job {{type Output;}} #[derive(Component)] pub struct JobResult<J:Job>({fields});"));
        inventory.source("crates/feature/receiver/src/lib.rs", &format!("use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use vmux_ecs::jobs::{{Job,JobResult}}; use crate::actual::Input; mod actual{{pub struct Input; impl vmux_ecs::jobs::Job for Input{{type Output=super::Bytes;}}}} #[derive(Component)] struct Bytes(Vec<u8>); type Mixed<T>=Query<(&'static JobResult<T>,&'static crate::actual::Input)>; fn receive(input:{parameter}){{}} struct RootPlugin; impl Plugin for RootPlugin{{fn build(&self,app:&mut App){{app.add_systems(Update,receive);}}}}"));
        inventory.resolve_usage();
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("fn:receive")],
                &Policy::default(),
                &mut BTreeSet::new(),
            ),
            expected,
            "{fields}: {parameter}"
        );
    }
    let mut inventory = Inventory::default();
    inventory.source("crates/util/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job{type Output;} #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
    inventory.source("crates/feature/receiver/src/lib.rs", "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::*; use vmux_ecs::jobs::{Job,JobResult}; struct Input<T>(std::marker::PhantomData<T>); struct End; impl<T> Job for Input<T>{type Output=JobResult<Input<Vec<T>>>;} fn receive(input:Query<&JobResult<Input<End>>>){} struct RootPlugin; impl Plugin for RootPlugin{fn build(&self,app:&mut App){app.add_systems(Update,receive);}}");
    inventory.resolve_usage();
    assert!(!inventory.canonical(
        &inventory.entries[&inventory.key("fn:receive")],
        &Policy::default(),
        &mut BTreeSet::new(),
    ));
}

#[test]
fn indexed_job_outputs_cannot_turn_ui_projections_into_domain_state() {
    let mut inventory = Inventory::default();
    inventory.source("crates/util/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job {type Output;} #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
    inventory.source(
        "crates/util/vmux_ecs/src/ui_state.rs",
        "use bevy_ecs::prelude::*; #[derive(Component)] pub struct UiState{pub text:String}",
    );
    inventory.source("crates/feature/receiver/src/lib.rs", "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::*; use vmux_ecs::jobs::{Job,JobResult}; use vmux_ecs::ui_state::UiState; struct Input; impl Job for Input{type Output=UiState;} fn receive(input:Query<&JobResult<Input>>){} fn view(input:Query<&UiState>){} struct RootPlugin; impl Plugin for RootPlugin{fn build(&self,app:&mut App){app.add_systems(Update,(receive,view));}}");
    inventory.resolve_usage();
    let output = &inventory.entries["crates/util/vmux_ecs/src/ui_state.rs||struct:UiState"];
    assert!(inventory.used(output));
    assert!(!inventory.canonical(
        &inventory.entries[&inventory.key("fn:receive")],
        &Policy::default(),
        &mut BTreeSet::new(),
    ));
}

#[test]
fn indexed_result_inference_does_not_bind_unresolved_parameters_to_shadow_types() {
    for (definition, parameter, registration) in [
        (
            "struct Input; struct T; impl Job for Input{type Output=UiState;} impl Job for T{type Output=Bytes;}",
            "fn receive<T:Job>(input:Query<&JobResult<T>>){}",
            "receive::<Input>",
        ),
        (
            "struct Input<T>(std::marker::PhantomData<T>); struct Read; impl Job for Read{type Output=UiState;} impl<T:Job> Job for Input<T>{type Output=T::Output;}",
            "fn receive(input:Query<&JobResult<Input<Read>>>){}",
            "receive",
        ),
        (
            "struct Input; impl Job for Input{type Output=Box<dyn Fn()>;}",
            "fn receive(input:Query<&JobResult<Input>>){}",
            "receive",
        ),
        (
            "struct Input; impl Job for Input{type Output=fn();}",
            "fn receive(input:Query<&JobResult<Input>>){}",
            "receive",
        ),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/util/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job{type Output;} #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
        inventory.source(
            "crates/util/vmux_ecs/src/ui_state.rs",
            "use bevy_ecs::prelude::*; #[derive(Component)] pub struct UiState{pub text:String}",
        );
        inventory.source("crates/feature/receiver/src/lib.rs", &format!("use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use vmux_ecs::jobs::{{Job,JobResult}}; use vmux_ecs::ui_state::UiState; #[derive(Component)] struct Bytes(Vec<u8>); {definition} {parameter} fn bytes(input:Query<&Bytes>){{}} struct RootPlugin; impl Plugin for RootPlugin{{fn build(&self,app:&mut App){{app.add_systems(Update,({registration},bytes));}}}}"));
        inventory.resolve_usage();
        assert!(
            !inventory.canonical(
                &inventory.entries[&inventory.key("fn:receive")],
                &Policy::default(),
                &mut BTreeSet::new(),
            ),
            "{definition}"
        );
    }
}

#[test]
fn canonical_job_inputs_cannot_hide_unowned_output_values() {
    for (output, legacy, expected) in [
        ("Unowned", false, false),
        ("Unowned", true, true),
        ("Self", false, true),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/util/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job{type Output;} #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
        inventory.source("crates/feature/receiver/src/lib.rs", &format!("use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use vmux_ecs::jobs::{{Job,JobResult}}; #[derive(Component)] struct Input; struct Unowned; impl Job for Input{{type Output={output};}} fn own(input:Query<&Input>){{}} fn receive(input:Query<&JobResult<Input>>){{}} struct RootPlugin; impl Plugin for RootPlugin{{fn build(&self,app:&mut App){{app.add_systems(Update,(own,receive));}}}}"));
        inventory.resolve_usage();
        let mut policy = Policy::default();
        if legacy {
            let key = inventory.key("struct:Unowned");
            policy.legacy.push(Legacy {
                key: key.clone(),
                fingerprint: inventory.entries[&key].fingerprint.clone(),
                issue: "VMX-253".into(),
            });
        }
        assert!(inventory.canonical(
            &inventory.entries[&inventory.key("struct:Input")],
            &policy,
            &mut BTreeSet::new()
        ));
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("fn:receive")],
                &policy,
                &mut BTreeSet::new()
            ),
            expected,
            "{output}: legacy={legacy}"
        );
    }
}

#[test]
fn unit_job_outputs_do_not_turn_presence_filters_into_payload_reads() {
    for parameter in [
        "Query<Entity,With<JobResult<Input>>>",
        "Query<Has<JobResult<Input>>>",
        "ParamSet<(Query<&JobResult<Other>>,Query<Entity,With<JobResult<Input>>>)>",
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/util/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job{type Output;} #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
        inventory.source("crates/feature/receiver/src/lib.rs", &format!("use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use vmux_ecs::jobs::{{Job,JobResult}}; struct Input; struct Other; impl Job for Input{{type Output=();}} impl Job for Other{{type Output=();}} fn receive(input:{parameter}){{}} fn payload(input:Query<&JobResult<Other>>){{}} struct RootPlugin; impl Plugin for RootPlugin{{fn build(&self,app:&mut App){{app.add_systems(Update,(receive,payload));}}}}"));
        inventory.resolve_usage();
        assert!(
            inventory
                .used(&inventory.entries["crates/util/vmux_ecs/src/jobs.rs||struct:JobResult"])
        );
        assert!(
            !inventory.canonical(
                &inventory.entries[&inventory.key("fn:receive")],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            "{parameter}"
        );
    }
}
