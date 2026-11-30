use super::*;
use std::collections::BTreeSet;
use std::process::Command;

#[test]
fn typed_page_boundaries_require_real_macros_renderers_and_complete_inputs() {
    for (actual, renderer, input, fields, expected) in [
        (
            true,
            "#[dioxus::prelude::component] fn Root() {}",
            "Metadata",
            ";",
            true,
        ),
        (
            false,
            "#[dioxus::prelude::component] fn Root() {}",
            "Metadata",
            ";",
            false,
        ),
        (true, "fn Root() {}", "Metadata", ";", false),
        (true, "", "Metadata", ";", false),
        (
            true,
            "#[dioxus::prelude::component] fn Root() {}",
            "\"Metadata\"",
            ";",
            false,
        ),
        (
            true,
            "#[dioxus::prelude::component] fn Root() {}",
            "Metadata, \"Other\"",
            ";",
            false,
        ),
        (
            true,
            "#[dioxus::prelude::component] fn Root() {}",
            "Other",
            ";",
            false,
        ),
        (
            true,
            "#[dioxus::prelude::component] fn Root() {}",
            "Metadata",
            "{ state: u64 }",
            false,
        ),
    ] {
        let mut inventory = Inventory::default();
        let attribute = if actual {
            "#[proc_macro_attribute]"
        } else {
            ""
        };
        inventory.source(
            "crates/util/vmux_macro/src/lib.rs",
            &format!(
                "{attribute} pub fn page() {{}} #[proc_macro_attribute] pub fn ui_state() {{}}"
            ),
        );
        inventory.source(
            "crates/util/vmux_page/src/lib.rs",
            "pub use vmux_macro::page;",
        );
        inventory.source(
            "crates/util/vmux_api/src/lib.rs",
            "pub use vmux_macro::ui_state;",
        );
        inventory.source("crates/feature/example/src/lib.rs", &format!("#[vmux_api::ui_state] struct Metadata {{ id: u64 }} struct Other; {renderer} #[vmux_page::page(component = Root, states = [{input}])] struct Entry {fields}"));
        inventory.resolve_usage();
        let entry = &inventory.entries["crates/feature/example/src/lib.rs||struct:Entry"];
        assert_eq!(
            inventory.typed_page(entry),
            expected,
            "{actual} {renderer} {input} {fields}"
        );
        assert_eq!(
            inventory.canonical(entry, &Policy::default(), &mut BTreeSet::new()),
            expected
        );
    }
}

#[test]
fn inventory_metadata_proves_the_constructed_type_and_rejects_spoofed_macros() {
    for (body, local, expected) in [
        ("inventory::collect!(Metadata);", "", true),
        ("inventory::submit!(Metadata::of());", "", true),
        ("inventory::submit!(Metadata {});", "", true),
        ("inventory::submit!(Other::of::<Metadata>());", "", false),
        ("inventory::collect!(\"Metadata\");", "", false),
        ("inventory::collect!(Metadata);", "mod inventory {}", false),
    ] {
        let inventory =
            Inventory::fixture(&format!("struct Metadata; struct Other; {local} {body}"));
        let metadata = &inventory.entries[&inventory.key("struct:Metadata")];
        let registration = inventory
            .entries
            .values()
            .find(|entry| matches!(entry.kind, Kind::Macro))
            .unwrap();
        assert_eq!(
            inventory.owner_references(registration, metadata),
            expected,
            "{body}; {local}"
        );
    }
}

