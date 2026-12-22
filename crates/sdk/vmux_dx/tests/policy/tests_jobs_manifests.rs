use super::*;
use std::collections::BTreeSet;

#[test]
fn indexed_job_result_evidence_refuses_shadowing_cycles_and_unmatched_implementations() {
    for (binding, implementation, definition, argument) in [
        (
            "use vmux_ecs::jobs::Job;",
            "impl Job for Input {type Output=Bytes;}",
            "struct JobResult<T>(T);",
            "Input",
        ),
        (
            "use vmux_ecs::jobs::JobResult; trait Job {type Output;}",
            "impl Job for Input {type Output=Bytes;}",
            "",
            "Input",
        ),
        ("use vmux_ecs::jobs::{Job,JobResult};", "", "", "Input"),
        (
            "use vmux_ecs::jobs::{Job,JobResult};",
            "impl Job for Input {type Output=Bytes;}",
            "type Alias=Other; type Other=Alias;",
            "Alias",
        ),
        (
            "use vmux_ecs::jobs::{Job,JobResult};",
            "impl Job for Input {type Output=Alias;}",
            "type Alias=Other; type Other=Alias;",
            "Input",
        ),
        (
            "use vmux_ecs::jobs::{Job,JobResult};",
            "impl Job for Input {type Output=JobResult<Input>;}",
            "",
            "Input",
        ),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/sdk/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job { type Output; } #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
        inventory.source("crates/feature/receiver/src/lib.rs", &format!("use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; {binding} struct Input; #[derive(Component)] struct Bytes(Vec<u8>); {definition} {implementation} fn receive(input:Query<&JobResult<{argument}>>){{}} struct RootPlugin; impl Plugin for RootPlugin{{ fn build(&self,app:&mut App){{app.add_systems(Update,receive);}} }}"));
        inventory.resolve_usage();
        assert!(
            !inventory.canonical(
                &inventory.entries[&inventory.key("fn:receive")],
                &Policy::default(),
                &mut BTreeSet::new(),
            ),
            "{binding} {implementation} {definition} {argument}"
        );
    }
}

#[test]
fn job_output_ownership_requires_payload_reads_instead_of_query_filters() {
    for (parameter, expected) in [
        ("Query<&JobResult<Input>>", true),
        ("Query<Option<&JobResult<Input>>>", true),
        ("Query<Entity,With<JobResult<Input>>>", false),
        ("Query<Entity,Without<JobResult<Input>>>", false),
        ("Query<Entity,Changed<JobResult<Input>>>", false),
        ("Query<Has<JobResult<Input>>>", false),
        ("Query<&JobResult<Other>,With<JobResult<Input>>>", false),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/sdk/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job { type Output; } #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
        inventory.source("crates/feature/receiver/src/lib.rs", &format!("use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use vmux_ecs::jobs::{{Job,JobResult}}; struct Input; struct Other; #[derive(Component)] struct Bytes(Vec<u8>); impl Job for Input {{ type Output=Bytes; }} impl Job for Other {{ type Output=(); }} fn receive(input:{parameter}) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self,app:&mut App) {{ app.add_systems(Update,receive); }} }}"));
        inventory.resolve_usage();
        let output = inventory
            .entries
            .values()
            .find(|entry| {
                entry.path == "crates/feature/receiver/src/lib.rs" && entry.name == "Bytes"
            })
            .unwrap();
        assert_eq!(inventory.used(output), expected, "{parameter}");
    }
}

#[test]
fn job_output_ownership_resolves_concrete_aliases_and_refuses_alias_cycles() {
    for (aliases, argument, expected) in [
        ("type Request=Input<Left>;", "Request", true),
        ("type Request<T>=Input<T>;", "Request<Left>", true),
        (
            "type Request=Other; type Other=Input<Left>;",
            "Request",
            true,
        ),
        ("type Request=Other; type Other=Request;", "Request", false),
        ("type Request=Missing;", "Request", false),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/sdk/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job { type Output; } #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
        inventory.source("crates/feature/receiver/src/lib.rs", &format!("use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use vmux_ecs::jobs::{{Job,JobResult}}; struct Left; struct Input<T>(std::marker::PhantomData<T>); #[derive(Component)] struct Bytes(Vec<u8>); impl Job for Input<Left> {{ type Output=Bytes; }} {aliases} fn receive(input:Query<&JobResult<{argument}>>) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self,app:&mut App) {{ app.add_systems(Update,receive); }} }}"));
        inventory.resolve_usage();
        let output = inventory
            .entries
            .values()
            .find(|entry| {
                entry.path == "crates/feature/receiver/src/lib.rs" && entry.name == "Bytes"
            })
            .unwrap();
        assert_eq!(inventory.used(output), expected, "{aliases}");
    }
}

