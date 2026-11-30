use super::*;
use std::collections::BTreeSet;

#[test]
fn real_plugin_build_only_exempts_framework_installation_statements() {
    let installations = "app.init_resource::<State>();\n".repeat(101);
    let business = "let value = 1;\n".repeat(101);
    let shape = ShapePolicy {
        revision: FROZEN_SHAPE_REVISION.into(),
        ..Default::default()
    };
    for (body, rejected) in [(installations, false), (business, true)] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::Plugin; struct Root; struct State; impl Plugin for Root {{ fn build(&self, app: &mut bevy_app::App) {{\n{body}}} }}"
        ));
        assert_eq!(
            shape
                .audit(&inventory, &Policy::default())
                .iter()
                .any(|error| error.contains("::build: body")),
            rejected
        );
    }
}

#[test]
fn inline_system_closures_cannot_hide_inside_large_plugin_installation_bodies() {
    let statements = "let value = 1;\n".repeat(101);
    let inventory = Inventory::fixture(&format!(
        "use bevy_app::Plugin; struct Root; impl Plugin for Root {{ fn build(&self, app: &mut bevy_app::App) {{ app.add_systems(Update, || {{\n{statements}}}); }} }}"
    ));
    let shape = ShapePolicy {
        revision: FROZEN_SHAPE_REVISION.into(),
        ..Default::default()
    };
    assert!(
        shape
            .audit(&inventory, &Policy::default())
            .iter()
            .any(|error| error.contains("::build: body"))
    );
}

#[test]
fn mechanical_body_exceptions_are_exact_not_global_or_stale_waivers() {
    let statements = "let value = 1;\n".repeat(101);
    let inventory = Inventory::fixture(&format!(
        "fn read() {{\n{statements}}}\nfn other() {{\n{statements}}}"
    ));
    let key = inventory.key("fn:read");
    let boundary = Boundary::fixture(&inventory, "fn:read");
    let policy = Policy {
        boundaries: vec![boundary],
        ..Default::default()
    };
    let mut shape = ShapePolicy {
        revision: FROZEN_SHAPE_REVISION.into(),
        bodies: vec![BodyException {
            key: key.clone(),
            fingerprint: inventory.entries[&key].bodies[0].fingerprint.clone(),
            boundary: key.clone(),
            reason: "one bounded native format operation".into(),
        }],
        ..Default::default()
    };
    let errors = shape.audit(&inventory, &policy);
    assert!(!errors.iter().any(|error| error.contains("fn:read")));
    assert!(errors.iter().any(|error| error.contains("fn:other: body")));
    shape.bodies[0].fingerprint = "stale".into();
    assert!(
        shape
            .audit(&inventory, &policy)
            .iter()
            .any(|error| error.contains("invalid mechanical body exception"))
    );
    shape.bodies[0].fingerprint = inventory.entries[&key].bodies[0].fingerprint.clone();
    shape.bodies[0].boundary = inventory.key("fn:other");
    assert!(
        shape
            .audit(&inventory, &policy)
            .iter()
            .any(|error| error.contains("invalid mechanical body exception"))
    );
}

#[test]
fn ui_encoder_purposes_require_the_real_framework_attribute_and_exact_boundary() {
    for fake in [false, true] {
        let mut inventory = Inventory::default();
        inventory.source(
            "crates/util/vmux_api/src/lib.rs",
            "pub use vmux_macro::ui_event_variants;",
        );
        let local = if fake {
            "mod vmux_api { pub use fake_macros::ui_event_variants; }"
        } else {
            ""
        };
        inventory.source(
            "fixture.rs",
            &format!("{local} #[vmux_api::ui_event_variants] enum Operation {{ Read, Write }}"),
        );
        inventory.resolve_usage();
        let key = inventory.key("enum:Operation");
        let boundary = Boundary::fixture(&inventory, "enum:Operation");
        let policy = Policy {
            boundaries: vec![boundary],
            ..Default::default()
        };
        let purpose = EnumPurpose {
            key: key.clone(),
            fingerprint: inventory.entries[&key].fingerprint.clone(),
            role: EnumRole::UiEncoder,
            owner: key.clone(),
            reason: "fixed translation to separately typed UI events".into(),
        };
        assert_eq!(
            purpose.valid(&inventory.entries[&key], &inventory, &policy),
            !fake
        );
    }
}