#[test]
fn command_components_require_the_actual_default_unit_binding_attribute() {
    for (attribute, fields, actual, expected) in [
        ("vmux_command::command", ";", true, true),
        ("vmux_command::command(message)", ";", true, false),
        ("vmux_command::command(binding)", ";", true, false),
        ("vmux_command::command", "{ hidden: String }", true, false),
        ("vmux_command::command", ";", false, false),
    ] {
        let mut inventory = Inventory::default();
        let implementation = if actual {
            "#[proc_macro_attribute] pub fn command() {}"
        } else {
            "pub fn command() {}"
        };
        inventory.source("crates/util/vmux_macro/src/lib.rs", implementation);
        inventory.source(
            "crates/feature/vmux_command/src/lib.rs",
            "pub use vmux_macro::command;",
        );
        inventory.source("crates/feature/example/src/lib.rs", &format!(
            "use bevy_app::{{App, Plugin, Update}}; use bevy_ecs::prelude::*; #[{attribute}] struct Binding {fields} fn consume(bindings: Query<(), With<Binding>>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, consume); }} }}"
        ));
        inventory.resolve_usage();
        let binding = &inventory.entries["crates/feature/example/src/lib.rs||struct:Binding"];
        assert_eq!(
            inventory.canonical(binding, &Policy::default(), &mut BTreeSet::new()),
            expected
        );
    }
}

#[test]
fn page_subscriptions_prove_only_typed_inputs_of_the_actual_attribute_macro() {
    for (field, input, actual, expected) in [
        ("states", "crate::Metadata", true, true),
        ("events", "crate::Metadata", true, true),
        ("states", "\"Metadata\"", true, false),
        ("states", "crate::Other", true, false),
        ("states", "crate::Metadata", false, false),
    ] {
        let mut inventory = Inventory::default();
        let attribute = if actual {
            "#[proc_macro_attribute]"
        } else {
            ""
        };
        inventory.source(
            "crates/util/vmux_macro/src/lib.rs",
            &format!("{attribute} pub fn page() {{}}"),
        );
        inventory.source(
            "crates/util/vmux_page/src/lib.rs",
            "pub use vmux_macro::page;",
        );
        inventory.source("crates/feature/example/src/lib.rs", &format!(
            "#[vmux_api::ui_state] struct Metadata {{ id: u64 }} struct Other; #[vmux_page::page({field} = [{input}])] struct Entry;"
        ));
        inventory.resolve_usage();
        assert_eq!(
            inventory.owner_references(
                &inventory.entries["crates/feature/example/src/lib.rs||struct:Entry"],
                &inventory.entries["crates/feature/example/src/lib.rs||struct:Metadata"],
            ),
            expected
        );
    }
}

#[test]
fn absolute_page_attributes_bind_the_external_macro_despite_local_globs() {
    for (prefix, expected) in [("::", true), ("", false)] {
        let mut inventory = Inventory::default();
        inventory.source(
            "crates/util/vmux_macro/src/lib.rs",
            "#[proc_macro_attribute] pub fn page() {}",
        );
        inventory.source(
            "crates/util/vmux_page/src/lib.rs",
            "pub use vmux_macro::page;",
        );
        inventory.source("crates/feature/example/src/lib.rs", &format!(
            "mod local {{ pub mod vmux_page {{ pub fn page() {{}} }} }} use local::*; #[vmux_api::ui_state] struct Metadata {{ id: u64 }} #[{prefix}vmux_page::page(states = [Metadata])] struct Entry;"
        ));
        inventory.resolve_usage();
        assert_eq!(
            inventory.owner_references(
                &inventory.entries["crates/feature/example/src/lib.rs||struct:Entry"],
                &inventory.entries["crates/feature/example/src/lib.rs||struct:Metadata"],
            ),
            expected
        );
    }
}

#[test]
fn new_source_exports_update_previously_missing_owner_references() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/example/src/lib.rs",
        "mod values; mod bridge; use bridge::Value; struct Owner { value: Value }",
    );
    inventory.source("crates/util/example/src/values.rs", "pub struct Value;");
    inventory.resolve_usage();
    let owner = "crates/util/example/src/lib.rs||struct:Owner";
    let value = "crates/util/example/src/values.rs||struct:Value";
    assert!(!inventory.owner_references(&inventory.entries[owner], &inventory.entries[value]));
    inventory.source(
        "crates/util/example/src/bridge.rs",
        "pub use crate::values::Value;",
    );
    inventory.resolve_usage();
    assert!(inventory.owner_references(&inventory.entries[owner], &inventory.entries[value]));
}

