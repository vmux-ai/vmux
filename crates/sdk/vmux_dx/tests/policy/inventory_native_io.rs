use super::*;
use std::collections::{BTreeMap, BTreeSet};
use syn::Item;

impl Inventory {
    pub(super) fn is_external_io_handle_path(resolved: &str) -> bool {
        const EXACT: &[&str] = &[
            "std::fs::File",
            "std::fs::ReadDir",
            "std::fs::DirEntry",
            "std::fs::FileType",
            "std::fs::Metadata",
            "std::io::BufReader",
            "std::io::BufWriter",
            "std::io::Stdin",
            "std::io::Stdout",
            "std::io::Stderr",
            "std::io::PipeReader",
            "std::io::PipeWriter",
            "std::io::Result",
            "std::io::Error",
            "std::process::Child",
            "std::process::ChildStdin",
            "std::process::ChildStdout",
            "std::process::ChildStderr",
            "std::process::Command",
            "std::net::TcpStream",
            "std::net::TcpListener",
            "std::net::UdpSocket",
            "std::os::unix::net::UnixStream",
            "std::os::unix::net::UnixListener",
            "std::os::unix::net::UnixDatagram",
            "std::os::fd::OwnedFd",
            "std::os::fd::RawFd",
            "std::os::unix::io::OwnedFd",
            "std::os::unix::io::RawFd",
            "std::sync::mpsc::Sender",
            "std::sync::mpsc::Receiver",
            "std::sync::mpsc::SyncSender",
            "std::thread::JoinHandle",
            "tokio::runtime::Runtime",
            "tokio::runtime::Handle",
            "tokio::task::JoinHandle",
            "tokio::task::AbortHandle",
            "tokio::task::JoinSet",
            "tokio::sync::mpsc::Sender",
            "tokio::sync::mpsc::Receiver",
            "tokio::sync::mpsc::UnboundedSender",
            "tokio::sync::mpsc::UnboundedReceiver",
            "tokio::sync::oneshot::Sender",
            "tokio::sync::oneshot::Receiver",
            "tokio::sync::watch::Sender",
            "tokio::sync::watch::Receiver",
            "tokio::sync::broadcast::Sender",
            "tokio::sync::broadcast::Receiver",
            "tokio::sync::Notify",
            "tokio::sync::Semaphore",
            "tokio::sync::Mutex",
            "tokio::sync::RwLock",
            "tokio::sync::OwnedSemaphorePermit",
            "tokio::net::TcpStream",
            "tokio::net::TcpListener",
            "tokio::net::UdpSocket",
            "tokio::net::UnixStream",
            "tokio::net::UnixListener",
            "tokio::process::Child",
            "tokio::process::ChildStdin",
            "tokio::process::ChildStdout",
            "tokio::process::ChildStderr",
            "tokio::process::Command",
            "tokio::io::BufReader",
            "tokio::io::BufWriter",
            "tokio::io::ReadHalf",
            "tokio::io::WriteHalf",
            "tokio::fs::File",
            "tokio::time::Interval",
            "tokio_util::sync::CancellationToken",
        ];
        if EXACT.contains(&resolved) {
            return true;
        }
        const PREFIXES: &[&str] = &[
            "async_io::",
            "socket2::",
            "libc::",
            "nix::",
            "rustix::",
            "signal_hook::",
            "crossbeam_channel::",
            "async_channel::",
            "flume::",
            "quinn::",
            "rustls::",
            "rcgen::",
            "rusqlite::",
            "reqwest::",
            "hyper::",
            "tokio_tungstenite::",
            "tungstenite::",
            "taffy::",
            "syntect::",
            "portable_pty::",
            "alacritty_terminal::",
            "vte::",
            "objc2::",
            "objc2_app_kit::",
            "objc2_foundation::",
            "objc2_core_foundation::",
            "objc2_av_foundation::",
            "objc2_screen_capture_kit::",
            "objc2_user_notifications::",
            "objc2_ui_kit::",
            "objc2_core_media::",
            "objc2_core_video::",
            "core_foundation::",
            "core_graphics::",
            "core_video::",
            "security_framework::",
            "block2::",
            "dispatch2::",
            "tempfile::",
            "notify::",
            "arboard::",
            "ring::",
            "ed25519_dalek::",
            "aes_gcm::",
            "argon2::",
            "hkdf::",
            "zip::",
            "tar::",
            "flate2::",
            "cef::",
            "winit::",
            "lsp_types::",
            "ropey::",
            "git2::",
            "tree_sitter::",
            "pulldown_cmark::",
            "ureq::",
            "wry::",
            "sysinfo::",
            "zeroize::",
            "polling::",
            "web_sys::",
            "js_sys::",
            "wasm_bindgen::",
            "image::",
            "fontdue::",
            "agent_client_protocol::",
            "async_lock::",
        ];
        PREFIXES.iter().any(|prefix| resolved.starts_with(prefix))
    }