#[test]
fn job_outputs_own_component_values_without_crediting_phantom_type_arguments() {
    for (output_type, expected) in [
        ("Bytes", true),
        ("Result<Option<Bytes>,String>", true),
        ("OutputAlias", true),
        ("std::marker::PhantomData<Bytes>", false),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/sdk/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job { type Output; } #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
        inventory.source("crates/feature/receiver/src/lib.rs", &format!("use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use vmux_ecs::jobs::{{Job,JobResult}}; struct Input; #[derive(Component)] struct Bytes(Vec<u8>); type OutputAlias=Result<Bytes,String>; impl Job for Input {{ type Output={output_type}; }} fn receive(input:Query<&JobResult<Input>>) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self,app:&mut App) {{ app.add_systems(Update,receive); }} }}"));
        inventory.resolve_usage();
        let output = inventory
            .entries
            .values()
            .find(|entry| {
                entry.path == "crates/feature/receiver/src/lib.rs" && entry.name == "Bytes"
            })
            .unwrap();
        assert_eq!(inventory.used(output), expected, "{output_type}");
    }
}

#[test]
fn job_output_components_follow_concrete_generic_system_instantiations() {
    let mut inventory = Inventory::default();
    inventory.source("crates/sdk/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job { type Output; } #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
    inventory.source("crates/feature/receiver/src/lib.rs", "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::*; use vmux_ecs::jobs::{Job,JobResult}; struct Input; struct T; #[derive(Component)] struct Bytes(Vec<u8>); #[derive(Component)] struct Shadowed(Vec<u8>); impl Job for Input { type Output=Bytes; } impl Job for T { type Output=Shadowed; } fn receive<T:Job>(input:Query<&JobResult<T>>) {} struct RootPlugin; impl Plugin for RootPlugin { fn build(&self,app:&mut App) { app.add_systems(Update,receive::<Input>); } }");
    inventory.resolve_usage();
    let output = inventory
        .entries
        .values()
        .find(|entry| entry.path == "crates/feature/receiver/src/lib.rs" && entry.name == "Bytes")
        .unwrap();
    assert!(inventory.used(output));
    let shadowed = inventory
        .entries
        .values()
        .find(|entry| {
            entry.path == "crates/feature/receiver/src/lib.rs" && entry.name == "Shadowed"
        })
        .unwrap();
    assert!(!inventory.used(shadowed));
}

#[test]
fn job_outputs_require_a_matching_implementation_for_concrete_input_arguments() {
    for (implementation, argument, expected) in [
        (
            "impl Job for Input<Left> { type Output=Bytes; }",
            "Left",
            true,
        ),
        (
            "impl Job for Input<Left> { type Output=Bytes; }",
            "Right",
            false,
        ),
        (
            "impl<T> Job for Input<T> { type Output=Bytes; }",
            "Right",
            true,
        ),
        (
            "impl Job for Input<Left> { type Output=Bytes; } impl Job for Input<Right> { type Output=OtherBytes; }",
            "Left",
            true,
        ),
        (
            "impl Job for Input<Left> { type Output=Bytes; } impl Job for Input<Right> { type Output=OtherBytes; }",
            "Right",
            false,
        ),
        (
            "impl<T> Job for Input<T> { type Output=Bytes; } impl Job for Input<Left> { type Output=OtherBytes; }",
            "Left",
            false,
        ),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/sdk/vmux_ecs/src/jobs.rs", "use bevy_ecs::prelude::*; pub trait Job { type Output; } #[derive(Component)] pub struct JobResult<J:Job>(pub Result<J::Output,String>);");
        inventory.source("crates/feature/receiver/src/lib.rs", &format!("use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use vmux_ecs::jobs::{{Job,JobResult}}; struct Left; struct Right; struct Input<T>(std::marker::PhantomData<T>); #[derive(Component)] struct Bytes(Vec<u8>); #[derive(Component)] struct OtherBytes(Vec<u8>); {implementation} fn receive(input:Query<&JobResult<Input<{argument}>>>) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self,app:&mut App) {{ app.add_systems(Update,receive); }} }}"));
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
            "{implementation}: {argument}"
        );
    }
}

#[test]
fn stateless_framework_bootstraps_keep_fixture_and_enum_edges_without_manual_records() {
    for (installed, expected) in [("RootPlugin", true), ("OtherPlugin", false)] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App, Plugin}}; use bevy_ecs::prelude::*; #[derive(Component)] struct State; #[derive(SystemSet)] enum Flow {{ Read }} fn read(state: Query<&State>) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read.in_set(Flow::Read)); }} }} struct OtherPlugin; #[cfg(test)] mod tests {{ use super::*; struct Fixture; impl Fixture {{ fn new() {{ let mut app = App::new(); app.add_plugins({installed}); }} }} }}"
        ));
        let mut boundary = Boundary::fixture(&inventory, "struct:Fixture");
        boundary.interface = "headless production-plugin fixture".into();
        boundary.input = "external: one isolated App".into();
        boundary.output = format!("ECS: {}", inventory.key("struct:State"));
        assert_eq!(boundary.references(&inventory), expected);
        let key = inventory.key("enum:Flow");
        let purpose = EnumPurpose {
            key: key.clone(),
            fingerprint: inventory.entries[&key].fingerprint.clone(),
            role: EnumRole::Boundary,
            owner: inventory.key("struct:RootPlugin"),
            reason: "real registered Bevy schedule ordering".into(),
        };
        assert!(purpose.valid(&inventory.entries[&key], &inventory, &Policy::default()));
    }
}

