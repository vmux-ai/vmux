use super::compiler_inputs::CompilerInputs;
use super::*;
use quote::ToTokens;
use std::collections::BTreeSet;
use std::path::Path;
use syn::Item;

#[test]
fn fixture_systems_prove_their_own_ecs_state_without_approving_production_state() {
    for (production_owner, expected_system) in [(true, true), (false, false)] {
        let production = if production_owner {
            "fn read(state:Query<&State>){} struct ProducerPlugin; impl Plugin for ProducerPlugin{fn build(&self,app:&mut App){app.add_systems(Update,read);}}"
        } else {
            ""
        };
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::{{Component,Resource,Query,Res}}; #[derive(Component)] struct State; {production} #[cfg(test)] mod tests {{ use super::State; use bevy_app::{{App,Plugin,Update}}; use bevy_ecs::prelude::{{Resource,Query,Res}}; #[derive(Resource)] struct NativeInput(u32); fn receive(input:Res<NativeInput>,state:Query<&State>){{}} struct ReceiverPlugin; impl Plugin for ReceiverPlugin{{fn build(&self,app:&mut App){{app.add_systems(Update,receive);}}}} }}"
        ));
        let input = &inventory.entries[&inventory.key("struct:NativeInput")];
        assert!(inventory.canonical(input, &Policy::default(), &mut BTreeSet::new()));
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("fn:receive")],
                &Policy::default(),
                &mut BTreeSet::new(),
            ),
            expected_system,
        );
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&inventory.key("struct:State")],
                &Policy::default(),
                &mut BTreeSet::new(),
            ),
            production_owner,
        );
    }
}

#[test]
fn fixture_registration_refuses_fake_framework_and_unowned_nested_state() {
    for source in [
        "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::{Resource,Res}; #[cfg(test)] mod tests { use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::{Resource,Res}; struct Row { id:u32 } #[derive(Resource)] struct NativeInput(Vec<Row>); fn receive(input:Res<NativeInput>){} struct ReceiverPlugin; impl Plugin for ReceiverPlugin{fn build(&self,app:&mut App){app.add_systems(Update,receive);}} }",
        "use bevy_app::{App,Update}; use bevy_ecs::prelude::{Resource,Res}; #[cfg(test)] mod tests { use bevy_app::{App,Update}; use bevy_ecs::prelude::{Resource,Res}; mod fake {pub trait Plugin {}} use fake::Plugin; #[derive(Resource)] struct NativeInput(u32); fn receive(input:Res<NativeInput>){} struct ReceiverPlugin; impl Plugin for ReceiverPlugin{fn build(&self,app:&mut App){app.add_systems(Update,receive);}} }",
        "use bevy_app::{Plugin,Update}; use bevy_ecs::prelude::{Resource,Res}; #[cfg(test)] mod tests { use bevy_app::{Plugin,Update}; use bevy_ecs::prelude::{Resource,Res}; struct App; #[derive(Resource)] struct NativeInput(u32); fn receive(input:Res<NativeInput>){} struct ReceiverPlugin; impl Plugin for ReceiverPlugin{fn build(&self,app:&mut App){app.add_systems(Update,receive);}} }",
        "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::{Resource,Res}; #[cfg(test)] mod tests { use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::{Resource,Res}; #[derive(Resource)] struct NativeInput(u32); fn receive(input:Res<NativeInput>){} fn forgotten(app:&mut App){app.add_systems(Update,receive);} }",
    ] {
        let inventory = Inventory::fixture(source);
        for name in ["struct:NativeInput", "fn:receive"] {
            let entry = &inventory.entries[&inventory.key(name)];
            assert!(!inventory.canonical(entry, &Policy::default(), &mut BTreeSet::new()));
        }
    }
}