    pub(super) fn automatic_native_io_adapter(&self, entry: &Declaration) -> bool {
        if !entry.production {
            return false;
        }
        self.ensure_native_io_adapters();
        self.native_io_adapters
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    pub(super) fn is_external_io_call_path(resolved: &str) -> bool {
        if Self::is_external_io_handle_path(resolved)
            || resolved
                .rsplit_once("::")
                .is_some_and(|(prefix, _)| Self::is_external_io_handle_path(prefix))
        {
            return true;
        }
        matches!(
            resolved,
            "std::fs::read"
                | "std::fs::read_to_string"
                | "std::fs::write"
                | "std::fs::read_dir"
                | "std::fs::create_dir"
                | "std::fs::create_dir_all"
                | "std::fs::remove_file"
                | "std::fs::remove_dir"
                | "std::fs::remove_dir_all"
                | "std::fs::rename"
                | "std::fs::copy"
                | "std::fs::metadata"
                | "std::fs::symlink_metadata"
                | "std::fs::read_link"
                | "std::fs::canonicalize"
                | "std::fs::hard_link"
                | "std::fs::set_permissions"
                | "std::env::var"
                | "std::env::var_os"
                | "std::env::vars"
                | "std::env::vars_os"
                | "std::env::current_dir"
                | "std::env::current_exe"
                | "std::thread::spawn"
                | "std::thread::park_timeout"
                | "std::thread::Builder::new"
                | "tokio::spawn"
                | "tokio::task::spawn"
                | "tokio::task::spawn_blocking"
                | "tokio::fs::read"
                | "tokio::fs::read_to_string"
                | "tokio::fs::write"
                | "tokio::fs::read_dir"
                | "tokio::fs::create_dir_all"
                | "tokio::fs::remove_file"
                | "tokio::fs::remove_dir_all"
                | "tokio::fs::rename"
                | "tokio::fs::metadata"
                | "tokio::fs::File::open"
                | "tokio::fs::File::create"
                | "std::fs::OpenOptions::new"
                | "std::sync::mpsc::channel"
                | "std::sync::mpsc::sync_channel"
                | "tokio::sync::mpsc::channel"
                | "tokio::sync::mpsc::unbounded_channel"
                | "tokio::sync::oneshot::channel"
                | "tokio::sync::watch::channel"
                | "tokio::sync::broadcast::channel"
        )
    }

    pub(super) fn native_io_adapter_shape(&self, entry: &Declaration) -> bool {
        if !entry.production
            || !matches!(entry.kind, Kind::Struct | Kind::Enum)
            || entry.ecs
            || entry.plugin
            || entry.local
            || entry.opaque
            || entry.projection
            || entry.bundle_derive.is_some()
            || entry.query_derive.is_some()
            || self.has_bevy_runtime_access(entry)
            || self.manifest_source(entry)
            || self.typed_page(entry)
            || self.host_page_marker(entry)
            || self.store_schema(entry)
        {
            return false;
        }
        if matches!(entry.kind, Kind::Enum)
            && (entry
                .enum_shape
                .as_ref()
                .is_some_and(|shape| shape.component || shape.signal)
                || self.enum_job(entry))
        {
            return false;
        }
        for implementation in self.implementations(entry) {
            if !implementation.production {
                continue;
            }
            if implementation.plugin
                || implementation.local
                || implementation.opaque
                || self.has_bevy_runtime_access(implementation)
            {
                return false;
            }
            if let Some(tr) = implementation.implemented_trait.as_deref() {
                let tail = tr.rsplit("::").next().unwrap_or(tr);
                if matches!(
                    tail,
                    "Plugin" | "FeatureManifestSource" | "LateLintPass" | "Job" | "Command"
                ) {
                    return false;
                }
            }
        }
        true
    }

    #[inline(never)]
    pub(super) fn ensure_native_io_adapters(&self) {
        if self.native_io_adapters.borrow().is_some() {
            return;
        }
        self.ensure_drop_guards();
        let mut io_aliases: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (ns, imports) in &self.imports {
            for (alias, target) in &imports.aliases {
                let first = target.split("::").next().unwrap_or("");
                if first == "std"
                    || first == "tokio"
                    || first == "tokio_util"
                    || Self::is_external_io_handle_path(&format!("{first}::"))
                {
                    io_aliases
                        .entry(ns.as_str())
                        .or_default()
                        .insert(alias.as_str());
                }
            }
        }
        let mut candidates = BTreeSet::new();
        let mut candidate_names = BTreeSet::new();
        let mut wrapper_pool = Vec::new();
        for entry in self.entries.values() {
            if entry.production
                && matches!(entry.kind, Kind::Function)
                && !entry.ecs
                && !entry.plugin
                && !entry.local
                && !entry.opaque
                && !entry.projection
                && !entry.renderer
                && !self.registered_keys.contains(&entry.key)
                && !self.has_bevy_runtime_access(entry)
                && entry.reference_paths.iter().any(|path| {
                    let first = path.split("::").next().unwrap_or("");
                    let plausible = first == "std"
                        || first == "tokio"
                        || first == "tokio_util"
                        || Self::is_external_io_handle_path(&format!("{first}::"))
                        || io_aliases
                            .get(entry.namespace.as_str())
                            .is_some_and(|set| set.contains(first));
                    plausible
                        && self
                            .external_path(&entry.namespace, path, &mut BTreeSet::new())
                            .is_some_and(|resolved| Self::is_external_io_call_path(&resolved))
                })
            {
                candidates.insert(entry.key.clone());
                candidate_names.insert(entry.name.clone());
                continue;
            }
            if entry.production
                && matches!(entry.kind, Kind::Macro)
                && let Some((macro_path, _)) = &entry.native_class
                && self
                    .external_path(&entry.namespace, macro_path, &mut BTreeSet::new())
                    .as_deref()
                    == Some("objc2::define_class")
            {
                candidates.insert(entry.key.clone());
                candidate_names.insert(entry.name.clone());
                continue;
            }
            if !self.native_io_adapter_shape(entry) {
                continue;
            }
            let has_io_field = entry.field_paths.iter().any(|path| {
                self.external_path(&entry.namespace, path, &mut BTreeSet::new())
                    .is_some_and(|resolved| Self::is_external_io_handle_path(&resolved))
            });
            let has_io_impl = !has_io_field
                && self.implementations(entry).into_iter().any(|imp| {
                    imp.production
                        && imp.reference_paths.iter().any(|path| {
                            let first = path.split("::").next().unwrap_or("");
                            let plausible = first == "std"
                                || first == "tokio"
                                || first == "tokio_util"
                                || Self::is_external_io_handle_path(&format!("{first}::"))
                                || io_aliases
                                    .get(imp.namespace.as_str())
                                    .is_some_and(|set| set.contains(first));
                            if !plausible {
                                return false;
                            }
                            self.external_path(&imp.namespace, path, &mut BTreeSet::new())
                                .is_some_and(|resolved| Self::is_external_io_call_path(&resolved))
                        })
                });
            if has_io_field || has_io_impl {
                candidates.insert(entry.key.clone());
                candidate_names.insert(entry.name.clone());
            } else {
                wrapper_pool.push(entry.key.clone());
            }
        }
        {
            let guards = self.drop_guards.borrow();
            let mut inner_keys = candidates.clone();
            if let Some(guard_keys) = guards.as_ref() {
                inner_keys.extend(guard_keys.iter().cloned());
            }
            let mut inner_names: BTreeSet<String> = inner_keys
                .iter()
                .filter_map(|key| self.entries.get(key).map(|e| e.name.clone()))
                .collect();
            loop {
                let before = candidates.len();
                for key in &wrapper_pool {
                    if candidates.contains(key) {
                        continue;
                    }
                    let entry = &self.entries[key];
                    let wraps_io = entry.field_paths.iter().any(|path| {
                        path.split("::")
                            .any(|segment| inner_names.contains(segment))
                            && self
                                .resolve_path_or_prefix(&entry.namespace, path)
                                .is_some_and(|target| inner_keys.contains(&target.key))
                    });
                    if wraps_io {
                        candidates.insert(key.clone());
                        candidate_names.insert(entry.name.clone());
                        inner_keys.insert(key.clone());
                        inner_names.insert(entry.name.clone());
                    }
                }
                if candidates.len() == before {
                    break;
                }
            }
        }
        let mut proved = BTreeSet::new();
        let mut queue = Vec::new();
        if !candidates.is_empty() {
            loop {
                let before = candidate_names.len();
                for imports in self.imports.values() {
                    for (alias, target) in &imports.aliases {
                        if candidate_names.contains(target.rsplit("::").next().unwrap_or(target)) {
                            candidate_names.insert(alias.clone());
                        }
                    }
                }
                if candidate_names.len() == before {
                    break;
                }
            }
            self.ensure_job_adapters();
            self.ensure_ecs_commands();
            self.ensure_renderer_graph();
            self.ensure_stateless_adapters();
            self.ensure_value_handles();
            let jobs = self.job_adapters.borrow();
            let cmds = self.ecs_commands.borrow();
            let renderers = self.renderer_graph.borrow();
            let adapters = self.stateless_adapters.borrow();
            let handles = self.value_handles.borrow();
            let guards = self.drop_guards.borrow();
            for owner in self.entries.values() {
                if !owner.production || owner.local || owner.opaque {
                    continue;
                }
                let valid_root =
                    (owner.ecs || owner.bundle_derive.is_some() || owner.query_derive.is_some())
                        && self.used(owner)
                        || matches!(owner.kind, Kind::Function) && self.registered(owner)
                        || self.automatic_binary_entrypoint(owner)
                        || self.automatic_pre_world_boundary(owner)
                        || jobs.as_ref().is_some_and(|keys| keys.contains(&owner.key))
                        || cmds.as_ref().is_some_and(|keys| keys.contains(&owner.key))
                        || renderers.as_ref().is_some_and(|(roots, helpers)| {
                            roots.contains(&owner.key) || helpers.contains(&owner.key)
                        })
                        || adapters
                            .as_ref()
                            .is_some_and(|keys| keys.contains(&owner.key))
                        || handles
                            .as_ref()
                            .is_some_and(|keys| keys.contains(&owner.key))
                        || guards
                            .as_ref()
                            .is_some_and(|keys| keys.contains(&owner.key));
                if !valid_root {
                    continue;
                }
                let mut sources = vec![owner];
                if matches!(owner.kind, Kind::Struct | Kind::Enum) {
                    for implementation in self.implementations(owner) {
                        if implementation.production {
                            sources.push(implementation);
                        }
                    }
                }
                for source in sources {
                    for path in source
                        .field_paths
                        .iter()
                        .chain(source.reference_paths.iter())
                    {
                        if !path
                            .split("::")
                            .any(|segment| candidate_names.contains(segment))
                        {
                            continue;
                        }
                        let Some(target) = self
                            .resolve_path_or_prefix(&source.namespace, path)
                            .or_else(|| {
                                self.function_reference(
                                    &source.namespace,
                                    path,
                                    &mut BTreeSet::new(),
                                )
                            })
                            .or_else(|| {
                                self.resolve_direct_import_function(&source.namespace, path)
                            })
                            .or_else(|| self.resolve_direct_import_symbol(&source.namespace, path))
                        else {
                            continue;
                        };
                        if candidates.contains(&target.key) && proved.insert(target.key.clone()) {
                            queue.push(target.key.clone());
                        }
                    }
                }
            }
            for entry in self.entries.values() {
                if candidates.contains(&entry.key)
                    && matches!(entry.kind, Kind::Macro)
                    && let Some((_, ivars)) = &entry.native_class
                {
                    let mut ivar_paths = BTreeSet::new();
                    Self::collect_non_collection_types(ivars, &mut ivar_paths);
                    let valid = ivar_paths.is_empty()
                        || ivar_paths.iter().any(|ivar| {
                            self.resolve(&entry.namespace, ivar, &mut BTreeSet::new())
                                .is_some_and(|t| {
                                    proved.contains(&t.key)
                                        || guards.as_ref().is_some_and(|g| g.contains(&t.key))
                                        || handles.as_ref().is_some_and(|h| h.contains(&t.key))
                                        || adapters.as_ref().is_some_and(|a| a.contains(&t.key))
                                        || self.used(t)
                                })
                        });
                    if valid && proved.insert(entry.key.clone()) {
                        queue.push(entry.key.clone());
                    }
                }
            }
            drop(jobs);
            drop(cmds);
            drop(renderers);
            drop(adapters);
            drop(handles);
            drop(guards);
            while let Some(owner_key) = queue.pop() {
                let owner = &self.entries[&owner_key];
                let mut sources = vec![owner];
                for implementation in self.implementations(owner) {
                    if implementation.production {
                        sources.push(implementation);
                    }
                }
                for source in sources {
                    for path in source
                        .field_paths
                        .iter()
                        .chain(source.reference_paths.iter())
                    {
                        if !path
                            .split("::")
                            .any(|segment| candidate_names.contains(segment))
                        {
                            continue;
                        }
                        let Some(target) = self.resolve_path_or_prefix(&source.namespace, path)
                        else {
                            continue;
                        };
                        if candidates.contains(&target.key) && proved.insert(target.key.clone()) {
                            queue.push(target.key.clone());
                        }
                    }
                }
            }
            let mut finalized = proved.clone();
            for key in &proved {
                let entry = &self.entries[key];
                for path in &entry.field_paths {
                    if let Some(target) = self.resolve(&entry.namespace, path, &mut BTreeSet::new())
                        && target.key != entry.key
                        && target.production
                        && target.path == entry.path
                        && matches!(target.kind, Kind::Struct)
                        && matches!(&target.syntax, Some(Item::Struct(s)) if matches!(s.vis, syn::Visibility::Inherited))
                        && !target.ecs
                        && !target.plugin
                        && !target.local
                        && !target.dynamic
                        && !target.opaque
                        && !target.projection
                        && !self.has_bevy_runtime_access(target)
                        && !self.renderer_helper_forbidden_field(target)
                        && self.value_impls_clean(target)
                    {
                        finalized.insert(target.key.clone());
                        for imp in self.implementations(target) {
                            if imp.production {
                                finalized.insert(imp.key.clone());
                            }
                        }
                    }
                }
                for implementation in self.implementations(entry) {
                    if implementation.production {
                        finalized.insert(implementation.key.clone());
                    }
                }
            }
            proved = finalized;
        }
        *self.native_io_adapters.borrow_mut() = Some(proved);
    }
}