#[test]
fn generic_registration_boundaries_keep_their_instantiation_paths() {
    let inventory = Inventory::fixture(
        "use bevy_app::{App,Plugin}; use bevy_ecs::prelude::*; #[derive(Component)] struct A; #[derive(Component)] struct B; #[derive(Component)] struct Shared; struct Bridge<T>(std::marker::PhantomData<T>); impl<T> Plugin for Bridge<T> { fn build(&self,app:&mut App) { app.add_observer(receive::<T>); } } fn receive<T>(event:Query<(&T,&Shared)>) {} struct First<T>(std::marker::PhantomData<T>); impl<T> Plugin for First<T> { fn build(&self,app:&mut App) { app.add_plugins(Bridge::<T>::default()); } } struct Second<T>(std::marker::PhantomData<T>); impl<T> Plugin for Second<T> { fn build(&self,app:&mut App) { app.add_plugins(Bridge::<T>::default()); } } struct Root; impl Plugin for Root { fn build(&self,app:&mut App) { app.add_plugins((First::<A>::default(),Second::<B>::default())); } }",
    );
    for (name, owns) in [("First", "A"), ("Second", "B")] {
        let owner = &inventory.entries[&inventory.key(&format!("struct:{name}"))];
        for endpoint in ["A", "B", "Shared"] {
            let endpoint_value = &inventory.entries[&inventory.key(&format!("struct:{endpoint}"))];
            assert_eq!(
                inventory.boundary_references(owner, endpoint_value, &mut BTreeSet::new()),
                endpoint == owns || endpoint == "Shared",
                "{name}: {endpoint}"
            );
        }
    }
}

#[test]
fn generic_registration_uses_struct_expressions_aliases_and_component_hooks() {
    for parameter in ["Query<&T>", "Data<T>", "Args<T>"] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin}}; use bevy_ecs::prelude::*; #[derive(Component)] #[component(on_add=added)] struct State; fn added() {{}} type Data<T> = Query<&T>; #[derive(SystemParam)] struct Args<T> {{ values:Query<&T> }} struct Bridge<T> {{ marker:std::marker::PhantomData<T> }} impl<T> Plugin for Bridge<T> {{ fn build(&self,app:&mut App) {{ app.add_systems(Update,receive::<T>); }} }} fn receive<T>(values:{parameter}) {{}} struct Root; impl Plugin for Root {{ fn build(&self,app:&mut App) {{ app.add_plugins(Bridge::<State> {{ marker:std::marker::PhantomData }}); }} }}"
        ));
        assert!(
            inventory.used(&inventory.entries[&inventory.key("struct:State")]),
            "{parameter}"
        );
        assert!(
            inventory
                .registered_keys
                .contains(&inventory.key("fn:added")),
            "{parameter}"
        );
    }
}

#[test]
fn generic_plugin_arguments_need_actual_registered_ecs_parameters() {
    for (interface, app, body, constructor, production, expected) in [
        (
            "bevy_app::Plugin",
            "bevy_app::App",
            "app.add_observer(receive::<J>);",
            "crate::jobs::Bridge",
            true,
            true,
        ),
        (
            "bevy_app::Plugin",
            "bevy_app::App",
            "app.add_observer(receive::<J>);",
            "crate::jobs::Alias",
            true,
            true,
        ),
        (
            "bevy_app::Plugin",
            "bevy_app::App",
            "app.add_systems(Update, read::<J>.in_set(Stage));",
            "crate::jobs::Bridge",
            true,
            true,
        ),
        (
            "bevy_app::Plugin",
            "bevy_app::App",
            "let _ = std::marker::PhantomData::<J>;",
            "crate::jobs::Bridge",
            true,
            false,
        ),
        (
            "bevy_app::Plugin",
            "bevy_app::App",
            "app.add_observer(phantom::<J>);",
            "crate::jobs::Bridge",
            true,
            false,
        ),
        (
            "bevy_app::Plugin",
            "bevy_app::App",
            "app.add_systems(Update, fake::<J>);",
            "crate::jobs::Bridge",
            true,
            false,
        ),
        (
            "crate::jobs::Plugin",
            "bevy_app::App",
            "app.add_observer(receive::<J>);",
            "crate::jobs::Bridge",
            true,
            false,
        ),
        (
            "bevy_app::Plugin",
            "crate::jobs::App",
            "app.add_observer(receive::<J>);",
            "crate::jobs::Bridge",
            true,
            false,
        ),
        (
            "bevy_app::Plugin",
            "bevy_app::App",
            "app.add_observer(receive::<J>);",
            "crate::jobs::Bridge",
            false,
            false,
        ),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/util/fixture/src/values.rs", "use bevy_ecs::prelude::*; #[derive(Component)] pub struct Registered; #[derive(Component)] pub struct Unused;");
        inventory.source("crates/util/fixture/src/jobs.rs", &format!("use bevy_ecs::prelude::*; pub trait Plugin {{}} pub struct App; struct FakeQuery<T>(std::marker::PhantomData<T>); pub struct Bridge<J,N>(std::marker::PhantomData<(J,N)>); pub use Bridge as Alias; impl<J,N> {interface} for Bridge<J,N> {{ fn build(&self, app: &mut {app}) {{ {body} }} }} fn receive<T>(event: On<Add,T>) {{}} fn read<T>(values: Query<&T>) {{}} fn phantom<T>(marker: std::marker::PhantomData<T>) {{}} fn fake<T>(values: FakeQuery<T>) {{}}"));
        let attribute = if production { "" } else { "#[cfg(test)]" };
        inventory.source("crates/util/fixture/src/lib.rs", &format!("mod jobs; mod values; struct Root; {attribute} impl bevy_app::Plugin for Root {{ fn build(&self, app: &mut bevy_app::App) {{ app.add_plugins({constructor}::<crate::values::Registered,crate::values::Unused>::default()); }} }}"));
        inventory.resolve_usage();
        for (name, used) in [("Registered", expected), ("Unused", false)] {
            let key = format!("crates/util/fixture/src/values.rs||struct:{name}");
            assert_eq!(
                inventory.used(&inventory.entries[&key]),
                used,
                "{interface} {app} {body} {production} {name}"
            );
        }
    }
}