#[test]
fn test_implementations_keep_fixture_registration_on_the_production_plugin() {
    for production_owner in [true, false] {
        let production = match production_owner {
            true => "fn read(state: Query<&State>) {}",
            false => "",
        };
        let register = match production_owner {
            true => "app.add_systems(Update, read);",
            false => "",
        };
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::{{App, Plugin, Update}}; use bevy_ecs::prelude::*; #[derive(Component)] struct State; {production} #[cfg(test)] #[derive(Resource)] struct NativeInput(u32); #[cfg(test)] fn receive(input: Res<NativeInput>, state: Query<&State>) {{}} struct OwnerPlugin; #[cfg(not(test))] impl Plugin for OwnerPlugin {{ fn build(&self, app: &mut App) {{ {register} }} }} #[cfg(test)] impl Plugin for OwnerPlugin {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, receive); }} }}"
        ));
        let input = &inventory.entries[&inventory.key("struct:NativeInput")];
        let state = &inventory.entries[&inventory.key("struct:State")];
        let callback = &inventory.entries[&inventory.key("fn:receive")];
        assert!(inventory.canonical(input, &Policy::default(), &mut BTreeSet::new()));
        assert_eq!(
            inventory.canonical(state, &Policy::default(), &mut BTreeSet::new()),
            production_owner
        );
        assert_eq!(
            inventory.canonical(callback, &Policy::default(), &mut BTreeSet::new()),
            production_owner
        );
    }
}

#[test]
fn fixture_boundary_edges_remain_scoped_to_the_test_world() {
    let inventory = Inventory::fixture(
        "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::{Component,Query}; #[derive(Component)] struct State; fn read(state:Query<&State>){} struct ProducerPlugin; impl Plugin for ProducerPlugin{fn build(&self,app:&mut App){app.add_systems(Update,read);}} struct Adapter { input:tests::NativeInput } #[cfg(test)] mod tests { use super::State; use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::{Resource,Res,Query}; #[derive(Resource)] pub struct NativeInput(u32); fn receive(input:Res<NativeInput>,state:Query<&State>){} pub struct ReceiverPlugin; impl Plugin for ReceiverPlugin{fn build(&self,app:&mut App){app.add_systems(Update,receive);}} }",
    );
    let mut fixture = Boundary::fixture(&inventory, "struct:ReceiverPlugin");
    fixture.input = format!("ECS: {}", inventory.key("struct:NativeInput"));
    fixture.output = format!("ECS: {}", inventory.key("struct:State"));
    assert!(fixture.references(&inventory));
    let mut production = Boundary::fixture(&inventory, "struct:Adapter");
    production.input = fixture.input;
    production.output = "external: one native observation".into();
    assert!(!production.references(&inventory));
}

#[test]
fn newly_loaded_implementations_prove_only_their_qualified_owner_references() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/ownership/src/lib.rs",
        "mod first { pub struct Owner; } mod second { pub struct Owner; } pub struct Value; mod access;",
    );
    for owner in ["first::Owner", "second::Owner"] {
        let owner = inventory
            .resolve("ownership", owner, &mut BTreeSet::new())
            .unwrap();
        let value = inventory
            .resolve("ownership", "Value", &mut BTreeSet::new())
            .unwrap();
        assert!(!inventory.owner_references(owner, value));
    }
    inventory.source(
        "crates/util/ownership/src/access.rs",
        "impl crate::first::Owner { fn value() -> crate::Value { crate::Value } }",
    );
    for (owner, expected) in [("first::Owner", true), ("second::Owner", false)] {
        let owner = inventory
            .resolve("ownership", owner, &mut BTreeSet::new())
            .unwrap();
        let value = inventory
            .resolve("ownership", "Value", &mut BTreeSet::new())
            .unwrap();
        assert_eq!(inventory.owner_references(owner, value), expected);
    }
}

