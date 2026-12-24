use super::*;
use std::collections::BTreeSet;
use syn::Type;

#[test]
fn event_open_plugin_parameters_do_not_resolve_same_named_concrete_types() {
    for (argument, expected) in [("S", false), ("self::S", true)] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin}};use bevy_ecs::prelude::*;trait Intent:EntityEvent{{}}#[derive(EntityEvent)]struct S{{entity:Entity,value:u32}}impl Intent for S{{}}fn receive<T:Intent>(event:On<T>){{}}struct BridgePlugin<S>(std::marker::PhantomData<S>);impl<S:Intent>Plugin for BridgePlugin<S>{{fn build(&self,app:&mut App){{app.add_observer(receive::<{argument}>);}}}}"
        ));
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("trait:Intent")],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected,
            "{argument}"
        );
    }
    let inventory = Inventory::fixture(
        "use bevy_app::{App,Plugin};use bevy_ecs::prelude::*;trait State:Send+Sync+'static{type Update:Send+Sync+'static;}struct Input;impl State for Input{type Update=u32;}trait Intent:EntityEvent{}#[derive(EntityEvent)]struct Request<S:State>{entity:Entity,value:S::Update}impl Intent for Request<Input>{}fn receive<T:Intent>(event:On<T>){}struct OwnerPlugin;impl Plugin for OwnerPlugin{fn build(&self,app:&mut App){app.add_observer(receive::<Request<Input>>);}}",
    );
    assert!(!inventory.canonical(
        &inventory.entries[&inventory.key("trait:Intent")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn event_generic_instances_refuse_wrong_impl_patterns_and_hidden_payloads() {
    for (payload, implementation, registration, expected) in [
        (
            "u32",
            "impl Intent for Request<u32,4>{}",
            "app.add_observer(receive::<Request<u32,4>>);",
            true,
        ),
        (
            "u32",
            "impl Intent for Request<u32,4>{}",
            "app.add_observer(receive::<Alias>);",
            true,
        ),
        (
            "u32",
            "impl Intent for Request<u32,4>{}",
            "app.add_observer(receive::<Request<u32,5>>);",
            false,
        ),
        (
            "u32",
            "impl Intent for Request<u32,4>{}",
            "app.add_observer(receive::<Request<String,4>>);",
            false,
        ),
        (
            "(u32,u32)",
            "impl<T:Send+Sync+'static>Intent for Request<(T,T),4>{}",
            "app.add_observer(receive::<Request<(u32,u32),4>>);",
            true,
        ),
        (
            "(u32,String)",
            "impl<T:Send+Sync+'static>Intent for Request<(T,T),4>{}",
            "app.add_observer(receive::<Request<(u32,String),4>>);",
            false,
        ),
        (
            "std::result::Result<u32,String>",
            "impl Intent for Request<std::result::Result<u32,String>,4>{}",
            "app.add_observer(receive::<Request<std::result::Result<u32,String>,4>>);",
            true,
        ),
        (
            "Engine",
            "impl Intent for Request<Engine,4>{}",
            "app.add_observer(receive::<Request<Engine,4>>);",
            false,
        ),
        (
            "Box<Engine>",
            "impl Intent for Request<Box<Engine>,4>{}",
            "app.add_observer(receive::<Request<Box<Engine>,4>>);",
            false,
        ),
        (
            "u32",
            "#[cfg(test)]impl Intent for Request<u32,4>{}",
            "app.add_observer(receive::<Request<u32,4>>);",
            false,
        ),
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin}};use bevy_ecs::prelude::*;struct Engine{{value:u32}}mod unrelated{{pub struct Result<T>{{value:T}}}}trait Intent:EntityEvent{{}}#[derive(EntityEvent)]struct Request<T:Send+Sync+'static,const N:usize>{{entity:Entity,value:T}}type Alias=Request<u32,4>;{implementation}fn receive<T:Intent>(input:On<T>){{}}struct OwnerPlugin;impl Plugin for OwnerPlugin{{fn build(&self,app:&mut App){{{registration}}}}}"
        ));
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("trait:Intent")],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected,
            "{payload}: {registration}"
        );
        if expected && registration.contains("::<Alias>") {
            assert!(inventory.canonical(
                &inventory.entries[&inventory.key("alias:Alias")],
                &Policy::default(),
                &mut BTreeSet::new()
            ));
        }
    }
}

