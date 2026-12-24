use super::*;
use std::collections::BTreeSet;
use syn::Type;

#[cfg(all(test, feature = "ci-runtime"))]
mod query_data_behavior_oracle {
    use bevy_app::{App, Plugin, Update};
    use bevy_ecs::prelude::{
        ChildOf, Component, IntoScheduleConfigs, Name, Query, ResMut, Resource,
    };
    use bevy_ecs::query::QueryData;

    #[derive(Component)]
    struct Counter(i32);

    #[derive(Component)]
    struct Offset(i32);

    #[derive(QueryData)]
    #[query_data(mutable)]
    struct Inner {
        counter: &'static mut Counter,
    }

    #[derive(QueryData)]
    #[query_data(mutable)]
    struct View {
        inner: Inner,
        offset: Option<&'static Offset>,
        parent: Option<&'static ChildOf>,
        name: Option<&'static Name>,
    }

    impl ViewItem<'_, '_> {
        fn advance(&mut self) {
            self.inner.counter.0 += self.offset.map_or(1, |offset| offset.0);
        }
    }

    impl ViewReadOnlyItem<'_, '_> {
        fn observed(&self) -> i32 {
            self.inner.counter.0
        }
    }

    fn advance(mut views: Query<View>) {
        for mut view in &mut views {
            view.advance();
        }
    }

    #[derive(Resource, Default)]
    struct Observed(Vec<i32>);

    fn observe(views: Query<ViewReadOnly>, mut observed: ResMut<Observed>) {
        observed.0.clear();
        for view in &views {
            observed.0.push(view.observed());
        }
        observed.0.sort_unstable();
    }

    struct OwnerPlugin;

    impl Plugin for OwnerPlugin {
        fn build(&self, app: &mut App) {
            app.init_resource::<Observed>()
                .add_systems(Update, (advance, observe).chain());
        }
    }

    #[test]
    fn real_bevy_query_data_item_mutation_and_readonly_projection_agree() {
        let mut app = App::new();
        app.add_plugins(OwnerPlugin);
        let parent = app.world_mut().spawn_empty().id();
        let first = app
            .world_mut()
            .spawn((Counter(10), Offset(3), ChildOf(parent), Name::new("first")))
            .id();
        let second = app.world_mut().spawn(Counter(20)).id();
        app.update();
        app.update();
        assert_eq!(app.world().resource::<Observed>().0, vec![16, 22]);
        let mut query = app.world_mut().query::<ViewReadOnly>();
        let view = query.get(app.world(), first).unwrap();
        assert_eq!(view.parent.unwrap().parent(), parent);
        assert_eq!(view.name.unwrap().as_str(), "first");
        assert_eq!(app.world().get::<Counter>(first).unwrap().0, 16);
        assert_eq!(app.world().get::<Counter>(second).unwrap().0, 22);
        assert_eq!(app.world().get::<Offset>(first).unwrap().0, 3);
    }
}

#[test]
fn generated_query_data_binds_type_and_const_arguments_without_owned_engines() {
    for (argument, expected) in [
        ("Position", true),
        ("Plain", false),
        ("WrappedEngine", false),
    ] {
        let source = format!(
            "use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use bevy_ecs::query::QueryData; #[derive(Component)] struct Position{{value:u32}} struct Plain{{value:u32}} struct Row{{id:u32}} #[derive(Component)] struct WrappedEngine{{rows:Vec<Row>}} #[derive(Component)] struct Slot<const N:usize>([u8;N]); #[derive(QueryData)] struct View<T:Component,const N:usize> {{position:&'static T,slot:&'static Slot<N>}} impl ViewItem<'_, '_, {argument}, 3>{{fn count(&self)->u32{{1}}}} fn read(rows:Query<View<Position,3>>){{}} struct RootPlugin; impl Plugin for RootPlugin{{fn build(&self,app:&mut App){{app.add_systems(Update,read);}}}}"
        );
        let inventory = Inventory::fixture(&source);
        let entry = inventory.entries.values().find(|entry| matches!(&entry.implemented_type, Some(Type::Path(value)) if value.path.segments.last().is_some_and(|segment| segment.ident == "ViewItem"))).unwrap();
        assert_eq!(
            inventory.canonical(entry, &Policy::default(), &mut BTreeSet::new()),
            expected,
            "{argument}"
        );
    }
}