#[test]
fn retired_shape_debt_cannot_return_even_if_the_old_declaration_still_exists() {
    let inventory = Inventory::fixture("enum A { One, Two } enum B { One, Two }");
    let a = inventory.key("enum:A");
    let b = inventory.key("enum:B");
    let make = |key: &str| ShapeDebt {
        key: key.into(),
        fingerprint: inventory.entries[key].fingerprint.clone(),
        issue: "VMX-253".into(),
        finding: "AU-13".into(),
    };
    let main = ShapePolicy {
        revision: FROZEN_SHAPE_REVISION.into(),
        debt: vec![make(&a)],
        ..Default::default()
    };
    let mut branch = ShapePolicy {
        revision: FROZEN_SHAPE_REVISION.into(),
        debt: vec![make(&a)],
        ..Default::default()
    };
    assert!(branch.monotonic_from(&main));
    branch.debt.push(make(&b));
    assert!(!branch.monotonic_from(&main));
    branch.debt.pop();
    branch.debt[0].fingerprint = "changed".into();
    assert!(!branch.monotonic_from(&main));
}

#[test]
fn io_component_multiplexers_cannot_claim_a_foreign_format_boundary_without_format_evidence() {
    let inventory = Inventory::fixture(
        "#[derive(Component)] enum Effect { Read(String), Copy(String, String) }",
    );
    let key = inventory.key("enum:Effect");
    let boundary = Boundary::fixture(&inventory, "enum:Effect");
    let policy = Policy {
        boundaries: vec![boundary],
        ..Default::default()
    };
    let purpose = EnumPurpose {
        key: key.clone(),
        fingerprint: inventory.entries[&key].fingerprint.clone(),
        role: EnumRole::Boundary,
        owner: key.clone(),
        reason: "generic IO dispatcher".into(),
    };
    assert!(!purpose.valid(&inventory.entries[&key], &inventory, &policy));
}

#[test]
fn standard_module_aliases_keep_their_identity_when_local_type_names_collide() {
    for (import, path) in [
        ("use std::io;", "io::ErrorKind"),
        ("use std::io as native_io;", "native_io::ErrorKind"),
        ("", "std::io::ErrorKind"),
    ] {
        let inventory = Inventory::fixture(&format!(
            "{import} enum ErrorKind {{ Invalid }} #[derive(Component)] struct State {{ kind: {path} }} fn read(state: Query<&State>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }}"
        ));
        let state = &inventory.entries[&inventory.key("struct:State")];
        assert!(inventory.external_type(state, path), "{import} {path}");
        assert!(
            inventory.canonical(state, &Policy::default(), &mut BTreeSet::new()),
            "{path}"
        );
    }
    let inventory = Inventory::fixture(
        "mod std { pub mod io { pub enum ErrorKind { Invalid } } } use std::io; #[derive(Component)] struct State { kind:io::ErrorKind }",
    );
    let state = &inventory.entries[&inventory.key("struct:State")];
    assert!(!inventory.external_type(state, "io::ErrorKind"));
}

#[test]
fn native_objc_class_references_require_the_real_macro_and_retained_target() {
    let cases = [
        (
            "direct",
            "use objc2::define_class;",
            "define_class",
            "#[ivars = EntityTarget<State>]",
            true,
        ),
        (
            "alias",
            "use objc2::define_class as Native;",
            "Native",
            "#[ivars = (EntityTarget<State>, std::sync::Weak<u32>)]",
            true,
        ),
        (
            "other_target",
            "use objc2::define_class;",
            "define_class",
            "#[ivars = EntityTarget<Other>]",
            false,
        ),
        (
            "owned_state",
            "use objc2::define_class;",
            "define_class",
            "#[ivars = State]",
            false,
        ),
        (
            "boxed_target",
            "use objc2::define_class;",
            "define_class",
            "#[ivars = Box<EntityTarget<State>>]",
            false,
        ),
        (
            "missing",
            "use objc2::define_class;",
            "define_class",
            "",
            false,
        ),
        (
            "malformed",
            "use objc2::define_class;",
            "define_class",
            "#[ivars = EntityTarget<]",
            false,
        ),
        (
            "duplicate",
            "use objc2::define_class;",
            "define_class",
            "#[ivars = EntityTarget<State>] #[ivars = EntityTarget<Other>]",
            false,
        ),
        (
            "other_macro",
            "use other::define_class;",
            "define_class",
            "#[ivars = EntityTarget<State>]",
            false,
        ),
        (
            "shadow_root",
            "mod objc2 {} use objc2::define_class;",
            "define_class",
            "#[ivars = EntityTarget<State>]",
            false,
        ),
    ];
    let target_path = "crates/util/vmux_ecs/src/component.rs";
    let target_source = std::fs::read_to_string(Workspace::current().0.join(target_path))
        .expect("the actual EntityTarget interface must exist");
    for (name, import, invocation, attributes, expected) in cases {
        let text = format!(
            "use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use vmux_ecs::component::EntityTarget; {import} #[derive(Component)] struct State; #[derive(Component)] struct Other; fn observe(values:Query<(&State,&Other)>){{}} struct RootPlugin; impl Plugin for RootPlugin{{fn build(&self,app:&mut App){{app.add_systems(Update,observe);}}}} {invocation}!({attributes} #[unsafe(super(NSObject))] struct Delegate; unsafe impl NSObjectProtocol for Delegate {{}});"
        );
        let mut inventory = Inventory::fixture(&text);
        inventory.source(target_path, &target_source);
        inventory.resolve_usage();
        let owner = inventory
            .entries
            .values()
            .find(|entry| matches!(entry.kind, Kind::Macro) && entry.path == "fixture.rs")
            .expect("native declaration macro");
        let endpoint = inventory
            .entries
            .values()
            .find(|entry| entry.name == "State" && entry.path == "fixture.rs")
            .expect("canonical state");
        assert_eq!(
            inventory.native_class_value(owner, endpoint),
            expected,
            "{name}"
        );
    }
}