#[test]
fn cached_namespaces_preserve_cyclic_glob_ambiguity_in_both_query_orders() {
    for reverse in [false, true] {
        let inventory = Inventory::fixture(
            "mod left { pub mod leaf {} } mod right { pub mod leaf {} } mod a { pub use crate::b::*; pub use crate::left::*; } mod b { pub use crate::a::*; pub use crate::right::*; }",
        );
        let mut ambiguous = ["a::leaf", "b::leaf"];
        if reverse {
            ambiguous.reverse();
        }
        for _ in 0..2 {
            for prefix in ambiguous {
                assert_eq!(
                    inventory.glob_namespace("fixture", prefix, &mut BTreeSet::new()),
                    None,
                    "{prefix}"
                );
            }
            assert_eq!(
                inventory
                    .glob_namespace("fixture", "left::leaf", &mut BTreeSet::new())
                    .as_deref(),
                Some("fixture::left::leaf")
            );
            assert_eq!(
                inventory
                    .glob_namespace("fixture", "right::leaf", &mut BTreeSet::new())
                    .as_deref(),
                Some("fixture::right::leaf")
            );
        }
    }
}

#[test]
fn cached_missing_modules_are_resolved_after_source_arrives() {
    let mut inventory = Inventory::default();
    inventory.source("crates/util/cache_fixture/src/lib.rs", "pub mod child;");
    for _ in 0..2 {
        assert_eq!(
            inventory.module_binding("cache_fixture", "child", &mut BTreeSet::new()),
            None
        );
        assert_eq!(
            inventory.glob_namespace("cache_fixture", "child", &mut BTreeSet::new()),
            None
        );
        assert!(
            inventory
                .resolve("cache_fixture", "child::Value", &mut BTreeSet::new())
                .is_none()
        );
    }
    inventory.source(
        "crates/util/cache_fixture/src/child.rs",
        "pub mod leaf {} pub struct Value;",
    );
    inventory.resolve_usage();
    for _ in 0..2 {
        assert_eq!(
            inventory
                .module_binding("cache_fixture", "child", &mut BTreeSet::new())
                .as_deref(),
            Some("cache_fixture::child")
        );
        assert_eq!(
            inventory
                .glob_namespace("cache_fixture", "child::leaf", &mut BTreeSet::new())
                .as_deref(),
            Some("cache_fixture::child::leaf")
        );
        assert_eq!(
            inventory
                .resolve("cache_fixture", "child::Value", &mut BTreeSet::new())
                .unwrap()
                .key,
            "crates/util/cache_fixture/src/child.rs||struct:Value"
        );
    }
}

#[test]
fn cached_declaration_lookup_keeps_the_callers_cycle_refusal() {
    let inventory =
        Inventory::fixture("mod first { pub struct Value; } mod second { pub struct Value; }");
    for _ in 0..2 {
        for (path, expected) in [
            ("first::Value", "fixture.rs|first|struct:Value"),
            ("second::Value", "fixture.rs|second|struct:Value"),
        ] {
            let mut visiting = BTreeSet::new();
            assert_eq!(
                inventory
                    .resolve("fixture", path, &mut visiting)
                    .unwrap()
                    .key,
                expected
            );
            assert!(inventory.resolve("fixture", path, &mut visiting).is_none());
        }
    }
}

#[test]
fn changed_sources_revoke_removed_component_ownership() {
    let source = "use bevy_app::{App,Plugin,Update}; use bevy_ecs::prelude::{Component,Query}; #[derive(Component)] struct State(u32); fn read(state:Query<&State>){} struct RootPlugin; impl Plugin for RootPlugin{fn build(&self,app:&mut App){app.add_systems(Update,read);}}";
    let original = Inventory::fixture(source);
    for (changed, expected) in [
        (source.to_string(), true),
        (
            source.replace("struct State(u32)", "struct State(Foreign); struct Foreign"),
            false,
        ),
        (source.replace("#[derive(Component)]", ""), false),
    ] {
        let mut inventory = Inventory {
            parsed: original.parsed.clone(),
            ..Default::default()
        };
        inventory.source("fixture.rs", &changed);
        inventory.resolve_usage();
        let key = inventory.key("struct:State");
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&key],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected,
            "{changed}"
        );
    }
}