#[test]
fn fixture_helpers_require_a_current_referenced_boundary_with_the_same_endpoint() {
    for (attributes, body, stale, other_endpoint, expected) in [
        ("#[cfg(test)]", "Source::bytes()", false, false, true),
        ("#[cfg(test)]", "", false, false, false),
        ("#[cfg(test)]", "Source::bytes()", true, false, false),
        ("#[cfg(test)]", "Source::bytes()", false, true, false),
        ("", "Source::bytes()", false, false, false),
    ] {
        let inventory = Inventory::fixture(&format!(
            "#[vmux_api::ui_state] struct State {{ x: u32 }} #[vmux_api::ui_state] struct Other {{ x: u32 }} struct Source; impl Source {{ fn bytes(state: &State) {{}} }} {attributes} struct Harness; {attributes} impl Harness {{ fn run() {{ {body}; }} }}"
        ));
        let endpoint = format!("ECS: {}", inventory.key("struct:State"));
        let mut parent = Boundary::fixture(&inventory, "impl:Source");
        parent.input = if other_endpoint {
            format!("ECS: {}", inventory.key("struct:Other"))
        } else {
            endpoint.clone()
        };
        parent.output = "external: fixture bytes".into();
        if stale {
            parent.fingerprint = "stale".into();
        }
        let mut child = Boundary::fixture(&inventory, "impl:Harness");
        child.input = endpoint;
        child.output = "external: isolated observation".into();
        let mut policy = Policy::default();
        policy.boundaries.push(parent);
        policy.boundaries.push(child.clone());
        assert_eq!(
            child.references_from(&inventory, &policy, &mut BTreeSet::new()),
            expected,
            "{attributes}; {body}; stale={stale}; other_endpoint={other_endpoint}",
        );
    }
}

#[test]
fn embedded_scripts_require_a_literal_source_edge_and_a_current_parent_boundary() {
    for (inclusion, production_consumer, expected) in [
        ("include_str!(\"fixture.js\")", "", true),
        ("\"fixture.js\"", "", false),
        ("include_str!(\"different.js\")", "", false),
        ("include_str!(\"../fixture.js\")", "", false),
        (
            "include_str!(\"fixture.js\")",
            "macro_rules! include_str { ($path:literal) => { \"unrelated\" } }",
            false,
        ),
        (
            "include_str!(\"fixture.js\")",
            "fn run() { include_str!(\"fixture.js\"); }",
            false,
        ),
    ] {
        let mut inventory = Inventory::fixture(&format!(
            "#[vmux_api::ui_state] struct State {{ x: u32 }} #[cfg(test)] struct Harness; #[cfg(test)] impl Harness {{ fn run(state: &State) {{ {inclusion}; }} }} {production_consumer}"
        ));
        inventory.script("fixture.js", "globalThis.ready = true;");
        let mut parent = Boundary::fixture(&inventory, "impl:Harness");
        parent.input = format!("ECS: {}", inventory.key("struct:State"));
        parent.output = "external: isolated DOM fixture".into();
        let child = Boundary {
            key: "fixture.js||script".into(),
            owner: Some(parent.key.clone()),
            fingerprint: inventory.entries["fixture.js||script"].fingerprint.clone(),
            ..parent.clone()
        };
        let mut policy = Policy::default();
        policy.boundaries.push(parent);
        policy.boundaries.push(child.clone());
        assert_eq!(
            child.references_from(&inventory, &policy, &mut BTreeSet::new()),
            expected,
            "{inclusion}; {production_consumer}",
        );
    }
}

#[test]
fn test_only_system_parameters_do_not_change_production_ownership() {
    for (parameter, expected) in [
        ("#[cfg(test)] fixture: Res<Recorder>", true),
        ("fixture: Res<Recorder>", false),
    ] {
        let inventory = Inventory::fixture(&format!(
            "#[derive(Component)] struct State; struct Recorder(Vec<String>); fn project(state: Query<&State>, {parameter}) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, project); }} }}"
        ));
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("fn:project")],
                &Policy::default(),
                &mut BTreeSet::new(),
            ),
            expected,
            "{parameter}",
        );
    }
}