#[test]
fn native_objc_class_ivars_must_belong_to_the_declared_native_class() {
    for source in [
        "#[ivars = EntityTarget<State>] fn unrelated() {} #[unsafe(super(NSObject))] struct Delegate; unsafe impl NSObjectProtocol for Delegate {}",
        "#[ivars = EntityTarget<State>] struct Delegate; unsafe impl NSObjectProtocol for Delegate {}",
        "#[ivars = EntityTarget<State>] #[unsafe(super(NSObject))] struct Delegate; unsafe impl NSObjectProtocol for Other {}",
        "#[ivars = EntityTarget<State>] #[unsafe(super(NSObject))] struct Delegate; struct Extra; unsafe impl NSObjectProtocol for Delegate {}",
    ] {
        assert!(
            References::native_class_ivars(source.parse().unwrap()).is_none(),
            "{source}"
        );
    }
}

#[test]
fn local_job_readers_keep_their_verified_framework_imports() {
    for (imports, expected) in [
        ("use bevy_ecs::prelude::*;", true),
        ("use bevy::prelude::*;", true),
        ("use bevy::ecs::prelude::*;", true),
        ("use bevy_ecs::prelude::*; struct Query<T>(T);", false),
        ("use bevy_ecs::prelude::*; use unknown::*;", false),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/util/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job { type Output; } #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
        inventory.source(
            "crates/feature/receiver/src/lib.rs",
            "mod child; mod unrelated; pub use unrelated::*;",
        );
        inventory.source(
            "crates/feature/receiver/src/unrelated.rs",
            "pub struct Unrelated;",
        );
        inventory.source("crates/feature/receiver/src/child.rs", &format!("use bevy_app::{{App,Plugin,Update}}; {imports} use vmux_ecs::jobs::{{Job,JobResult}}; struct Input; #[derive(Component)] struct Bytes(Vec<u8>); impl Job for Input {{ type Output=Bytes; }} fn receive(input:Query<&JobResult<Input>>) {{}} struct ReceiverPlugin; impl Plugin for ReceiverPlugin {{ fn build(&self,app:&mut App) {{ app.add_systems(Update,receive); }} }}"));
        inventory.resolve_usage();
        let output = &inventory.entries["crates/feature/receiver/src/child.rs||struct:Bytes"];
        assert_eq!(inventory.used(output), expected, "{imports}");
    }
}