#[test]
fn nested_generic_plugins_preserve_argument_positions_and_boundary_edges() {
    let mut inventory = Inventory::default();
    inventory.source("crates/util/fixture/src/values.rs", "use bevy_ecs::prelude::*; #[derive(Component)] pub struct Registered; #[derive(Component)] pub struct Unused;");
    inventory.source("crates/util/fixture/src/jobs.rs", "use bevy_app::{App,Plugin}; use bevy_ecs::prelude::*; pub struct Outer<A,B>(std::marker::PhantomData<(A,B)>); pub struct Inner<A,B>(std::marker::PhantomData<(A,B)>); impl<J,N> Plugin for Outer<J,N> { fn build(&self,app:&mut App) { app.add_plugins(Inner::<N,J>::default()); } } impl<J,N> Plugin for Inner<N,J> { fn build(&self,app:&mut App) { app.add_observer(receive::<J>); } } fn receive<T>(event: On<Add,T>) {}");
    inventory.source("crates/util/fixture/src/lib.rs", "mod jobs; mod values; struct Root; impl bevy_app::Plugin for Root { fn build(&self,app:&mut bevy_app::App) { app.add_plugins(crate::jobs::Outer::<crate::values::Registered,crate::values::Unused>::default()); } }");
    inventory.resolve_usage();
    let registered = &inventory.entries["crates/util/fixture/src/values.rs||struct:Registered"];
    let unused = &inventory.entries["crates/util/fixture/src/values.rs||struct:Unused"];
    assert!(inventory.used(registered));
    assert!(!inventory.used(unused));
    let receiver = &inventory.entries["crates/util/fixture/src/jobs.rs||struct:Inner"];
    assert!(inventory.boundary_references(receiver, registered, &mut BTreeSet::new()));
    assert!(!inventory.boundary_references(receiver, unused, &mut BTreeSet::new()));
}

#[test]
fn generic_example_registrations_resolve_hyphenated_package_directories() {
    let mut inventory = Inventory::default();
    let path = "tests/sdk/core/tests/generic.rs";
    inventory.source(path, "use bevy_app::{App,Plugin}; use bevy_ecs::prelude::*; #[derive(Component)] struct State; struct Bridge<T>(std::marker::PhantomData<T>); impl<J> Plugin for Bridge<J> { fn build(&self,app:&mut App) { app.add_observer(receive::<J>); } } fn receive<T>(event:On<Add,T>) {} struct Root; impl Plugin for Root { fn build(&self,app:&mut App) { app.add_plugins(Bridge::<State>::default()); } }");
    inventory.resolve_usage();
    assert!(inventory.used(&inventory.entries[&format!("{path}||struct:State")]));
}

