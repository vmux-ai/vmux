use super::compiler_inputs::{CompilerInputs, InputOwner};
use super::*;
use quote::ToTokens;
use std::fs;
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
            .join("crates/sdk/vmux_dx/lints/src/registrations.rs");
        let mut file = syn::parse_file(&fs::read_to_string(&source).unwrap()).unwrap();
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
        fs::write(source, file.to_token_stream().to_string()).unwrap();
        let result = CompilerInputs::try_from(fixture.0.path());
        if change == "valid" {
            let inputs = result.unwrap();
            assert!(
                InputOwner::from((&inputs, fixture.input("private").as_path()))
                    .0
                    .is_some()
            );
        } else if let Ok(inputs) = result {
            assert!(
                InputOwner::from((&inputs, fixture.input("private").as_path()))
                    .0
                    .is_none(),
                "{change}"
            );
        }
    }
}

#[test]
fn compiler_inputs_bind_each_literal_target_to_its_last_actual_write() {
    for change in ["literal_overwrite", "explicit_match", "explicit_mismatch"] {
        let fixture = CompilerInputFixture::new();
        let root = fixture.0.path().join("crates/sdk/vmux_dx/lints");
        let source = root.join("src/registrations.rs");
        let mut file = syn::parse_file(&fs::read_to_string(&source).unwrap()).unwrap();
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
            fs::write(root.join("Cargo.toml"), manifest).unwrap();
        }
        fs::write(source, file.to_token_stream().to_string()).unwrap();
        let inputs = CompilerInputs::try_from(fixture.0.path()).unwrap();
        assert_eq!(
            InputOwner::from((&inputs, fixture.input("private").as_path()))
                .0
                .is_some(),
            change == "explicit_match",
            "{change}"
        );
        assert!(
            InputOwner::from((&inputs, fixture.input("unrelated").as_path()))
                .0
                .is_some(),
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
            .join("crates/sdk/vmux_dx/lints/src/registrations.rs");
        let mut file = syn::parse_file(&fs::read_to_string(&source).unwrap()).unwrap();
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
        fs::write(source, file.to_token_stream().to_string()).unwrap();
        let result = CompilerInputs::try_from(fixture.0.path());
        if change == "alias" {
            let inputs = result.unwrap();
            assert!(
                InputOwner::from((&inputs, fixture.input("private").as_path()))
                    .0
                    .is_some()
            );
        } else if let Ok(inputs) = result {
            assert!(
                InputOwner::from((&inputs, fixture.input("private").as_path()))
                    .0
                    .is_none()
            );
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
            .join("crates/sdk/vmux_dx/lints/src/registrations.rs");
        let mut file = syn::parse_file(&fs::read_to_string(&source).unwrap()).unwrap();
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
        fs::write(source, file.to_token_stream().to_string()).unwrap();
        let result = CompilerInputs::try_from(fixture.0.path());
        if matches!(change, "and_executed" | "or_executed") {
            let inputs = result.unwrap();
            assert!(
                InputOwner::from((&inputs, fixture.input("private").as_path()))
                    .0
                    .is_some(),
                "{change}"
            );
        } else if let Ok(inputs) = result {
            assert!(
                InputOwner::from((&inputs, fixture.input("private").as_path()))
                    .0
                    .is_none(),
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
            .join("crates/sdk/vmux_dx/lints/src/registrations.rs");
        let mut file = syn::parse_file(&fs::read_to_string(&source).unwrap()).unwrap();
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
        fs::write(source, file.to_token_stream().to_string()).unwrap();
        let inputs = CompilerInputs::try_from(fixture.0.path()).unwrap();
        assert!(
            InputOwner::from((&inputs, fixture.input("private").as_path()))
                .0
                .is_none(),
            "{cfg}"
        );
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
        let inputs = CompilerInputs::try_from(fixture.0.path()).unwrap();
        assert!(
            InputOwner::from((&inputs, fixture.input("private").as_path()))
                .0
                .is_some()
        );
        let source = fixture
            .0
            .path()
            .join("crates/sdk/vmux_dx/lints/src/registrations.rs");
        let mut file = syn::parse_file(&fs::read_to_string(&source).unwrap()).unwrap();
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
        fs::write(source, file.to_token_stream().to_string()).unwrap();
        let error = CompilerInputs::try_from(fixture.0.path())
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
        .join("crates/sdk/vmux_dx/lints/src/registrations.rs");
    let original = fs::read_to_string(&source).unwrap();
    let inputs = CompilerInputs::try_from(fixture.0.path()).unwrap();
    assert!(
        InputOwner::from((&inputs, fixture.input("private").as_path()))
            .0
            .is_some()
    );
    let replacement = original.replace(
        "std::fs::write(self.directory.path().join(\"examples\").join(format!(\"{name}.rs\")), source).unwrap();",
        "let destination = self.directory.path().join(\"examples\").join(format!(\"{name}.rs\")); fn unused(destination: std::path::PathBuf, source: &str) { std::fs::write(destination, source).unwrap(); }",
    );
    assert_ne!(replacement, original);
    fs::write(source, replacement).unwrap();
    let inputs = CompilerInputs::try_from(fixture.0.path()).unwrap();
    assert!(
        InputOwner::from((&inputs, fixture.input("private").as_path()))
            .0
            .is_none()
    );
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
            .join("crates/sdk/vmux_dx/lints/src/registrations.rs");
        let original = fs::read_to_string(&source).unwrap();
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
        fs::write(source, replacement).unwrap();
        let inputs = CompilerInputs::try_from(fixture.0.path()).unwrap();
        assert_eq!(
            InputOwner::from((&inputs, fixture.input("private").as_path()))
                .0
                .is_some(),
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
            .join("crates/sdk/vmux_dx/lints/src/registrations.rs");
        let original = fs::read_to_string(&source).unwrap();
        let replacement = original.replace(
            "(\"private\", include_str!",
            &format!("#[cfg({cfg})] (\"private\", include_str!"),
        );
        assert_ne!(original, replacement);
        fs::write(source, replacement).unwrap();
        let inputs = CompilerInputs::try_from(fixture.0.path()).unwrap();
        assert!(
            InputOwner::from((&inputs, fixture.input("private").as_path()))
                .0
                .is_none(),
            "{cfg}"
        );
        assert!(
            InputOwner::from((&inputs, fixture.input("unrelated").as_path()))
                .0
                .is_some(),
            "{cfg}"
        );
    }
}

#[test]
fn compiler_inputs_recognize_the_automatic_package_binary_and_explicit_overrides() {
    for explicit in [false, true] {
        let fixture = CompilerInputFixture::new();
        let root = fixture.0.path().join("crates/sdk/vmux_dx/lints");
        let source = root.join("src/registrations.rs");
        let original = fs::read_to_string(&source).unwrap();
        let replacement = original
            .replace(
                "join(\"examples\").join(format!(\"{name}.rs\"))",
                "join(\"src/main.rs\")",
            )
            .replace("\"--example\", name", "\"--bin\", \"compiler-fixture\"");
        assert_ne!(original, replacement);
        fs::write(source, replacement).unwrap();
        if explicit {
            let manifest = fs::read_to_string(root.join("Cargo.toml")).unwrap();
            fs::write(
                root.join("Cargo.toml"),
                format!("{manifest}\n[[bin]]\nname=\"compiler-fixture\"\npath=\"src/other.rs\"\n"),
            )
            .unwrap();
        }
        let inputs = CompilerInputs::try_from(fixture.0.path()).unwrap();
        assert_eq!(
            InputOwner::from((&inputs, fixture.input("private").as_path()))
                .0
                .is_some(),
            !explicit
        );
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
            .join("crates/sdk/vmux_dx/lints/src/registrations.rs");
        let original = fs::read_to_string(&source).unwrap();
        let changed = original.replace(
            "Command::new(\"cargo\")",
            &format!("Command::new(\"cargo\").env({key:?}, {value:?})"),
        );
        assert_ne!(original, changed);
        fs::write(source, changed).unwrap();
        let inputs = CompilerInputs::try_from(fixture.0.path()).unwrap();
        assert_eq!(
            InputOwner::from((&inputs, fixture.input("private").as_path()))
                .0
                .is_some(),
            expected,
            "{key}: {value}"
        );
    }
}

#[test]
fn compiler_inputs_keep_the_registered_production_corpus_connected_to_its_cargo_harness() {
    let root = Workspace::current();
    let inputs = CompilerInputs::try_from(root.0.as_path()).unwrap();
    let files = fs::read_dir(root.0.join("crates/sdk/vmux_dx/lints/ui")).unwrap();
    let mut checked = 0;
    for file in files {
        let path = file.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "rs") {
            assert!(
                InputOwner::from((&inputs, path.as_path())).0.is_some(),
                "uncompiled input {}",
                path.display()
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "compiler input corpus is missing");
}
