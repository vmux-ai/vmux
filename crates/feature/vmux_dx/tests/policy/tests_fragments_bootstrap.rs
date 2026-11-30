use super::*;
use std::collections::BTreeSet;

#[test]
fn renderer_owner_chains_reach_the_original_typed_parent() {
    for (rendered, expected) in [("rsx! { Leaf {} }", true), ("rsx! { div {} }", false)] {
        let inventory = Inventory::fixture(&format!(
            "#[derive(Message)] struct State {{ value:String }} #[component] fn Parent(state:State)->Element {{ rsx! {{ Middle {{}} }} }} #[component] fn Middle()->Element {{ {rendered} }} #[component] fn Leaf()->Element {{ rsx! {{ div {{}} }} }} struct Root; impl Plugin for Root {{ fn build(&self, app:&mut App) {{ app.add_message::<State>(); }} }}"
        ));
        let mut parent = Boundary::fixture(&inventory, "fn:Parent");
        parent.input = format!("ECS: {}", inventory.key("struct:State"));
        parent.output = "external: Dioxus DOM".into();
        let mut middle = parent.clone();
        middle.key = inventory.key("fn:Middle");
        middle.fingerprint = inventory.entries[&middle.key].fingerprint.clone();
        middle.owner = Some(parent.key.clone());
        let mut leaf = parent.clone();
        leaf.key = inventory.key("fn:Leaf");
        leaf.fingerprint = inventory.entries[&leaf.key].fingerprint.clone();
        leaf.owner = Some(middle.key.clone());
        let mut policy = Policy {
            boundaries: vec![parent, middle, leaf.clone()],
            ..Default::default()
        };
        assert_eq!(
            leaf.references_from(&inventory, &policy, &mut BTreeSet::new()),
            expected,
            "{rendered}"
        );
        policy.boundaries[1].fingerprint = "stale".into();
        assert!(!leaf.references_from(&inventory, &policy, &mut BTreeSet::new()));
    }
}

#[test]
fn io_adapters_can_name_an_actual_canonical_component_owner() {
    for (registration, expected) in [("app.add_systems(Update, read);", true), ("", false)] {
        let inventory = Inventory::fixture(&format!(
            "struct Reader {{ bytes:Vec<u8> }} #[derive(Component)] struct State {{ reader:Reader }} fn read(state:Query<&State>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app:&mut App) {{ {registration} }} }}"
        ));
        let mut boundary = Boundary::fixture(&inventory, "struct:Reader");
        boundary.owner = Some(inventory.key("struct:State"));
        boundary.input = format!("ECS: {}", inventory.key("struct:State"));
        boundary.output = "external: bounded file bytes".into();
        let policy = Policy {
            boundaries: vec![boundary.clone()],
            ..Default::default()
        };
        assert_eq!(
            boundary.references_from(&inventory, &policy, &mut BTreeSet::new()),
            expected,
            "{registration}"
        );
    }
}

#[test]
fn local_policy_fragments_preserve_global_adapter_checks_and_duplicate_refusal() {
    let repository = Repository::new();
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/alpha/src/lib.rs",
        "#[vmux_api::ui_event] pub struct State { pub bytes: Vec<u8> }",
    );
    inventory.source(
        "crates/util/beta/src/lib.rs",
        "use alpha::State; pub struct Codec { bytes: Vec<u8> } impl Codec { pub fn decode(self) -> State { State { bytes: self.bytes } } }",
    );
    inventory.resolve_usage();
    let mut boundaries = Vec::new();
    for key in [
        "crates/util/beta/src/lib.rs||struct:Codec",
        "crates/util/beta/src/lib.rs||impl:Codec",
    ] {
        let mut boundary = Boundary::fixture(&inventory, key);
        boundary.interface = "network: bounded wire codec".into();
        boundary.input = "external: framed bytes".into();
        boundary.output = "ECS: crates/util/alpha/src/lib.rs||struct:State".into();
        boundaries.push(boundary);
    }
    let fragment = Policy {
        boundaries,
        ..Default::default()
    };
    repository.write(
        "crates/util/beta/ecs-policy.ron",
        &ron::to_string(&fragment).unwrap(),
    );
    let policy = Policy::load(repository.0.path()).unwrap();
    let errors = policy.audit(&inventory);
    assert!(errors.is_empty(), "{errors:?}");
    let mut duplicate = fragment;
    duplicate.boundaries.push(duplicate.boundaries[0].clone());
    repository.write(
        "crates/util/beta/ecs-policy.ron",
        &ron::to_string(&duplicate).unwrap(),
    );
    let policy = Policy::load(repository.0.path()).unwrap();
    assert!(
        policy
            .audit(&inventory)
            .iter()
            .any(|error| error.contains("duplicate policy entry"))
    );
    duplicate.boundaries.pop();
    duplicate.boundaries[0].fingerprint = "stale".into();
    repository.write(
        "crates/util/beta/ecs-policy.ron",
        &ron::to_string(&duplicate).unwrap(),
    );
    let policy = Policy::load(repository.0.path()).unwrap();
    assert!(
        policy
            .audit(&inventory)
            .iter()
            .any(|error| error.contains("stale/incomplete adapter"))
    );
}