#[test]
fn event_registration_cfg_on_local_and_block_preserves_execution_scope() {
    for (registration, production, fixture) in [
        ("app.add_observer(receive::<Request>);", true, false),
        (
            "#[cfg(test)]let installed=app.add_observer(receive::<Request>);",
            false,
            true,
        ),
        (
            "#[cfg(test)]{app.add_observer(receive::<Request>);}",
            false,
            true,
        ),
        (
            "#[cfg_attr(not(test),cfg(test))]app.add_observer(receive::<Request>);",
            false,
            true,
        ),
        (
            "#[cfg_attr(all(),cfg(any()))]app.add_observer(receive::<Request>);",
            false,
            false,
        ),
        (
            "#[cfg_attr(test,cfg(any()))]app.add_observer(receive::<Request>);",
            true,
            false,
        ),
        (
            "#[cfg(any())]let installed=app.add_observer(receive::<Request>);",
            false,
            false,
        ),
        (
            "#[cfg(any())]{app.add_observer(receive::<Request>);}",
            false,
            false,
        ),
        (
            "let future=async{app.add_observer(receive::<Request>);};",
            false,
            false,
        ),
        (
            "if false{app.add_observer(receive::<Request>);}",
            false,
            false,
        ),
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin}};use bevy_ecs::prelude::*;#[derive(EntityEvent)]struct Request{{entity:Entity}}fn receive<T:EntityEvent>(input:On<T>){{}}struct OwnerPlugin;impl Plugin for OwnerPlugin{{fn build(&self,app:&mut App){{{registration}}}}}"
        ));
        let event = &inventory.entries[&inventory.key("struct:Request")];
        assert_eq!(
            inventory.event_used_keys.contains(&event.key),
            production,
            "{registration}"
        );
        assert_eq!(
            inventory.fixture_event_used_keys.contains(&event.key),
            fixture,
            "{registration}"
        );
    }
}

#[test]
fn event_trait_signatures_cannot_authorize_unowned_capability_engines() {
    for (signature, expected) in [
        ("fn value(&self)->u32;", true),
        ("type Output;fn value(&self)->Self::Output;", false),
        ("fn value<T>(&self,input:T)->T;", false),
        ("fn engine(&self)->&Engine;", false),
        ("fn create(&self)->Engine{Engine{value:1}}", false),
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin}};use bevy_ecs::prelude::*;struct Engine{{value:u32}}trait Intent:EntityEvent{{{signature}}}#[derive(EntityEvent)]struct Request{{entity:Entity}}impl Intent for Request{{}}fn receive<T:Intent>(input:On<T>){{}}struct OwnerPlugin;impl Plugin for OwnerPlugin{{fn build(&self,app:&mut App){{app.add_observer(receive::<Request>);}}}}"
        ));
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("trait:Intent")],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected,
            "{signature}"
        );
    }
}

#[test]
fn event_fixture_callbacks_propagate_real_query_data_without_production_credit() {
    let inventory = Inventory::fixture(
        "use bevy_app::{App,Plugin};use bevy_ecs::prelude::*;use bevy_ecs::query::QueryData;#[cfg(test)]#[derive(Component)]struct Position(u32);#[cfg(test)]#[derive(QueryData)]struct View{position:&'static Position}#[cfg(test)]#[derive(EntityEvent)]struct Request{entity:Entity}fn receive<T:EntityEvent,V:QueryData>(input:On<T>,values:Query<V>){}struct OwnerPlugin;impl Plugin for OwnerPlugin{fn build(&self,app:&mut App){#[cfg(test)]app.add_observer(receive::<Request,View>);}}",
    );
    let view = &inventory.entries[&inventory.key("struct:View")];
    assert!(!inventory.query_used_keys.contains(&view.key));
    assert!(inventory.fixture_query_used_keys.contains(&view.key));
    assert!(inventory.canonical(view, &Policy::default(), &mut BTreeSet::new()));
    assert!(inventory.canonical(
        &inventory.entries[&inventory.key("struct:Position")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    let callback = &inventory.entries[&inventory.key("fn:receive")];
    assert!(!inventory.registered(callback));
}

#[test]
fn event_nested_envelopes_validate_each_retained_specialization() {
    for (argument, expected) in [("u32", true), ("Engine", false)] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin}};use bevy_ecs::prelude::*;struct Engine{{value:u32}}#[derive(Event)]struct Payload<T:Send+Sync+'static>{{value:T}}#[derive(Event)]struct Envelope<T:Send+Sync+'static>{{payload:Option<Payload<T>>}}fn receive(input:On<Envelope<{argument}>>){{}}struct OwnerPlugin;impl Plugin for OwnerPlugin{{fn build(&self,app:&mut App){{app.add_observer(receive);}}}}"
        ));
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("struct:Envelope")],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected,
            "{argument}"
        );
    }
}