#[test]
fn compiler_boundaries_require_external_framework_or_real_compiler_input_io() {
    for (source, accepted, canonical) in [
        (
            "use rustc_lint::LateLintPass as Pass; struct Adapter; impl Pass for Adapter {}",
            true,
            false,
        ),
        (
            "use rustc_hir::intravisit::Visitor; struct Adapter; impl Visitor for Adapter {}",
            true,
            false,
        ),
        (
            "use rustc_lint::LintStore; use rustc_session::Session; fn register_lints(_: &Session, store: &mut LintStore) {}",
            false,
            false,
        ),
        (
            "struct LintStore; struct Session; fn register_lints(_: &Session, store: &mut LintStore) {}",
            false,
            false,
        ),
        (
            "trait LateLintPass {} struct Adapter; impl LateLintPass for Adapter {}",
            false,
            false,
        ),
        (
            "mod rustc_lint { pub trait LateLintPass {} } struct Adapter; impl rustc_lint::LateLintPass for Adapter {}",
            false,
            false,
        ),
        (
            "struct Adapter { data: Vec<String> } impl Adapter { fn choose(&self) {} }",
            false,
            false,
        ),
        (
            "use std::process::Command; #[cfg(test)] struct Adapter { directory: tempfile::TempDir } #[cfg(test)] impl Adapter { fn check(&self) { Command::new(\"cargo\"); } } #[test] fn fixture() { let _ = include_str!(\"case.rs\"); Adapter::check(); }",
            false,
            false,
        ),
        (
            "use std::process::Command; #[cfg(test)] struct Adapter { directory: tempfile::TempDir } #[cfg(test)] impl Adapter { fn new() -> Self { Self { directory: tempfile::tempdir().unwrap() } } fn check(&self, name: &str, source: &str) { std::fs::write(self.directory.path().join(name), source).unwrap(); Command::new(\"cargo\").current_dir(self.directory.path()).args([\"dylint\"]).output().unwrap(); } } #[test] fn fixture() { let adapter = Adapter::new(); for (name, source) in [(\"valid\", include_str!(\"case.rs\"))] { adapter.check(name, source); } }",
            false,
            false,
        ),
        (
            "use rustc_lint::{LateLintPass, LintStore}; use rustc_session::Session; struct Adapter; impl LateLintPass for Adapter {} #[unsafe(no_mangle)] fn register_lints(_: &Session, store: &mut LintStore) { store.register_late_lint_pass(Box::new(|_| Box::new(Adapter))); }",
            true,
            true,
        ),
        (
            "use rustc_lint::{LateLintPass, LintStore}; use rustc_session::Session; struct Adapter; impl LateLintPass for Adapter {} struct Other; impl LateLintPass for Other {} #[unsafe(no_mangle)] fn register_lints(_: &Session, store: &mut LintStore) { let _unused = Adapter; store.register_late_lint_pass(Box::new(|_| Box::new(Other))); }",
            true,
            false,
        ),
        (
            "use rustc_lint::{LateLintPass,LintStore}; use rustc_session::Session; struct Adapter; impl LateLintPass for Adapter {} #[unsafe(no_mangle)] fn register_lints(_: &Session, store: &mut LintStore) { store.register_late_lint_pass(Box::new(|_| { Box::new(Adapter) })); }",
            true,
            true,
        ),
        (
            "use rustc_lint::{LateLintPass,LintStore}; use rustc_session::Session; struct Adapter; impl LateLintPass for Adapter {} struct Other; impl LateLintPass for Other {} #[unsafe(no_mangle)] fn register_lints(_: &Session, store: &mut LintStore) { store.register_late_lint_pass(Box::new(|_| { if true { return Box::new(Other); } Box::new(Adapter) })); }",
            true,
            false,
        ),
        (
            "use rustc_lint::{LateLintPass,LintStore}; use rustc_session::Session; struct Adapter; impl LateLintPass for Adapter {} #[cfg(not(test))] #[unsafe(no_mangle)] fn register_lints(_: &Session, store: &mut LintStore) {} #[cfg(test)] fn register_lints(_: &Session, store: &mut LintStore) { store.register_late_lint_pass(Box::new(|_| Box::new(Adapter))); }",
            true,
            false,
        ),
        (
            "use rustc_lint::{LateLintPass,LintStore}; use rustc_session::Session; struct Adapter; impl LateLintPass for Adapter {} #[unsafe(no_mangle)] fn register_lints(_: &Session, store: &mut LintStore) { if true { return; } store.register_late_lint_pass(Box::new(|_| Box::new(Adapter))); }",
            true,
            false,
        ),
        (
            "use rustc_lint::{LateLintPass,LintStore}; use rustc_session::Session; struct Adapter; impl LateLintPass for Adapter {} #[unsafe(no_mangle)] fn register_lints(_: &Session, store: &mut LintStore) { #[cfg(test)] store.register_late_lint_pass(Box::new(|_| Box::new(Adapter))); }",
            true,
            false,
        ),
    ] {
        let inventory = Inventory::fixture(source);
        let adapter = inventory
            .entries
            .get("fixture.rs||struct:Adapter")
            .or_else(|| inventory.entries.get("fixture.rs||fn:register_lints"))
            .unwrap();
        assert_eq!(inventory.compiler_boundary(adapter), accepted, "{source}");
        assert_eq!(
            inventory.canonical(adapter, &Policy::default(), &mut BTreeSet::new()),
            canonical,
            "{source}"
        );
    }
}

#[test]
fn ownership_rejects_parallel_models_unused_derives_and_hidden_state() {
    for source in [
        "struct Record { id: String, message: String }",
        "#[derive(Component)] struct Unused { position: f32 }",
        "#[derive(Component)] struct Unused { position: f32 } fn unregistered(state: Query<&Unused>) {}",
        "struct Row { id: String } #[derive(Resource)] struct Registry { rows: std::collections::HashMap<String, Row> } fn install(app: &mut App) { app.init_resource::<Registry>(); }",
        "trait Engine { fn run(&mut self); } #[derive(Resource)] struct State { engine: Box<dyn Engine> } fn install(app: &mut App) { app.init_resource::<State>(); }",
        "fn install(app: &mut App) { app.add_systems(Update, advance); } fn advance(mut state: Local<u64>) { *state += 1; }",
        "static STATE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());",
        "#[derive(Component)] struct State { graph: Graph } struct Graph { records: Vec<Record> } struct Record { id: String } fn advance(state: Query<&State>) {} fn install(app: &mut App) { app.add_systems(Update, advance); }",
        "#[vmux_api::ui_state] struct View { rows: Vec<String> } impl View { fn authorize(&self) -> bool { !self.rows.is_empty() } }",
    ] {
        let inventory = Inventory::fixture(source);
        assert!(
            !Policy::default().audit(&inventory).is_empty(),
            "accepted hidden ownership: {source}"
        );
    }
}