#[test]
fn generated_query_data_name_collisions_and_wrong_namespaces_fail_closed() {
    let source = "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::*; mod first {use bevy_ecs::prelude::*; use bevy_ecs::query::QueryData; #[derive(Component)] pub struct Position{value:u32} #[derive(QueryData)] pub struct View{position:&'static Position}} mod second {use bevy_ecs::prelude::*; use bevy_ecs::query::QueryData; #[derive(Component)] pub struct Position{value:u32} #[derive(QueryData)] pub struct View{position:&'static Position}} impl second::ViewItem<'_, '_>{fn count(&self)->u32{1}} fn read(rows:Query<first::View>){} struct RootPlugin; impl Plugin for RootPlugin{fn build(&self,app:&mut App){app.add_systems(Update,read);}}";
    let inventory = Inventory::fixture(source);
    let entry = inventory.entries.values().find(|entry| matches!(&entry.implemented_type, Some(Type::Path(value)) if value.path.segments.last().is_some_and(|segment| segment.ident == "ViewItem"))).unwrap();
    assert!(!inventory.canonical(entry, &Policy::default(), &mut BTreeSet::new()));
    let collision = Inventory::fixture(
        "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::*; use bevy_ecs::query::QueryData; #[derive(Component)] struct Position{value:u32} #[derive(QueryData)] struct View{position:&'static Position} #[derive(Component)] struct ViewItem{owned:Vec<Position>} fn read(rows:Query<View>){} struct RootPlugin; impl Plugin for RootPlugin{fn build(&self,app:&mut App){app.add_systems(Update,read);}}",
    );
    assert!(
        Policy::default()
            .audit(&collision)
            .iter()
            .any(|error| error.contains("generated QueryData identity collides"))
    );
}

#[test]
fn generated_query_data_associations_invalidate_missing_owner_cache() {
    let mut inventory = Inventory::default();
    inventory.source("crates/util/fixture/src/lib.rs", "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::*; use bevy_ecs::system::Query; use crate::data::*; mod data; fn read(rows:Query<View>){} struct RootPlugin; impl Plugin for RootPlugin{fn build(&self,app:&mut App){app.add_systems(Update,read);}}");
    inventory.resolve_usage();
    assert!(
        inventory
            .resolve("fixture::data", "ViewItem", &mut BTreeSet::new())
            .is_none()
    );
    inventory.source("crates/util/fixture/src/data.rs", "use bevy_ecs::prelude::*; use bevy_ecs::query::QueryData; #[derive(Component)] pub struct Position{value:u32} #[derive(QueryData)] pub struct View{position:&'static Position} impl ViewItem<'_, '_>{fn count(&self)->u32{1}}");
    inventory.resolve_usage();
    let item = inventory
        .resolve("fixture::data", "ViewItem", &mut BTreeSet::new())
        .unwrap();
    assert!(inventory.canonical(item, &Policy::default(), &mut BTreeSet::new()));
}

#[test]
fn generated_query_data_projects_aliases_from_the_resolved_namespace() {
    for reverse in [false, true] {
        let mut source = vec![
            (
                "crates/util/fixture/src/lib.rs",
                "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::*; use bevy_ecs::query::QueryData; mod data; use data::Inner as Alias; #[derive(Component)] pub struct Position { pub value:u32 } #[derive(QueryData)] #[query_data(mutable)] struct View { inner:Alias } impl ViewReadOnlyItem<'_, '_> { fn count(&self)->u32 { self.inner.position.value } } fn read(rows:Query<ViewReadOnly>){} struct RootPlugin; impl Plugin for RootPlugin{fn build(&self,app:&mut App){app.add_systems(Update,read);}}",
            ),
            (
                "crates/util/fixture/src/data.rs",
                "use bevy_ecs::query::QueryData; use crate::Position; #[derive(QueryData)] #[query_data(mutable)] pub struct Inner { pub position:&'static mut Position }",
            ),
        ];
        if reverse {
            source.reverse();
        }
        let mut inventory = Inventory::default();
        for (path, source) in source {
            inventory.source(path, source);
        }
        inventory.resolve_usage();
        let entry = inventory.entries.values().find(|entry| matches!(&entry.implemented_type, Some(Type::Path(value)) if value.path.segments.last().is_some_and(|segment| segment.ident == "ViewReadOnlyItem"))).unwrap();
        assert!(
            inventory.canonical(entry, &Policy::default(), &mut BTreeSet::new()),
            "reverse={reverse}"
        );
        let generated = inventory
            .resolve("fixture", "ViewReadOnlyItem", &mut BTreeSet::new())
            .unwrap();
        let nested = &generated.field_types[0];
        assert!(inventory.borrowed_type(
            &generated.namespace,
            nested,
            &inventory.entries[&inventory.key("struct:Position")],
            true,
            false,
            &mut BTreeSet::new()
        ));
    }
}