#[test]
fn event_generic_callbacks_refuse_generated_query_items_instead_of_descriptors() {
    let inventory = Inventory::fixture(
        "use bevy_app::{App,Plugin};use bevy_ecs::prelude::*;use bevy_ecs::query::QueryData;#[derive(Component)]struct Position(u32);#[derive(QueryData)]struct View{position:&'static Position}trait Intent:EntityEvent{}#[derive(EntityEvent)]struct Request{entity:Entity}impl Intent for Request{}fn receive<T:Intent>(input:On<T>,values:Query<ViewItem<'_, '_>>){}struct OwnerPlugin;impl Plugin for OwnerPlugin{fn build(&self,app:&mut App){app.add_observer(receive::<Request>);}}",
    );
    let event = &inventory.entries[&inventory.key("struct:Request")];
    assert!(!inventory.event_used_keys.contains(&event.key));
    assert!(!inventory.canonical(
        &inventory.entries[&inventory.key("trait:Intent")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[cfg(all(test, feature = "ci-runtime"))]
mod ecs_interface_behavior_oracle {
    use bevy_app::{App, Plugin};
    use bevy_ecs::prelude::{Bundle, Component, World};
    use bevy_ecs::prelude::{Commands, Entity, EntityEvent, Event, On, Query};

    #[derive(Component)]
    struct Counter(i32);

    #[derive(Component)]
    struct Label(String);

    #[derive(Bundle)]
    struct Inner {
        counter: Counter,
    }

    #[derive(Bundle)]
    struct Document {
        inner: Inner,
        label: Label,
    }

    #[derive(Component)]
    struct Epoch(u64);

    trait Intent: EntityEvent {
        fn epoch(&self) -> u64;
        fn delta(&self) -> i32;
    }

    #[derive(EntityEvent)]
    struct Increase {
        entity: Entity,
        epoch: u64,
        amount: i32,
    }

    impl Intent for Increase {
        fn epoch(&self) -> u64 {
            self.epoch
        }
        fn delta(&self) -> i32 {
            self.amount
        }
    }

    #[derive(EntityEvent)]
    struct Decrease {
        entity: Entity,
        epoch: u64,
        amount: i32,
    }

    impl Intent for Decrease {
        fn epoch(&self) -> u64 {
            self.epoch
        }
        fn delta(&self) -> i32 {
            -self.amount
        }
    }

    #[cfg(test)]
    #[derive(EntityEvent)]
    struct FixtureIncrease {
        entity: Entity,
    }

    #[cfg(test)]
    impl Intent for FixtureIncrease {
        fn epoch(&self) -> u64 {
            7
        }
        fn delta(&self) -> i32 {
            4
        }
    }

    #[derive(Event)]
    struct Forward<E: Event> {
        event: Option<E>,
    }

    fn apply<T: Intent>(input: On<T>, mut counters: Query<(&mut Counter, &Epoch)>) {
        let Ok((mut counter, epoch)) = counters.get_mut(input.event_target()) else {
            return;
        };
        if epoch.0 != input.epoch() {
            return;
        }
        counter.0 += input.delta();
    }

    fn forward<E: Event>(mut input: On<Forward<E>>, mut commands: Commands)
    where
        for<'a> E::Trigger<'a>: Default,
    {
        if let Some(event) = input.event_mut().event.take() {
            commands.trigger(event);
        }
    }

    struct EventOwnerPlugin;

    impl Plugin for EventOwnerPlugin {
        fn build(&self, app: &mut App) {
            app.add_observer(apply::<Increase>)
                .add_observer(apply::<Decrease>)
                .add_observer(forward::<Decrease>);
            #[cfg(test)]
            app.add_observer(apply::<FixtureIncrease>);
        }
    }

    #[test]
    fn event_observers_bind_concrete_payloads_and_refuse_stale_target_epochs() {
        let mut app = App::new();
        app.add_plugins(EventOwnerPlugin);
        let target = app.world_mut().spawn((Counter(10), Epoch(7))).id();
        app.world_mut().trigger(Increase {
            entity: target,
            epoch: 7,
            amount: 5,
        });
        app.world_mut().trigger(Decrease {
            entity: target,
            epoch: 8,
            amount: 50,
        });
        app.world_mut().trigger(Forward {
            event: Some(Decrease {
                entity: target,
                epoch: 7,
                amount: 3,
            }),
        });
        app.world_mut().trigger(FixtureIncrease { entity: target });
        app.update();
        assert_eq!(app.world().get::<Counter>(target).unwrap().0, 16);
        app.world_mut().get_mut::<Epoch>(target).unwrap().0 = 8;
        app.world_mut().trigger(Increase {
            entity: target,
            epoch: 7,
            amount: 100,
        });
        app.update();
        assert_eq!(app.world().get::<Counter>(target).unwrap().0, 16);
    }

    #[test]
    fn bundle_move_preserves_mutated_canonical_components_and_removes_source() {
        let mut world = World::new();
        let source = world
            .spawn(Document {
                inner: Inner {
                    counter: Counter(10),
                },
                label: Label("buffer".into()),
            })
            .id();
        world.get_mut::<Counter>(source).unwrap().0 += 6;
        let document = world.entity_mut(source).take::<Document>().unwrap();
        assert!(world.get::<Counter>(source).is_none());
        assert!(world.get::<Label>(source).is_none());
        let target = world.spawn(document).id();
        world.get_mut::<Counter>(target).unwrap().0 += 3;
        assert_eq!(world.get::<Counter>(target).unwrap().0, 19);
        assert_eq!(world.get::<Label>(target).unwrap().0, "buffer");
    }
}

#[test]
fn binary_child_namespaces_do_not_depend_on_source_order() {
    for reverse in [false, true] {
        let mut sources = [
            (
                "crates/util/fixture/src/bin/alpha.rs",
                "use bevy_ecs::prelude::*; #[derive(Component)] pub struct State { value:u32 }",
            ),
            (
                "crates/util/fixture/src/bin/zeta.rs",
                "use bevy_app::App; use bevy_ecs::prelude::*; mod alpha; fn read(rows:Query<&alpha::State>) {} fn main() { let mut app=App::new(); app.add_systems(Update,read); }",
            ),
        ];
        if reverse {
            sources.reverse();
        }
        let mut inventory = Inventory::default();
        for (path, source) in sources {
            inventory.source(path, source);
        }
        inventory.resolve_usage();
        assert!(inventory.canonical(
            &inventory.entries[&inventory.key("struct:State")],
            &Policy::default(),
            &mut BTreeSet::new()
        ));
    }
}

#[test]
fn a_nested_bin_directory_preserves_ordinary_child_module_resolution() {
    let mut inventory = Inventory::default();
    for (path, source) in [
        (
            "crates/util/fixture/src/lib.rs",
            "use bevy_app::{App,Plugin}; use bevy_ecs::prelude::*; mod tools; fn read(rows:Query<&tools::bin::worker::state::State>) {} struct Root; impl Plugin for Root { fn build(&self,app:&mut App) { app.add_systems(Update,read); } }",
        ),
        ("crates/util/fixture/src/tools.rs", "pub mod bin;"),
        ("crates/util/fixture/src/tools/bin.rs", "pub mod worker;"),
        (
            "crates/util/fixture/src/tools/bin/worker.rs",
            "pub mod state;",
        ),
        (
            "crates/util/fixture/src/tools/bin/worker/state.rs",
            "use bevy_ecs::prelude::*; #[derive(Component)] pub struct State { value:u32 }",
        ),
    ] {
        inventory.source(path, source);
    }
    inventory.resolve_usage();
    assert!(inventory.canonical(
        &inventory.entries[&inventory.key("struct:State")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn outlined_binary_children_use_their_resolved_logical_parent() {
    for (path, expected) in [
        ("crates/util/fixture/src/bin/alpha/state.rs", true),
        ("crates/util/fixture/src/bin/state.rs", false),
    ] {
        for reverse in [false, true] {
            let mut sources = [
                ("crates/util/fixture/src/bin/alpha.rs", "pub mod state;"),
                (
                    "crates/util/fixture/src/bin/zeta.rs",
                    "use bevy_app::App; use bevy_ecs::prelude::*; mod alpha; fn read(rows:Query<&alpha::state::State>) {} fn main() { let mut app=App::new(); app.add_systems(Update,read); }",
                ),
                (
                    path,
                    "use bevy_ecs::prelude::*; #[derive(Component)] pub struct State { value:u32 }",
                ),
            ];
            if reverse {
                sources.reverse();
            }
            let mut inventory = Inventory::default();
            for (path, source) in sources {
                inventory.source(path, source);
            }
            inventory.resolve_usage();
            assert_eq!(
                inventory.canonical(
                    &inventory.entries[&inventory.key("struct:State")],
                    &Policy::default(),
                    &mut BTreeSet::new()
                ),
                expected,
                "{path}, reverse={reverse}"
            );
        }
    }
}

#[test]
fn generated_query_data_ownership_respects_fields_namespaces_and_real_registration() {
    let cases = [
        (
            "mutable",
            "#[derive(QueryData)] #[query_data(mutable)] struct View { position:&'static mut Position }",
            "View",
            "ViewItem",
            true,
        ),
        (
            "readonly_only",
            "#[derive(QueryData)] #[query_data(mutable)] struct View { position:&'static mut Position }",
            "ViewReadOnly",
            "ViewReadOnlyItem",
            true,
        ),
        (
            "nested",
            "#[derive(QueryData)] #[query_data(mutable)] struct Inner { position:&'static mut Position } #[derive(QueryData)] #[query_data(mutable)] struct View { inner:Inner, optional:Option<&'static mut Position> }",
            "ViewReadOnly",
            "ViewReadOnlyItem",
            true,
        ),
        (
            "tuple",
            "#[derive(QueryData)] struct View(&'static Position, Option<&'static Position>);",
            "View",
            "ViewItem",
            true,
        ),
        (
            "repeated_readonly_alias_tuple",
            "type Alias = &'static Position; #[derive(QueryData)] struct View { pair:(Alias,Alias) }",
            "View",
            "ViewItem",
            true,
        ),
        (
            "foreign_hierarchy_and_name",
            "#[derive(QueryData)] struct View { parent:&'static ChildOf, name:&'static Name, children:Option<&'static Children> }",
            "View",
            "ViewItem",
            true,
        ),
        (
            "shadow_foreign_component",
            "struct ChildOf { value:u32 } #[derive(QueryData)] struct View { parent:&'static ChildOf }",
            "View",
            "ViewItem",
            false,
        ),
        (
            "wrong_foreign_component_namespace",
            "use bevy_ecs::entity::ChildOf as Parent; #[derive(QueryData)] struct View { parent:&'static Parent }",
            "View",
            "ViewItem",
            false,
        ),
        (
            "empty",
            "#[derive(QueryData)] struct View;",
            "View",
            "ViewItem",
            true,
        ),
        (
            "derive_alias",
            "use bevy_ecs::query::QueryData as Data; #[derive(Data)] struct View { position:&'static Position }",
            "View",
            "ViewItem",
            true,
        ),
        (
            "query_alias",
            "#[derive(QueryData)] #[query_data(mutable)] struct View { position:&'static mut Position } type Read = ViewReadOnly;",
            "Read",
            "ViewReadOnlyItem",
            true,
        ),
        (
            "item_alias",
            "#[derive(QueryData)] struct View { position:&'static Position } type Row<'w,'s> = ViewItem<'w,'s>;",
            "View",
            "Row",
            true,
        ),
        (
            "owned",
            "#[derive(QueryData)] struct View { position:Position }",
            "View",
            "ViewItem",
            false,
        ),
        (
            "owned_engine",
            "struct Engine { rows:Vec<Position> } #[derive(QueryData)] struct View { engine:Engine }",
            "View",
            "ViewItem",
            false,
        ),
        (
            "borrowed_wrapped_engine",
            "struct Row { id:u32 } #[derive(Component)] struct WrappedEngine { rows:Vec<Row> } #[derive(QueryData)] struct View { engine:&'static WrappedEngine }",
            "View",
            "ViewItem",
            false,
        ),
        (
            "opaque",
            "#[derive(QueryData)] struct View { engine:Box<dyn Send> }",
            "View",
            "ViewItem",
            false,
        ),
        (
            "borrowed_plain",
            "struct Plain { value:u32 } #[derive(QueryData)] struct View { value:&'static Plain }",
            "View",
            "ViewItem",
            false,
        ),
        (
            "immutable_mut",
            "#[derive(QueryData)] struct View { position:&'static mut Position }",
            "View",
            "ViewItem",
            false,
        ),
        (
            "fake_derive",
            "mod fake {pub struct QueryData;} use fake::QueryData as Data; #[derive(Data)] struct View { position:&'static Position }",
            "View",
            "ViewItem",
            false,
        ),
        (
            "shadow_derive",
            "struct QueryData; #[derive(QueryData)] struct View { position:&'static Position }",
            "View",
            "ViewItem",
            false,
        ),
        (
            "collision",
            "#[derive(QueryData)] struct View { position:&'static Position } struct ViewItem<'w,'s> { data:&'w Position, marker:std::marker::PhantomData<&'s()> }",
            "View",
            "ViewItem",
            false,
        ),
        (
            "item_as_descriptor",
            "#[derive(QueryData)] struct View { position:&'static Position }",
            "ViewItem<'static,'static>",
            "ViewItem",
            false,
        ),
        (
            "item_as_resource",
            "#[derive(QueryData)] struct View { position:&'static Position }",
            "&Position",
            "ViewItem",
            false,
        ),
        (
            "invalid_option",
            "#[derive(QueryData)] #[query_data(unknown)] struct View { position:&'static Position }",
            "View",
            "ViewItem",
            false,
        ),
    ];
    for (name, declarations, query, owner, expected) in cases {
        let source = format!(
            "use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use bevy_ecs::query::QueryData; #[derive(Component)] struct Position {{value:u32}} {declarations} impl {owner}<'_, '_> {{ fn count(&self)->u32 {{ 1 }} }} fn read(rows:Query<{query}>) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self,app:&mut App) {{ app.add_systems(Update,read); }} }}"
        );
        let inventory = Inventory::fixture(&source);
        let entry = inventory.entries.values().find(|entry| matches!(&entry.implemented_type, Some(Type::Path(value)) if value.path.segments.last().is_some_and(|segment| segment.ident == owner))).unwrap();
        assert_eq!(
            inventory.canonical(entry, &Policy::default(), &mut BTreeSet::new()),
            expected,
            "{name}"
        );
    }
    for (app, plugin) in [("struct App;", ""), ("", "struct Plugin;")] {
        let source = format!(
            "use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use bevy_ecs::query::QueryData; {app} {plugin} #[derive(Component)] struct Position {{value:u32}} #[derive(QueryData)] struct View {{position:&'static Position}} impl ViewItem<'_, '_>{{ fn count(&self)->u32{{1}} }} fn read(rows:Query<View>){{}} struct RootPlugin; impl Plugin for RootPlugin{{fn build(&self,app:&mut App){{app.add_systems(Update,read);}}}}"
        );
        let inventory = Inventory::fixture(&source);
        let entry = inventory.entries.values().find(|entry| matches!(&entry.implemented_type, Some(Type::Path(value)) if value.path.segments.last().is_some_and(|segment| segment.ident == "ViewItem"))).unwrap();
        assert!(!inventory.canonical(entry, &Policy::default(), &mut BTreeSet::new()));
    }
    let inventory = Inventory::fixture(
        "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::*; use bevy_ecs::query::QueryData; #[derive(Component)] struct Position{value:u32} #[derive(QueryData)] struct View{position:&'static Position} fn legitimate(rows:Query<View>){} fn misuse(rows:Query<ViewItem<'static,'static>>){} struct RootPlugin; impl Plugin for RootPlugin{fn build(&self,app:&mut App){app.add_systems(Update,(legitimate,misuse));}}",
    );
    for (function, expected) in [("legitimate", true), ("misuse", false)] {
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key(&format!("fn:{function}"))],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected
        );
    }
}
