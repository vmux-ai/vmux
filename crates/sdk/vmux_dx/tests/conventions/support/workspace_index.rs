use std::any::Any;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, mpsc};
use std::thread;

use syn::File;

use super::ast::crate_dir_of;
use super::git::{
    list_base_crate_tree, list_renames_since_base, read_git_blob, read_git_blobs_batch,
    resolve_merge_base,
};
use crate::Workspace;
use crate::compiler_inputs::{CompilerInputs, CurrentCompilerInputs, InputOwner};

static WORKSPACE_INDEX: OnceLock<WorkspaceIndex> = OnceLock::new();

pub(crate) fn workspace_index() -> &'static WorkspaceIndex {
    WORKSPACE_INDEX.get_or_init(WorkspaceIndex::build)
}

pub(crate) struct WorkspaceRustFile {
    pub(crate) rel_path: String,
    pub(crate) abs_path: PathBuf,
    pub(crate) source: String,
    pub(crate) crate_root: String,
    pub(crate) is_in_crates: bool,
    pub(crate) is_sdk: bool,
    pub(crate) is_product: bool,
    pub(crate) is_production_source: bool,
    pub(crate) is_production_build_script: bool,
    pub(crate) is_audited_file_size: bool,
    pub(crate) is_compiler_input: bool,
}

pub(crate) struct WorkspaceManifest {
    pub(crate) rel_path: String,
    pub(crate) crate_root: String,
    pub(crate) raw: String,
    pub(crate) table: toml::Table,
    pub(crate) package_name: Option<String>,
    pub(crate) is_sdk: bool,
    pub(crate) is_product: bool,
    pub(crate) is_lints: bool,
}

pub(crate) struct ParsedRustFile<'a> {
    pub(crate) meta: &'a WorkspaceRustFile,
    pub(crate) parsed: Result<&'a File, &'a str>,
}

pub(crate) struct ParsedWorkspace<'a> {
    files: &'a [ParsedRustFile<'a>],
}

impl<'a> ParsedWorkspace<'a> {
    pub(crate) fn all_files(&self) -> &'a [ParsedRustFile<'a>] {
        self.files
    }

    pub(crate) fn production_files(
        &self,
    ) -> impl Iterator<Item = (&'a WorkspaceRustFile, &'a File)> {
        self.files.iter().filter_map(|entry| {
            if !entry.meta.is_production_source {
                return None;
            }
            entry.parsed.ok().map(|file| (entry.meta, file))
        })
    }

    pub(crate) fn sdk_production_files(
        &self,
    ) -> impl Iterator<Item = (&'a WorkspaceRustFile, &'a File)> {
        self.production_files().filter(|(meta, _)| meta.is_sdk)
    }

    pub(crate) fn production_files_under(
        &self,
        prefix: &'a str,
    ) -> impl Iterator<Item = (&'a WorkspaceRustFile, &'a File)> {
        self.production_files()
            .filter(move |(meta, _)| meta.rel_path.starts_with(prefix))
    }

    pub(crate) fn walk_files(&self) -> impl Iterator<Item = &'a ParsedRustFile<'a>> {
        self.files
            .iter()
            .filter(|entry| !entry.meta.is_compiler_input)
    }

    pub(crate) fn crates_walk_files(&self) -> impl Iterator<Item = &'a ParsedRustFile<'a>> {
        self.files
            .iter()
            .filter(|entry| entry.meta.is_in_crates && !entry.meta.is_compiler_input)
    }
}