#[test]
fn renamed_component_derives_require_verified_imports_and_real_ownership() {
    for (binding, after, fields, reader, expected) in [
        (
            "use bevy_ecs::prelude::Component as StateComponent;",
            false,
            "u32",
            true,
            true,
        ),
        (
            "use bevy_ecs::prelude::Component as StateComponent;",
            true,
            "u32",
            true,
            true,
        ),
        (
            "use bevy::prelude::Component as StateComponent;",
            false,
            "u32",
            true,
            true,
        ),
        (
            "use bevy_ecs::prelude::Component as StateComponent;",
            false,
            "u32",
            false,
            false,
        ),
        (
            "use fake::Component as StateComponent; mod fake { pub struct Component; }",
            false,
            "u32",
            true,
            false,
        ),
        (
            "use bevy_ecs::prelude::Component as StateComponent;",
            false,
            "Vec<Independent>",
            true,
            false,
        ),
    ] {
        let before = if after { "" } else { binding };
        let after = if after { binding } else { "" };
        let system = if reader { "read" } else { "unrelated" };
        let mut inventory = Inventory::default();
        inventory.source("crates/feature/receiver/src/lib.rs", &format!("use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::Query; {before} struct Independent{{id:u32}} #[derive(StateComponent)] struct State({fields}); {after} fn read(state:Query<&State>){{}} fn unrelated(){{}} struct ReceiverPlugin; impl Plugin for ReceiverPlugin{{fn build(&self,app:&mut App){{app.add_systems(Update,{system});}}}}"));
        inventory.resolve_usage();
        let state = &inventory.entries[&inventory.key("struct:State")];
        assert_eq!(
            inventory.canonical(state, &Policy::default(), &mut BTreeSet::new()),
            expected,
            "{binding}: {fields}: {reader}"
        );
    }
    let mut inventory = Inventory::default();
    inventory.source("crates/feature/receiver/src/lib.rs", "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::{Query,Component as StateComponent}; #[derive(StateComponent)] struct State(u32); fn read(state:Query<&State>){} struct ReceiverPlugin; impl Plugin for ReceiverPlugin{fn build(&self,app:&mut App){app.add_systems(Update,read);}}");
    inventory.resolve_usage();
    assert!(inventory.canonical(
        &inventory.entries[&inventory.key("struct:State")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    inventory.source(
        "crates/util/bevy_ecs/src/lib.rs",
        "pub mod prelude { pub struct Component; }",
    );
    inventory.resolve_usage();
    assert!(!inventory.canonical(
        &inventory.entries[&inventory.key("struct:State")],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn automatic_renderers_follow_typed_pages_and_real_dioxus_components() {
    for (imports, child_attr, parent_body, expected) in [
        (
            "use dioxus::prelude::*; use crate::events::*;",
            "#[component]",
            "rsx! { Child {} }",
            true,
        ),
        (
            "use dioxus::prelude::*; use mystery_external::*;",
            "#[component]",
            "rsx! { Child {} }",
            false,
        ),
        (
            "use dioxus::prelude::*;",
            "#[component]",
            "rsx! { div { \"Child\" } }",
            false,
        ),
        (
            "use dioxus::prelude::*;",
            "#[fake::component]",
            "rsx! { Child {} }",
            false,
        ),
        (
            "use dioxus::prelude::*;",
            "#[component] #[cfg(test)]",
            "rsx! { Child {} }",
            false,
        ),
    ] {
        let mut inventory = Inventory::default();
        inventory.source(
            "crates/util/vmux_macro/src/lib.rs",
            "#[proc_macro_attribute] pub fn page() {} #[proc_macro_attribute] pub fn ui_state() {}",
        );
        inventory.source(
            "crates/util/vmux_page/src/lib.rs",
            "pub use vmux_macro::page;",
        );
        inventory.source(
            "crates/util/vmux_api/src/lib.rs",
            "pub use vmux_macro::ui_state;",
        );
        inventory.source(
            "crates/feature/example/src/events.rs",
            "#[vmux_api::ui_state] pub struct Metadata { pub id: u64 }",
        );
        inventory.source(
            "crates/feature/example/src/lib.rs",
            &format!(
                "mod events; {imports} #[vmux_page::page(component = Root, states = [events::Metadata])] struct Entry; #[component] fn Root() -> Element {{ {parent_body} }} {child_attr} fn Child() -> Element {{ rsx! {{ div {{}} }} }} #[component] fn Dead() -> Element {{ rsx! {{ div {{}} }} }}"
            ),
        );
        inventory.resolve_usage();
        let child = &inventory.entries["crates/feature/example/src/lib.rs||fn:Child"];
        let dead = &inventory.entries["crates/feature/example/src/lib.rs||fn:Dead"];
        assert_eq!(
            inventory.automatic_boundary(child),
            expected,
            "{imports} | {child_attr} | {parent_body}"
        );
        assert!(!inventory.automatic_boundary(dead));
    }
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn page() {} #[proc_macro_attribute] pub fn ui_state() {}",
    );
    inventory.source(
        "crates/util/vmux_page/src/lib.rs",
        "pub use vmux_macro::page;",
    );
    inventory.source(
        "crates/util/vmux_api/src/lib.rs",
        "pub use vmux_macro::ui_state;",
    );
    inventory.source(
        "crates/feature/example/src/lib.rs",
        "use dioxus::prelude::*; #[vmux_api::ui_state] struct Metadata { id: u64 } #[vmux_page::page(component = Root, states = [Metadata])] struct Entry; #[component] fn Root() -> Element { rsx! { BadIo {} BadQuery {} } } #[component] fn BadIo() -> Element { let _ = std::fs::read(\"x\"); rsx! { div {} } } #[component] fn BadQuery(q: bevy_ecs::prelude::Query<()>) -> Element { let _ = q; rsx! { div {} } }",
    );
    inventory.resolve_usage();
    assert!(
        !inventory
            .automatic_boundary(&inventory.entries["crates/feature/example/src/lib.rs||fn:BadIo"])
    );
    assert!(
        !inventory.automatic_boundary(
            &inventory.entries["crates/feature/example/src/lib.rs||fn:BadQuery"]
        )
    );
}

#[test]
fn automatic_renderer_helpers_enforce_ui_only_presentation_bounds() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn page() {} #[proc_macro_attribute] pub fn ui_state() {}",
    );
    inventory.source(
        "crates/util/vmux_page/src/lib.rs",
        "pub use vmux_macro::page;",
    );
    inventory.source(
        "crates/util/vmux_api/src/lib.rs",
        "pub use vmux_macro::ui_state;",
    );
    inventory.source(
        "crates/feature/example/src/lib.rs",
        "use dioxus::prelude::*; use std::collections::HashMap; #[vmux_api::ui_state] struct Metadata { id: u64 } #[vmux_page::page(component = Root, states = [Metadata])] struct Entry; const INPUT_ID: &str = \"q\"; enum SidebarView { Files, Search } impl SidebarView { fn is_search(self) -> bool { matches!(self, Self::Search) } } enum PayloadChoice { Open(String), Close } struct Row { title: String } struct Rows { items: Vec<Row> } impl Rows { fn first(&self) -> Option<&Row> { self.items.first() } } struct BadMap { entries: HashMap<String, String> } struct SharedWithHost { label: String } fn host_consumer(shared: SharedWithHost) { let _ = shared.label; } #[component] fn Root() -> Element { let _ = (INPUT_ID, SidebarView::Files.is_search(), PayloadChoice::Close, Rows { items: Vec::new() }.first(), BadMap { entries: HashMap::new() }, SharedWithHost { label: String::new() }); rsx! { div {} } }",
    );
    inventory.resolve_usage();
    for key in [
        "crates/feature/example/src/lib.rs||fn:Root",
        "crates/feature/example/src/lib.rs||const:INPUT_ID",
        "crates/feature/example/src/lib.rs||enum:SidebarView",
        "crates/feature/example/src/lib.rs||impl:SidebarView",
        "crates/feature/example/src/lib.rs||struct:Row",
        "crates/feature/example/src/lib.rs||struct:Rows",
        "crates/feature/example/src/lib.rs||impl:Rows",
    ] {
        assert!(
            inventory.automatic_boundary(&inventory.entries[key]),
            "expected proved renderer helper: {key}"
        );
    }
    assert!(inventory.automatic_enum_purpose(
        &inventory.entries["crates/feature/example/src/lib.rs||enum:SidebarView"],
        &Policy::default(),
    ));
    for key in [
        "crates/feature/example/src/lib.rs||enum:PayloadChoice",
        "crates/feature/example/src/lib.rs||struct:BadMap",
        "crates/feature/example/src/lib.rs||struct:SharedWithHost",
    ] {
        assert!(
            !inventory.automatic_boundary(&inventory.entries[key]),
            "expected rejected helper: {key}"
        );
    }
    assert!(!inventory.automatic_enum_purpose(
        &inventory.entries["crates/feature/example/src/lib.rs||enum:PayloadChoice"],
        &Policy::default(),
    ));
}

#[test]
fn automatic_job_adapters_require_registered_job_plugin_and_concrete_struct() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_ecs/src/jobs.rs",
        "use std::marker::PhantomData; use bevy_app::{App, Plugin}; use bevy_ecs::prelude::*; pub trait Job { type Output; fn run(self) -> Self::Output; } pub struct JobPlugin<J: Job>(PhantomData<fn() -> J>); impl<J: Job> Default for JobPlugin<J> { fn default() -> Self { Self(PhantomData) } } impl<J: Job> Plugin for JobPlugin<J> { fn build(&self, app: &mut App) { let _ = app; } }",
    );
    inventory.source(
        "crates/feature/worker/src/lib.rs",
        "use bevy_app::{App, Plugin}; use vmux_ecs::jobs::{Job, JobPlugin}; pub trait IoJob: Job<Output = Result<Self::Data, String>> { type Data; } pub struct Tracked<J: IoJob>(J); impl<J: IoJob> Job for Tracked<J> { type Output = Result<J::Data, String>; fn run(self) -> Self::Output { self.0.run() } } pub struct IoPlugin<J: IoJob>(std::marker::PhantomData<fn() -> J>); impl<J: IoJob> Default for IoPlugin<J> { fn default() -> Self { Self(std::marker::PhantomData) } } impl<J: IoJob> Plugin for IoPlugin<J> { fn build(&self, app: &mut App) { app.add_plugins(JobPlugin::<Tracked<J>>::default()); } } struct ReadDirect; impl Job for ReadDirect { type Output = u32; fn run(self) -> u32 { 1 } } struct ReadWrapped; impl IoJob for ReadWrapped { type Data = u32; } impl Job for ReadWrapped { type Output = Result<u32, String>; fn run(self) -> Result<u32, String> { Ok(1) } } struct UnregisteredJob; impl Job for UnregisteredJob { type Output = u32; fn run(self) -> u32 { 0 } } enum EnumJob { A, B } impl Job for EnumJob { type Output = u32; fn run(self) -> u32 { 0 } } struct BadBevyJob; impl Job for BadBevyJob { type Output = u32; fn run(self) -> u32 { let _: Option<bevy_ecs::prelude::World> = None; 0 } } struct RootPlugin; impl Plugin for RootPlugin { fn build(&self, app: &mut App) { app.add_plugins((JobPlugin::<ReadDirect>::default(), IoPlugin::<ReadWrapped>::default(), JobPlugin::<EnumJob>::default(), JobPlugin::<BadBevyJob>::default())); } }",
    );
    inventory.resolve_usage();
    for key in [
        "crates/feature/worker/src/lib.rs||struct:ReadDirect",
        "crates/feature/worker/src/lib.rs||impl:Job for ReadDirect",
        "crates/feature/worker/src/lib.rs||struct:Tracked",
        "crates/feature/worker/src/lib.rs||impl:Job for Tracked < J >",
        "crates/feature/worker/src/lib.rs||struct:ReadWrapped",
        "crates/feature/worker/src/lib.rs||impl:Job for ReadWrapped",
        "crates/feature/worker/src/lib.rs||impl:IoJob for ReadWrapped",
    ] {
        assert!(
            inventory.automatic_boundary(&inventory.entries[key]),
            "expected proved job adapter: {key}"
        );
    }
    for key in [
        "crates/feature/worker/src/lib.rs||struct:UnregisteredJob",
        "crates/feature/worker/src/lib.rs||impl:Job for UnregisteredJob",
        "crates/feature/worker/src/lib.rs||enum:EnumJob",
        "crates/feature/worker/src/lib.rs||impl:Job for EnumJob",
        "crates/feature/worker/src/lib.rs||struct:BadBevyJob",
        "crates/feature/worker/src/lib.rs||impl:Job for BadBevyJob",
    ] {
        assert!(
            !inventory.automatic_boundary(&inventory.entries[key]),
            "expected rejected job adapter: {key}"
        );
    }
}

#[test]
fn automatic_enum_purposes_prove_unit_canonical_and_system_set_enums() {
    let inventory = Inventory::fixture(
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; #[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)] enum WorkSet { Prepare, Apply } #[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)] enum UnusedSet { A } #[derive(Component, Default)] enum LifecyclePhase { #[default] Pending, Done } #[derive(Component)] #[require(LifecyclePhase)] struct Task; #[derive(Clone, Copy)] enum Tone { Quiet, Loud } #[derive(Component)] struct Banner { tone: Tone } #[derive(Message)] enum BadSignal { Go, Stop } #[derive(Component)] enum BadPayload { One(u32), Two } fn run(tasks: Query<(&Task, &LifecyclePhase)>, banners: Query<&Banner>) { let _ = (tasks, banners); } struct RootPlugin; impl Plugin for RootPlugin { fn build(&self, app: &mut App) { app.add_message::<BadSignal>().add_systems(Update, run.in_set(WorkSet::Apply)); } }",
    );
    let policy = Policy {
        values: vec![ValueOwner {
            key: inventory.key("enum:Tone"),
            owner: inventory.key("struct:Banner"),
            lifetime: "One banner tone".into(),
        }],
        ..Default::default()
    };
    for name in ["enum:WorkSet", "enum:LifecyclePhase", "enum:Tone"] {
        assert!(
            inventory.automatic_enum_purpose(&inventory.entries[&inventory.key(name)], &policy),
            "expected proved enum purpose: {name}"
        );
    }
    for name in ["enum:UnusedSet", "enum:BadSignal", "enum:BadPayload"] {
        assert!(
            !inventory.automatic_enum_purpose(&inventory.entries[&inventory.key(name)], &policy),
            "expected rejected enum purpose: {name}"
        );
    }
}

#[test]
fn automatic_owned_values_prove_unit_enums_and_reject_unowned_structs() {
    let inventory = Inventory::fixture(
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; enum Mode { Ready, Idle } impl Mode { fn ready(self) -> bool { matches!(self, Self::Ready) } } enum PayloadEnum { A(u32), B } enum VecMode { X, Y } enum UnusedMode { Z } struct UnownedModel { value: String } #[derive(Component)] struct Owner { mode: Option<Mode>, payload: PayloadEnum, modes: Vec<VecMode>, model: UnownedModel } #[derive(Component)] struct UnusedOwner { mode: UnusedMode } fn read(a: Query<&Owner>) { let _ = a; } struct RootPlugin; impl Plugin for RootPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    );
    let policy = Policy::default();
    for name in ["enum:Mode", "impl:Mode"] {
        assert!(
            inventory.canonical(
                &inventory.entries[&inventory.key(name)],
                &policy,
                &mut BTreeSet::new()
            ),
            "expected proved unit enum value: {name}"
        );
    }
    for name in [
        "enum:PayloadEnum",
        "enum:VecMode",
        "enum:UnusedMode",
        "struct:UnownedModel",
    ] {
        assert!(
            !inventory.canonical(
                &inventory.entries[&inventory.key(name)],
                &policy,
                &mut BTreeSet::new()
            ),
            "expected rejected value: {name}"
        );
    }
}

#[test]
fn automatic_test_fixtures_prove_test_reachable_harnesses_and_preserve_isolation() {
    let inventory = Inventory::fixture(
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; struct ProdOrphan { v: u32 } #[cfg(test)] mod tests { use bevy_ecs::prelude::*; #[derive(Resource, Default)] struct Recorded(u32); fn capture(mut r: ResMut<Recorded>) { r.0 += 1; } struct Harness { count: u32 } impl Harness { fn new() -> Self { let _ = (Recorded::default(), capture); Self { count: 1 } } } fn helper() -> Harness { Harness::new() } struct DeadFixture { x: u32 } #[derive(Resource)] struct UnregisteredRes(u32); fn unregistered_system(r: Res<UnregisteredRes>) { let _ = r; } #[test] fn exercises_harness() { let _ = helper(); } }",
    );
    let policy = Policy::default();
    for name in [
        "struct:Harness",
        "impl:Harness",
        "fn:helper",
        "struct:Recorded",
        "fn:capture",
    ] {
        assert!(
            inventory.canonical(
                &inventory.entries[&inventory.key(name)],
                &policy,
                &mut BTreeSet::new()
            ),
            "expected proved test fixture: {name}"
        );
    }
    for name in [
        "struct:ProdOrphan",
        "struct:DeadFixture",
        "struct:UnregisteredRes",
        "fn:unregistered_system",
    ] {
        assert!(
            !inventory.canonical(
                &inventory.entries[&inventory.key(name)],
                &policy,
                &mut BTreeSet::new()
            ),
            "expected rejected declaration: {name}"
        );
    }
}

#[test]
fn automatic_job_helpers_enforce_job_only_ownership_and_pre_world_bounds() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_ecs/src/jobs.rs",
        "use std::marker::PhantomData; use bevy_app::{App, Plugin}; pub trait Job { type Output; fn run(self) -> Self::Output; } pub struct JobPlugin<J: Job>(PhantomData<fn() -> J>); impl<J: Job> Default for JobPlugin<J> { fn default() -> Self { Self(PhantomData) } } impl<J: Job> Plugin for JobPlugin<J> { fn build(&self, app: &mut App) { let _ = app; } }",
    );
    inventory.source(
        "crates/feature/worker/src/lib.rs",
        "use bevy_app::{App, Plugin}; use vmux_ecs::jobs::{Job, JobPlugin}; struct IoHelper { path: String } impl IoHelper { fn read(&self) -> usize { self.path.len() } } struct LeakedHelper { path: String } fn domain_caller(h: LeakedHelper) -> usize { h.path.len() } struct ReadJob { helper: IoHelper, leaked: LeakedHelper } impl Job for ReadJob { type Output = usize; fn run(self) -> usize { self.helper.read() + self.leaked.path.len() } } struct RootPlugin; impl Plugin for RootPlugin { fn build(&self, app: &mut App) { app.add_plugins(JobPlugin::<ReadJob>::default()); } }",
    );
    inventory.source(
        "crates/util/vmux_macro/src/lib.rs",
        "pub struct MacroHelper; impl MacroHelper { pub fn emit() {} }",
    );
    inventory.source(
        "crates/feature/example/src/runtime.rs",
        "pub struct RuntimeLeak; impl RuntimeLeak { pub fn run() {} }",
    );
    inventory.resolve_usage();
    for key in [
        "crates/feature/worker/src/lib.rs||struct:IoHelper",
        "crates/feature/worker/src/lib.rs||impl:IoHelper",
        "crates/util/vmux_macro/src/lib.rs||struct:MacroHelper",
        "crates/util/vmux_macro/src/lib.rs||impl:MacroHelper",
    ] {
        assert!(
            inventory.automatic_boundary(&inventory.entries[key]),
            "expected proved job helper or pre-world boundary: {key}"
        );
    }
    for key in [
        "crates/feature/worker/src/lib.rs||struct:LeakedHelper",
        "crates/feature/example/src/runtime.rs||struct:RuntimeLeak",
    ] {
        assert!(
            !inventory.automatic_boundary(&inventory.entries[key]),
            "expected rejected helper or runtime type: {key}"
        );
    }
}

