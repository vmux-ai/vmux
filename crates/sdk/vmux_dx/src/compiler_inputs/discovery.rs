use std::fs;
use std::path::{Path, PathBuf};

use quote::ToTokens;
use syn::visit::Visit;
use syn::{Item, Type};

use super::{CompilerInputs, InputOwner};

pub(super) fn discover(
    inputs: &mut CompilerInputs,
    root: &Path,
    source: &Path,
    file: &syn::File,
) -> Result<(), String> {
    let workspace = root.canonicalize().map_err(|error| error.to_string())?;
    let source = source.canonicalize().map_err(|error| error.to_string())?;
    let relative = source
        .strip_prefix(&workspace)
        .map_err(|error| error.to_string())?;
    let parent = source.parent().ok_or("Compiler harness has no directory")?;
    for item in &file.items {
        let Item::Struct(structure) = item else {
            continue;
        };
        if !super::interfaces::testing(&structure.attrs) {
            continue;
        }
        let name = structure.ident.to_string();
        let Ok(proof) = harness(file, &name, &source) else {
            continue;
        };
        let owner = format!("{}||impl:{name}", relative.display());
        for included in proof.included {
            let path = parent.join(included);
            regular(&path)?;
            let path = path.canonicalize().map_err(|error| error.to_string())?;
            if !path.starts_with(&workspace) {
                return Err("Compiler input is outside the workspace".into());
            }
            if path.extension().is_none_or(|extension| extension != "rs") {
                return Err("Compiler input must be an ordinary Rust file".into());
            }
            if let Some(previous) = inputs.files.insert(path, owner.clone())
                && previous != owner
            {
                return Err("Compiler input has multiple harness owners".into());
            }
        }
    }
    Ok(())
}

pub(super) fn paths(directory: &Path, entries: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        if entry
            .file_type()
            .map_err(|error| error.to_string())?
            .is_dir()
        {
            if matches!(
                path.file_name().and_then(|name| name.to_str()),
                Some("target" | ".git" | ".worktrees" | ".vmux" | ".build-tools" | "node_modules")
            ) {
                continue;
            }
            paths(&path, entries)?;
        } else if path.extension().is_some_and(|extension| extension == "rs")
            || path.file_name().is_some_and(|name| name == "Cargo.toml")
        {
            entries.push(path);
        }
    }
    Ok(())
}

pub(super) fn regular(path: &Path) -> Result<String, String> {
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.is_symlink() {
        return Err(format!(
            "Compiler input must be a regular file: {}",
            path.display()
        ));
    }
    fs::read_to_string(path).map_err(|error| error.to_string())
}

pub(super) fn harness(
    file: &syn::File,
    name: &str,
    source: &Path,
) -> Result<CompilerInputs, String> {
    let mut proof = CompilerInputs {
        harness: name.into(),
        source_directory: super::interfaces::cargo_directory(source)?,
        ..CompilerInputs::default()
    };
    super::interfaces::interfaces(&mut proof, file)?;
    let structure = file
        .items
        .iter()
        .find_map(|item| match item {
            Item::Struct(value) if value.ident == name => Some(value),
            _ => None,
        })
        .ok_or("Compiler harness owner is not a struct")?;
    for field in &structure.fields {
        let Type::Path(path) = &field.ty else {
            continue;
        };
        if super::interfaces::external(&proof, &path.path) == "tempfile::TempDir"
            && let Some(name) = &field.ident
        {
            proof.temporaries.insert(name.to_string());
        }
    }
    if !super::interfaces::testing(&structure.attrs) || proof.temporaries.is_empty() {
        return Err("Compiler harness must own a test-only temporary project".into());
    }
    let implementation = file
        .items
        .iter()
        .find_map(|item| match item {
            Item::Impl(value) if value.self_ty.to_token_stream().to_string() == name => Some(value),
            _ => None,
        })
        .ok_or("Compiler harness implementation is missing")?;
    if !super::interfaces::testing(&implementation.attrs) {
        return Err("Compiler harness implementation must be test-only".into());
    }
    for item in &implementation.items {
        let syn::ImplItem::Fn(function) = item else {
            continue;
        };
        if super::project::constructor(function, name)
            && super::analysis::enabled(&function.attrs, false, Some(true))
        {
            super::project::project(&mut proof, function)?;
        }
    }
    proof.visit_item_impl(implementation);
    if proof.methods.is_empty() {
        return Err("Compiler harness must compile its written source through Cargo".into());
    }
    for item in &file.items {
        if let Item::Fn(function) = item
            && function
                .attrs
                .iter()
                .any(|attribute| attribute.path().is_ident("test"))
        {
            proof.bindings.clear();
            proof.uncertain = false;
            if super::analysis::enabled(&function.attrs, false, Some(true)) {
                proof.visit_item_fn(function);
            }
        }
    }
    if proof.included.is_empty() {
        return Err("Compiler harness must compile included source fixtures".into());
    }
    Ok(proof)
}

pub(super) fn refuse_modules(inputs: &CompilerInputs, paths: &[PathBuf]) -> Result<(), String> {
    if inputs.files.is_empty() {
        return Ok(());
    }
    for path in paths {
        if path.file_name().is_some_and(|name| name == "Cargo.toml") {
            refuse_targets(inputs, path)?;
            continue;
        }
        if path.extension().is_none_or(|extension| extension != "rs")
            || InputOwner::from((inputs, path.as_path())).0.is_some()
        {
            continue;
        }
        let source = regular(path)?;
        let file = syn::parse_file(&source).map_err(|error| error.to_string())?;
        let directory = path
            .parent()
            .ok_or("Rust source has no directory")?
            .to_path_buf();
        let module_base = match path.file_stem().and_then(|name| name.to_str()) {
            Some("lib" | "main" | "mod") => directory.clone(),
            _ => match path.file_stem() {
                Some(stem) => directory.join(stem),
                None => return Err("Rust source has no file stem".into()),
            },
        };
        let mut references = CompilerInputs {
            file_base: directory.clone(),
            attribute_base: directory,
            module_base,
            ..CompilerInputs::default()
        };
        references.visit_file(&file);
        for target in references.modules {
            if InputOwner::from((inputs, target.as_path())).0.is_some() {
                return Err(format!(
                    "Compiler input is also a Rust module: {}",
                    target.display()
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn refuse_targets(inputs: &CompilerInputs, manifest: &Path) -> Result<(), String> {
    let source = regular(manifest)?;
    let metadata: toml::Value = toml::from_str(&source).map_err(|error| error.to_string())?;
    let directory = manifest.parent().ok_or("Cargo manifest has no directory")?;
    if let Some(path) = metadata
        .get("lib")
        .and_then(|value| value.get("path"))
        .and_then(toml::Value::as_str)
        && InputOwner::from((inputs, directory.join(path).as_path()))
            .0
            .is_some()
    {
        return Err("Compiler input is also a Cargo library target".into());
    }
    if let Some(binaries) = metadata.get("bin").and_then(toml::Value::as_array) {
        for binary in binaries {
            if let Some(path) = binary.get("path").and_then(toml::Value::as_str)
                && InputOwner::from((inputs, directory.join(path).as_path()))
                    .0
                    .is_some()
            {
                return Err("Compiler input is also a Cargo binary target".into());
            }
        }
    }
    Ok(())
}