#[test]
fn compiler_inputs_require_actual_cargo_data_flow_and_cannot_be_product_modules() {
    for change in [
        "valid",
        "unused",
        "shadowed",
        "assigned",
        "renamed",
        "owner_renamed",
        "import_shadow",
        "duplicate_import",
        "receiver",
        "disabled",
        "disconnected",
        "cargo",
        "macro",
        "content",
        "unrecorded",
        "unconsumed",
        "module",
        "plain_module",
        "inline_module",
        "target",
    ] {
        let fixture = CompilerInputFixture::new();
        let source = fixture
            .0
            .path()
            .join("crates/feature/vmux_dx/lints/src/registrations.rs");
        let original = std::fs::read_to_string(&source).unwrap();
        match change {
            "unused" => std::fs::write(
                &source,
                original.replace(
                    "fixture.check(name, source, expected);",
                    "fixture.check(name, \"\", expected);",
                ),
            )
            .unwrap(),
            "shadowed" => std::fs::write(
                &source,
                original.replace(
                    "fixture.check(name, source, expected);",
                    "let source = \"\"; fixture.check(name, source, expected);",
                ),
            )
            .unwrap(),
            "cargo" => {
                std::fs::write(
                    &source,
                    original.replace("Command::new(\"cargo\")", "Command::new(\"echo\")"),
                )
                .unwrap();
            }
            "renamed" => {
                let source_text = original
                    .replace("source", "code")
                    .replace("fn check(", "fn compile(")
                    .replace("fixture.check(", "fixture.compile(")
                    .replace("fn new(", "fn start(")
                    .replace("Fixture::new()", "Fixture::start()");
                std::fs::write(&source, source_text).unwrap();
            }
            "owner_renamed" => {
                std::fs::write(&source, original.replace("Fixture", "Harness")).unwrap();
            }
            "import_shadow" => {
                std::fs::write(&source, format!("struct Command;\n{original}")).unwrap();
            }
            "duplicate_import" => {
                std::fs::write(&source, format!("use fake::Command;\n{original}")).unwrap();
            }
            "assigned" => std::fs::write(
                &source,
                original
                    .replace(
                        "for (name, source, expected)",
                        "for (name, mut source, expected)",
                    )
                    .replace(
                        "fixture.check(name, source, expected);",
                        "source = \"\"; fixture.check(name, source, expected);",
                    ),
            )
            .unwrap(),
            "receiver" => std::fs::write(
                &source,
                original.replace(
                    "for (name, source, expected)",
                    "let fixture = Other; for (name, source, expected)",
                ),
            )
            .unwrap(),
            "disabled" => std::fs::write(
                &source,
                original.replace("#[test]", "#[test] #[cfg(any())]"),
            )
            .unwrap(),
            "disconnected" => {
                let source_text = original.replace(
                    "let output = Command::new(\"cargo\")",
                    "let _unused = Command::new(\"cargo\"); let output = Other",
                );
                std::fs::write(&source, source_text).unwrap();
            }
            "macro" => std::fs::write(
                &source,
                format!("macro_rules! include_str {{ ($path:literal) => {{ \"\" }} }}\n{original}"),
            )
            .unwrap(),
            "content" => std::fs::write(fixture.input("private"), "fn main() {}\n").unwrap(),
            "unrecorded" => {
                std::fs::write(fixture.input("added"), "fn main() {}\n").unwrap();
                std::fs::write(
                    &source,
                    original.replace(
                        "(\"private\", include_str!(\"../ui/private.rs\"), &[][..]),",
                        "(\"private\", include_str!(\"../ui/private.rs\"), &[][..]), (\"added\", include_str!(\"../ui/added.rs\"), &[][..]),",
                    ),
                )
                .unwrap();
            }
            "unconsumed" => {
                std::fs::write(fixture.input("added"), "fn main() {}\n").unwrap();
            }
            "module" => std::fs::write(
                source.parent().unwrap().join("lib.rs"),
                "#[path=\"../ui/private.rs\"] mod input;",
            )
            .unwrap(),
            "plain_module" => {
                let input = source.parent().unwrap().join("domain.rs");
                std::fs::rename(fixture.input("private"), &input).unwrap();
                std::fs::write(&source, original.replace("../ui/private.rs", "domain.rs")).unwrap();
                std::fs::write(source.parent().unwrap().join("lib.rs"), "mod domain;").unwrap();
            }
            "inline_module" => {
                std::fs::create_dir(source.parent().unwrap().join("nested")).unwrap();
                std::fs::write(
                    source.parent().unwrap().join("lib.rs"),
                    "mod nested { #[path=\"../../ui/private.rs\"] mod input; }",
                )
                .unwrap();
            }
            "target" => std::fs::write(
                source
                    .parent()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .join("Cargo.toml"),
                "[package]\nname=\"fixture\"\nversion=\"0.0.0\"\n[lib]\npath=\"ui/private.rs\"\n",
            )
            .unwrap(),
            "valid" => {}
            _ => unreachable!(),
        }
        if !matches!(
            change,
            "valid" | "content" | "unconsumed" | "module" | "inline_module" | "target"
        ) {
            assert_ne!(
                std::fs::read_to_string(&source).unwrap(),
                original,
                "compiler fixture mutation must change its input: {change}"
            );
        }
        let result = CompilerInputs::read(fixture.0.path());
        if !matches!(
            change,
            "valid" | "renamed" | "owner_renamed" | "content" | "unrecorded" | "unconsumed"
        ) {
            if let Ok(inputs) = result {
                assert!(
                    inputs.owner(&fixture.input("private")).is_none(),
                    "{change}"
                );
            }
            continue;
        }
        let inputs = result.unwrap();
        let owner = if change == "owner_renamed" {
            "crates/feature/vmux_dx/lints/src/registrations.rs||impl:Harness"
        } else {
            "crates/feature/vmux_dx/lints/src/registrations.rs||impl:Fixture"
        };
        assert_eq!(
            inputs.owner(Path::new("crates/feature/vmux_dx/lints/ui/private.rs")),
            Some(owner),
            "workspace-relative input must not depend on the test process directory: {change}"
        );
        for name in [
            "adapters",
            "aliases",
            "block_results",
            "branch_join",
            "exported",
            "inside_branch",
            "loops",
            "overwritten",
            "private",
            "qualified",
            "reassigned",
            "uninitialized",
            "unrelated",
        ] {
            assert_eq!(inputs.owner(&fixture.input(name)), Some(owner), "{name}");
        }
        if change == "unrecorded" {
            assert_eq!(
                inputs.owner(&fixture.input("added")),
                Some("crates/feature/vmux_dx/lints/src/registrations.rs||impl:Fixture"),
            );
        }
        if change == "unconsumed" {
            assert!(inputs.owner(&fixture.input("added")).is_none());
        }
    }
}

