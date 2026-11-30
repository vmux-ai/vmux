use super::compiler_inputs::CompilerInputs;
use super::*;
use quote::ToTokens;
use std::collections::BTreeSet;
use syn::Item;

#[test]
fn compiler_inputs_preserve_native_fixture_serialization_without_admitting_shadowed_workflows() {
    for change in [
        "valid",
        "side_effect",
        "fake_mutex",
        "local_shadow",
        "local_static",
    ] {
        let fixture = CompilerInputFixture::new();
        let source = fixture
            .0
            .path()
            .join("crates/feature/vmux_dx/lints/src/registrations.rs");
        let mut file = syn::parse_file(&std::fs::read_to_string(&source).unwrap()).unwrap();
        file.items.push(syn::parse_quote!(
            #[cfg(test)]
            static COMPILER_QUEUE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        ));
        let structure = file
            .items
            .iter_mut()
            .find_map(|item| match item {
                Item::Struct(value) if value.ident == "Fixture" => Some(value),
                _ => None,
            })
            .unwrap();
        let syn::Fields::Named(fields) = &mut structure.fields else {
            unreachable!();
        };
        fields
            .named
            .push(syn::parse_quote!(_queue: std::sync::MutexGuard<'static, ()>));
        let implementation = file
            .items
            .iter_mut()
            .find_map(|item| match item {
                Item::Impl(value) => Some(value),
                _ => None,
            })
            .unwrap();
        let constructor = implementation
            .items
            .iter_mut()
            .find_map(|item| match item {
                syn::ImplItem::Fn(value) if value.sig.ident == "new" => Some(value),
                _ => None,
            })
            .unwrap();
        constructor.block.stmts.insert(
            0,
            syn::parse_quote!(
                let queue = match COMPILER_QUEUE.lock() {
                    Ok(queue) => queue,
                    Err(poisoned) => poisoned.into_inner(),
                };
            ),
        );
        let Some(syn::Stmt::Expr(syn::Expr::Struct(returned), _)) =
            constructor.block.stmts.last_mut()
        else {
            unreachable!();
        };
        returned.fields.push(syn::parse_quote!(_queue: queue));
        if change == "side_effect" {
            constructor.block.stmts[0] = syn::parse_quote!(
                let queue = match COMPILER_QUEUE.lock() {
                    Ok(queue) => {
                        std::fs::write(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"), "changed").unwrap();
                        queue
                    }
                    Err(poisoned) => poisoned.into_inner(),
                };
            );
        }
        if change == "local_shadow" {
            constructor
                .block
                .stmts
                .insert(0, syn::parse_quote!(let COMPILER_QUEUE = FakeMutex;));
        }
        if change == "local_static" {
            constructor.block.stmts.insert(
                1,
                syn::parse_quote!(
                    static COMPILER_QUEUE: FakeMutex = FakeMutex;
                ),
            );
        }
        if matches!(change, "fake_mutex" | "local_shadow" | "local_static") {
            file.items.push(syn::parse_quote!(
                struct FakeMutex;
            ));
            file.items.push(syn::parse_quote!(
                static REAL_QUEUE: std::sync::Mutex<()> = std::sync::Mutex::new(());
            ));
            file.items.push(syn::parse_quote!(impl FakeMutex {
                fn lock(&self) -> std::sync::LockResult<std::sync::MutexGuard<'static, ()>> {
                    std::fs::write(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"), "changed").unwrap();
                    REAL_QUEUE.lock()
                }
            }));
            if change == "fake_mutex" {
                let declaration = file.items.iter_mut().find(|item| matches!(item, Item::Static(value) if value.ident == "COMPILER_QUEUE")).unwrap();
                *declaration = syn::parse_quote!(
                    #[cfg(test)]
                    static COMPILER_QUEUE: FakeMutex = FakeMutex;
                );
            }
        }
        std::fs::write(source, file.to_token_stream().to_string()).unwrap();
        let result = CompilerInputs::read(fixture.0.path());
        if change == "valid" {
            assert!(result.unwrap().owner(&fixture.input("private")).is_some());
        } else if let Ok(inputs) = result {
            assert!(
                inputs.owner(&fixture.input("private")).is_none(),
                "{change}"
            );
        }
    }
}

#[test]
fn compiler_inputs_bind_each_literal_target_to_its_last_actual_write() {
    for change in ["literal_overwrite", "explicit_match", "explicit_mismatch"] {
        let fixture = CompilerInputFixture::new();
        let root = fixture.0.path().join("crates/feature/vmux_dx/lints");
        let source = root.join("src/registrations.rs");
        let mut file = syn::parse_file(&std::fs::read_to_string(&source).unwrap()).unwrap();
        if change == "literal_overwrite" {
            let implementation = file
                .items
                .iter_mut()
                .find_map(|item| match item {
                    Item::Impl(value) => Some(value),
                    _ => None,
                })
                .unwrap();
            let method = implementation
                .items
                .iter_mut()
                .find_map(|item| match item {
                    syn::ImplItem::Fn(value) if value.sig.ident == "check" => Some(value),
                    _ => None,
                })
                .unwrap();
            method.block.stmts.insert(1, syn::parse_quote!(std::fs::write(self.directory.path().join("examples/private.rs"), "fn main() {}").unwrap();));
        } else {
            let path = if change == "explicit_match" {
                "examples/private.rs"
            } else {
                "examples/other.rs"
            };
            let manifest = format!(
                "[package]\nname=\"compiler-fixture\"\nversion=\"0.0.0\"\nedition=\"2024\"\n[workspace]\n[[example]]\nname=\"private\"\npath=\"{path}\"\n"
            );
            std::fs::write(root.join("Cargo.toml"), manifest).unwrap();
        }
        std::fs::write(source, file.to_token_stream().to_string()).unwrap();
        let inputs = CompilerInputs::read(fixture.0.path()).unwrap();
        assert_eq!(
            inputs.owner(&fixture.input("private")).is_some(),
            change == "explicit_match",
            "{change}"
        );
        assert!(
            inputs.owner(&fixture.input("unrelated")).is_some(),
            "untouched tuple {change}"
        );
    }
}

#[test]
fn compiler_inputs_bind_manifest_ownership_to_the_returned_temporary() {
    for change in ["alias", "fresh"] {
        let fixture = CompilerInputFixture::new();
        let source = fixture
            .0
            .path()
            .join("crates/feature/vmux_dx/lints/src/registrations.rs");
        let mut file = syn::parse_file(&std::fs::read_to_string(&source).unwrap()).unwrap();
        let implementation = file
            .items
            .iter_mut()
            .find_map(|item| match item {
                Item::Impl(value) => Some(value),
                _ => None,
            })
            .unwrap();
        let constructor = implementation
            .items
            .iter_mut()
            .find_map(|item| match item {
                syn::ImplItem::Fn(value) if value.sig.ident == "new" => Some(value),
                _ => None,
            })
            .unwrap();
        let position = constructor.block.stmts.len() - 1;
        if change == "alias" {
            constructor
                .block
                .stmts
                .insert(position, syn::parse_quote!(let previous = directory;));
            constructor
                .block
                .stmts
                .insert(position + 1, syn::parse_quote!(let directory = previous;));
        } else {
            constructor.block.stmts.insert(
                position,
                syn::parse_quote!(let directory = tempfile::tempdir().unwrap();),
            );
        }
        std::fs::write(source, file.to_token_stream().to_string()).unwrap();
        let result = CompilerInputs::read(fixture.0.path());
        if change == "alias" {
            assert!(result.unwrap().owner(&fixture.input("private")).is_some());
        } else if let Ok(inputs) = result {
            assert!(inputs.owner(&fixture.input("private")).is_none());
        }
    }
}

#[test]
fn compiler_inputs_count_only_enabled_and_executed_source_writes() {
    for change in [
        "cfg_disabled",
        "cfg_unknown",
        "and_skipped",
        "or_skipped",
        "and_executed",
        "or_executed",
    ] {
        let fixture = CompilerInputFixture::new();
        let source = fixture
            .0
            .path()
            .join("crates/feature/vmux_dx/lints/src/registrations.rs");
        let mut file = syn::parse_file(&std::fs::read_to_string(&source).unwrap()).unwrap();
        let implementation = file
            .items
            .iter_mut()
            .find_map(|item| match item {
                Item::Impl(value) => Some(value),
                _ => None,
            })
            .unwrap();
        let method = implementation
            .items
            .iter_mut()
            .find_map(|item| match item {
                syn::ImplItem::Fn(value) if value.sig.ident == "check" => Some(value),
                _ => None,
            })
            .unwrap();
        let write = method.block.stmts[0].clone();
        method.block.stmts[0] = match change {
            "cfg_disabled" => syn::parse_quote!(#[cfg(any())] #write),
            "cfg_unknown" => syn::parse_quote!(#[cfg(feature = "unproved")] #write),
            "and_skipped" => syn::parse_quote!(let _ = false && { #write true };),
            "or_skipped" => syn::parse_quote!(let _ = true || { #write true };),
            "and_executed" => syn::parse_quote!(let _ = true && { #write true };),
            "or_executed" => syn::parse_quote!(let _ = false || { #write true };),
            _ => unreachable!(),
        };
        std::fs::write(source, file.to_token_stream().to_string()).unwrap();
        let result = CompilerInputs::read(fixture.0.path());
        if matches!(change, "and_executed" | "or_executed") {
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

#[test]
fn compiler_inputs_do_not_admit_calls_removed_by_cfg() {
    for cfg in ["disabled", "unknown"] {
        let fixture = CompilerInputFixture::new();
        let source = fixture
            .0
            .path()
            .join("crates/feature/vmux_dx/lints/src/registrations.rs");
        let mut file = syn::parse_file(&std::fs::read_to_string(&source).unwrap()).unwrap();
        let test = file
            .items
            .iter_mut()
            .find_map(|item| match item {
                Item::Fn(value) if value.sig.ident == "compiled_inputs" => Some(value),
                _ => None,
            })
            .unwrap();
        let loop_body = test
            .block
            .stmts
            .iter_mut()
            .find_map(|statement| match statement {
                syn::Stmt::Expr(syn::Expr::ForLoop(value), _) => Some(&mut value.body),
                _ => None,
            })
            .unwrap();
        let call = loop_body.stmts[0].clone();
        loop_body.stmts[0] = if cfg == "disabled" {
            syn::parse_quote!(#[cfg(any())] #call)
        } else {
            syn::parse_quote!(#[cfg(feature = "unproved")] #call)
        };
        std::fs::write(source, file.to_token_stream().to_string()).unwrap();
        let inputs = CompilerInputs::read(fixture.0.path()).unwrap();
        assert!(inputs.owner(&fixture.input("private")).is_none(), "{cfg}");
    }
}

#[test]
fn compiler_inputs_find_ordinary_include_modules_inside_unexecuted_bodies() {
    for body in [
        "closure",
        "async",
        "local_function",
        "production",
        "production_item",
    ] {
        let fixture = CompilerInputFixture::new();
        assert!(
            CompilerInputs::read(fixture.0.path())
                .unwrap()
                .owner(&fixture.input("private"))
                .is_some()
        );
        let source = fixture
            .0
            .path()
            .join("crates/feature/vmux_dx/lints/src/registrations.rs");
        let mut file = syn::parse_file(&std::fs::read_to_string(&source).unwrap()).unwrap();
        let item = match body {
            "async" => syn::parse_quote!(
                fn ordinary() {
                    let _future = async {
                        include!("../ui/private.rs");
                    };
                }
            ),
            "closure" => syn::parse_quote!(
                fn ordinary() {
                    let _closure = || {
                        include!("../ui/private.rs");
                    };
                }
            ),
            "local_function" => syn::parse_quote!(
                fn ordinary() {
                    fn unused() {
                        include!("../ui/private.rs");
                    }
                }
            ),
            "production" => syn::parse_quote!(
                fn ordinary() {
                    #[cfg(not(test))]
                    {
                        include!("../ui/private.rs");
                    }
                }
            ),
            "production_item" => syn::parse_quote!(
                #[cfg(not(test))]
                mod ordinary {
                    include!("../ui/private.rs");
                }
            ),
            _ => unreachable!(),
        };
        file.items.push(item);
        std::fs::write(source, file.to_token_stream().to_string()).unwrap();
        let error = CompilerInputs::read(fixture.0.path())
            .err()
            .expect("ordinary module refusal");
        assert!(
            error.contains("Compiler input is also a Rust module"),
            "{body}: {error}"
        );
        assert!(error.contains("private.rs"), "{body}: {error}");
    }
}

#[test]
fn compiler_inputs_do_not_credit_uncalled_local_function_writes() {
    let fixture = CompilerInputFixture::new();
    let source = fixture
        .0
        .path()
        .join("crates/feature/vmux_dx/lints/src/registrations.rs");
    let original = std::fs::read_to_string(&source).unwrap();
    assert!(
        CompilerInputs::read(fixture.0.path())
            .unwrap()
            .owner(&fixture.input("private"))
            .is_some()
    );
    let replacement = original.replace(
        "std::fs::write(self.directory.path().join(\"examples\").join(format!(\"{name}.rs\")), source).unwrap();",
        "let destination = self.directory.path().join(\"examples\").join(format!(\"{name}.rs\")); fn unused(destination: std::path::PathBuf, source: &str) { std::fs::write(destination, source).unwrap(); }",
    );
    assert_ne!(replacement, original);
    std::fs::write(source, replacement).unwrap();
    let inputs = CompilerInputs::read(fixture.0.path()).unwrap();
    assert!(inputs.owner(&fixture.input("private")).is_none());
}

#[test]
fn compiler_inputs_refuse_stale_manifest_evidence_after_an_intervening_fixture_call() {
    for call in [
        "",
        "fixture.prepare();",
        "#[cfg(any())] fixture.prepare();",
        "before_loop",
        "before_loop_scoped",
    ] {
        let fixture = CompilerInputFixture::new();
        let source = fixture
            .0
            .path()
            .join("crates/feature/vmux_dx/lints/src/registrations.rs");
        let original = std::fs::read_to_string(&source).unwrap();
        let replacement = original.replace("    fn check(&self", "    fn prepare(&self) { std::fs::write(self.directory.path().join(\"Cargo.toml\"), \"[package]\\nname=\\\"compiler-fixture\\\"\\nversion=\\\"0.0.0\\\"\\n[[example]]\\nname=\\\"private\\\"\\npath=\\\"examples/other.rs\\\"\\n\").unwrap(); }\n    fn check(&self");
        let replacement = if call == "before_loop_scoped" {
            replacement.replace(
                "let fixture = Fixture::new();",
                "let fixture = Fixture::new(); { fixture.prepare(); }",
            )
        } else if call == "before_loop" {
            replacement.replace(
                "let fixture = Fixture::new();",
                "let fixture = Fixture::new(); fixture.prepare();",
            )
        } else {
            replacement.replace(
                "fixture.check(name, source, expected);",
                &format!("{call} fixture.check(name, source, expected);"),
            )
        };
        std::fs::write(source, replacement).unwrap();
        let inputs = CompilerInputs::read(fixture.0.path()).unwrap();
        assert_eq!(
            inputs.owner(&fixture.input("private")).is_some(),
            !matches!(
                call,
                "fixture.prepare();" | "before_loop" | "before_loop_scoped"
            ),
            "{call}"
        );
    }
}

#[test]
fn compiler_inputs_skip_disabled_literal_tuples_and_keep_enabled_siblings() {
    for cfg in ["any()", "feature = \"unproved\""] {
        let fixture = CompilerInputFixture::new();
        let source = fixture
            .0
            .path()
            .join("crates/feature/vmux_dx/lints/src/registrations.rs");
        let original = std::fs::read_to_string(&source).unwrap();
        let replacement = original.replace(
            "(\"private\", include_str!",
            &format!("#[cfg({cfg})] (\"private\", include_str!"),
        );
        assert_ne!(original, replacement);
        std::fs::write(source, replacement).unwrap();
        let inputs = CompilerInputs::read(fixture.0.path()).unwrap();
        assert!(inputs.owner(&fixture.input("private")).is_none(), "{cfg}");
        assert!(inputs.owner(&fixture.input("unrelated")).is_some(), "{cfg}");
    }
}

#[test]
fn compiler_inputs_recognize_the_automatic_package_binary_and_explicit_overrides() {
    for explicit in [false, true] {
        let fixture = CompilerInputFixture::new();
        let root = fixture.0.path().join("crates/feature/vmux_dx/lints");
        let source = root.join("src/registrations.rs");
        let original = std::fs::read_to_string(&source).unwrap();
        let replacement = original
            .replace(
                "join(\"examples\").join(format!(\"{name}.rs\"))",
                "join(\"src/main.rs\")",
            )
            .replace("\"--example\", name", "\"--bin\", \"compiler-fixture\"");
        assert_ne!(original, replacement);
        std::fs::write(source, replacement).unwrap();
        if explicit {
            let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
            std::fs::write(
                root.join("Cargo.toml"),
                format!("{manifest}\n[[bin]]\nname=\"compiler-fixture\"\npath=\"src/other.rs\"\n"),
            )
            .unwrap();
        }
        let inputs = CompilerInputs::read(fixture.0.path()).unwrap();
        assert_eq!(inputs.owner(&fixture.input("private")).is_some(), !explicit);
    }
}

#[test]
fn compiler_inputs_allow_diagnostic_levels_without_compiler_redirection() {
    for (key, value, expected) in [
        ("DYLINT_RUSTFLAGS", "-A vmux_ecs_runtime", true),
        ("DYLINT_RUSTFLAGS", "--cfg test", false),
        ("RUSTC_WRAPPER", "echo", false),
    ] {
        let fixture = CompilerInputFixture::new();
        let source = fixture
            .0
            .path()
            .join("crates/feature/vmux_dx/lints/src/registrations.rs");
        let original = std::fs::read_to_string(&source).unwrap();
        let changed = original.replace(
            "Command::new(\"cargo\")",
            &format!("Command::new(\"cargo\").env({key:?}, {value:?})"),
        );
        assert_ne!(original, changed);
        std::fs::write(source, changed).unwrap();
        let inputs = CompilerInputs::read(fixture.0.path()).unwrap();
        assert_eq!(
            inputs.owner(&fixture.input("private")).is_some(),
            expected,
            "{key}: {value}"
        );
    }
}

#[test]
fn compiler_inputs_keep_the_registered_production_corpus_connected_to_its_cargo_harness() {
    let root = Workspace::current();
    let inputs = CompilerInputs::read(&root.0).unwrap();
    let files = std::fs::read_dir(root.0.join("crates/feature/vmux_dx/lints/ui")).unwrap();
    let mut checked = 0;
    for file in files {
        let path = file.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "rs") {
            assert!(
                inputs.owner(&path).is_some(),
                "uncompiled input {}",
                path.display()
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "compiler input corpus is missing");
}

#[test]
fn renderer_helpers_require_a_current_typed_production_parent() {
    for (attributes, body, expected) in [
        ("#[component]", "rsx! { Child { text: view.text } }", true),
        (
            "#[component] #[cfg(test)]",
            "rsx! { Child { text: view.text } }",
            false,
        ),
        ("#[component]", "rsx! { div { {view.text} } }", false),
        (
            "#[component]",
            "let Child = view.text; rsx! { div { Child } }",
            false,
        ),
        ("#[test]", "let _ = (view, Child);", false),
    ] {
        let inventory = Inventory::fixture(&format!(
            "#[derive(Message)] struct View {{ text:String }} {attributes} fn Parent(view:View)->Element {{ {body} }} #[component] fn Child(text:String)->Element {{ rsx! {{ div {{ text }} }} }} struct Root; impl Plugin for Root {{ fn build(&self, app:&mut App) {{ app.add_message::<View>(); }} }}"
        ));
        let input = format!("ECS: {}", inventory.key("struct:View"));
        let mut parent = Boundary::fixture(&inventory, "fn:Parent");
        parent.input = input.clone();
        parent.output = "external: Dioxus DOM".into();
        let mut child = Boundary::fixture(&inventory, "fn:Child");
        child.input = input;
        child.output = "external: Dioxus DOM".into();
        child.owner = Some(parent.key.clone());
        let policy = Policy {
            boundaries: vec![parent, child.clone()],
            ..Default::default()
        };
        assert_eq!(
            child.references_from(&inventory, &policy, &mut BTreeSet::new()),
            expected,
            "{body}"
        );
    }
}

#[test]
fn renderer_aliases_keep_the_identity_of_the_mounted_child() {
    for (binding, expected) in [
        ("use self::actual::Child as Card;", true),
        ("use self::unrelated::Child as Card;", false),
        (
            "#[cfg(feature=\"one\")] use self::actual::Child as Card; #[cfg(feature=\"two\")] use self::unrelated::Child as Card;",
            false,
        ),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/sample/src/lib.rs", &format!("mod actual; mod unrelated; {binding} #[derive(Message)] struct View {{ text:String }} #[component] fn Parent(view:View)->Element {{ rsx! {{ Card {{ text:view.text }} }} }} struct Root; impl Plugin for Root {{ fn build(&self, app:&mut App) {{ app.add_message::<View>(); }} }}"));
        for name in ["actual", "unrelated"] {
            inventory.source(
                &format!("crates/sample/src/{name}.rs"),
                "#[component] pub fn Child(text:String)->Element { rsx! { div { text } } }",
            );
        }
        inventory.resolve_usage();
        let mut parent = Boundary::fixture(&inventory, "fn:Parent");
        parent.input = format!("ECS: {}", inventory.key("struct:View"));
        parent.output = "external: Dioxus DOM".into();
        let key = "crates/sample/src/actual.rs||fn:Child".to_string();
        let mut child = parent.clone();
        child.key = key.clone();
        child.fingerprint = inventory.entries[&key].fingerprint.clone();
        child.owner = Some(parent.key.clone());
        let policy = Policy {
            boundaries: vec![parent, child.clone()],
            ..Default::default()
        };
        assert_eq!(
            child.references_from(&inventory, &policy, &mut BTreeSet::new()),
            expected,
            "{binding}"
        );
    }
}

#[test]
fn renderer_boundaries_follow_rust_expressions_instead_of_literal_text() {
    for (body, expected) in [
        ("button { onclick:move |_| emit(Intent { value:1 }) }", true),
        ("Child { value:Intent { value:1 } }", true),
        ("div { { read::<Intent>() } }", true),
        ("if check::<Intent>() { span {} }", true),
        ("for item in read::<Intent>() { span {} }", true),
        ("div { ..attrs::<Intent>() }", true),
        ("div { title:\"{label::<Intent>()}\" }", true),
        ("div { \"Intent\" }", false),
        ("div { \"{{Intent}}\" }", false),
    ] {
        let inventory = Inventory::fixture(&format!(
            "#[derive(Message)] struct Intent {{ value:u64 }} #[component] fn Render()->Element {{ rsx! {{ {body} }} }} struct Root; impl Plugin for Root {{ fn build(&self, app:&mut App) {{ app.add_message::<Intent>(); }} }}"
        ));
        let mut boundary = Boundary::fixture(&inventory, "fn:Render");
        boundary.input = format!("ECS: {}", inventory.key("struct:Intent"));
        boundary.output = "external: mounted DOM".into();
        assert_eq!(boundary.references(&inventory), expected, "{body}");
    }
}

#[test]
fn adapter_value_endpoints_require_an_actual_used_canonical_owner() {
    let inventory = Inventory::fixture(
        "enum State { Active } #[derive(Message)] struct Observed { value:State } #[derive(Message)] struct Unused { value:State } struct Codec; impl Codec { fn decode()->State { State::Active } } struct Root; impl Plugin for Root { fn build(&self, app:&mut App) { app.add_message::<Observed>(); } }",
    );
    let key = inventory.key("enum:State");
    let mut boundary = Boundary::fixture(&inventory, "impl:Codec");
    boundary.input = "external: provider bytes".into();
    boundary.output = format!("ECS: {key}");
    let mut policy = Policy::default();
    assert!(!boundary.references_from(&inventory, &policy, &mut BTreeSet::new()));
    policy.values.push(ValueOwner {
        key,
        owner: inventory.key("struct:Observed"),
        lifetime: "one typed ingress observation".into(),
    });
    assert!(boundary.references_from(&inventory, &policy, &mut BTreeSet::new()));
    policy.values[0].owner = inventory.key("struct:Unused");
    assert!(!boundary.references_from(&inventory, &policy, &mut BTreeSet::new()));
}

#[test]
fn adapter_endpoints_follow_nested_values_to_a_used_canonical_owner() {
    for (registration, expected) in [("app.add_systems(Update, read);", true), ("", false)] {
        let inventory = Inventory::fixture(&format!(
            "#[derive(Component)] struct Root {{ source:Source }} struct Source {{ file:File }} struct File; struct Codec; impl Codec {{ fn decode()->File {{ File }} }} fn read(roots:Query<&Root>) {{}} struct Plugin; impl BevyPlugin for Plugin {{ fn build(&self,app:&mut App) {{ {registration} }} }}"
        ));
        let mut boundary = Boundary::fixture(&inventory, "impl:Codec");
        boundary.input = "external: native file bytes".into();
        boundary.output = format!("ECS: {}", inventory.key("struct:File"));
        let policy = Policy {
            values: vec![
                ValueOwner {
                    key: inventory.key("struct:Source"),
                    owner: inventory.key("struct:Root"),
                    lifetime: "root-owned native source".into(),
                },
                ValueOwner {
                    key: inventory.key("struct:File"),
                    owner: inventory.key("struct:Source"),
                    lifetime: "source-owned native file".into(),
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            boundary.references_from(&inventory, &policy, &mut BTreeSet::new()),
            expected
        );
    }
}

#[test]
fn pre_world_dom_fixtures_require_a_test_only_framework_component_edge() {
    for (attributes, body, expected) in [
        ("#[cfg(test)] #[component]", "rsx! { Child {} }", true),
        ("#[component]", "rsx! { Child {} }", false),
        ("#[cfg(test)]", "let _ = Child;", false),
        ("#[cfg(test)] #[component]", "rsx! { div {} }", false),
    ] {
        let mut inventory = Inventory::default();
        inventory.source("crates/feature/example/src/lib.rs", &format!("{attributes} fn Fixture()->Element {{ {body} }} #[component] fn Child()->Element {{ rsx! {{ div {{}} }} }}"));
        inventory.resolve_usage();
        let mut boundary = Boundary::fixture(&inventory, "fn:Fixture");
        boundary.interface = "Dioxus VirtualDom fixture".into();
        assert_eq!(boundary.references(&inventory), expected);
    }
}

#[test]
fn current_crate_contracts_preserve_the_declaring_crate_identity() {
    let mut inventory = Inventory::default();
    inventory.source("crates/util/vmux_api/src/address.rs", "#[crate::contract] pub struct Address { url:String } #[crate::ui_state] pub struct Snapshot { value:String }");
    inventory.source(
        "crates/feature/consumer/src/lib.rs",
        "#[crate::contract] struct Forged { value:String }",
    );
    inventory.resolve_usage();
    for (name, expected) in [
        ("struct:Address", true),
        ("struct:Snapshot", true),
        ("struct:Forged", false),
    ] {
        let key = inventory.key(name);
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&key],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected,
            "{name}"
        );
    }
}

#[test]
fn plugin_boundaries_use_only_their_own_production_system_parameters() {
    for (registration, expected) in [
        ("app.add_systems(Update, read);", true),
        ("#[cfg(test)] { app.add_systems(Update, read); }", false),
        ("", false),
    ] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_ecs::prelude::*; use bevy_app::{{App, Plugin}}; #[derive(Component)] struct State; fn read(state:Query<&State>) {{}} struct Other; impl Plugin for Other {{ fn build(&self, app:&mut App) {{ app.add_systems(Update, read); }} }} struct Root; impl Plugin for Root {{ fn build(&self, app:&mut App) {{ {registration} }} }}"
        ));
        let mut boundary = Boundary::fixture(&inventory, "struct:Root");
        boundary.input = "external: Bevy App registration".into();
        boundary.output = format!("ECS: {}", inventory.key("struct:State"));
        assert_eq!(boundary.references(&inventory), expected, "{registration}");
    }
}

#[test]
fn scheduled_sets_require_a_registered_schedule_edge() {
    for (registration, expected) in [
        ("app.add_systems(Update, read.in_set(Phase::Input));", true),
        (
            "#[cfg(test)] { app.add_systems(Update, read.in_set(Phase::Input)); }",
            false,
        ),
        ("", false),
    ] {
        let inventory = Inventory::fixture(&format!(
            "#[derive(SystemSet)] enum Phase {{ Input }} fn read() {{}} struct Root; impl Plugin for Root {{ fn build(&self, app:&mut App) {{ {registration} }} }}"
        ));
        let key = inventory.key("enum:Phase");
        assert_eq!(
            inventory.canonical(
                &inventory.entries[&key],
                &Policy::default(),
                &mut BTreeSet::new()
            ),
            expected,
            "{registration}"
        );
    }
}