#[test]
fn policy_fragments_reject_foreign_records_provenance_and_malformed_files() {
    for (path, source, expected) in [
        (
            "crates/util/alpha/ecs-policy.ron",
            "(revision: \"changed\")",
            "Global provenance",
        ),
        (
            "crates/util/alpha/ecs-policy.ron",
            "(unknown: [])",
            "Unexpected field",
        ),
        (
            "crates/util/alpha/src/ecs-policy.ron",
            "()",
            "Misplaced policy fragment",
        ),
        (
            "website/ecs-policy.ron",
            "(legacy: [(key: \"scripts/fixture.sh||script\", fingerprint: \"fixed\", issue: \"VMX-253\")])",
            "Foreign policy record",
        ),
        (
            "crates/ecs-policy.ron",
            "(values: [(key: \"crates/util/alpha/src/lib.rs||struct:Value\", owner: \"crates/util/alpha/src/lib.rs||struct:State\", lifetime: \"one operation\")])",
            "Foreign policy record",
        ),
    ] {
        let repository = Repository::new();
        repository.write(path, source);
        let error = Policy::load(repository.0.path())
            .err()
            .expect("invalid fragment must fail");
        assert!(error.contains(expected), "{path}: {error}");
    }
    let repository = Repository::new();
    repository.write("ecs-policy.ron", "(revision: \"fixed\", legacy: [(key: \"fixture.rs||struct:Value\", fingerprint: \"fixed\", issue: \"VMX-253\")])");
    assert!(
        Policy::load(repository.0.path())
            .err()
            .unwrap()
            .contains("Root policy holds only")
    );
}

#[test]
#[cfg(unix)]
fn policy_fragments_refuse_symlinks_instead_of_reading_another_location() {
    let repository = Repository::new();
    repository.write("website/source.ron", "()");
    std::os::unix::fs::symlink(
        "source.ron",
        repository.0.path().join("website/ecs-policy.ron"),
    )
    .unwrap();
    let error = Policy::load(repository.0.path())
        .err()
        .expect("symlink fragment must fail");
    assert!(error.contains("regular file"), "{error}");
}