#[test]
fn compiler_inputs_require_the_last_written_selected_target_before_execution() {
    for change in [
        "valid",
        "unused_target",
        "postcompile",
        "other_target",
        "overwrite",
        "deferred",
        "autoexamples_disabled",
        "explicit_other_target",
        "runtime_manifest_disabled",
        "removed_target",
        "unexecuted_loop",
        "local_native_shadow",
        "effectful_library_expect",
        "format_named_override",
        "effectful_output_argument",
        "scoped_path_shadow",
        "imported_format_shadow",
        "macro_use_format_shadow",
        "glob_format_shadow",
        "local_inclusion_shadow",
        "std_macro_import",
        "unhandled_write_failure",
        "absolute_target",
        "generated_manifest",
        "renamed_directory",
    ] {
        let fixture = CompilerInputFixture::new();
        let root = fixture.0.path().join("crates/feature/vmux_dx/lints");
        let source = root.join("src/registrations.rs");
        let original = std::fs::read_to_string(&source).unwrap();
        let mut file = syn::parse_file(&original).unwrap();
        let implementation = file
            .items
            .iter_mut()
            .find_map(|item| match item {
                Item::Impl(value) => Some(value),
                _ => None,
            })
            .unwrap();
        let check = implementation
            .items
            .iter_mut()
            .find_map(|item| match item {
                syn::ImplItem::Fn(value) if value.sig.ident == "check" => Some(value),
                _ => None,
            })
            .unwrap();
        match change {
            "unused_target" => check.block.stmts[0] = syn::parse_quote!(std::fs::write(self.directory.path().join("unused.rs"), source).unwrap();),
            "other_target" => check.block.stmts[0] = syn::parse_quote!(std::fs::write(self.directory.path().join("examples").join("other.rs"), source).unwrap();),
            "postcompile" => check.block.stmts.swap(0, 1),
            "overwrite" => check.block.stmts.insert(1, syn::parse_quote!(std::fs::write(self.directory.path().join("examples").join(format!("{name}.rs")), "").unwrap();)),
            "deferred" => {
                let written = check.block.stmts.remove(0);
                check.block.stmts.insert(0, syn::parse_quote!(let _deferred = || { #written };));
            }
            "effectful_library_expect" => check.block.stmts[1] = syn::parse_quote!(let output = Command::new("cargo").current_dir(self.directory.path()).args(["dylint", "--path", self.library.to_str().expect({ std::fs::write(self.directory.path().join("examples").join(format!("{name}.rs")), "changed").unwrap(); "path" }), "--", "--example", name]).output().unwrap();),
            "format_named_override" => check.block.stmts[0] = syn::parse_quote!(std::fs::write(self.directory.path().join("examples").join(format!("{name}.rs", name = "unused")), source).unwrap();),
            "effectful_output_argument" => check.block.stmts[1] = syn::parse_quote!(let output = Command::new("cargo").current_dir(self.directory.path()).args(["dylint", "--path", self.library.to_str().unwrap(), "--", "--example", name]).output({ std::fs::write(self.directory.path().join("examples").join(format!("{name}.rs")), "changed").unwrap(); }).unwrap();),
            "scoped_path_shadow" => {
                check.block.stmts[0] = syn::parse_quote!(std::fs::write(path, source).unwrap(););
                check.block.stmts.insert(0, syn::parse_quote!({ let path = self.directory.path().join("examples").join(format!("{name}.rs")); }));
                check.block.stmts.insert(0, syn::parse_quote!(let path = self.directory.path().join("unused.rs");));
            }
            "runtime_manifest_disabled" => check.block.stmts.insert(0, syn::parse_quote!(std::fs::write(self.directory.path().join("Cargo.toml"), "[package]\nname=\"fixture\"\nversion=\"0.0.0\"\nautoexamples=false\n[workspace]\n").unwrap();)),
            "removed_target" => check.block.stmts.insert(1, syn::parse_quote!(std::fs::remove_file(self.directory.path().join("examples").join(format!("{name}.rs"))).unwrap();)),
            "unexecuted_loop" => {
                let written = check.block.stmts.remove(0);
                check.block.stmts.insert(0, syn::parse_quote!(while false { #written }));
            }
            "local_native_shadow" => {
                check.block.stmts.insert(0, syn::parse_quote!(use crate::impostor::Command;));
            }
            "autoexamples_disabled" | "explicit_other_target" => {
                let manifest = root.join("Cargo.toml");
                let mut metadata: toml::Value = toml::from_str(&std::fs::read_to_string(&manifest).unwrap()).unwrap();
                if change == "autoexamples_disabled" {
                    metadata.get_mut("package").unwrap().as_table_mut().unwrap().insert("autoexamples".into(), toml::Value::Boolean(false));
                } else {
                    metadata.as_table_mut().unwrap().insert("example".into(), toml::Value::Array(vec![toml::Value::Table(toml::map::Map::from_iter([
                        ("name".into(), toml::Value::String("private".into())),
                        ("path".into(), toml::Value::String("unrelated.rs".into())),
                    ]))]));
                }
                std::fs::write(manifest, toml::to_string(&metadata).unwrap()).unwrap();
            }
            "unhandled_write_failure" => check.block.stmts[0] = syn::parse_quote!(let _failed = std::fs::write(self.directory.path().join("examples").join(format!("{name}.rs")), source);),
            "absolute_target" => check.block.stmts[0] = syn::parse_quote!(std::fs::write(self.directory.path().join("/examples").join(format!("{name}.rs")), source).unwrap();),
            "std_macro_import" | "imported_format_shadow" | "glob_format_shadow" | "macro_use_format_shadow" | "local_inclusion_shadow" => {},
            "valid" | "generated_manifest" | "renamed_directory" => {}
            _ => unreachable!(),
        }
        if change == "generated_manifest" {
            let manifest = syn::LitStr::new(
                &std::fs::read_to_string(root.join("Cargo.toml")).unwrap(),
                proc_macro2::Span::call_site(),
            );
            let constructor = implementation
                .items
                .iter_mut()
                .find_map(|item| match item {
                    syn::ImplItem::Fn(value) if value.sig.ident == "new" => Some(value),
                    _ => None,
                })
                .unwrap();
            constructor.block.stmts[5] = syn::parse_quote!(std::fs::write(directory.path().join("Cargo.toml"), #manifest).unwrap(););
        }
        match change {
            "std_macro_import" => file.items.push(syn::parse_quote!(
                use std::format;
            )),
            "imported_format_shadow" | "glob_format_shadow" => {
                file.items.push(syn::parse_quote!(
                    mod aliases {
                        macro_rules! other {
                            ($($tokens:tt)*) => {
                                ::std::string::String::from("unused.rs")
                            };
                        }
                        pub(crate) use other as format;
                    }
                ));
                if change == "glob_format_shadow" {
                    file.items.push(syn::parse_quote!(
                        use aliases::*;
                    ));
                } else {
                    file.items.push(syn::parse_quote!(
                        use aliases::format;
                    ));
                }
            }
            "macro_use_format_shadow" => file.items.push(syn::parse_quote!(
                #[macro_use]
                mod aliases {
                    macro_rules! format {
                        ($($tokens:tt)*) => {
                            ::std::string::String::from("unused.rs")
                        };
                    }
                }
            )),
            "local_inclusion_shadow" => {
                file.items.push(syn::parse_quote!(
                    mod aliases {
                        macro_rules! other {
                            ($($tokens:tt)*) => {
                                "fn main() {}"
                            };
                        }
                        pub(crate) use other as include_str;
                    }
                ));
                let test = file
                    .items
                    .iter_mut()
                    .find_map(|item| match item {
                        Item::Fn(value) if value.sig.ident == "compiled_inputs" => Some(value),
                        _ => None,
                    })
                    .unwrap();
                test.block.stmts.insert(
                    0,
                    syn::parse_quote!(
                        use aliases::include_str;
                    ),
                );
            }
            _ => {}
        }
        if change == "local_native_shadow" {
            file.items.push(syn::parse_quote!(
                mod impostor {
                    pub struct Command;
                    impl Command {
                        pub fn new(_: &str) -> Self {
                            Self
                        }
                        pub fn current_dir(self, _: &std::path::Path) -> Self {
                            self
                        }
                        pub fn args(self, _: [&str; 6]) -> Self {
                            self
                        }
                        pub fn output(self) -> std::io::Result<std::process::Output> {
                            unreachable!()
                        }
                    }
                }
            ));
        }
        let mut text = file.to_token_stream().to_string();
        if change == "renamed_directory" {
            text = text.replace("directory", "sandbox");
        }
        std::fs::write(&source, text).unwrap();
        let result = CompilerInputs::read(fixture.0.path());
        if matches!(
            change,
            "valid" | "generated_manifest" | "renamed_directory" | "std_macro_import"
        ) {
            assert!(
                result.unwrap().owner(&fixture.input("private")).is_some(),
                "{change}"
            );
        } else if let Ok(inputs) = result {
            assert!(
                inputs.owner(&fixture.input("private")).is_none(),
                "{change}"
            );
        }
    }
}