type AstJob = Box<dyn FnOnce(&ParsedWorkspace<'_>) + Send>;

struct AstWorker {
    sender: Mutex<mpsc::Sender<AstJob>>,
}

impl AstWorker {
    fn start(files: &'static [WorkspaceRustFile]) -> Self {
        let (sender, receiver) = mpsc::channel::<AstJob>();
        thread::Builder::new()
            .name("conventions-ast".to_string())
            .spawn(move || {
                let parsed_owned: Vec<Result<File, String>> = files
                    .iter()
                    .map(|meta| syn::parse_file(&meta.source).map_err(|err| err.to_string()))
                    .collect();
                let entries: Vec<ParsedRustFile<'_>> = files
                    .iter()
                    .zip(parsed_owned.iter())
                    .map(|(meta, parsed)| ParsedRustFile {
                        meta,
                        parsed: match parsed {
                            Ok(file) => Ok(file),
                            Err(err) => Err(err.as_str()),
                        },
                    })
                    .collect();
                let view = ParsedWorkspace { files: &entries };
                while let Ok(job) = receiver.recv() {
                    job(&view);
                }
            })
            .expect("spawn conventions AST worker thread");
        Self {
            sender: Mutex::new(sender),
        }
    }

    fn execute<R: Send + 'static>(
        &self,
        f: impl FnOnce(&ParsedWorkspace<'_>) -> R + Send + 'static,
    ) -> R {
        let (reply_tx, reply_rx) = mpsc::sync_channel::<Result<R, Box<dyn Any + Send>>>(1);
        let job: AstJob = Box::new(move |workspace| {
            let outcome = catch_unwind(AssertUnwindSafe(|| f(workspace)));
            let _ = reply_tx.send(outcome);
        });
        {
            let guard = self.sender.lock().expect("AST worker sender lock");
            guard.send(job).expect("send job to conventions AST worker");
        }
        match reply_rx
            .recv()
            .expect("receive result from conventions AST worker")
        {
            Ok(value) => value,
            Err(payload) => resume_unwind(payload),
        }
    }
}

pub(crate) struct WorkspaceIndex {
    root: PathBuf,
    rust_files: OnceLock<Vec<WorkspaceRustFile>>,
    manifests: OnceLock<Vec<WorkspaceManifest>>,
    ast_worker: OnceLock<AstWorker>,
    merge_base: OnceLock<String>,
    base_crate_tree: OnceLock<Vec<String>>,
    git_renames: OnceLock<BTreeMap<String, String>>,
    git_blobs: Mutex<HashMap<String, Option<String>>>,
}

impl WorkspaceIndex {
    fn build() -> Self {
        Self {
            root: Workspace::current().0,
            rust_files: OnceLock::new(),
            manifests: OnceLock::new(),
            ast_worker: OnceLock::new(),
            merge_base: OnceLock::new(),
            base_crate_tree: OnceLock::new(),
            git_renames: OnceLock::new(),
            git_blobs: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn rust_files(&'static self) -> &'static [WorkspaceRustFile] {
        self.rust_files
            .get_or_init(|| collect_rust_files(&self.root))
    }

    pub(crate) fn rust_source_by_rel(&'static self, rel: &str) -> Option<&'static str> {
        let files = self.rust_files();
        files
            .binary_search_by(|entry| entry.rel_path.as_str().cmp(rel))
            .ok()
            .map(|idx| files[idx].source.as_str())
    }

    pub(crate) fn base_crate_tree(&self) -> &[String] {
        self.base_crate_tree
            .get_or_init(|| list_base_crate_tree(&self.root, self.merge_base()))
    }

    pub(crate) fn git_renames(&self) -> &BTreeMap<String, String> {
        self.git_renames
            .get_or_init(|| list_renames_since_base(&self.root, self.merge_base()))
    }

    pub(crate) fn manifests(&self) -> &[WorkspaceManifest] {
        self.manifests.get_or_init(|| collect_manifests(&self.root))
    }

    pub(crate) fn with_parsed_files<R: Send + 'static>(
        &'static self,
        f: impl FnOnce(&ParsedWorkspace<'_>) -> R + Send + 'static,
    ) -> R {
        let worker = self
            .ast_worker
            .get_or_init(|| AstWorker::start(self.rust_files()));
        worker.execute(f)
    }

    pub(crate) fn merge_base(&self) -> &str {
        self.merge_base
            .get_or_init(|| resolve_merge_base(&self.root))
    }

    pub(crate) fn load_base_file(&self, rel: &str) -> Option<String> {
        {
            let cache = self.git_blobs.lock().expect("git_blobs lock");
            if let Some(cached) = cache.get(rel) {
                return cached.clone();
            }
        }
        let loaded = read_git_blob(&self.root, self.merge_base(), rel);
        let mut cache = self.git_blobs.lock().expect("git_blobs lock");
        cache.insert(rel.to_string(), loaded.clone());
        loaded
    }

    pub(crate) fn load_base_files_batch(&self, rels: &[String]) -> BTreeMap<String, String> {
        let mut result = BTreeMap::new();
        let mut missing = Vec::new();
        {
            let cache = self.git_blobs.lock().expect("git_blobs lock");
            for rel in rels {
                if let Some(cached) = cache.get(rel) {
                    if let Some(content) = cached {
                        result.insert(rel.clone(), content.clone());
                    }
                } else {
                    missing.push(rel.clone());
                }
            }
        }
        if missing.is_empty() {
            return result;
        }
        let fetched = read_git_blobs_batch(&self.root, self.merge_base(), &missing);
        let mut cache = self.git_blobs.lock().expect("git_blobs lock");
        for rel in missing {
            let content = fetched.get(&rel).cloned();
            if let Some(text) = &content {
                result.insert(rel.clone(), text.clone());
            }
            cache.insert(rel, content);
        }
        result
    }
}

fn collect_rust_files(root: &Path) -> Vec<WorkspaceRustFile> {
    let compiler_inputs = CurrentCompilerInputs::default().0;
    let mut files = Vec::new();
    for subdir in ["crates", "website"] {
        let dir = root.join(subdir);
        if dir.is_dir() {
            walk_rs_dir(&dir, root, compiler_inputs, &mut files);
        }
    }
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    files
}

fn walk_rs_dir(
    dir: &Path,
    root: &Path,
    compiler_inputs: &CompilerInputs,
    out: &mut Vec<WorkspaceRustFile>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if name == "target" {
                continue;
            }
            walk_rs_dir(&path, root, compiler_inputs, out);
            continue;
        }
        if !name.ends_with(".rs") {
            continue;
        }
        let Ok(rel_os) = path.strip_prefix(root) else {
            continue;
        };
        let Ok(source) = fs::read_to_string(&path) else {
            continue;
        };
        let rel_path = rel_os.to_string_lossy().replace('\\', "/");
        let is_in_crates = rel_path.starts_with("crates/");
        let is_sdk = rel_path.starts_with("crates/sdk/");
        let is_product = rel_path.starts_with("crates/product/");
        let is_test_path = has_component(rel_os, "tests")
            || name == "tests.rs"
            || name.ends_with("_test.rs")
            || name.ends_with("_tests.rs");
        let excluded_prod_dir = has_any_component(
            rel_os,
            &["target", "tests", "examples", "benches", "patches", "lints"],
        );
        let is_production_source =
            is_in_crates && !excluded_prod_dir && name != "build.rs" && !is_test_path;
        let is_production_build_script = is_in_crates && !excluded_prod_dir && name == "build.rs";
        let is_compiler_input = InputOwner::from((compiler_inputs, path.as_path()))
            .0
            .is_some();
        let excluded_audit_dir =
            has_any_component(rel_os, &["target", "benches", "examples", "lints"]);
        let is_audited_file_size =
            is_in_crates && !excluded_audit_dir && name != "build.rs" && !is_compiler_input;
        let crate_root = crate_dir_of(&rel_path);
        out.push(WorkspaceRustFile {
            rel_path,
            abs_path: path,
            source,
            crate_root,
            is_in_crates,
            is_sdk,
            is_product,
            is_production_source,
            is_production_build_script,
            is_audited_file_size,
            is_compiler_input,
        });
    }
}

fn has_component(rel: &Path, target: &str) -> bool {
    rel.components().any(|part| part.as_os_str() == target)
}

fn has_any_component(rel: &Path, targets: &[&str]) -> bool {
    rel.components().any(|part| {
        part.as_os_str()
            .to_str()
            .is_some_and(|name| targets.contains(&name))
    })
}

fn collect_manifests(root: &Path) -> Vec<WorkspaceManifest> {
    let mut paths = Vec::new();
    walk_manifest_dir(&root.join("crates"), &mut paths);
    paths.sort();
    let mut manifests = Vec::new();
    for abs_path in paths {
        let raw = fs::read_to_string(&abs_path)
            .unwrap_or_else(|error| panic!("failed to read {}: {error}", abs_path.display()));
        let table = toml::from_str::<toml::Table>(&raw)
            .unwrap_or_else(|error| panic!("failed to parse {}: {error}", abs_path.display()));
        let rel_path = abs_path
            .strip_prefix(root)
            .unwrap_or(&abs_path)
            .to_string_lossy()
            .replace('\\', "/");
        let crate_root = abs_path
            .parent()
            .and_then(|parent| parent.strip_prefix(root).ok())
            .map(|parent| parent.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let package_name = table
            .get("package")
            .and_then(toml::Value::as_table)
            .and_then(|pkg| pkg.get("name"))
            .and_then(toml::Value::as_str)
            .map(str::to_string);
        let is_sdk = rel_path.starts_with("crates/sdk/");
        let is_product = rel_path.starts_with("crates/product/");
        let is_lints = rel_path.starts_with("crates/sdk/vmux_dx/lints/");
        manifests.push(WorkspaceManifest {
            rel_path,
            crate_root,
            raw,
            table,
            package_name,
            is_sdk,
            is_product,
            is_lints,
        });
    }
    manifests
}

fn walk_manifest_dir(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(name, "target" | "patches") {
                continue;
            }
            walk_manifest_dir(&path, out);
        } else if name == "Cargo.toml" {
            out.push(path);
        }
    }
}