#[test]
fn shape_fragments_compare_debt_with_the_fetched_tree_instead_of_local_files() {
    let repository = Repository::new();
    repository.write(
        "ecs-policy.ron",
        &format!(
            "(revision: \"{FROZEN_REVISION}\", shape: (revision: \"{FROZEN_SHAPE_REVISION}\"))"
        ),
    );
    let path = "crates/util/alpha/src/lib.rs";
    let mut inventory = Inventory::default();
    inventory.source(path, "enum A { One, Two } enum B { One, Two }");
    let a = inventory.key("enum:A");
    let b = inventory.key("enum:B");
    let mut fragment = Policy {
        shape: ShapePolicy {
            debt: vec![ShapeDebt {
                key: a.clone(),
                fingerprint: inventory.entries[&a].fingerprint.clone(),
                issue: "VMX-253".into(),
                finding: "AU-13".into(),
            }],
            ..Default::default()
        },
        ..Default::default()
    };
    repository.write(
        "crates/util/alpha/ecs-policy.ron",
        &ron::to_string(&fragment).unwrap(),
    );
    repository.snapshot();
    let unchanged = Policy::load(repository.0.path()).unwrap();
    assert!(
        unchanged
            .shape
            .monotonic_from(&Policy::fetched(repository.0.path()).shape)
    );
    fragment.shape.debt.push(ShapeDebt {
        key: b.clone(),
        fingerprint: inventory.entries[&b].fingerprint.clone(),
        issue: "VMX-253".into(),
        finding: "AU-13".into(),
    });
    repository.write(
        "crates/util/alpha/ecs-policy.ron",
        &ron::to_string(&fragment).unwrap(),
    );
    let restored = Policy::load(repository.0.path()).unwrap();
    let panic = std::panic::catch_unwind(|| restored.shape.prove(repository.0.path()))
        .expect_err("restored debt must be refused before historical lookup");
    let message = if let Some(message) = panic.downcast_ref::<String>() {
        message.as_str()
    } else {
        panic.downcast_ref::<&str>().unwrap()
    };
    assert!(message.contains("retired shape debt"), "{message}");
    fragment.shape.debt.pop();
    fragment.shape.debt.push(ShapeDebt {
        key: a.clone(),
        fingerprint: inventory.entries[&a].fingerprint.clone(),
        issue: "VMX-253".into(),
        finding: "AU-13".into(),
    });
    repository.write(
        "crates/util/alpha/ecs-policy.ron",
        &ron::to_string(&fragment).unwrap(),
    );
    let duplicate = Policy::load(repository.0.path()).unwrap();
    assert!(
        duplicate
            .shape
            .audit(&inventory, &Policy::default())
            .iter()
            .any(|error| error.contains("stale/invalid shape debt"))
    );
}

#[test]
fn shape_fragments_refuse_foreign_records_and_fragment_provenance() {
    let debt = "debt: [(key: \"crates/util/alpha/src/lib.rs||enum:State\", fingerprint: \"fixed\", issue: \"VMX-253\", finding: \"AU-13\")]";
    let purpose = "enums: [(key: \"crates/util/alpha/src/lib.rs||enum:State\", fingerprint: \"fixed\", role: Scalar, owner: \"crates/util/alpha/src/lib.rs||struct:Owner\", reason: \"canonical scalar\")]";
    let body = "bodies: [(key: \"crates/util/alpha/src/lib.rs||impl:Reader::read\", fingerprint: \"fixed\", boundary: \"crates/util/alpha/src/lib.rs||impl:Reader\", reason: \"bounded input\")]";
    for records in [debt, purpose, body] {
        let repository = Repository::new();
        repository.write("website/ecs-policy.ron", &format!("(shape: ({records}))"));
        let error = Policy::load(repository.0.path()).err().unwrap();
        assert!(error.contains("Foreign policy record"), "{error}");
        repository.snapshot();
        let error = Policy::from_git(repository.0.path(), "origin/main")
            .err()
            .unwrap();
        assert!(error.contains("Foreign policy record"), "{error}");
        std::fs::remove_file(repository.0.path().join("website/ecs-policy.ron")).unwrap();
        repository.write("ecs-policy.ron", &format!("(shape: ({records}))"));
        let error = Policy::load(repository.0.path()).err().unwrap();
        assert!(error.contains("Root policy holds only"), "{error}");
    }
    let repository = Repository::new();
    repository.write("website/ecs-policy.ron", "(shape: (revision: \"changed\"))");
    let error = Policy::load(repository.0.path()).err().unwrap();
    assert!(error.contains("Global provenance"), "{error}");
    repository.snapshot();
    let error = Policy::from_git(repository.0.path(), "origin/main")
        .err()
        .unwrap();
    assert!(error.contains("Global provenance"), "{error}");
}

#[test]
#[cfg(unix)]
fn fetched_policy_refuses_symlink_fragments_in_its_own_tree() {
    let repository = Repository::new();
    repository.write("website/source.ron", "()");
    std::os::unix::fs::symlink(
        "source.ron",
        repository.0.path().join("website/ecs-policy.ron"),
    )
    .unwrap();
    repository.snapshot();
    let error = Policy::from_git(repository.0.path(), "origin/main")
        .err()
        .expect("Git tree symlinks must not be decoded as policy");
    assert!(error.contains("regular file"), "{error}");
}

#[test]
fn fetched_policy_refuses_the_same_misplaced_fragments_as_the_filesystem() {
    let repository = Repository::new();
    repository.write("crates/misc/ecs-policy.ron", "()");
    let error = Policy::load(repository.0.path()).err().unwrap();
    assert!(error.contains("Misplaced policy fragment"), "{error}");
    repository.snapshot();
    let error = Policy::from_git(repository.0.path(), "origin/main")
        .err()
        .unwrap();
    assert!(error.contains("Misplaced policy fragment"), "{error}");
}