#[test]
fn private_helpers_count_qualified_aliases_callbacks_and_other_modules() {
    for extra in [
        "",
        "fn second(state: Query<&State>) { crate::helper(state); }",
        "fn second(state: Option<Query<&State>>) { state.map(crate::helper); }",
        "use crate::helper as callback; fn second(state: Option<Query<&State>>) { state.map(callback); }",
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/feature/example/src/lib.rs", "mod other; #[derive(Component)] struct State { value: u32 } fn helper(state: Query<&State>) {} fn first(state: Query<&State>) { self::helper(state); } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, first); } }");
        inventory.source("crates/feature/example/src/other.rs", extra);
        inventory.resolve_usage();
        let helper = &inventory.entries["crates/feature/example/src/lib.rs||fn:helper"];
        assert_eq!(
            inventory.canonical(helper, &Policy::default(), &mut BTreeSet::new()),
            extra.is_empty(),
            "{extra}"
        );
    }
}

#[test]
fn nested_owned_geometry_values_require_a_complete_referenced_component_chain() {
    for dynamic in [false, true] {
        let fields = if dynamic {
            "Row(Box<dyn Engine>)"
        } else {
            "Row"
        };
        let inventory = Inventory::fixture(&format!(
            "trait Engine {{}} #[derive(Component)] struct Split {{ direction: Direction }} enum Direction {{ {fields} }} struct Gaps {{ size: f32 }} impl Direction {{ fn gaps(&self) -> Gaps {{ Gaps {{ size: 4.0 }} }} }} fn read(split: Query<&Split>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }}"
        ));

        let mut policy = Policy::default();
        for (key, owner) in [
            ("enum:Direction", "struct:Split"),
            ("struct:Gaps", "enum:Direction"),
        ] {
            policy.values.push(ValueOwner {
                key: inventory.key(key),
                owner: inventory.key(owner),
                lifetime: "one immutable component-owned geometry value".into(),
            });
        }
        let gaps = &inventory.entries[&inventory.key("struct:Gaps")];
        assert_eq!(
            inventory.canonical(gaps, &policy, &mut BTreeSet::new()),
            !dynamic
        );
        policy.values.remove(0);
        assert!(!inventory.canonical(gaps, &policy, &mut BTreeSet::new()));
    }
}

#[test]
fn fixture_mutex_boundaries_cannot_approve_product_state_or_shadowed_standard_types() {
    for (source, allowed) in [
        (
            "#[cfg(test)] static GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());",
            true,
        ),
        (
            "static GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());",
            false,
        ),
        (
            "#[cfg(test)] static GUARD: std::sync::Mutex<fn()> = std::sync::Mutex::new(callback);",
            false,
        ),
        (
            "#[cfg(test)] static GUARD: std::sync::Mutex<&()> = std::sync::Mutex::new(&());",
            false,
        ),
        (
            "#[cfg(test)] static GUARD: std::sync::Mutex<[(); 1]> = std::sync::Mutex::new([()]);",
            false,
        ),
        (
            "#[cfg(test)] static GUARD: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());",
            false,
        ),
        (
            "mod std {} #[cfg(test)] static GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());",
            false,
        ),
    ] {
        let inventory = Inventory::fixture(source);
        let guard = &inventory.entries[&inventory.key("static:GUARD")];
        assert_eq!(inventory.fixture_lock(guard), allowed, "{source}");
    }
}

#[test]
fn querying_frozen_components_does_not_approve_new_component_models() {
    for copied in [false, true] {
        let extra = if copied {
            "#[derive(Component)] struct Copy { model: Model } fn copy(state: Query<&Copy>) {}"
        } else {
            ""
        };
        let systems = if copied { "(read, copy)" } else { "read" };
        let inventory = Inventory::fixture(&format!(
            "struct Model {{ value: String }} #[derive(Component)] struct LegacyState {{ model: Model }} fn read(state: Query<&LegacyState>) {{}} {extra} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, {systems}); }} }}"
        ));
        let mut policy = Policy::default();
        for key in ["struct:Model", "struct:LegacyState"] {
            let key = inventory.key(key);
            policy.legacy.push(Legacy {
                fingerprint: inventory.entries[&key].fingerprint.clone(),
                key,
                issue: "VMX-253".into(),
            });
        }
        let read = &inventory.entries[&inventory.key("fn:read")];
        assert!(inventory.canonical(read, &policy, &mut BTreeSet::new()));
        if copied {
            let copy = &inventory.entries[&inventory.key("struct:Copy")];
            assert!(!inventory.canonical(copy, &policy, &mut BTreeSet::new()));
        }
    }
}