#[test]
fn query_data_generated_item_methods_require_the_actual_used_descriptor() {
    for (derive, options, query, owner, expected) in [
        (
            "QueryData",
            "#[query_data(mutable)]",
            "View",
            "ViewItem",
            true,
        ),
        (
            "QueryData",
            "#[query_data(mutable)]",
            "ViewReadOnly",
            "ViewReadOnlyItem",
            true,
        ),
        ("QueryData", "", "View", "ViewItem", true),
        ("QueryData", "", "View", "ViewReadOnlyItem", false),
        ("", "", "View", "ViewItem", false),
        (
            "QueryData",
            "#[query_data(mutable)]",
            "&Position",
            "ViewItem",
            false,
        ),
    ] {
        let derive = if derive.is_empty() {
            String::new()
        } else {
            format!("#[derive({derive})]")
        };
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use bevy_ecs::query::QueryData; #[derive(Component)] struct Position {{ value:u32 }} {derive} {options} struct View {{ position:&'static Position }} impl {owner}<'_, '_> {{ fn value(&self)->u32 {{ self.position.value }} }} fn read(rows:Query<{query}>) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self,app:&mut App) {{ app.add_systems(Update,read); }} }}"
        ));
        let entry = inventory.entries.values().find(|entry| matches!(&entry.implemented_type, Some(Type::Path(value)) if value.path.segments.last().is_some_and(|segment| segment.ident == owner))).expect("declared generated Item implementation");
        assert_eq!(
            inventory.canonical(entry, &Policy::default(), &mut BTreeSet::new()),
            expected,
            "{derive} {options} {query} {owner}"
        );
    }
}

#[test]
fn query_data_is_owned_only_through_registered_queries() {
    for (registered, suffix) in [(true, "struct:View"), (false, "struct:Unused")] {
        let source = if registered {
            "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::*; use bevy_ecs::query::QueryData; #[derive(Component)] struct Position { x:f32 } #[derive(QueryData)] struct View { position:&'static Position } fn read(rows:Query<View>) {} struct Root; impl Plugin for Root { fn build(&self,app:&mut App) { app.add_systems(Update,read); } }"
        } else {
            "use bevy_ecs::query::QueryData; #[derive(QueryData)] struct Unused { value:&'static String }"
        };
        let inventory = Inventory::fixture(source);
        let key = inventory.key(suffix);
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&key],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            registered
        );
    }
}

