use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[test]
fn component_hooks_require_a_used_component_and_real_hook_metadata() {
    for (derive, metadata, parameter, expected) in [
        (
            "Component",
            "component(on_add = hook)",
            "state: Query<&State>",
            true,
        ),
        (
            "Component",
            "component(on_discard = hook)",
            "state: Query<&State>",
            true,
        ),
        ("Component", "component(on_discard = hook)", "", false),
        (
            "Component",
            "component(on_discard = hook())",
            "state: Query<&State>",
            true,
        ),
        (
            "Component",
            "component(on_discard = ::callbacks::capture())",
            "state: Query<&State>",
            false,
        ),
        ("Component", "component(on_add = hook)", "", false),
        (
            "Resource",
            "component(on_add = hook)",
            "state: Res<State>",
            false,
        ),
        (
            "Component",
            "unrelated(on_add = hook)",
            "state: Query<&State>",
            false,
        ),
        (
            "Component",
            "component(unrelated = hook)",
            "state: Query<&State>",
            false,
        ),
        (
            "Component",
            "cfg_attr(test, component(on_add = hook))",
            "state: Query<&State>",
            false,
        ),
        (
            "Component",
            "component(on_add = hook::<State>)",
            "state: Query<&State>",
            true,
        ),
        (
            "Component",
            "component(on_add = ::callbacks::capture::<State>)",
            "state: Query<&State>",
            false,
        ),
    ] {
        let generics = if metadata.contains("::<") { "<T>" } else { "" };
        let inventory = Inventory::fixture(&format!(
            "mod callbacks {{ pub fn capture{generics}(world: bevy_ecs::world::DeferredWorld, context: bevy_ecs::lifecycle::HookContext) {{}} }} use callbacks::capture as hook; #[derive({derive})] #[{metadata}] struct State {{ value: u32 }} fn read({parameter}) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }}"
        ));
        let hook = &inventory.entries[&inventory.key("callbacks|fn:capture")];
        assert_eq!(
            inventory.canonical(hook, &Policy::default(), &mut BTreeSet::new()),
            expected
        );
    }
}

#[test]
fn canonical_components_and_registered_systems_share_one_owner() {
    let inventory = Inventory::fixture(
        "#[derive(Component)] struct Position { x: f32 } impl Position { fn move_by(&mut self, x: f32) { self.x += x; } } fn move_position(mut positions: Query<&mut Position>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, move_position); } }",
    );
    let mut policy = Policy::default();
    for key in ["struct:Root", "impl:Plugin for Root"] {
        policy.boundaries.push(Boundary::fixture(&inventory, key));
    }
    assert!(policy.audit(&inventory).is_empty());
}