#[test]
fn new_declarations_have_canonical_ownership_or_an_explicit_boundary() {
    let root = Workspace::current();
    assert!(
        !root.0.join("ecs-policy.ron").exists(),
        "root ecs-policy.ron has been retired"
    );
    let policy = Policy::load(&root.0).expect("valid zero-policy workspace");
    assert!(
        policy.legacy.is_empty()
            && policy.boundaries.is_empty()
            && policy.values.is_empty()
            && policy.shape.debt.is_empty()
            && policy.shape.enums.is_empty()
            && policy.shape.bodies.is_empty(),
        "ecs-policy.ron files have been retired"
    );
    let architecture = std::fs::read_to_string(root.0.join("docs/dx/architecture.md"))
        .expect("architecture boundary contract");
    assert!(
        architecture
            .lines()
            .any(|line| line == "### ECS ownership boundaries"),
        "document the policy's adapter boundary"
    );
    let inventory = Inventory::workspace(&root.0);
    let mut errors = Vec::new();
    for entry in inventory.entries.values() {
        if entry.path.starts_with("patches/") || !entry.shape_source() {
            continue;
        }
        if entry.renderer
            && !inventory.registered_keys.contains(&entry.key)
            && entry.contract_paths.iter().any(|path| {
                inventory
                    .framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                    .as_deref()
                    == Some("component")
            })
        {
            continue;
        }
        for body in &entry.bodies {
            if !body.production
                || body.lines <= 100
                || body.composition
                    && body.name == "build"
                    && entry.plugin_path.as_deref().is_some_and(|path| {
                        inventory
                            .framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                            .as_deref()
                            == Some("Plugin")
                    })
            {
                continue;
            }
            errors.push(format!(
                "{}: body has {} production token lines; maximum is 100 [fingerprint: {}]",
                body.key, body.lines, body.fingerprint
            ));
        }
    }
    for symbol in &inventory.generated_collisions {
        errors.push(format!(
            "generated QueryData identity collides with a source declaration: {symbol}"
        ));
    }
    assert!(
        errors.is_empty(),
        "ECS workspace invariants failed:\n{}",
        errors.join("\n")
    );
    policy.prove_legacy(&root.0);
    policy.shape.prove(&root.0);
}

#[test]
fn reviewed_app_extensions_reference_only_their_actual_framework_composition() {
    for (binding, owner, installed, expected) in [
        ("use bevy_app::App;", "App", "Root", true),
        ("use bevy_app::App as Host;", "Host", "Root", true),
        ("struct App;", "App", "Root", false),
        ("use native::App;", "App", "Root", false),
        ("use bevy_app::App;", "App", "Other", false),
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::Plugin; use bevy_ecs::prelude::*; {binding} #[derive(Component)] struct State; fn read(state: Query<&State>) {{}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut bevy_app::App) {{ app.add_systems(Update, read); }} }} struct Other; impl Plugin for Other {{ fn build(&self, app: &mut bevy_app::App) {{}} }} trait Install {{}} impl Install for {owner} {{ fn install(&mut self) {{ self.add_plugins({installed}); }} }}"
        ));
        let mut boundary = Boundary::fixture(&inventory, &format!("impl:Install for {owner}"));
        boundary.interface = "Bevy App extension plugin installation".into();
        boundary.input = "external: Bevy App composition".into();
        boundary.output = format!("ECS: {}", inventory.key("struct:State"));
        assert_eq!(
            boundary.references(&inventory),
            expected,
            "{binding} {installed}"
        );
    }
}

#[test]
fn component_aliases_require_used_canonical_components_and_preserve_field_ownership() {
    for (declaration, registered, expected) in [
        ("#[derive(Component)] struct Owner;", true, true),
        ("#[derive(Component)] struct Owner;", false, false),
        ("struct Owner;", true, false),
        (
            "struct Business { entries: Vec<String> } #[derive(Component)] struct Owner { business: Business }",
            true,
            false,
        ),
    ] {
        let registration = if registered {
            "app.add_systems(Update, read);"
        } else {
            ""
        };
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App, Plugin, Update}}; use bevy_ecs::prelude::*; {declaration} type Alias = Owner; fn read(input: Query<&Alias>) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self, app: &mut App) {{ {registration} }} }}"
        ));
        let key = inventory.key("alias:Alias");
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&key],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected,
            "{declaration}; registered={registered}"
        );
    }
}