#[test]
fn a_binary_import_cannot_replace_its_library_export() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/fixture/src/lib.rs",
        "mod settings; mod engine; pub use settings::Settings;",
    );
    inventory.source(
        "crates/util/fixture/src/settings.rs",
        "#[derive(Component)] pub struct Settings { value:u32 }",
    );
    inventory.source("crates/util/fixture/src/engine.rs", "use crate::Settings; fn read(state:Query<&Settings>) {} struct Root; impl Plugin for Root { fn build(&self,app:&mut App) { app.add_systems(Update,read); } }");
    inventory.source(
        "crates/util/fixture/src/main.rs",
        "use fixture::Settings; struct Unowned { value:String } fn main() {}",
    );
    inventory.resolve_usage();
    let key = inventory.key("struct:Settings");
    assert!(inventory.canonical(
        &inventory.entries[&key],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    let key = inventory.key("struct:Unowned");
    assert!(!inventory.canonical(
        &inventory.entries[&key],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn binary_module_ownership_requires_the_declared_source_and_one_crate_context() {
    for (source, shared, accepted) in [
        ("state.rs", false, true),
        ("different.rs", false, false),
        ("state.rs", true, false),
    ] {
        let mut inventory = Inventory::default();
        if shared {
            inventory.source(
                "crates/util/fixture/src/lib.rs",
                "mod state; pub use state::State;",
            );
        }
        inventory.source("crates/util/fixture/src/main.rs", "use bevy_app::App; use bevy_ecs::prelude::*; mod state; fn read(rows:Query<&state::State>) {} fn main() { let mut app=App::new(); app.add_systems(Update,read); }");
        inventory.source(
            &format!("crates/util/fixture/src/{source}"),
            "use bevy_ecs::prelude::*; #[derive(Component)] pub struct State { value:u32 }",
        );
        inventory.resolve_usage();
        let key = inventory.key("struct:State");
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&key],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            accepted,
            "{source}, shared={shared}"
        );
    }
}

#[test]
fn ordinary_main_and_lib_modules_resolve_children_under_their_stem() {
    for module in ["main", "lib"] {
        let mut inventory = Inventory::default();
        inventory.source(
            "crates/util/fixture/src/lib.rs",
            &format!("mod tools; fn read(rows:Query<&tools::{module}::state::State>) {{}} struct Root; impl Plugin for Root {{ fn build(&self,app:&mut App) {{ app.add_systems(Update,read); }} }}"),
        );
        inventory.source(
            "crates/util/fixture/src/tools.rs",
            &format!("pub mod {module};"),
        );
        inventory.source(
            &format!("crates/util/fixture/src/tools/{module}.rs"),
            "pub mod state;",
        );
        inventory.source(
            &format!("crates/util/fixture/src/tools/{module}/state.rs"),
            "#[derive(Component)] pub struct State { value:u32 }",
        );
        inventory.resolve_usage();
        let key = inventory.key("struct:State");
        assert!(
            inventory.canonical(
                &inventory.entries[&key],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            "ordinary {module}.rs"
        );
    }
}

#[test]
fn ambiguous_module_files_cannot_prove_ownership_through_a_unique_symbol() {
    let mut inventory = Inventory::default();
    inventory.source("crates/util/fixture/src/main.rs", "use bevy_app::App; use bevy_ecs::prelude::*; mod state; fn read(rows:Query<&state::State>) {} fn main() { let mut app=App::new(); app.add_systems(Update,read); }");
    inventory.source(
        "crates/util/fixture/src/state.rs",
        "use bevy_ecs::prelude::*; #[derive(Component)] pub struct State { value:u32 }",
    );
    inventory.source("crates/util/fixture/src/state/mod.rs", "pub struct Other;");
    inventory.resolve_usage();
    let key = inventory.key("struct:State");
    assert!(!inventory.canonical(
        &inventory.entries[&key],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn module_resolution_preserves_named_binary_roots_and_raw_inline_names() {
    for raw in [false, true] {
        let mut inventory = Inventory::default();
        if raw {
            inventory.source("crates/util/fixture/src/main.rs", "use bevy_app::App; use bevy_ecs::prelude::*; mod r#async { pub mod state; } fn read(rows:Query<&r#async::state::State>) {} fn main() { let mut app=App::new(); app.add_systems(Update,read); }");
            inventory.source(
                "crates/util/fixture/src/async/state.rs",
                "use bevy_ecs::prelude::*; #[derive(Component)] pub struct State { value:u32 }",
            );
        } else {
            inventory.source("crates/util/fixture/src/bin/example.rs", "use bevy_app::App; use bevy_ecs::prelude::*; #[derive(Component)] struct State { value:u32 } fn read(rows:Query<&crate::State>) {} fn main() { let mut app=App::new(); app.add_systems(Update,read); }");
        }
        inventory.resolve_usage();
        let key = inventory.key("struct:State");
        assert!(
            inventory.canonical(
                &inventory.entries[&key],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            "raw={raw}"
        );
    }
}

#[test]
fn module_barrel_reexports_can_revisit_a_completed_prefix_without_a_false_cycle() {
    let mut inventory = Inventory::default();
    inventory.source("crates/util/fixture/src/lib.rs", "use bevy_app::{App,Plugin}; use bevy_ecs::prelude::*; mod host; pub use host::{stack,active_pane}; fn read(rows:Query<&stack::State>) {} struct Root; impl Plugin for Root { fn build(&self,app:&mut App) { app.add_systems(Update,read); } }");
    inventory.source(
        "crates/util/fixture/src/host.rs",
        "pub mod stack; pub mod active_pane;",
    );
    inventory.source(
        "crates/util/fixture/src/host/stack.rs",
        "pub use crate::active_pane::State;",
    );
    inventory.source(
        "crates/util/fixture/src/host/active_pane.rs",
        "use bevy_ecs::prelude::*; #[derive(Component)] pub struct State { value:u32 }",
    );
    inventory.resolve_usage();
    let key = inventory.key("struct:State");
    assert!(inventory.canonical(
        &inventory.entries[&key],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn adapter_owner_values_require_a_used_canonical_root_and_real_field_edges() {
    for (field, registered, accepted) in [
        ("page:Page", true, true),
        ("value:u32", true, false),
        ("page:Page", false, false),
    ] {
        let registration = if registered {
            "app.add_systems(Update, read);"
        } else {
            ""
        };
        let inventory = Inventory::fixture(&format!(
            "#[derive(Component)] struct Root {{ {field} }} struct Page {{ value:u32 }} impl Page {{ fn render(&self) {{ let _codec=Codec; }} }} struct Codec; fn read(rows:Query<&Root>) {{}} struct PluginRoot; impl Plugin for PluginRoot {{ fn build(&self,app:&mut App) {{ {registration} }} }}"
        ));
        let mut boundary = Boundary::fixture(&inventory, "struct:Codec");
        boundary.owner = Some(inventory.key("struct:Page"));
        boundary.input = format!("ECS: {}", inventory.key("struct:Root"));
        boundary.output = "external: scoped native codec output".into();
        let mut policy = Policy::default();
        policy.values.push(ValueOwner {
            key: inventory.key("struct:Page"),
            owner: inventory.key("struct:Root"),
            lifetime: "immutable page metadata retained by the root entity".into(),
        });
        policy.boundaries.push(boundary.clone());
        assert_eq!(
            boundary.references_from(&inventory, &policy, &mut BTreeSet::new()),
            accepted,
            "{field}, registered={registered}"
        );
    }
}

#[test]
fn self_qualified_contracts_belong_to_the_contract_crate() {
    for (path, accepted) in [
        ("crates/sdk/vmux_api/src/lib.rs", true),
        ("crates/feature/sample/src/lib.rs", false),
    ] {
        let mut inventory = Inventory::default();
        inventory.source(
            path,
            "#[crate::contract] pub struct Payload { value:String }",
        );
        inventory.resolve_usage();
        let key = inventory.key("struct:Payload");
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&key],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            accepted
        );
    }
}

#[test]
fn renderer_ownership_follows_component_nodes_and_ignores_labels() {
    for (body, referenced) in [
        ("rsx! { Child {} }", true),
        ("rsx! { div { \"Child\" } }", false),
    ] {
        let inventory = Inventory::fixture(&format!(
            "#[component] fn Child() -> Element {{ rsx! {{ div {{}} }} }} #[component] fn Parent() -> Element {{ {body} }}"
        ));
        let parent = inventory.key("fn:Parent");
        let child = inventory.key("fn:Child");
        assert_eq!(
            inventory.owner_references(&inventory.entries[&parent], &inventory.entries[&child]),
            referenced
        );
    }
}

#[test]
fn nested_adapter_owners_retain_the_root_contract() {
    let inventory = Inventory::fixture(
        "#[vmux_api::contract] struct View { value:u32 } struct Root { view:View, middle:Middle } struct Middle { leaf:Leaf } struct Leaf;",
    );
    let mut policy = Policy::default();
    for (name, owner) in [
        ("struct:Root", None),
        ("struct:Middle", Some("struct:Root")),
        ("struct:Leaf", Some("struct:Middle")),
    ] {
        let mut boundary = Boundary::fixture(&inventory, name);
        boundary.input = format!("ECS: {}", inventory.key("struct:View"));
        boundary.output = "external: bounded rendering".into();
        boundary.owner = owner.map(|owner| inventory.key(owner));
        policy.boundaries.push(boundary);
    }
    let leaf = policy.boundaries.last().unwrap();
    assert!(leaf.references_from(&inventory, &policy, &mut BTreeSet::new()));
    policy.boundaries[1].owner = Some(inventory.key("struct:Leaf"));
    assert!(!policy.boundaries.last().unwrap().references_from(
        &inventory,
        &policy,
        &mut BTreeSet::new()
    ));
}

#[test]
fn embedded_script_ownership_requires_an_actual_include() {
    for (body, included) in [("include_str!(\"boot.sh\")", true), ("\"boot.sh\"", false)] {
        let mut inventory = Inventory::default();
        inventory.source(
            "crates/util/fixture/src/adapter.rs",
            &format!("struct Adapter; impl Adapter {{ fn script() -> &'static str {{ {body} }} }}"),
        );
        inventory.script("crates/util/fixture/src/boot.sh", "exit 0");
        let owner = inventory.key("struct:Adapter");
        let script = inventory.key("boot.sh||script");
        assert_eq!(
            inventory.owner_references(&inventory.entries[&owner], &inventory.entries[&script]),
            included
        );
    }
}

#[test]
fn codec_boundaries_use_their_declared_canonical_endpoint() {
    let inventory = Inventory::fixture(
        "#[vmux_api::ui_event] struct Received { bytes: Vec<u8> } #[vmux_api::ui_state] struct Theme { dark: bool } struct Codec { bytes: Vec<u8> } impl Codec { fn decode(self) -> Received { Received { bytes: self.bytes } } }",
    );
    let mut policy = Policy::default();
    for key in ["struct:Codec", "impl:Codec"] {
        let mut boundary = Boundary::fixture(&inventory, key);
        boundary.interface = "network: external byte frame codec".into();
        boundary.input = "external: framed bytes".into();
        boundary.output = format!("ECS: {}", inventory.key("struct:Received"));
        policy.boundaries.push(boundary);
    }
    assert!(policy.audit(&inventory).is_empty());
    for boundary in &mut policy.boundaries {
        boundary.output = format!("ECS: {}", inventory.key("struct:Theme"));
    }
    assert!(!policy.audit(&inventory).is_empty());
}

#[test]
fn trait_adapter_contracts_follow_the_same_owner_and_module() {
    let inventory = Inventory::fixture(
        "#[vmux_api::ui_event] struct Received { bytes: Vec<u8> } struct Codec { bytes: Vec<u8> } impl Codec { fn decode(self) -> Received { Received { bytes:self.bytes } } } impl Drop for Codec { fn drop(&mut self) {} }",
    );
    let mut boundary = Boundary::fixture(&inventory, "impl:Drop for Codec");
    boundary.input = "external: owned byte buffer".into();
    boundary.output = format!("ECS: {}", inventory.key("struct:Received"));
    assert!(boundary.references(&inventory));
    let unrelated = Inventory::fixture(
        "#[vmux_api::ui_event] struct Received { bytes:Vec<u8> } mod one { struct Codec; impl Drop for Codec { fn drop(&mut self) {} } } mod two { struct Codec; impl Codec { fn decode(self) -> super::Received { super::Received { bytes:vec![] } } } }",
    );
    boundary.key = unrelated.key("one|impl:Drop for Codec");
    boundary.fingerprint = unrelated.entries[&boundary.key].fingerprint.clone();
    boundary.output = format!("ECS: {}", unrelated.key("struct:Received"));
    assert!(!boundary.references(&unrelated));
}

#[test]
fn qualified_impl_owners_cannot_borrow_another_types_boundary_endpoint() {
    for source in [
        "#[vmux_api::ui_event] struct Received { bytes:Vec<u8> } mod one { pub struct Codec; } mod two { pub struct Codec; } impl Drop for one::Codec { fn drop(&mut self) {} } impl two::Codec { fn decode(self) -> Received { Received { bytes:vec![] } } }",
        "#[vmux_api::ui_event] struct Received { bytes:Vec<u8> } mod one { pub struct Codec; } mod two { pub struct Codec; } use two::Codec as Other; impl Drop for one::Codec { fn drop(&mut self) {} } impl Other { fn decode(self) -> Received { Received { bytes:vec![] } } }",
    ] {
        let inventory = Inventory::fixture(source);
        let mut boundary = Boundary::fixture(&inventory, "impl:Drop for one :: Codec");
        boundary.input = "external: byte buffer".into();
        boundary.output = format!("ECS: {}", inventory.key("struct:Received"));
        assert!(!boundary.references(&inventory));
    }
    let inventory = Inventory::fixture(
        "#[vmux_api::ui_event] struct Received { bytes:Vec<u8> } mod one { pub struct Codec; } use one::Codec as Same; impl Drop for one::Codec { fn drop(&mut self) {} } impl Same { fn decode(self) -> Received { Received { bytes:vec![] } } }",
    );
    let mut boundary = Boundary::fixture(&inventory, "impl:Drop for one :: Codec");
    boundary.input = "external: byte buffer".into();
    boundary.output = format!("ECS: {}", inventory.key("struct:Received"));
    assert!(boundary.references(&inventory));
}

#[test]
fn path_overridden_module_exports_cannot_establish_standard_type_bindings() {
    for attribute in [
        "#[path=\"implementation.rs\"]",
        "#[cfg_attr(target_os=\"linux\",path=\"implementation.rs\")]",
        "#[cfg_attr(feature=\"host\",cfg_attr(target_os=\"linux\",path=\"implementation.rs\"))]",
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/sample/src/lib.rs", &format!("{attribute} mod adapter; use adapter::*; #[derive(Message)] struct Completed {{ result: std::result::Result<u64,String> }} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_message::<Completed>(); }} }}"));
        inventory.source("crates/sample/src/adapter.rs", "");
        inventory.source(
            "crates/sample/src/implementation.rs",
            "pub mod std { pub mod result { pub struct Result<T,E> { value:T,error:E } } }",
        );
        inventory.resolve_usage();
        let entry = &inventory.entries[&inventory.key("struct:Completed")];
        assert!(!inventory.canonical(entry, &Policy::default(), &mut BTreeSet::new()));
    }
}

#[test]
fn module_directory_exports_keep_their_logical_namespace() {
    let mut inventory = Inventory::default();
    inventory.source("crates/sample/src/lib.rs", "mod adapter; use adapter::*; #[derive(Message)] struct Completed { result: std::result::Result<u64,String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }");
    inventory.source(
        "crates/sample/src/adapter/mod.rs",
        "pub mod std { pub mod result { pub struct Result<T,E> { value:T,error:E } } }",
    );
    inventory.resolve_usage();
    let entry = &inventory.entries[&inventory.key("struct:Completed")];
    assert!(!inventory.canonical(entry, &Policy::default(), &mut BTreeSet::new()));
}

#[test]
fn inline_module_path_overrides_block_unproven_descendant_exports() {
    let mut inventory = Inventory::default();
    inventory.source("crates/sample/src/lib.rs", "#[path=\"alternate\"] mod facade { mod inner; pub use inner::*; } use facade::*; #[derive(Message)] struct Completed { result:std::result::Result<u64,String> } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Completed>(); } }");
    inventory.source(
        "crates/sample/src/alternate/inner.rs",
        "pub mod std { pub mod result { pub struct Result<T,E> { value:T,error:E } } }",
    );
    inventory.resolve_usage();
    let entry = &inventory.entries[&inventory.key("struct:Completed")];
    assert!(!inventory.canonical(entry, &Policy::default(), &mut BTreeSet::new()));
}

#[test]
fn ui_projection_inputs_require_a_rendering_or_transport_boundary() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/sdk/vmux_ecs/src/ui_state.rs",
        "#[derive(Component)] pub struct UiState<T>(T);",
    );
    inventory.source("fixture.rs", "use vmux_ecs::ui_state::UiState; #[vmux_api::ui_state] struct View { allowed: bool } fn authorize(state: Query<&UiState<View>>) -> bool { true } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, authorize); } }");
    inventory.resolve_usage();
    let key = inventory.key("fn:authorize");
    assert!(!inventory.canonical(
        &inventory.entries[&key],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn test_only_expressions_and_nested_items_do_not_prove_production_ownership() {
    for attribute in ["#[cfg(test)]", "#[cfg_attr(not(test), cfg(test))]"] {
        let source = format!(
            "#[derive(Message)] struct Received; struct Child; impl Plugin for Child {{ fn build(&self, app: &mut App) {{ app.add_message::<Received>(); }} }} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ {attribute} app.add_plugins(Child); }} }}"
        );
        let inventory = Inventory::fixture(&source);
        let mut boundary = Boundary::fixture(&inventory, "struct:Root");
        boundary.input = format!("ECS: {}", inventory.key("struct:Received"));
        boundary.output = "external: installed production plugin graph".into();
        assert!(!boundary.references(&inventory));
        let source = format!(
            "enum Mode {{ Active }} #[derive(Component)] struct State; impl State {{ fn production(&self) {{ {attribute} fn accept(mode: Mode) {{}} }} }} fn read(states: Query<&State>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }}"
        );
        let inventory = Inventory::fixture(&source);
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
}

#[test]
fn owned_constants_resolve_their_qualified_declarations() {
    let inventory = Inventory::fixture(
        "mod one { pub const LIMIT: usize = 1; } mod two { pub const LIMIT: usize = 2; } #[derive(Component)] struct State; impl State { fn limit(&self) -> usize { one::LIMIT } } fn read(states: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    );
    let mut policy = Policy::default();
    policy.values.push(ValueOwner {
        key: inventory.key("one|const:LIMIT"),
        owner: inventory.key("struct:State"),
        lifetime: "one canonical capability lookup".into(),
    });
    assert!(inventory.canonical(
        &inventory.entries[&policy.values[0].key],
        &policy,
        &mut BTreeSet::new()
    ));
    policy.values[0].key = inventory.key("two|const:LIMIT");
    assert!(!inventory.canonical(
        &inventory.entries[&policy.values[0].key],
        &policy,
        &mut BTreeSet::new()
    ));
}

#[test]
fn plugin_values_exclude_attributed_tuple_members_and_follow_only_struct_constructors() {
    for (value, expected) in [
        ("(#[cfg(test)] Child, Empty)", false),
        ("(#[cfg_attr(not(test),cfg(test))] Child, Empty)", false),
        ("Child { marker: PhantomData::<Empty> }", true),
        ("Empty { marker: PhantomData::<Child> }", false),
    ] {
        let source = format!(
            "#[derive(Message)] struct Received; struct Child; impl Plugin for Child {{ fn build(&self, app: &mut App) {{ app.add_message::<Received>(); }} }} struct Empty; impl Plugin for Empty {{ fn build(&self, app: &mut App) {{}} }} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_plugins({value}); }} }}"
        );
        let inventory = Inventory::fixture(&source);
        let mut boundary = Boundary::fixture(&inventory, "struct:Root");
        boundary.input = format!("ECS: {}", inventory.key("struct:Received"));
        boundary.output = "external: installed production graph".into();
        assert_eq!(boundary.references(&inventory), expected, "{value}");
    }
}

#[test]
fn imported_system_aliases_retain_exclusive_constructor_usage() {
    let inventory = Inventory::fixture(
        "use bevy_ecs::system::SystemState; use self::read as run; #[derive(Component)] struct State; #[derive(SystemParam)] struct Params { states: Query<&State> } fn read(world: &mut World) { let mut state = SystemState::<Params>::new(world); state.get_mut(world); } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, run); } }",
    );
    assert!(inventory.canonical(
        &inventory.entries[&inventory.key("struct:State")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    let inventory = Inventory::fixture(
        "use bevy_ecs::system::SystemState; #[derive(Component)] struct State; #[derive(SystemParam)] struct Params { states: Query<&State> } fn read(world: &mut World) { let mut state = SystemState::<Params>::new(world); state.get_mut(world); }",
    );
    assert!(!inventory.canonical(
        &inventory.entries[&inventory.key("struct:State")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn possible_test_attributes_do_not_exempt_production_functions() {
    let inventory =
        Inventory::fixture("#[cfg_attr(feature = \"debug\", test)] fn unregistered() {}");
    assert!(!inventory.canonical(
        &inventory.entries[&inventory.key("fn:unregistered")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    let inventory = Inventory::fixture("#[test] fn unit_test() {}");
    assert!(inventory.canonical(
        &inventory.entries[&inventory.key("fn:unit_test")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn test_only_local_initializers_and_match_arms_do_not_compose_plugins() {
    for attribute in ["#[cfg(test)]", "#[cfg_attr(not(test), cfg(test))]"] {
        for body in [
            format!("{attribute} let _ = app.add_plugins(Child);"),
            format!("match 1 {{ {attribute} 0 => app.add_plugins(Child), _ => app }};"),
        ] {
            let source = format!(
                "#[derive(Message)] struct Received; struct Child; impl Plugin for Child {{ fn build(&self, app: &mut App) {{ app.add_message::<Received>(); }} }} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ {body} }} }}"
            );
            let inventory = Inventory::fixture(&source);
            let mut boundary = Boundary::fixture(&inventory, "struct:Root");
            boundary.input = format!("ECS: {}", inventory.key("struct:Received"));
            boundary.output = "external: installed production plugin graph".into();
            assert!(!boundary.references(&inventory));
        }
    }
}