#[test]
fn extended_plugin_bootstrap_proves_ui_state_and_page_factories() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn page() {} #[proc_macro_attribute] pub fn ui_state() {}",
    );
    inventory.source(
        "crates/util/vmux_page/src/lib.rs",
        "pub use vmux_macro::page;",
    );
    inventory.source(
        "crates/util/vmux_api/src/lib.rs",
        "pub use vmux_macro::ui_state;",
    );
    inventory.source(
        "crates/util/vmux_ecs/src/ui_state.rs",
        "use std::marker::PhantomData; use bevy_app::{App, Plugin}; pub struct UiStatePlugin<S> { post_update: bool, state: PhantomData<fn() -> S> } impl<S> Default for UiStatePlugin<S> { fn default() -> Self { Self { post_update: false, state: PhantomData } } } impl<S> UiStatePlugin<S> { pub fn with_post_update_flush() -> Self { Self { post_update: true, state: PhantomData } } } impl<S> Plugin for UiStatePlugin<S> { fn build(&self, app: &mut App) { let _ = app; } }",
    );
    inventory.source(
        "crates/feature/sample/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use dioxus::prelude::*; use vmux_ecs::ui_state::UiStatePlugin; #[vmux_api::ui_state] struct SampleUiState { id: u64 } #[vmux_page::page(component = Page, states = [SampleUiState])] struct SamplePage; #[component] fn Page() -> Element { rsx! { div {} } } fn tick() {} struct ClaimPlugin; impl Plugin for ClaimPlugin { fn build(&self, app: &mut App) { app.add_plugins((UiStatePlugin::<SampleUiState>::default(), SamplePage::plugin())).add_systems(Update, tick); } } struct FakeUiStatePlugin<S>(std::marker::PhantomData<fn() -> S>); impl<S> Default for FakeUiStatePlugin<S> { fn default() -> Self { Self(std::marker::PhantomData) } } struct BadPlugin; impl Plugin for BadPlugin { fn build(&self, app: &mut App) { app.add_plugins(FakeUiStatePlugin::<SampleUiState>::default()).add_systems(Update, tick); } }",
    );
    inventory.resolve_usage();
    for key in [
        "crates/feature/sample/src/lib.rs||struct:ClaimPlugin",
        "crates/feature/sample/src/lib.rs||impl:Plugin for ClaimPlugin",
    ] {
        assert!(
            inventory.automatic_boundary(&inventory.entries[key]),
            "expected proved plugin bootstrap: {key}"
        );
    }
    for key in [
        "crates/feature/sample/src/lib.rs||struct:BadPlugin",
        "crates/feature/sample/src/lib.rs||impl:Plugin for BadPlugin",
    ] {
        assert!(
            !inventory.automatic_boundary(&inventory.entries[key]),
            "expected rejected fake plugin bootstrap: {key}"
        );
    }
}