#[test]
fn component_aliases_do_not_approve_wrappers_shadowed_names_or_cycles() {
    for declaration in [
        "struct Wrapper<T>(T); #[derive(Component)] struct Owner; type Alias = Wrapper<Owner>;",
        "mod native { #[derive(Component)] pub struct Owner; } mod shadow { pub struct Owner; } use shadow::Owner; type Alias = Owner;",
        "type Alias = Other; type Other = Alias;",
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App, Plugin, Update}}; use bevy_ecs::prelude::*; {declaration} fn read(input: Query<&Alias>) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }}"
        ));
        let key = inventory.key("alias:Alias");
        assert!(
            !inventory.canonical(
                &inventory.entries[&key],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            "{declaration}"
        );
    }
}

#[test]
fn stateless_plugin_defaults_require_real_markers_and_pure_standard_construction() {
    for (fields, construction, bindings, expected) in [
        (
            "(PhantomData<fn()->T>)",
            "Self(PhantomData)",
            "use std::marker::PhantomData;",
            true,
        ),
        (
            "{ marker: PhantomData<T> }",
            "Self { marker: PhantomData }",
            "use std::marker::PhantomData;",
            true,
        ),
        (
            "(Marker<T>)",
            "Self(Marker)",
            "use std::marker::PhantomData as Marker;",
            true,
        ),
        (
            "(Scope<T>)",
            "Self(PhantomData)",
            "use std::marker::PhantomData; type Scope<T> = PhantomData<fn()->T>;",
            true,
        ),
        (
            "(Scope<T>)",
            "Self(PhantomData)",
            "use std::marker::PhantomData; type Scope<T> = std::sync::Mutex<T>;",
            false,
        ),
        (
            "(Scope<T>)",
            "Self(PhantomData)",
            "use std::marker::PhantomData; type Scope<T> = Other<T>; type Other<T> = Scope<T>;",
            false,
        ),
        (
            "(PhantomData<T>)",
            "Self(PhantomData)",
            "struct PhantomData<T>(T);",
            false,
        ),
        (
            "(PhantomData<T>)",
            "work(); Self(PhantomData)",
            "use std::marker::PhantomData;",
            false,
        ),
        (
            "(PhantomData<T>)",
            "Self(make())",
            "use std::marker::PhantomData;",
            false,
        ),
        (
            "(PhantomData<T>,u64)",
            "Self(PhantomData,0)",
            "use std::marker::PhantomData;",
            false,
        ),
        (
            "(PhantomData<T>)",
            "Self(PhantomData)",
            "use std::marker::PhantomData; trait Default { fn default()->Self; }",
            false,
        ),
    ] {
        let terminator = if fields.starts_with('{') { "" } else { ";" };
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; {bindings} #[derive(Component)] struct State; struct BridgePlugin<T>{fields}{terminator} impl<T> Default for BridgePlugin<T> {{ fn default()->Self {{ {construction} }} }} impl<T> Plugin for BridgePlugin<T> {{ fn build(&self, app:&mut App) {{ app.add_systems(Update,read); }} }} fn read(state:Query<&State>) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self,app:&mut App) {{ app.add_plugins(BridgePlugin::<State>::default()); }} }}"
        ));
        for key in ["impl:Default for BridgePlugin < T >", "struct:RootPlugin"] {
            assert_eq!(
                inventory.automatic_boundary(&inventory.entries[&inventory.key(key)]),
                expected,
                "{key}: {bindings} {construction}"
            );
        }
    }
}

#[test]
fn stateless_plugin_defaults_preserve_registration_and_cycle_refusal() {
    for (build, expected) in [
        ("app.add_systems(Update,read);", true),
        ("", false),
        ("app.add_systems(Update,read); work();", false),
        (
            "app.add_plugins(BridgePlugin::<T>::default()).add_systems(Update,read);",
            false,
        ),
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::*; use std::marker::PhantomData; #[derive(Component)] struct State; struct BridgePlugin<T>(PhantomData<T>); impl<T> Default for BridgePlugin<T> {{ fn default()->Self {{ Self(PhantomData) }} }} impl<T> Plugin for BridgePlugin<T> {{ fn build(&self,app:&mut App) {{ {build} }} }} fn read(state:Query<&State>) {{}} struct RootPlugin; impl Plugin for RootPlugin {{ fn build(&self,app:&mut App) {{ app.add_plugins(BridgePlugin::<State>::default()); }} }}"
        ));
        assert_eq!(
            Policy::default().audit(&inventory).is_empty(),
            expected,
            "{build}"
        );
    }
}