#[test]
fn entity_events_resolve_through_module_aliases_and_barrel_exports() {
    let inventory = Inventory::fixture(
        "use bevy_app::{App,Plugin};use bevy_ecs::prelude::On;mod events { use bevy_ecs::prelude::{EntityEvent,Entity};#[derive(EntityEvent)] pub struct Received { entity: Entity } } mod bridge { pub use crate::events::*; } pub use bridge as input; fn receive(event: On<crate::input::Received>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_observer(receive); } }",
    );
    let event = inventory.key("events|struct:Received");
    let system = inventory.key("fn:receive");
    for key in [event, system] {
        assert!(inventory.canonical(
            &inventory.entries[&key],
            &Policy::default(),
            &mut BTreeSet::new()
        ));
    }
    let mut shadowed = Inventory::default();
    shadowed.source(
        "crates/feature/input/src/lib.rs",
        "extern crate self as input;use bevy_ecs::prelude::{EntityEvent,Entity}; #[derive(EntityEvent)] pub struct Received { entity:Entity }",
    );
    shadowed.source(
        "crates/feature/consumer/src/lib.rs",
        "struct Domain { value:String } mod domain { #[derive(EntityEvent)] pub struct Received { value:crate::Domain } } use domain as input; fn receive(event:On<input::Received>) {} struct Root; impl Plugin for Root { fn build(&self, app:&mut App) { app.add_observer(receive); } }",
    );
    shadowed.source(
        "crates/feature/client/src/lib.rs",
        "use bevy_app::{App,Plugin};use bevy_ecs::prelude::On;fn accepted(event:On<input::Received>) {} struct Root; impl Plugin for Root { fn build(&self, app:&mut App) { app.add_observer(accepted); } }",
    );
    shadowed.resolve_usage();
    let accepted = shadowed.key("fn:accepted");
    assert!(shadowed.canonical(
        &shadowed.entries[&accepted],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    let system = shadowed.key("fn:receive");
    assert!(!shadowed.canonical(
        &shadowed.entries[&system],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    let declarations = Inventory::fixture(
        "struct Domain { value:String } #[derive(EntityEvent)] struct Received { entity:Entity } mod input { #[cfg(target_os=\"linux\")] #[derive(EntityEvent)] pub struct Received { value:crate::Domain } #[cfg(target_os=\"macos\")] #[derive(EntityEvent)] pub struct Received { value:crate::Domain } } pub use input as events; fn receive(event:On<events::Received>) {} struct Root; impl Plugin for Root { fn build(&self, app:&mut App) { app.add_observer(receive); } }",
    );
    let system = declarations.key("fn:receive");
    assert!(!declarations.canonical(
        &declarations.entries[&system],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    let ambiguous = Inventory::fixture(
        "struct Domain { value:String } mod domain { #[derive(EntityEvent)] pub struct Received { value:crate::Domain } } mod events { #[derive(EntityEvent)] pub struct Received { entity:Entity } } mod bridge { #[cfg(target_os=\"linux\")] pub use crate::domain::Received; #[cfg(target_os=\"macos\")] pub use crate::events::Received; } pub use bridge as input; fn receive(event:On<crate::input::Received>) {} struct Root; impl Plugin for Root { fn build(&self, app:&mut App) { app.add_observer(receive); } }",
    );
    let system = ambiguous.key("fn:receive");
    assert!(!ambiguous.canonical(
        &ambiguous.entries[&system],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    for source in [
        "#[derive(EntityEvent)] struct Received { entity:Entity }",
        "#[derive(EntityEvent)] struct Received { entity:Entity } fn receive(event:On<Received>) {} struct Root; impl Plugin for Root { fn build(&self, app:&mut App) { #[cfg(test)] { app.add_observer(receive); } } }",
    ] {
        let inventory = Inventory::fixture(source);
        let key = inventory.key("struct:Received");
        assert!(!inventory.canonical(
            &inventory.entries[&key],
            &Policy::default(),
            &mut BTreeSet::new()
        ));
    }
}

#[test]
fn shallow_barrel_probes_do_not_consume_the_recursion_budget() {
    let mut source = String::from("use bevy_app::{App,Plugin};use bevy_ecs::prelude::On;mod bag {");
    for index in 0..200 {
        source.push_str(&format!(
            "mod a{index:03} {{}} pub use self::a{index:03}::*;"
        ));
    }
    source.push_str("mod zed { use bevy_ecs::prelude::{EntityEvent,Entity};#[derive(EntityEvent)] pub struct Received { entity:Entity } } pub use self::zed::*; } use bag::*; fn receive(event:On<Received>) {} struct Root; impl Plugin for Root { fn build(&self, app:&mut App) { app.add_observer(receive); } }");
    let inventory = Inventory::fixture(&source);
    let system = inventory.key("fn:receive");
    assert!(inventory.canonical(
        &inventory.entries[&system],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    let cyclic = Inventory::fixture(
        "mod inaccessible { #[derive(EntityEvent)] pub struct Received { entity:Entity } } mod one { pub use crate::two::*; } mod two { pub use crate::one::*; } use one::*; fn receive(event:On<Received>) {} struct Root; impl Plugin for Root { fn build(&self, app:&mut App) { app.add_observer(receive); } }",
    );
    let system = cyclic.key("fn:receive");
    assert!(!cyclic.canonical(
        &cyclic.entries[&system],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn boundary_records_require_current_code_and_a_real_lifetime() {
    let inventory = Inventory::fixture("struct Codec { bytes: Vec<u8> }");
    let mut policy = Policy::default();
    let boundary = Boundary::fixture(&inventory, "struct:Codec");
    policy.boundaries.push(boundary.clone());
    assert!(policy.audit(&inventory).is_empty());
    policy.boundaries[0].lifetime.clear();
    assert!(!policy.audit(&inventory).is_empty());
    policy.boundaries[0] = boundary;
    policy.boundaries[0].fingerprint = "obsolete".into();
    assert!(!policy.audit(&inventory).is_empty());
}

#[test]
fn shared_product_build_adapters_do_not_approve_runtime_configuration_models() {
    for (path, accepted) in [
        ("crates/app/vmux_desktop/build.rs", true),
        ("crates/util/vmux_profile/build.rs", true),
        ("crates/util/vmux_profile/src/product.rs", false),
        ("crates/feature/vmux_setting/src/product.rs", false),
    ] {
        let mut inventory = Inventory::default();
        inventory.source(
            path,
            "pub struct Metadata; impl Metadata { pub fn read() {} }",
        );
        inventory.resolve_usage();
        let mut policy = Policy::default();
        policy
            .boundaries
            .push(Boundary::fixture(&inventory, "struct:Metadata"));
        policy
            .boundaries
            .push(Boundary::fixture(&inventory, "impl:Metadata"));
        assert_eq!(policy.audit(&inventory).is_empty(), accepted, "{path}");
    }
}

#[test]
fn bevy_window_reexports_bind_the_pinned_component_without_accepting_shadow_modules() {
    for (prefix, allowed) in [
        ("", true),
        ("mod bevy { pub mod window { pub struct Window; } }", false),
        (
            "mod other { pub mod window { pub struct Window; } } use other as bevy;",
            false,
        ),
    ] {
        let mut inventory = Inventory::default();
        inventory.source(
            "patches/bevy_window-0.20.1/src/lib.rs",
            "pub mod window; pub use window::Window;",
        );
        inventory.source(
            "patches/bevy_window-0.20.1/src/window.rs",
            "#[derive(Component)] pub struct Window;",
        );
        inventory.source("crates/app/example/src/lib.rs", &format!("{prefix} use bevy::window::Window as NativeWindow; pub struct Factory; impl Factory {{ pub fn create() -> NativeWindow {{ NativeWindow }} }} fn inspect(windows: Query<&NativeWindow>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app:&mut App) {{ app.add_systems(Update, inspect); }} }}"));
        inventory.resolve_usage();
        let mut boundary = Boundary::fixture(&inventory, "impl:Factory");
        boundary.input = "external: native window metadata".into();
        boundary.output = "ECS: patches/bevy_window-0.20.1/src/window.rs||struct:Window".into();
        assert_eq!(boundary.references(&inventory), allowed, "{prefix}");
    }
}

#[test]
fn registered_systems_borrow_exact_upstream_components_without_approving_local_copies() {
    for (target, expected) in [("NativeWindow", true), ("Model", false), ("Copy", false)] {
        let mut inventory = Inventory::default();
        inventory.source(
            "patches/bevy_window-0.20.1/src/lib.rs",
            "pub mod window; pub use window::Window;",
        );
        inventory.source(
            "patches/bevy_window-0.20.1/src/window.rs",
            "struct Handle; #[derive(Component)] pub struct Window { handle: Handle }",
        );
        inventory.source("crates/app/example/src/lib.rs", &format!("use bevy::window::Window as NativeWindow; struct Model {{ value: String }} #[derive(Component)] struct Copy {{ model: Model }} fn inspect(windows: Query<&{target}>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app:&mut App) {{ app.add_systems(Update, inspect); }} }}"));
        inventory.resolve_usage();
        let window = inventory.key("struct:Window");
        let mut policy = Policy {
            upstream: vec![Upstream {
                package: "bevy_window".into(),
                version: "0.20.1".into(),
                archive_sha256: String::new(),
                entries: BTreeMap::from([(
                    window.clone(),
                    inventory.entries[&window].fingerprint.clone(),
                )]),
            }],
            ..Default::default()
        };
        let inspect = &inventory.entries[&inventory.key("fn:inspect")];
        assert_eq!(
            inventory.canonical(inspect, &policy, &mut BTreeSet::new()),
            expected,
            "{target}"
        );
        policy.upstream[0].entries.insert(window, "changed".into());
        assert!(!inventory.canonical(inspect, &policy, &mut BTreeSet::new()));
    }
}

#[test]
fn legacy_revision_cannot_be_moved_to_refresh_domain_debt() {
    let policy = Policy {
        revision: "0000000000000000000000000000000000000000".into(),
        ..Policy::default()
    };
    assert!(std::panic::catch_unwind(|| policy.prove_legacy(Path::new("."))).is_err());
}

#[test]
fn test_only_and_dead_registration_cannot_establish_production_ownership() {
    for source in [
        "#[derive(Component)] struct State { x: f32 } #[test] fn fixture() { app.world_mut().spawn(State { x: 0.0 }); }",
        "#[derive(Component)] struct State { x: f32 } fn dead(app: &mut App) { app.add_systems(Update, read); } fn read(state: Query<&State>) {}",
        "#[derive(Component)] struct State { x: f32 } fn read(state: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } } mod forgotten { #[derive(Component)] struct State { x: f32 } fn read(state: Query<&State>) {} }",
    ] {
        let inventory = Inventory::fixture(source);
        let mut policy = Policy::default();
        for entry in inventory.entries.values() {
            if !entry.ecs && !matches!(entry.kind, Kind::Function) {
                policy.boundaries.push(Boundary::fixture(
                    &inventory,
                    entry.key.rsplit('|').next().unwrap(),
                ));
            }
        }
        let mut rejected = false;
        for entry in inventory.entries.values() {
            if entry.name == "State"
                && matches!(entry.kind, Kind::Struct)
                && !inventory.canonical(entry, &policy, &mut BTreeSet::new())
            {
                rejected = true;
            }
        }
        assert!(rejected, "accepted unowned production state: {source}");
    }
}

#[test]
fn same_named_components_resolve_within_their_registered_module() {
    let inventory = Inventory::fixture(
        "mod one { #[derive(Component)] struct State { x: f32 } fn read(state: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } } } mod two { #[derive(Component)] struct State { y: f32 } fn read(state: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } } }",
    );
    let mut policy = Policy::default();
    for entry in inventory.entries.values() {
        if entry.name == "Root" || entry.owner.as_deref() == Some("Root") {
            let key = entry.key.split_once('|').unwrap().1;
            policy.boundaries.push(Boundary::fixture(&inventory, key));
        }
    }
    assert!(
        policy.audit(&inventory).is_empty(),
        "{:?}",
        policy.audit(&inventory)
    );
}

#[test]
fn standard_result_does_not_resolve_to_an_unrelated_module_alias() {
    for source in [
        "mod unrelated { type Result<T> = T; } #[derive(Message)] struct Completed { result: Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } #[derive(Message)] struct Completed { result: std::result::Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } #[derive(Message)] struct Completed { result: core::result::Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod local { pub struct Other; } use local::*; mod unrelated { type Result<T> = T; } #[derive(Message)] struct Completed { result: std::result::Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
    ] {
        let inventory = Inventory::fixture(source);
        let entry = &inventory.entries[&inventory.key("struct:Completed")];
        assert!(inventory.canonical(entry, &Policy::default(), &mut BTreeSet::new()));
    }
    for source in [
        "struct Result<T, E> { payload: T, error: E } #[derive(Message)] struct Completed { result: Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } use missing::Result; #[derive(Message)] struct Completed { result: Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } use missing as std; #[derive(Message)] struct Completed { result: std::result::Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } mod std { pub mod result {} } #[derive(Message)] struct Completed { result: std::result::Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } extern crate missing as core; #[derive(Message)] struct Completed { result: core::result::Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } mod local { pub use missing::Result; } use local::*; #[derive(Message)] struct Completed { result: Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod one { pub struct Result<T,E> { value: T, error: E } } mod two { pub struct Result<T,E> { value: T, error: E } } use one::*; use two::*; #[derive(Message)] struct Completed { result: Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } mod local { pub mod std { pub mod result {} } } use local::*; #[derive(Message)] struct Completed { result: std::result::Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } mod inner { pub mod core { pub mod result {} } } mod outer { pub use super::inner::*; } use outer::*; #[derive(Message)] struct Completed { result: core::result::Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } mod owner { pub mod inner { pub mod std { pub mod result {} } } } use owner::*; use inner::*; #[derive(Message)] struct Completed { result: std::result::Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } mod source { pub mod std { pub mod result {} } pub mod bridge { pub use super::*; } } use source::bridge::*; #[derive(Message)] struct Completed { result: std::result::Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } mod local { pub mod surface { pub mod core { pub mod result {} } } } mod facade { pub use crate::local::*; } use facade::surface::*; #[derive(Message)] struct Completed { result: core::result::Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } #[derive(Message)] struct Completed<Result: Send + Sync + 'static> { result: Result } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed<LegacyDomain>>(); } }",
        "mod unrelated { type Result<T> = T; } mod one { pub mod inner {} } mod two { pub mod inner { pub mod std { pub mod result {} } } } use one::*; use two::*; use inner::*; #[derive(Message)] struct Completed { result: std::result::Result<u64, String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod domain { pub struct Result<T,E> { value: T, error: E } } #[cfg(target_os=\"linux\")] use domain::Result; #[cfg(target_os=\"macos\")] use std::result::Result; #[derive(Message)] struct Completed { result: Result<u64,String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } mod domain { pub mod std { pub mod result {} } } mod neutral {} #[cfg(target_os=\"linux\")] use domain as fixture; #[cfg(target_os=\"macos\")] use neutral as fixture; use fixture::*; #[derive(Message)] struct Completed { result: std::result::Result<u64,String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod domain { pub mod result { pub struct Result<T,E> { value:T,error:E } } } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { use domain as std; #[derive(Message)] struct Completed { result:std::result::Result<u64,String> } app.add_message::<Completed>(); } }",
        "mod owner { pub mod std { pub mod result {} } } use owner::std::{self}; mod unrelated { type Result<T> = T; } #[derive(Message)] struct Completed { result:std::result::Result<u64,String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod owner { pub mod inner { pub mod std { pub mod result {} } } } use owner::inner::{self}; use inner::*; mod unrelated { type Result<T> = T; } #[derive(Message)] struct Completed { result:std::result::Result<u64,String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod r#std { pub mod result { pub struct Result<T,E> { value:T,error:E } } } #[derive(Message)] struct Completed { result:std::result::Result<u64,String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod domain { pub mod result { pub struct Result<T,E> { value:T,error:E } } } use domain as r#std; #[derive(Message)] struct Completed { result:std::result::Result<u64,String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }",
        "mod unrelated { type Result<T> = T; } #[derive(Message)] struct Completed<r#Result: Send + Sync + 'static> { result:Result } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed<LegacyDomain>>(); } }",
    ] {
        let inventory = Inventory::fixture(source);
        let entry = &inventory.entries[&inventory.key("struct:Completed")];
        assert!(!inventory.canonical(entry, &Policy::default(), &mut BTreeSet::new()));
    }
}

#[test]
fn io_results_require_a_proven_standard_library_binding() {
    for path in ["std::io::Result", "io::Result", "Result"] {
        let inventory = Inventory::fixture(&format!(
            "use std::io; use std::io::Result; #[derive(Component)] struct Work {{ result: {path}<()> }} fn read(work: Query<&Work>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }}"
        ));
        let key = inventory.key("struct:Work");
        assert!(inventory.canonical(
            &inventory.entries[&key],
            &Policy::default(),
            &mut BTreeSet::new()
        ));
    }
    let inventory = Inventory::fixture(
        "mod io { pub struct Result<T> { pub value:T } } struct Domain { value:String } #[derive(Component)] struct Work { result:io::Result<Domain> } fn read(work:Query<&Work>) {} struct Root; impl Plugin for Root { fn build(&self, app:&mut App) { app.add_systems(Update,read); } }",
    );
    let key = inventory.key("struct:Work");
    assert!(!inventory.canonical(
        &inventory.entries[&key],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    let inventory = Inventory::fixture(
        "use std::io; mod domain { pub mod io { pub struct Result<T> { value:T } } } mod consumer { use crate::domain::*; #[derive(Component)] pub struct Work { result:io::Result<()> } fn read(rows:Query<&Work>) {} struct Root; impl Plugin for Root { fn build(&self,app:&mut App) { app.add_systems(Update,read); } } }",
    );
    let key = inventory.key("struct:Work");
    assert!(!inventory.canonical(
        &inventory.entries[&key],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn query_data_fields_are_valid_registered_boundary_endpoints() {
    for field in [
        "&'static Position",
        "Option<&'static Position>",
        "std::option::Option<&'static Position>",
        "core::option::Option<&'static Position>",
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_ecs::prelude::*; use bevy_app::{{App,Plugin}}; use bevy_ecs::query::QueryData; #[derive(Component)] struct Position {{ x:f32 }} #[derive(QueryData)] struct View {{ position:{field} }} fn read(rows:Query<View>) {{}} struct Root; impl Plugin for Root {{ fn build(&self,app:&mut App) {{ app.add_systems(Update,read); }} }}"
        ));
        let mut boundary = Boundary::fixture(&inventory, "fn:read");
        boundary.input = format!("ECS: {}", inventory.key("struct:Position"));
        boundary.output = "external: observed positions".into();
        assert!(
            boundary.references_from(&inventory, &Policy::default(), &mut BTreeSet::new()),
            "{field}"
        );
    }
    let inventory = Inventory::fixture(
        "use bevy_app::{App,Plugin}; use bevy_ecs::query::QueryData; mod model { #[derive(bevy_ecs::prelude::Component)] pub struct Position { x:f32 } } use model::*; #[derive(QueryData)] struct View { position:Option<&'static Position> } fn read(rows:bevy_ecs::system::Query<View>) {} struct Root; impl Plugin for Root { fn build(&self,app:&mut App) { app.add_systems(bevy_app::Update,read); } }",
    );
    let mut boundary = Boundary::fixture(&inventory, "fn:read");
    boundary.input = format!("ECS: {}", inventory.key("struct:Position"));
    boundary.output = "external: observed positions".into();
    assert!(boundary.references_from(&inventory, &Policy::default(), &mut BTreeSet::new()));
    for source in [
        "use bevy_ecs::prelude::*; use bevy_app::{App,Plugin}; use bevy_ecs::query::QueryData; #[derive(Component)] struct Position { x:f32 } #[derive(QueryData)] struct View { position:Option<Position> } fn read(rows:Query<View>) {} struct Root; impl Plugin for Root { fn build(&self,app:&mut App) { app.add_systems(Update,read); } }",
        "use bevy_ecs::prelude::*; use bevy_app::{App,Plugin}; use bevy_ecs::query::QueryData; struct Option<T> { value:T } #[derive(Component)] struct Position { x:f32 } #[derive(QueryData)] struct View { position:Option<&'static Position> } fn read(rows:Query<View>) {} struct Root; impl Plugin for Root { fn build(&self,app:&mut App) { app.add_systems(Update,read); } }",
        "use foreign::*; use bevy_app::{App,Plugin}; use bevy_ecs::query::QueryData; #[derive(bevy_ecs::prelude::Component)] struct Position { x:f32 } #[derive(QueryData)] struct View { position:Option<&'static Position> } fn read(rows:bevy_ecs::system::Query<View>) {} struct Root; impl Plugin for Root { fn build(&self,app:&mut App) { app.add_systems(bevy_app::Update,read); } }",
    ] {
        let inventory = Inventory::fixture(source);
        let mut boundary = Boundary::fixture(&inventory, "fn:read");
        boundary.input = format!("ECS: {}", inventory.key("struct:Position"));
        boundary.output = "external: observed positions".into();
        assert!(!boundary.references_from(&inventory, &Policy::default(), &mut BTreeSet::new()));
    }
}

#[test]
fn bundle_ownership_requires_actual_installation_and_flattened_canonical_fields() {
    for (extra, installation, expected) in [
        (
            "",
            "commands.spawn(Outer { inner:Inner { left:Left(1) }, right:Right(2) });",
            true,
        ),
        (
            "",
            "commands.entity(Entity::PLACEHOLDER).insert(Outer { inner:Inner { left:Left(1) }, right:Right(2) });",
            true,
        ),
        (
            "",
            "commands.spawn((ChildOf(Entity::PLACEHOLDER),Outer { inner:Inner { left:Left(1) }, right:Right(2) }));",
            true,
        ),
        (
            "struct ChildOf(Entity);",
            "commands.spawn((ChildOf(Entity::PLACEHOLDER),Outer { inner:Inner { left:Left(1) }, right:Right(2) }));",
            false,
        ),
        (
            "",
            "let value=Outer { inner:Inner { left:Left(1) }, right:Right(2) }; drop(value);",
            false,
        ),
        (
            "struct Fake; impl Fake { fn spawn<T>(&mut self,value:T){} }",
            "let mut fake=Fake; fake.spawn(Outer { inner:Inner { left:Left(1) }, right:Right(2) });",
            false,
        ),
        (
            "",
            "if false { commands.spawn(Outer { inner:Inner { left:Left(1) }, right:Right(2) }); }",
            false,
        ),
        (
            "",
            "#[cfg(any())] commands.spawn(Outer { inner:Inner { left:Left(1) }, right:Right(2) });",
            false,
        ),
        (
            "",
            "let closure=|| { commands.spawn(Outer { inner:Inner { left:Left(1) }, right:Right(2) }); };",
            false,
        ),
    ] {
        let source = format!(
            "use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; #[derive(Component)] struct Left(i32); #[derive(Component)] struct Right(i32); #[derive(Bundle)] struct Inner{{left:Left}} #[derive(Bundle)] struct Outer{{inner:Inner,right:Right}} {extra} fn install(mut commands:Commands){{{installation}}} struct OwnerPlugin; impl Plugin for OwnerPlugin{{fn build(&self,app:&mut App){{app.add_systems(Update,install);}}}}"
        );
        let inventory = Inventory::fixture(&source);
        for key in ["struct:Inner", "struct:Outer"] {
            assert_eq!(
                inventory.canonical(
                    &inventory.entries[&inventory.key(key)],
                    &Policy::default(),
                    &mut BTreeSet::new()
                ),
                expected,
                "{key}: {installation}"
            );
        }
    }
}

#[test]
fn bundle_constructors_and_aliases_preserve_the_actual_component_graph() {
    for source in [
        "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::{Bundle as Group,Component,Commands}; #[derive(Component)] struct State(u32);type Leaf=State; #[derive(Group)] struct Inner{state:Leaf} impl Inner{fn new()->Self{Self{state:State(1)}}} #[derive(Group)] struct Outer{inner:Inner} impl Outer{fn new(inner:Inner)->Self{Self{inner}}} type Alias=Outer; fn install(mut commands:Commands){commands.spawn(Alias::new(Inner::new()));} struct OwnerPlugin; impl Plugin for OwnerPlugin{fn build(&self,app:&mut App){app.add_systems(Update,install);}}",
        "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::{Bundle as Group,Component,Commands}; use bevy_ecs::system::SystemParam; #[derive(Component)] struct State(u32);type Leaf=State; #[derive(Group)] struct Inner{state:Leaf} impl Inner{fn new()->Self{Self{state:State(1)}}} #[derive(Group)] struct Outer{inner:Inner} impl Outer{fn new(inner:Inner)->Self{Self{inner}}} type Alias=Outer; #[derive(SystemParam)] struct Transfer<'w,'s>{commands:Commands<'w,'s>} impl Transfer<'_,'_>{fn spawn(&mut self){self.commands.spawn(Alias::new(Inner::new()));}} fn install(mut transfer:Transfer){transfer.spawn();} struct OwnerPlugin; impl Plugin for OwnerPlugin{fn build(&self,app:&mut App){app.add_systems(Update,install);}}",
        "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::{Bundle as Group,Component,Commands}; use bevy_ecs::system::SystemParam; #[derive(Component)] struct State(u32);type Leaf=State; #[derive(Group)] struct Inner{state:Leaf} impl Inner{fn new()->Self{Self{state:State(1)}}} #[derive(Group)] struct Outer{inner:Inner} impl Outer{fn new(inner:Inner)->Self{Self{inner}}} type Alias=Outer; #[derive(SystemParam)] struct Transfer<'w,'s>{commands:Commands<'w,'s>} fn install(mut transfer:Transfer){transfer.commands.spawn(Alias::new(Inner::new()));} struct OwnerPlugin; impl Plugin for OwnerPlugin{fn build(&self,app:&mut App){app.add_systems(Update,install);}}",
    ] {
        let inventory = Inventory::fixture(source);
        for key in [
            "struct:Inner",
            "struct:Outer",
            "impl:Inner",
            "impl:Outer",
            "alias:Alias",
            "alias:Leaf",
        ] {
            assert!(
                inventory.canonical(
                    &inventory.entries[&inventory.key(key)],
                    &Policy::default(),
                    &mut BTreeSet::new()
                ),
                "{key}: {source}"
            );
        }
    }
}

#[test]
fn bundle_ignored_or_unowned_fields_and_fake_derives_are_not_owners() {
    for declaration in [
        "struct Row{value:u32} #[derive(Component)] struct State{rows:Vec<Row>} #[derive(Bundle)] struct Outer{state:State}",
        "struct Engine{rows:Vec<u32>} #[derive(Component)] struct State(u32); #[derive(Bundle)] struct Outer{state:State,#[bundle(ignore)] engine:Engine}",
        "struct Bundle; #[derive(Component)] struct State(u32); #[derive(Bundle)] struct Outer{state:State}",
        "mod fake{pub struct Bundle;} #[derive(Component)] struct State(u32); #[derive(fake::Bundle)] struct Outer{state:State}",
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; {declaration} fn install(mut commands:Commands){{commands.entity(Entity::PLACEHOLDER).remove::<Outer>();}} struct OwnerPlugin; impl Plugin for OwnerPlugin{{fn build(&self,app:&mut App){{app.add_systems(Update,install);}}}}"
        ));
        assert!(!inventory.canonical(
            &inventory.entries[&inventory.key("struct:Outer")],
            &Policy::default(),
            &mut BTreeSet::new()
        ));
    }
}

#[test]
fn event_registration_resolves_concrete_traits_and_keeps_fixture_scope_separate() {
    let source = "use bevy_app::{App as Host,Plugin,Update}; use bevy_ecs::prelude::*; trait Intent:EntityEvent {fn value(&self)->u32;} #[derive(EntityEvent)] struct Request{entity:Entity,value:u32} impl Intent for Request{fn value(&self)->u32{self.value}} #[cfg(test)] #[derive(EntityEvent)] struct FixtureRequest{entity:Entity,value:u32} #[cfg(test)] impl Intent for FixtureRequest{fn value(&self)->u32{self.value}} fn receive<T:Intent>(input:On<T>){} struct OwnerPlugin; impl Plugin for OwnerPlugin{fn build(&self,app:&mut Host){app.add_observer(receive::<Request>); #[cfg(test)] app.add_observer(receive::<FixtureRequest>);}}";
    let inventory = Inventory::fixture(source);
    for key in [
        "struct:Request",
        "struct:FixtureRequest",
        "impl:Intent for FixtureRequest",
        "trait:Intent",
        "fn:receive",
    ] {
        assert!(
            inventory.canonical(
                &inventory.entries[&inventory.key(key)],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            "{key}"
        );
    }
    let fixture = &inventory.entries[&inventory.key("struct:FixtureRequest")];
    assert!(!inventory.event_used_keys.contains(&fixture.key));
    assert!(inventory.fixture_event_used_keys.contains(&fixture.key));
}

#[test]
fn event_trait_proof_refuses_fake_unused_and_unowned_implementors() {
    for (extra, event, registration) in [
        (
            "",
            "#[derive(EntityEvent)] struct Request{entity:Entity,value:u32}",
            "",
        ),
        (
            "struct EntityEvent;",
            "#[derive(EntityEvent)] struct Request{entity:Entity,value:u32}",
            "app.add_observer(receive::<Request>);",
        ),
        (
            "",
            "#[derive(Event)] struct Request{entity:Entity,value:u32}",
            "app.add_observer(receive::<Request>);",
        ),
        (
            "struct Engine{value:u32}",
            "#[derive(EntityEvent)] struct Request{entity:Entity,value:Engine}",
            "app.add_observer(receive::<Request>);",
        ),
        (
            "",
            "#[derive(EntityEvent)] struct Request{entity:Entity,value:u32}",
            "app.observe(receive::<Request>);",
        ),
        (
            "struct Fake;impl Fake{fn add_observer<T>(&mut self,value:T){}}",
            "#[derive(EntityEvent)] struct Request{entity:Entity,value:u32}",
            "let mut app=Fake;app.add_observer(receive::<Request>);",
        ),
        (
            "struct Fake;impl Fake{fn add_observer<T>(&mut self,value:T){}}",
            "#[derive(EntityEvent)] struct Request{entity:Entity,value:u32}",
            "let (mut app,_)= (Fake,0);app.add_observer(receive::<Request>);",
        ),
        (
            "",
            "#[derive(EntityEvent)] struct Request{entity:Entity,value:u32}",
            "if false {app.add_observer(receive::<Request>);}",
        ),
        (
            "",
            "#[derive(EntityEvent)] struct Request{entity:Entity,value:u32}",
            "#[cfg(any())] app.add_observer(receive::<Request>);",
        ),
        (
            "",
            "#[derive(EntityEvent)] struct Request{entity:Entity,value:u32}",
            "let closure=||{app.add_observer(receive::<Request>);};",
        ),
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin}}; use bevy_ecs::prelude::*; {extra} trait Intent:EntityEvent{{fn value(&self)->u32;}} {event} impl Intent for Request{{fn value(&self)->u32{{1}}}} fn receive<T:Intent>(input:On<T>){{}} struct OwnerPlugin; impl Plugin for OwnerPlugin{{fn build(&self,app:&mut App){{{registration}}}}}"
        ));
        assert!(
            !inventory.canonical(
                &inventory.entries[&inventory.key("trait:Intent")],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            "{event}: {registration}"
        );
    }
}

#[test]
fn event_fixture_registration_does_not_authorize_production_event_ownership() {
    let inventory = Inventory::fixture(
        "use bevy_app::{App,Plugin}; use bevy_ecs::prelude::*; #[derive(EntityEvent)] struct Request{entity:Entity} fn receive<T:EntityEvent>(input:On<T>){} struct OwnerPlugin; impl Plugin for OwnerPlugin{fn build(&self,app:&mut App){#[cfg(test)] app.add_observer(receive::<Request>);}}",
    );
    let event = &inventory.entries[&inventory.key("struct:Request")];
    assert!(!inventory.event_used_keys.contains(&event.key));
    assert!(inventory.fixture_event_used_keys.contains(&event.key));
    assert!(!inventory.canonical(event, &Policy::default(), &mut BTreeSet::new()));
}

#[test]
fn bundle_generic_storage_checks_concrete_retained_fields_and_scope() {
    for (value, installation, expected) in [
        (
            "u32",
            "commands.spawn(Outer::<u32,4>{state:State(1)});",
            true,
        ),
        (
            "Engine",
            "commands.entity(Entity::PLACEHOLDER).remove::<Outer<Engine,4>>();",
            false,
        ),
        (
            "Box<Engine>",
            "commands.entity(Entity::PLACEHOLDER).remove::<Outer<Box<Engine>,4>>();",
            false,
        ),
        (
            "u32",
            "#[cfg(test)] commands.entity(Entity::PLACEHOLDER).remove::<Outer<u32,4>>();",
            false,
        ),
        (
            "u32",
            "#[cfg(any())] let ignored=commands.entity(Entity::PLACEHOLDER).remove::<Outer<u32,4>>();",
            false,
        ),
    ] {
        let source = format!(
            "use bevy_app::{{App,Plugin,Update}};use bevy_ecs::prelude::*;struct Engine{{value:u32}} #[derive(Component)] struct State<T>(T); #[derive(Bundle)] struct Outer<T:Send+Sync+'static,const N:usize>{{state:State<T>}} fn install(mut commands:Commands){{{installation}}} struct OwnerPlugin;impl Plugin for OwnerPlugin{{fn build(&self,app:&mut App){{app.add_systems(Update,install);}}}}"
        );
        let inventory = Inventory::fixture(&source);
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("struct:Outer")],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected,
            "{value}: {installation}"
        );
    }
}

#[test]
fn bundle_receiver_identity_survives_aliases_but_not_shadow_or_dead_locals() {
    for (installation, expected) in [
        (
            "let mut world=World::new(); let value:Outer=Outer{state:State(1)};world.spawn(value);",
            true,
        ),
        (
            "let mut entity=commands.entity(Entity::PLACEHOLDER);entity.insert(Outer{state:State(1)});",
            true,
        ),
        (
            "let mut commands=Fake;commands.spawn(Outer{state:State(1)});",
            false,
        ),
        (
            "struct Plain<'w,'s>{commands:Commands<'w,'s>} let mut plain=Plain{commands};plain.commands.spawn(Outer{state:State(1)});",
            false,
        ),
        (
            "#[cfg(any())] let ignored=commands.spawn(Outer{state:State(1)});",
            false,
        ),
        (
            "#[cfg(test)] let ignored=commands.spawn(Outer{state:State(1)});",
            false,
        ),
        (
            "let future=async {commands.spawn(Outer{state:State(1)});};",
            false,
        ),
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin,Update}};use bevy_ecs::prelude::*;#[derive(Component)]struct State(u32);#[derive(Bundle)]struct Outer{{state:State}}struct Fake;impl Fake{{fn spawn<T>(&mut self,value:T){{}}}}fn install(mut commands:Commands){{{installation}}}struct OwnerPlugin;impl Plugin for OwnerPlugin{{fn build(&self,app:&mut App){{app.add_systems(Update,install);}}}}"
        ));
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("struct:Outer")],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected,
            "{installation}"
        );
    }
}