#[test]
fn opaque_scripts_and_unparsed_macros_require_explicit_boundaries() {
    let inventory = Inventory::fixture(
        "thread_local! { static STATE: RefCell<Vec<String>> = RefCell::default(); }",
    );
    assert!(!Policy::default().audit(&inventory).is_empty());
    let mut inventory = Inventory::default();
    inventory.script("fixture.js", "globalThis.registry = new Map();");
    assert!(!Policy::default().audit(&inventory).is_empty());
}

#[test]
fn invalid_source_is_an_error_instead_of_missing_inventory() {
    assert!(std::panic::catch_unwind(|| Inventory::fixture("struct")).is_err());
}

#[test]
fn system_import_aliases_preserve_canonical_ownership() {
    let inventory = Inventory::fixture(
        "use self::read as update; #[derive(Component)] struct State { x: f32 } fn read(state: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, update); } }",
    );
    let state = inventory.key("struct:State");
    let read = inventory.key("fn:read");
    assert!(inventory.canonical(
        &inventory.entries[&state],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
    assert!(inventory.canonical(
        &inventory.entries[&read],
        &Policy::default(),
        &mut BTreeSet::new()
    ));
}

#[test]
fn test_only_blocks_and_methods_do_not_register_production_systems() {
    for source in [
        "#[derive(Component)] struct State { x: f32 } fn read(state: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { #[cfg(test)] { app.add_systems(Update, read); } } }",
        "#[derive(Component)] struct State { x: f32 } fn read(state: Query<&State>) {} struct Root; impl Plugin for Root { #[cfg(test)] fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    ] {
        let inventory = Inventory::fixture(source);
        let state = inventory.key("struct:State");
        assert!(!inventory.canonical(
            &inventory.entries[&state],
            &Policy::default(),
            &mut BTreeSet::new()
        ));
    }
}

#[test]
fn adding_component_to_a_ui_payload_does_not_create_business_ownership() {
    let inventory = Inventory::fixture(
        "#[derive(Component)] #[vmux_api::ui_state] struct View { allowed: bool } impl View { fn authorize(&self) -> bool { self.allowed } } fn authorize(state: Query<&View>) -> bool { true } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, authorize); } }",
    );
    for suffix in ["struct:View", "impl:View", "fn:authorize"] {
        let key = inventory.key(suffix);
        assert!(!inventory.canonical(
            &inventory.entries[&key],
            &Policy::default(),
            &mut BTreeSet::new()
        ));
    }
}

#[test]
fn domain_signal_enums_require_explicit_external_interface_purposes() {
    let inventory = Inventory::fixture(
        "#[derive(Message)] enum Commands { Build(String), Run(String) } struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_message::<Commands>(); } }",
    );
    let shape = ShapePolicy {
        revision: FROZEN_SHAPE_REVISION.into(),
        ..Default::default()
    };
    let errors = shape.audit(&inventory, &Policy::default());
    assert!(errors.iter().any(|error| error.contains("enum:Commands")));
}

#[test]
fn canonical_phase_purposes_require_real_owners_and_cannot_cover_signal_enums() {
    for signal in [false, true] {
        let derive = if signal { "Message" } else { "Clone" };
        let source = format!(
            "#[derive({derive})] enum Phase {{ Pending, Complete }} #[derive(Component)] struct State {{ phase: Phase }} fn read(states: Query<&State>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }}"
        );
        let inventory = Inventory::fixture(&source);
        let key = inventory.key("enum:Phase");
        let purpose = EnumPurpose {
            key: key.clone(),
            fingerprint: inventory.entries[&key].fingerprint.clone(),
            role: EnumRole::Phase,
            owner: inventory.key("struct:State"),
            reason: "One state owner's pending/completed lifecycle".into(),
        };
        let policy = Policy {
            values: vec![ValueOwner {
                key: key.clone(),
                owner: inventory.key("struct:State"),
                lifetime: "One canonical state lifecycle".into(),
            }],
            ..Default::default()
        };
        assert_eq!(
            purpose.valid(&inventory.entries[&key], &inventory, &policy),
            !signal
        );
        let mut bogus = purpose;
        bogus.owner = key.clone();
        assert!(!bogus.valid(&inventory.entries[&key], &inventory, &policy));
    }
}

#[test]
fn required_phase_purposes_follow_used_bevy_components_and_production_metadata() {
    for (owner, attributes, phase, import, consumers, expected) in [
        (
            "Component",
            "#[require(Phase)]",
            "Component",
            "",
            "&Input, &mut Phase",
            true,
        ),
        (
            "Component",
            "#[require(Phase = Phase::Start)]",
            "Component",
            "",
            "&Input, &mut Phase",
            true,
        ),
        (
            "Component",
            "#[require(Other)]",
            "Component",
            "",
            "&Input, &mut Phase",
            false,
        ),
        (
            "Component",
            "#[fake::require(Phase)]",
            "Component",
            "",
            "&Input, &mut Phase",
            false,
        ),
        (
            "Component",
            "#[cfg_attr(test, require(Phase))]",
            "Component",
            "",
            "&Input, &mut Phase",
            false,
        ),
        (
            "Resource",
            "#[require(Phase)]",
            "Component",
            "",
            "&Input, &mut Phase",
            false,
        ),
        (
            "Component",
            "#[require(Phase)]",
            "Message",
            "",
            "&Input, &mut Phase",
            false,
        ),
        (
            "Component",
            "#[require(Phase)]",
            "Component",
            "struct Component;",
            "&Input, &mut Phase",
            false,
        ),
        (
            "Component",
            "#[require(Phase)]",
            "Component",
            "",
            "&Input",
            false,
        ),
        (
            "Component",
            "#[require(Phase)]",
            "Component",
            "",
            "&mut Phase",
            false,
        ),
    ] {
        let source = format!(
            "use bevy_app::{{App, Plugin, Update}}; use bevy_ecs::prelude::*; {import} #[derive({phase}, Default)] enum Phase {{ #[default] Start, Done }} #[derive({owner})] {attributes} struct Input; fn advance(state: Query<({consumers})>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, advance); }} }}"
        );
        let inventory = Inventory::fixture(&source);
        let key = inventory.key("enum:Phase");
        let purpose = EnumPurpose {
            key: key.clone(),
            fingerprint: inventory.entries[&key].fingerprint.clone(),
            role: EnumRole::Phase,
            owner: inventory.key("struct:Input"),
            reason: "One accepted input requires its own coherent lifecycle state".into(),
        };
        assert_eq!(
            purpose.valid(&inventory.entries[&key], &inventory, &Policy::default()),
            expected,
            "{source}"
        );
    }
}

#[test]
fn scalar_vocabularies_are_owned_values_rather_than_command_payloads() {
    let inventory = Inventory::fixture(
        "enum Tone { Plain, Strong, Quiet } #[derive(Component)] struct State { tone: Tone } fn read(states: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    );
    let key = inventory.key("enum:Tone");
    let purpose = EnumPurpose {
        key: key.clone(),
        fingerprint: inventory.entries[&key].fingerprint.clone(),
        role: EnumRole::Scalar,
        owner: inventory.key("struct:State"),
        reason: "One canonical state's display tone".into(),
    };
    let policy = Policy {
        values: vec![ValueOwner {
            key: key.clone(),
            owner: inventory.key("struct:State"),
            lifetime: "One canonical display tone".into(),
        }],
        ..Default::default()
    };
    assert!(purpose.valid(&inventory.entries[&key], &inventory, &policy));
    let changed = Inventory::fixture(
        "enum Tone { Build(String), Run(String) } #[derive(Component)] struct State { tone: Tone } fn read(states: Query<&State>) {} struct Root; impl Plugin for Root { fn build(&self, app: &mut App) { app.add_systems(Update, read); } }",
    );
    assert!(!purpose.valid(&changed.entries[&key], &changed, &Policy::default()));
}

#[test]
fn body_budget_counts_code_tokens_and_excludes_comments_and_test_only_blocks() {
    let source = "fn read() {\n let value = 1;\n // ignored comment\n\n #[cfg(test)] {\n  let a = 2;\n  let b = 3;\n }\n let other = 4;\n}\n";
    let inventory = Inventory::fixture(source);
    let entry = &inventory.entries[&inventory.key("fn:read")];
    assert_eq!(entry.bodies[0].lines, 4);
    let changed = Inventory::fixture(
        "fn read() {\n let value = 1;\n /* many\n comment\n lines */\n let other = 4;\n}\n",
    );
    assert_eq!(changed.entries[&changed.key("fn:read")].bodies[0].lines, 4);
}

#[test]
fn body_budget_preserves_production_tokens_on_test_only_shared_lines() {
    let statements = "let production = 1; #[cfg(test)] { let testing = 2; }\n".repeat(101);
    let inventory = Inventory::fixture(&format!("fn read() {{\n{statements}}}"));
    let shape = ShapePolicy {
        revision: FROZEN_SHAPE_REVISION.into(),
        ..Default::default()
    };
    assert!(
        shape
            .audit(&inventory, &Policy::default())
            .iter()
            .any(|error| error.contains("fn:read: body"))
    );
}

#[test]
fn trait_default_bodies_share_the_budget_without_counting_test_only_defaults() {
    let statements = "let value = 1;\n".repeat(101);
    let inventory = Inventory::fixture(&format!(
        "trait Behavior {{ fn required(); fn dispatch(&self) {{\n{statements}}} #[cfg(test)] fn fixture(&self) {{\n{statements}}} }} struct Owner; impl Behavior for Owner {{ fn dispatch(&self) {{\n{statements}}} }}"
    ));
    let shape = ShapePolicy {
        revision: FROZEN_SHAPE_REVISION.into(),
        ..Default::default()
    };
    let errors = shape.audit(&inventory, &Policy::default());
    assert!(
        errors
            .iter()
            .any(|error| error.contains("trait:Behavior::dispatch: body"))
    );
    assert!(
        errors
            .iter()
            .any(|error| error.contains("impl:Behavior for Owner::dispatch: body"))
    );
    assert!(!errors.iter().any(|error| error.contains("::fixture: body")));
}

#[test]
fn a_trait_body_waiver_cannot_cover_another_platforms_same_named_default() {
    let statements = "let value = 1;\n".repeat(101);
    let inventory = Inventory::fixture(&format!(
        "trait Behavior {{ #[cfg(unix)] fn dispatch(&self) {{\n{statements}}} #[cfg(windows)] fn dispatch(&self) {{\n{statements}}} }}"
    ));
    let entry = &inventory.entries[&inventory.key("trait:Behavior")];
    let first = &entry.bodies[0];
    let shape = ShapePolicy {
        revision: FROZEN_SHAPE_REVISION.into(),
        debt: vec![ShapeDebt {
            key: first.key.clone(),
            fingerprint: first.fingerprint.clone(),
            issue: "VMX-253".into(),
            finding: "AU-14".into(),
        }],
        ..Default::default()
    };
    assert!(
        shape
            .audit(&inventory, &Policy::default())
            .iter()
            .any(|error| error.contains("trait:Behavior::dispatch#2: body"))
    );
}

#[test]
fn installation_arguments_cannot_hide_oversized_computation() {
    let statements = "let value = 1;\n".repeat(101);
    let inventory = Inventory::fixture(&format!(
        "use bevy_app::Plugin; struct Root; struct State; impl Plugin for Root {{ fn build(&self,app:&mut bevy_app::App) {{ app.insert_resource({{\n{statements}State }}); }} }}"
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
fn body_budget_rejects_oversized_registered_systems_and_associated_dispatchers() {
    let statements = " let value = 1;\n".repeat(101);
    let inventory = Inventory::fixture(&format!(
        "fn read(state: Query<&State>) {{\n{statements}}}\n#[derive(Component)] struct State; struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }} impl State {{ fn dispatch(&self) {{\n{statements}}} }}"
    ));
    let shape = ShapePolicy {
        revision: FROZEN_SHAPE_REVISION.into(),
        ..Default::default()
    };
    let errors = shape.audit(&inventory, &Policy::default());
    assert!(errors.iter().any(|error| error.contains("fn:read: body")));
    assert!(
        errors
            .iter()
            .any(|error| error.contains("::dispatch: body"))
    );
}

#[test]
fn plugin_and_renderer_names_do_not_bypass_body_budgets_without_framework_bindings() {
    let statements = " let value = 1;\n".repeat(101);
    let inventory = Inventory::fixture(&format!(
        "trait Plugin {{}} struct Root; impl Plugin for Root {{ fn build(&self) {{\n{statements}}} }} #[component] fn Screen() {{\n{statements}}}"
    ));
    let shape = ShapePolicy {
        revision: FROZEN_SHAPE_REVISION.into(),
        ..Default::default()
    };
    let errors = shape.audit(&inventory, &Policy::default());
    assert!(errors.iter().any(|error| error.contains("::build: body")));
    assert!(errors.iter().any(|error| error.contains("fn:Screen: body")));
}

#[test]
fn shape_debt_is_exact_and_cannot_cover_changed_or_deleted_items() {
    let source = "enum Commands { Build, Run }";
    let inventory = Inventory::fixture(source);
    let key = inventory.key("enum:Commands");
    let shape = ShapePolicy {
        revision: FROZEN_SHAPE_REVISION.into(),
        debt: vec![ShapeDebt {
            key: key.clone(),
            fingerprint: inventory.entries[&key].fingerprint.clone(),
            issue: "VMX-253".into(),
            finding: "AU-13".into(),
        }],
        ..Default::default()
    };
    assert!(shape.audit(&inventory, &Policy::default()).is_empty());
    assert!(
        shape
            .audit(
                &Inventory::fixture("enum Commands { Build, Run, Stop }"),
                &Policy::default()
            )
            .iter()
            .any(|error| error.contains("stale/invalid shape debt"))
    );
    assert!(
        shape
            .audit(&Inventory::fixture(""), &Policy::default())
            .iter()
            .any(|error| error.contains("stale/invalid shape debt"))
    );
}

#[test]
fn shape_debt_fingerprints_are_proven_against_the_fixed_git_snapshot() {
    let root = Workspace::current();
    let fetched = Policy::fetched(&root.0);
    let mut shape = if let Some(debt) = fetched.shape.debt.first() {
        let path = debt.key.split('|').next().unwrap();
        let output = Command::new("git")
            .args(["show", &format!("{FROZEN_SHAPE_REVISION}:{path}")])
            .current_dir(&root.0)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "required frozen Git fixture is missing"
        );
        let source = String::from_utf8(output.stdout).unwrap();
        let mut historical = Inventory::default();
        historical.source(path, &source);
        assert!(historical.shape_matches(&debt.key, &debt.fingerprint));
        ShapePolicy {
            revision: FROZEN_SHAPE_REVISION.into(),
            debt: vec![ShapeDebt {
                key: debt.key.clone(),
                fingerprint: debt.fingerprint.clone(),
                issue: debt.issue.clone(),
                finding: debt.finding.clone(),
            }],
            ..Default::default()
        }
    } else {
        ShapePolicy {
            revision: FROZEN_SHAPE_REVISION.into(),
            ..Default::default()
        }
    };
    shape.prove(&root.0);
    if !shape.debt.is_empty() {
        shape.debt[0].fingerprint = "0000000000000000".into();
        assert!(std::panic::catch_unwind(|| shape.prove(&root.0)).is_err());
    }
    let mut inventory = Inventory::default();
    inventory.source("new.rs", "enum NewCommand { Build, Run }");
    let key = inventory.key("enum:NewCommand");
    shape.debt = vec![ShapeDebt {
        key: key.clone(),
        fingerprint: inventory.entries[&key].fingerprint.clone(),
        issue: "VMX-253".into(),
        finding: "AU-13".into(),
    }];
    assert!(std::panic::catch_unwind(|| shape.prove(&root.0)).is_err());
}