#[test]
fn app_composition_metadata_reaches_only_its_declared_plugin_payloads() {
    for (attribute, allowed) in [("app_plugin", true), ("vmux_api::app_plugin", false)] {
        let inventory = Inventory::fixture(&format!(
            "use vmux_macro::app_plugin; #[derive(Component)] struct Position {{ x: f32 }} fn read(position: Query<&Position>) {{}} struct Child; impl Plugin for Child {{ fn build(&self, app: &mut App) {{ app.register_type::<Position>().add_systems(Update, read); }} }} #[{attribute}] enum Composition {{ #[plugin] Child(Child) }}"
        ));
        let adapter = &inventory.entries[&inventory.key("enum:Composition")];
        let endpoint = &inventory.entries[&inventory.key("struct:Position")];
        assert_eq!(
            inventory.boundary_references(adapter, endpoint, &mut BTreeSet::new()),
            allowed
        );
    }
}

#[test]
fn manifest_metadata_boundaries_require_the_real_interface_and_a_stateless_marker() {
    for (fields, interface, allowed) in [
        ("", "vmux_feature::manifest::FeatureManifestSource", true),
        (
            "{ state: String }",
            "vmux_feature::manifest::FeatureManifestSource",
            false,
        ),
        (
            "{ callback: fn() }",
            "vmux_feature::manifest::FeatureManifestSource",
            false,
        ),
        (
            "{ unit: () }",
            "vmux_feature::manifest::FeatureManifestSource",
            false,
        ),
        ("", "LocalSource", false),
    ] {
        let mut inventory = Inventory::default();
        inventory.source(
            "crates/sdk/vmux_feature/src/manifest.rs",
            "pub trait FeatureManifestSource { const SOURCE: &'static str; }",
        );
        let terminator = if fields.is_empty() { ";" } else { "" };
        inventory.source("crates/feature/example/src/lib.rs", &format!("trait LocalSource {{ const SOURCE: &'static str; }} struct Feature {fields}{terminator} impl {interface} for Feature {{ const SOURCE: &'static str = \"manifest\"; }}"));
        inventory.resolve_usage();
        let marker = &inventory.entries["crates/feature/example/src/lib.rs||struct:Feature"];
        assert_eq!(inventory.manifest_source(marker), allowed);
        assert_eq!(
            inventory.canonical(marker, &Policy::default(), &mut BTreeSet::new()),
            allowed
        );
        let implementation = inventory
            .entries
            .values()
            .find(|entry| matches!(entry.kind, Kind::Impl))
            .unwrap();
        assert_eq!(inventory.manifest_source(implementation), allowed);
    }
}

#[test]
fn manifest_sources_do_not_approve_inherent_workflows_or_test_only_implementations() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/sdk/vmux_feature/src/manifest.rs",
        "pub trait FeatureManifestSource { const SOURCE: &'static str; }",
    );
    inventory.source("crates/feature/example/src/lib.rs", "struct Feature; impl vmux_feature::manifest::FeatureManifestSource for Feature { const SOURCE: &'static str = \"manifest\"; } impl Feature { fn workflow(&self) { loop {} } }");
    inventory.resolve_usage();
    let marker = &inventory.entries["crates/feature/example/src/lib.rs||struct:Feature"];
    let workflow = &inventory.entries["crates/feature/example/src/lib.rs||impl:Feature"];
    assert!(inventory.manifest_source(marker));
    assert!(!inventory.manifest_source(workflow));
    assert!(!inventory.canonical(workflow, &Policy::default(), &mut BTreeSet::new()));
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/sdk/vmux_feature/src/manifest.rs",
        "pub trait FeatureManifestSource { const SOURCE: &'static str; }",
    );
    inventory.source("crates/feature/example/src/lib.rs", "struct Feature; #[cfg(test)] impl vmux_feature::manifest::FeatureManifestSource for Feature { const SOURCE: &'static str = \"manifest\"; }");
    inventory.resolve_usage();
    let marker = &inventory.entries["crates/feature/example/src/lib.rs||struct:Feature"];
    assert!(!inventory.manifest_source(marker));
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/sdk/vmux_feature/src/manifest.rs",
        "pub trait FeatureManifestSource { const SOURCE: &'static str; }",
    );
    inventory.source("crates/feature/example/src/lib.rs", "#[cfg(test)] mod tests { struct Feature; impl vmux_feature::manifest::FeatureManifestSource for Feature { const SOURCE: &'static str = \"fixture manifest\"; } }");
    inventory.resolve_usage();
    let marker = &inventory.entries["crates/feature/example/src/lib.rs|tests|struct:Feature"];
    assert!(inventory.manifest_source(marker));
}