#[test]
fn stateless_framework_bootstraps_require_real_interfaces_and_registration() {
    for (binding, fields, body, expected) in [
        (
            "use bevy_app::{App, Plugin};",
            ";",
            "app.add_systems(Update, read);",
            true,
        ),
        (
            "use bevy_app::{App, Plugin};",
            ";",
            "if !app.is_plugin_added::<OtherPlugin>() { app.add_systems(Update, read); }",
            true,
        ),
        (
            "use bevy_app::{App, Plugin}; use bevy_cef::prelude::UiEventPlugin;",
            ";",
            "app.add_plugins(UiEventPlugin::default()).add_systems(Update, read);",
            true,
        ),
        (
            "use bevy_app::{App, Plugin}; struct UiEventPlugin;",
            ";",
            "app.add_plugins(UiEventPlugin::default()).add_systems(Update, read);",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            ";",
            "app.insert_resource(State).add_systems(Update, read);",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            "{ state: State }",
            "app.add_systems(Update, read);",
            false,
        ),
        (
            "trait Plugin {} struct App;",
            ";",
            "app.add_systems(Update, read);",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            ";",
            "app.world_mut().insert_resource(State);",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            ";",
            "loop { app.add_systems(Update, read); }",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            ";",
            "app.add_systems(Update, || read());",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            ";",
            "app.add_plugins(hidden_workflow()).add_systems(Update, read);",
            false,
        ),
        ("use bevy_app::{App, Plugin};", ";", "", false),
    ] {
        let inventory = Inventory::fixture(&format!(
            "{binding} use bevy_ecs::prelude::*; #[derive(Component)] struct State; fn read(state: Query<&State>) {{}} struct OtherPlugin; struct RootPlugin {fields} impl Plugin for RootPlugin {{ fn build(&self, app: &mut App) {{ {body} }} }}"
        ));
        for key in ["struct:RootPlugin", "impl:Plugin for RootPlugin"] {
            let key = inventory.key(key);
            assert_eq!(
                inventory.canonical(
                    &inventory.entries[&key],
                    &Policy::default(),
                    &mut BTreeSet::new()
                ),
                expected,
                "{binding} {fields} {body} {key}"
            );
        }
    }
}

#[test]
fn framework_initialization_preserves_registration_without_owning_hidden_state() {
    for (binding, fields, initialization, expected) in [
        (
            "use bevy_app::{App, Plugin};",
            ";",
            "init_resource::<State>()",
            true,
        ),
        (
            "use bevy_app::{App, Plugin};",
            ";",
            "init_non_send::<Native>()",
            true,
        ),
        (
            "struct App; trait Plugin {}",
            ";",
            "init_non_send::<Native>()",
            false,
        ),
        (
            "use bevy_app::{App, Plugin};",
            "{ engine: Native }",
            "init_non_send::<Native>()",
            false,
        ),
    ] {
        let inventory = Inventory::fixture(&format!(
            "{binding} use bevy_ecs::prelude::*; #[derive(Component, Resource, Default)] struct State; #[derive(Default)] struct Native {{ rows: std::collections::HashMap<String, String> }} fn read(state: Query<&State>) {{}} struct RootPlugin{fields} impl Plugin for RootPlugin {{ fn build(&self, app: &mut App) {{ app.{initialization}.add_systems(Update, read); }} }}"
        ));
        for key in ["struct:RootPlugin", "impl:Plugin for RootPlugin"] {
            let entry = &inventory.entries[&inventory.key(key)];
            assert_eq!(
                inventory.canonical(entry, &Policy::default(), &mut BTreeSet::new()),
                expected,
                "{binding} {fields} {initialization} {key}"
            );
        }
        let hidden = &inventory.entries[&inventory.key("struct:Native")];
        assert!(
            !inventory.canonical(hidden, &Policy::default(), &mut BTreeSet::new()),
            "initialization cannot own hidden native/domain state"
        );
    }
}
