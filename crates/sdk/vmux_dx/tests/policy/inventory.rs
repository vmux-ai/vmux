use std::any::Any;
use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::mem;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, OnceLock, mpsc};
use std::thread;

use syn::ext::IdentExt;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::Visit;
use syn::{Expr, Item, Meta, Token, UseTree};

use super::compiler_inputs::{CurrentCompilerInputs, InputOwner};
use super::{
    Declaration, Declarations, Imports, Inventory, Kind, Namespace, PluginConfigure, Usage,
    Workspace, format_path,
};

type InventoryJob = Box<dyn FnOnce(&Inventory) + Send>;

struct WorkspaceInventoryWorker {
    sender: Mutex<mpsc::Sender<InventoryJob>>,
}

static WORKSPACE_INVENTORY: OnceLock<WorkspaceInventoryWorker> = OnceLock::new();

impl WorkspaceInventoryWorker {
    fn start(root: &'static Path) -> Self {
        let (sender, receiver) = mpsc::channel::<InventoryJob>();
        thread::Builder::new()
            .name("policy-workspace-inventory".to_string())
            .spawn(move || {
                let inventory = Inventory::workspace(root);
                while let Ok(job) = receiver.recv() {
                    job(&inventory);
                }
            })
            .expect("spawn policy workspace inventory worker");
        Self {
            sender: Mutex::new(sender),
        }
    }

    fn execute<R: Send + 'static>(&self, f: impl FnOnce(&Inventory) -> R + Send + 'static) -> R {
        let (reply_tx, reply_rx) = mpsc::sync_channel::<Result<R, Box<dyn Any + Send>>>(1);
        let job: InventoryJob = Box::new(move |inventory| {
            let outcome = catch_unwind(AssertUnwindSafe(|| f(inventory)));
            let _ = reply_tx.send(outcome);
        });
        {
            let guard = self.sender.lock().expect("inventory worker sender lock");
            guard
                .send(job)
                .expect("send job to policy workspace inventory worker");
        }
        match reply_rx
            .recv()
            .expect("receive result from policy workspace inventory worker")
        {
            Ok(value) => value,
            Err(payload) => resume_unwind(payload),
        }
    }
}

pub(super) fn find_policy_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    let root_policy = root.join("ecs-policy.ron");
    if root_policy.exists() {
        files.push(root_policy);
    }
    for directory in ["crates", "examples", "website", "patches", "scripts"] {
        let path = root.join(directory);
        if path.is_dir() {
            collect_policy_files(&path, &mut files)?;
        }
    }
    files.sort();
    Ok(files)
}

fn collect_policy_files(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("{}: {error}", directory.display())),
    };
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if kind.is_dir() {
            if matches!(
                path.file_name().and_then(|name| name.to_str()),
                Some(
                    "target"
                        | "node_modules"
                        | ".git"
                        | ".worktrees"
                        | "dist"
                        | ".vmux"
                        | ".build-tools"
                )
            ) {
                continue;
            }
            collect_policy_files(&path, files)?;
        } else if path
            .file_name()
            .is_some_and(|name| name == "ecs-policy.ron")
        {
            files.push(path);
        }
    }
    Ok(())
}