#[test]
fn manifest_sources_keep_bounded_multiline_declarations_as_immutable_metadata() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/sdk/vmux_feature/src/manifest.rs",
        "pub trait FeatureManifestSource { const SOURCE: &'static str; }",
    );
    let keywords = (0..40)
        .map(|index| format!("\"keyword{index}\""))
        .collect::<Vec<_>>()
        .join(",\n");
    let manifest = format!(
        "(pages: [(name: \"main\", url: \"vmux://example/\", title: \"Example\", keywords: [{keywords}])])"
    );
    inventory.source("crates/feature/example/src/lib.rs", &format!("struct Feature; impl vmux_feature::manifest::FeatureManifestSource for Feature {{ const SOURCE: &'static str = {manifest:?}; }}"));
    inventory.resolve_usage();
    let key = inventory.key("impl:vmux_feature :: manifest :: FeatureManifestSource for Feature");
    assert!(inventory.manifest_source(&inventory.entries[&key]));
    assert!(inventory.canonical(
        &inventory.entries[&key],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn feature_manifest_macro_proves_stateless_markers_and_rejects_shadowed_or_stateful_ones() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/sdk/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn feature_manifest() {}",
    );
    inventory.source(
        "crates/sdk/vmux_feature/src/lib.rs",
        "pub use vmux_macro::feature_manifest as manifest; pub mod manifest;",
    );
    inventory.source(
        "crates/sdk/vmux_feature/src/manifest.rs",
        "pub trait FeatureManifestSource { const SOURCE: &'static str; }",
    );
    inventory.source(
        "crates/feature/example/src/lib.rs",
        r#"
        #[vmux_feature::manifest("feature.ron")]
        pub(crate) struct ExplicitFeature;

        #[vmux_feature::manifest("vmux.ron")]
        pub(crate) struct VmuxFeature;

        #[vmux_feature::manifest]
        pub(crate) struct DefaultFeature;

        #[cfg_attr(feature = "host", vmux_feature::manifest("../feature.ron"))]
        pub struct GatedFeature;

        #[vmux_feature::manifest("feature.ron")]
        pub struct StatefulFeature {
            state: String,
        }

        #[vmux_feature::manifest("feature.ron")]
        pub struct GenericFeature<T>;

        #[cfg_attr(test, vmux_feature::manifest("feature.ron"))]
        pub struct TestOnlyAttrFeature;

        #[vmux_feature::manifest("feature.ron")]
        pub struct WithWorkflow;

        impl WithWorkflow {
            fn workflow(&self) {
                loop {}
            }
        }

        mod fake {
            pub fn manifest() {}
        }

        #[fake::manifest("feature.ron")]
        pub struct FakeFeature;

        #[cfg(test)]
        mod tests {
            #[vmux_feature::manifest("feature.ron")]
            struct FixtureFeature;
        }
        "#,
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/example/src/lib.rs||struct:ExplicitFeature",
        "crates/feature/example/src/lib.rs||struct:VmuxFeature",
        "crates/feature/example/src/lib.rs||struct:DefaultFeature",
        "crates/feature/example/src/lib.rs||struct:GatedFeature",
        "crates/feature/example/src/lib.rs||struct:WithWorkflow",
        "crates/feature/example/src/lib.rs|tests|struct:FixtureFeature",
    ] {
        let entry = &inventory.entries[key];
        assert!(
            inventory.manifest_source(entry),
            "expected manifest source: {key}"
        );
        assert!(
            inventory.canonical(entry, &policy, &mut BTreeSet::new()),
            "expected canonical manifest source: {key}"
        );
    }
    for rejected in [
        "crates/feature/example/src/lib.rs||struct:StatefulFeature",
        "crates/feature/example/src/lib.rs||struct:GenericFeature",
        "crates/feature/example/src/lib.rs||struct:TestOnlyAttrFeature",
        "crates/feature/example/src/lib.rs||impl:WithWorkflow",
        "crates/feature/example/src/lib.rs||struct:FakeFeature",
    ] {
        let entry = &inventory.entries[rejected];
        assert!(
            !inventory.manifest_source(entry),
            "unexpected manifest source approval: {rejected}"
        );
        assert!(
            !inventory.canonical(entry, &policy, &mut BTreeSet::new()),
            "unexpected canonical approval: {rejected}"
        );
    }
}

#[test]
fn reciprocal_relationship_targets_require_a_used_source() {
    for (parameter, inverse, expected) in [
        ("binding: Query<&Binding>", "Binding", true),
        ("", "Binding", false),
        ("binding: Query<&Binding>", "Other", false),
    ] {
        let inventory = Inventory::fixture(&format!(
            "#[derive(Component)] #[relationship(relationship_target = Users)] struct Binding(Entity); #[derive(Component)] #[relationship_target(relationship = {inverse})] struct Users(Vec<Entity>); #[derive(Component)] struct Other(Entity); fn read({parameter}) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }}"
        ));
        let users = &inventory.entries[&inventory.key("struct:Users")];
        assert_eq!(
            inventory.canonical(users, &Policy::default(), &mut BTreeSet::new()),
            expected
        );
    }
}

#[test]
fn registered_query_filter_aliases_are_not_plain_tuple_models() {
    for (alias, argument, expected) in [
        (
            "(With<Marker>, Changed<State>)",
            "state: Query<&State, Scope>",
            true,
        ),
        (
            "(State, Marker)",
            "state: Query<&State>, other: Scope",
            false,
        ),
    ] {
        let inventory = Inventory::fixture(&format!(
            "#[derive(Component)] struct Marker; #[derive(Component)] struct State {{ value: u32 }} type Scope = {alias}; fn read({argument}) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }}"
        ));
        let scope = &inventory.entries[&inventory.key("alias:Scope")];
        assert_eq!(
            inventory.canonical(scope, &Policy::default(), &mut BTreeSet::new()),
            expected
        );
    }
}