impl Inventory {
    pub(super) fn with_workspace<R: Send + 'static>(
        f: impl FnOnce(&Self) -> R + Send + 'static,
    ) -> R {
        WORKSPACE_INVENTORY
            .get_or_init(|| WorkspaceInventoryWorker::start(Workspace::root()))
            .execute(f)
    }

    pub(super) fn workspace(root: &Path) -> Self {
        let mut inventory = Self::default();
        for directory in ["crates", "examples", "website", "patches", "scripts"] {
            let path = root.join(directory);
            if path.is_dir() {
                inventory.walk(root, &path);
            }
        }
        inventory.resolve_usage();
        inventory
    }

    fn walk(&mut self, root: &Path, directory: &Path) {
        let mut paths = Vec::new();
        for item in fs::read_dir(directory).expect("ownership source directory") {
            paths.push(item.expect("ownership directory entry").path());
        }
        paths.sort_by_key(|path| {
            let order = match path.file_name().and_then(|name| name.to_str()) {
                Some("lib.rs" | "mod.rs") => 0,
                Some("main.rs") => 1,
                _ if path.is_dir() => 3,
                _ => 2,
            };
            (order, path.clone())
        });
        for path in paths {
            if path.is_dir() {
                if matches!(
                    path.file_name().and_then(|name| name.to_str()),
                    Some(
                        "target"
                            | "node_modules"
                            | ".git"
                            | ".worktrees"
                            | "dist"
                            | ".vmux"
                            | ".build-tools"
                    )
                ) {
                    continue;
                }
                self.walk(root, &path);
            } else if path.extension().and_then(|name| name.to_str()) == Some("rs")
                && InputOwner::from((CurrentCompilerInputs::default().0, path.as_path()))
                    .0
                    .is_none()
            {
                let relative = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .expect("UTF-8 source path");
                let source = fs::read_to_string(&path).expect("read ownership source");
                self.source(relative, &source);
            }
        }
    }

    pub(super) fn fixture(source: &str) -> Self {
        let mut inventory = Self::default();
        inventory.source("fixture.rs", source);
        inventory.resolve_usage();
        inventory
    }

    pub(super) fn source(&mut self, path: &str, source: &str) {
        self.lookup_ready = false;
        self.clear_caches();
        self.generated_collisions.clear();
        self.sources.insert(path.into(), source.into());
        if !path.ends_with(".rs") {
            return;
        }
        let namespace = self.namespace(path, &[]).0;
        if let Some(root) = namespace.split("::").next() {
            self.roots.insert(root.to_string());
            self.imports.entry(root.to_string()).or_default();
        }
        let file = match self.parsed.get(path) {
            Some((cached, file)) if cached == source => Rc::clone(file),
            _ => {
                let file = Rc::new(
                    syn::parse_file(source).unwrap_or_else(|error| panic!("{path}: {error}")),
                );
                self.parsed
                    .insert(path.into(), (source.into(), Rc::clone(&file)));
                file
            }
        };
        let mut usage = Usage {
            testing: path.contains("/tests/"),
            namespace: self.namespace(path, &[]).0,
            ..Usage::default()
        };
        usage.visit_file(&file);
        self.usage.insert(path.to_string(), usage);
        Declarations {
            path,
            scope: Vec::new(),
            inventory: self,
            production: true,
        }
        .visit_file(&file);
        self.root_namespaces.get_mut().clear();
        self.root_modules.get_mut().clear();
        self.exported_binding_cache.get_mut().clear();
        self.root_declarations.get_mut().clear();
    }

    fn rebuild_module_or_alias_names(&mut self) {
        self.module_or_alias_names.clear();
        self.function_or_alias_names.clear();
        for imports in self.imports.values() {
            for name in &imports.modules {
                self.module_or_alias_names.insert(name.clone());
            }
            for name in imports.aliases.keys() {
                self.module_or_alias_names.insert(name.clone());
                self.function_or_alias_names.insert(name.clone());
            }
        }
        for entry in self.entries.values() {
            if matches!(entry.kind, Kind::Function) {
                self.function_or_alias_names.insert(entry.name.clone());
            }
        }
    }

    fn clear_caches(&mut self) {
        self.local_bindings.get_mut().clear();
        self.root_bindings.get_mut().clear();
        self.root_namespaces.get_mut().clear();
        self.root_modules.get_mut().clear();
        self.exported_binding_cache.get_mut().clear();
        self.root_declarations.get_mut().clear();
        self.framework_handle_cache.get_mut().clear();
        self.function_reference_cache.get_mut().clear();
        *self.shadowed_roots.get_mut() = None;
    }

    pub(super) fn namespace(&self, path: &str, scope: &[String]) -> Namespace {
        let original = Namespace::of(path, scope);
        let Some(candidates) = self
            .resolved_namespaces
            .get(path)
            .or_else(|| self.module_namespaces.get(path))
        else {
            return original;
        };
        if candidates.len() != 1 {
            return original;
        }
        let root = Namespace::of(path, &[]).0;
        let suffix = original.0.strip_prefix(&root).unwrap();
        Namespace(format!("{}{suffix}", candidates.first().unwrap()))
    }

    pub(super) fn key(&self, suffix: &str) -> String {
        self.entries
            .keys()
            .find(|key| key.ends_with(suffix))
            .expect("fixture declaration")
            .clone()
    }

    pub(super) fn resolve_usage(&mut self) {
        self.root_namespaces.get_mut().clear();
        self.root_modules.get_mut().clear();
        self.exported_binding_cache.get_mut().clear();
        self.root_declarations.get_mut().clear();
        if self.usage.iter().any(|(path, usage)| {
            path.ends_with(".rs") && usage.namespace != self.namespace(path, &[]).0
        }) {
            let sources = mem::take(&mut self.sources);
            let mut bindings = mem::take(&mut self.module_namespaces);
            for _ in 0..=sources.len() {
                let mut inventory = Self {
                    parsed: mem::take(&mut self.parsed),
                    resolved_namespaces: bindings.clone(),
                    ..Default::default()
                };
                for (path, source) in &sources {
                    inventory.source(path, source);
                }
                let stable = inventory.module_namespaces == bindings;
                bindings = inventory.module_namespaces.clone();
                *self = inventory;
                if stable {
                    break;
                }
            }
        }
        self.lookup_ready = true;
        self.clear_caches();
        self.rebuild_module_or_alias_names();
        self.check_generated_query_collisions();

        let mut registered = BTreeSet::new();
        for usage in self.usage.values() {
            for symbol in &usage.systems {
                if let Some(entry) = self.resolve_function(symbol, &mut BTreeSet::new())
                    && entry.production
                {
                    registered.insert(entry.key.clone());
                }
            }
        }
        let mut verified_configure_owners = BTreeSet::new();
        for entry in self.entries.values() {
            if !entry.production || !matches!(entry.kind, Kind::Struct) {
                continue;
            }
            match self.plugin_macro_configure(entry) {
                Some(PluginConfigure::Method) => {
                    verified_configure_owners.insert((entry.namespace.clone(), entry.name.clone()));
                }
                Some(PluginConfigure::Function(path)) => {
                    if let Some(target) =
                        self.function_reference(&entry.namespace, &path, &mut BTreeSet::new())
                        && target.production
                    {
                        verified_configure_owners
                            .insert((target.namespace.clone(), format!("fn:{}", target.name)));
                    }
                }
                None => {}
            }
        }
        for usage in self.usage.values() {
            for (owner_key, symbols) in &usage.configure_systems {
                if !verified_configure_owners.contains(owner_key) {
                    continue;
                }
                for symbol in symbols {
                    if let Some(entry) = self.resolve_function(symbol, &mut BTreeSet::new())
                        && entry.production
                    {
                        registered.insert(entry.key.clone());
                    }
                }
            }
        }
        self.registered_keys = registered;
    }

    fn check_generated_query_collisions(&mut self) {
        self.generated_collisions.clear();
        let mut parents = Vec::new();
        for entry in self.entries.values() {
            if !matches!(entry.kind, Kind::Struct) {
                continue;
            }
            for path in &entry.derive_paths {
                if self
                    .framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                    .as_deref()
                    == Some("QueryData")
                {
                    parents.push(entry.key.clone());
                    break;
                }
            }
        }
        for key in parents {
            let parent = &self.entries[&key];
            let Some(mutable) = parent.query_options else {
                continue;
            };
            let mut variants = vec![format!("{}Item", parent.name)];
            if mutable {
                variants.push(format!("{}ReadOnly", parent.name));
                variants.push(format!("{}ReadOnlyItem", parent.name));
            }
            for name in variants {
                let symbol = format!("{}::{name}", parent.namespace);
                if self
                    .symbols
                    .get(&symbol)
                    .is_some_and(|entries| !entries.is_empty())
                {
                    self.generated_collisions.insert(symbol);
                }
            }
        }
    }

    fn plugin_macro_configure(&self, entry: &Declaration) -> Option<PluginConfigure> {
        let Some(Item::Struct(item)) = &entry.syntax else {
            return None;
        };
        let expected = "crates/sdk/vmux_macro/src/lib.rs||fn:plugin";
        for meta in Declarations::metadata(&item.attrs, true) {
            let path = format_path(meta.path());
            let is_plugin_macro = self
                .function_reference(&entry.namespace, &path, &mut BTreeSet::new())
                .is_some_and(|attr| attr.key == expected && attr.is_proc_macro_attribute);
            if !is_plugin_macro {
                continue;
            }
            let Meta::List(list) = meta else {
                continue;
            };
            let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
            let Ok(items) = parser.parse2(list.tokens) else {
                continue;
            };
            for item in items {
                match item {
                    Meta::Path(path) if path.is_ident("configure") => {
                        return Some(PluginConfigure::Method);
                    }
                    Meta::NameValue(value) if value.path.is_ident("configure") => {
                        if let Expr::Path(path) = value.value {
                            return Some(PluginConfigure::Function(format_path(&path.path)));
                        }
                    }
                    _ => {}
                }
            }
        }
        None
    }

    pub(super) fn audit_workspace_shape(&self) -> Vec<String> {
        let mut errors = Vec::new();
        for entry in self.entries.values() {
            if entry.path.starts_with("patches/") || !entry.shape_source() {
                continue;
            }
            if entry.renderer
                && !self.registered_keys.contains(&entry.key)
                && entry.contract_paths.iter().any(|path| {
                    self.framework_handle(&entry.namespace, path, &mut BTreeSet::new())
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
                            self.framework_handle(&entry.namespace, path, &mut BTreeSet::new())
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
        for symbol in &self.generated_collisions {
            errors.push(format!(
                "generated QueryData identity collides with a source declaration: {symbol}"
            ));
        }
        errors
    }
}

impl Namespace {
    pub(super) fn of(path: &str, scope: &[String]) -> Self {
        let parts = path.split('/').collect::<Vec<_>>();
        let mut module = Vec::new();
        if let Some(source) = parts.iter().position(|part| *part == "src") {
            let package = if parts[0] == "crates" {
                parts[2]
            } else if source > 0 {
                parts[source - 1]
            } else {
                parts[0]
            };
            let package = if package == "website" {
                "vmux_website"
            } else {
                package
            };
            let mut package = package.split("-0.").next().unwrap().replace('-', "_");
            if parts[source + 1..] == ["main.rs"] {
                package.push_str("__bin");
            } else if parts.get(source + 1) == Some(&"bin")
                && let Some(binary) = parts.get(source + 2)
            {
                package.push_str("__bin_");
                package.push_str(binary.trim_end_matches(".rs"));
            }
            module.push(package);
            let start = if parts.get(source + 1) == Some(&"bin") {
                source + 3
            } else {
                source + 1
            };
            for part in &parts[start..] {
                let name = part.trim_end_matches(".rs");
                if !matches!(name, "lib" | "main" | "mod") {
                    module.push(name.into());
                }
            }
        } else {
            module.push(
                path.trim_end_matches(".rs")
                    .replace('/', "::")
                    .replace('-', "_"),
            );
        }
        for part in scope {
            if !part.starts_with("fn ") && !part.starts_with("impl ") {
                module.push(part.strip_prefix("r#").unwrap_or(part).to_string());
            }
        }
        Self(module.join("::"))
    }
}

impl Imports {
    pub(super) fn bind_alias(&mut self, name: String, target: String) {
        if self
            .aliases
            .get(&name)
            .is_some_and(|previous| *previous != target)
        {
            self.ambiguous.insert(name.clone());
        }
        self.aliases.insert(name, target);
    }

    pub(super) fn add_with_vis(&mut self, tree: &UseTree, prefix: &str, is_pub: bool) {
        match tree {
            UseTree::Path(path) => {
                let prefix = if prefix.is_empty() {
                    path.ident.unraw().to_string()
                } else {
                    format!("{prefix}::{}", path.ident.unraw())
                };
                self.add_with_vis(&path.tree, &prefix, is_pub);
            }
            UseTree::Name(name) => {
                if name.ident == "self" && !prefix.is_empty() {
                    let alias = prefix.rsplit("::").next().unwrap().to_string();
                    self.bind_alias(alias.clone(), prefix.to_string());
                    if is_pub {
                        self.pub_aliases.insert(alias, prefix.to_string());
                    }
                    return;
                }
                let target = if prefix.is_empty() {
                    name.ident.unraw().to_string()
                } else {
                    format!("{prefix}::{}", name.ident.unraw())
                };
                let alias = name.ident.unraw().to_string();
                self.bind_alias(alias.clone(), target.clone());
                if is_pub {
                    self.pub_aliases.insert(alias, target);
                }
            }
            UseTree::Rename(name) => {
                let target = if name.ident == "self" && !prefix.is_empty() {
                    prefix.to_string()
                } else if prefix.is_empty() {
                    name.ident.unraw().to_string()
                } else {
                    format!("{prefix}::{}", name.ident.unraw())
                };
                let alias = name.rename.unraw().to_string();
                self.bind_alias(alias.clone(), target.clone());
                if is_pub {
                    self.pub_aliases.insert(alias, target);
                }
            }
            UseTree::Glob(_) => {
                self.globs.insert(prefix.into());
                if is_pub {
                    self.pub_globs.insert(prefix.into());
                }
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.add_with_vis(item, prefix, is_pub);
                }
            }
        }
    }
}
