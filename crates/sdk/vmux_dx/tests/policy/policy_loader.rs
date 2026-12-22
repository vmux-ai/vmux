use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

impl Policy {
    pub(super) fn load(root: &Path) -> Result<Self, String> {
        let mut files = Vec::new();
        for directory in ["crates", "examples", "website", "patches", "scripts"] {
            let path = root.join(directory);
            if path.is_dir() {
                Self::paths(&path, &mut files)?;
            }
        }
        files.sort();
        let root_policy = root.join("ecs-policy.ron");
        if !root_policy.exists() {
            if !files.is_empty() {
                return Err("Missing root policy while policy fragments remain".into());
            }
            return Ok(Self::default());
        }
        let mut policy = Self::read(&root_policy)?;
        policy.check_root()?;
        for path in files {
            let relative = path.strip_prefix(root).map_err(|error| error.to_string())?;
            policy.append(relative, Self::read(&path)?)?;
        }
        Ok(policy)
    }

    pub(super) fn check_root(&self) -> Result<(), String> {
        if !self.legacy.is_empty()
            || !self.boundaries.is_empty()
            || !self.values.is_empty()
            || !self.shape.debt.is_empty()
            || !self.shape.enums.is_empty()
            || !self.shape.bodies.is_empty()
        {
            return Err(
                "Root policy holds only historical revisions and upstream references".into(),
            );
        }
        Ok(())
    }

    pub(super) fn append(&mut self, relative: &Path, fragment: Self) -> Result<(), String> {
        let directory = relative
            .parent()
            .ok_or("Policy fragment needs a directory")?;
        if Self::directory(relative).as_deref() != Some(directory) {
            return Err(format!("Misplaced policy fragment {}", relative.display()));
        }
        if !fragment.revision.is_empty()
            || !fragment.upstream.is_empty()
            || !fragment.shape.revision.is_empty()
        {
            return Err(format!(
                "Global provenance belongs in root policy: {}",
                relative.display()
            ));
        }
        for record in &fragment.legacy {
            Self::check_record(directory, &record.key)?;
        }
        for record in &fragment.boundaries {
            Self::check_record(directory, &record.key)?;
        }
        for record in &fragment.values {
            Self::check_record(directory, &record.key)?;
        }
        for record in &fragment.shape.debt {
            Self::check_record(directory, &record.key)?;
        }
        for record in &fragment.shape.enums {
            Self::check_record(directory, &record.key)?;
        }
        for record in &fragment.shape.bodies {
            Self::check_record(directory, &record.key)?;
        }
        self.legacy.extend(fragment.legacy);
        self.boundaries.extend(fragment.boundaries);
        self.values.extend(fragment.values);
        self.shape.debt.extend(fragment.shape.debt);
        self.shape.enums.extend(fragment.shape.enums);
        self.shape.bodies.extend(fragment.shape.bodies);
        Ok(())
    }

    pub(super) fn check_record(directory: &Path, key: &str) -> Result<(), String> {
        let source = Path::new(key.split('|').next().unwrap());
        if Self::directory(source).as_deref() != Some(directory) {
            return Err(format!(
                "Foreign policy record {key} in {}",
                directory.display()
            ));
        }
        Ok(())
    }

    pub(super) fn read(path: &Path) -> Result<Self, String> {
        let metadata = std::fs::symlink_metadata(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if !metadata.is_file() {
            return Err(format!("Policy must be a regular file: {}", path.display()));
        }
        let source = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(&source)
            .map_err(|error| format!("{}: {error}", path.display()))
    }

    pub(super) fn paths(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
        let entries = match std::fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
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
                Self::paths(&path, files)?;
            } else if path
                .file_name()
                .is_some_and(|name| name == "ecs-policy.ron")
            {
                files.push(path);
            }
        }
        Ok(())
    }

    pub(super) fn directory(path: &Path) -> Option<PathBuf> {
        for container in [
            "crates/product/app",
            "crates/product/feature",
            "crates/product",
            "crates/sdk",
            "crates/util",
            "examples",
            "patches",
        ] {
            if let Ok(relative) = path.strip_prefix(container) {
                return Some(Path::new(container).join(relative.components().next()?.as_os_str()));
            }
        }
        for directory in ["website", "scripts"] {
            if path.starts_with(directory) {
                return Some(directory.into());
            }
        }
        if path.parent() == Some(Path::new("crates")) {
            return Some("crates".into());
        }
        None
    }

    pub(super) fn audit(&self, inventory: &Inventory) -> Vec<String> {
        let mut errors = Vec::new();
        let mut records = BTreeSet::new();
        let mut legacy_by_key = BTreeMap::new();
        let mut upstream_keys = BTreeSet::new();
        for upstream in &self.upstream {
            let pinned = UPSTREAM_SETS.iter().any(|(package, digest)| {
                *package == upstream.package && *digest == upstream.digest()
            });
            if !pinned || upstream.archive_sha256.len() != 64 {
                errors.push(format!(
                    "unverified upstream reference {}",
                    upstream.package
                ));
            }
            for (key, fingerprint) in &upstream.entries {
                if !key.starts_with("patches/") || !upstream_keys.insert(key) {
                    errors.push(format!("invalid/duplicate upstream entry {key}"));
                }
                if inventory.matches(key, fingerprint) {
                    records.insert(key);
                    legacy_by_key.insert(key.as_str(), fingerprint.as_str());
                }
            }
        }
        for legacy in &self.legacy {
            legacy_by_key.insert(legacy.key.as_str(), legacy.fingerprint.as_str());
            if !records.insert(&legacy.key) {
                errors.push(format!("duplicate policy entry {}", legacy.key));
            }
            if legacy.issue != "VMX-253" {
                errors.push(format!(
                    "legacy entry needs its migration issue: {}",
                    legacy.key
                ));
            }
            if !inventory.matches(&legacy.key, &legacy.fingerprint) {
                errors.push(format!(
                    "remove changed/deleted legacy entry {}",
                    legacy.key
                ));
            }
        }
        for boundary in &self.boundaries {
            if !records.insert(&boundary.key) {
                errors.push(format!("duplicate policy entry {}", boundary.key));
            }
            let referenced = boundary.references_from(inventory, self, &mut BTreeSet::new());
            if !inventory.matches(&boundary.key, &boundary.fingerprint)
                || !boundary.valid()
                || !referenced
            {
                errors.push(format!(
                    "stale/incomplete adapter boundary {} [current fingerprint: {}; references: {}]",
                    boundary.key,
                    inventory.entries.get(&boundary.key).map_or("missing", |entry| entry.fingerprint.as_str()),
                    referenced
                ));
            }
        }
        for value in &self.values {
            if !records.insert(&value.key) {
                errors.push(format!("duplicate policy entry {}", value.key));
            }
            let Some(entry) = inventory.entries.get(&value.key) else {
                errors.push(format!("remove deleted owned value {}", value.key));
                continue;
            };
            let Some(owner) = inventory.entries.get(&value.owner) else {
                errors.push(format!("missing canonical value owner {}", value.key));
                continue;
            };
            if value.lifetime.trim().is_empty()
                || !inventory.owner_references(owner, entry)
                || !matches!(
                    entry.kind,
                    Kind::Struct | Kind::Enum | Kind::Alias | Kind::Const
                )
                || !inventory.canonical(owner, self, &mut BTreeSet::new())
            {
                errors.push(format!(
                    "value lacks actual canonical ownership {}",
                    value.key
                ));
            }
        }
        for entry in inventory.entries.values() {
            if entry.generated_query.is_some() {
                continue;
            }
            if legacy_by_key
                .get(entry.key.as_str())
                .is_some_and(|fingerprint| *fingerprint == entry.fingerprint)
            {
                continue;
            }
            if !inventory.canonical(entry, self, &mut BTreeSet::new()) {
                errors.push(format!(
                    "{}: declare its canonical owner or actual external boundary [fingerprint: {}]",
                    entry.key, entry.fingerprint
                ));
            }
        }
        errors.extend(self.shape.audit(inventory, self));
        for symbol in &inventory.generated_collisions {
            errors.push(format!(
                "generated QueryData identity collides with a source declaration: {symbol}"
            ));
        }
        errors
    }

    pub(super) fn fetched(root: &Path) -> Self {
        Self::from_git(root, "origin/main")
            .expect("fetch valid origin main before policy validation")
    }

    pub(super) fn from_git(root: &Path, revision: &str) -> Result<Self, String> {
        let output = Command::new("git")
            .args(["rev-parse", "--verify", &format!("{revision}^{{commit}}")])
            .current_dir(root)
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(format!("Cannot resolve policy revision {revision}"));
        }
        let captured = String::from_utf8(output.stdout).map_err(|error| error.to_string())?;
        let revision = captured.trim();
        let output = Command::new("git")
            .args(["ls-tree", "-r", "-z", revision])
            .current_dir(root)
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(format!("Cannot read policy tree {revision}"));
        }
        let source = String::from_utf8(output.stdout).map_err(|error| error.to_string())?;
        let mut paths = BTreeSet::new();
        for entry in source.split('\0') {
            if entry.is_empty() {
                continue;
            }
            let (header, path) = entry.split_once('\t').ok_or("Invalid Git tree entry")?;
            let path = Path::new(path);
            if path.file_name().is_none_or(|name| name != "ecs-policy.ron") {
                continue;
            }
            if path != Path::new("ecs-policy.ron")
                && (!["crates", "examples", "website", "patches", "scripts"]
                    .iter()
                    .any(|directory| path.starts_with(directory))
                    || path.components().any(|part| {
                        matches!(
                            part.as_os_str().to_str(),
                            Some(
                                "target"
                                    | "node_modules"
                                    | ".git"
                                    | ".worktrees"
                                    | "dist"
                                    | ".vmux"
                                    | ".build-tools"
                            )
                        )
                    }))
            {
                continue;
            }
            if header
                .split_whitespace()
                .next()
                .is_none_or(|mode| !matches!(mode, "100644" | "100755"))
            {
                return Err(format!("Policy must be a regular file: {}", path.display()));
            }
            paths.insert(path.to_path_buf());
        }
        if !paths.remove(Path::new("ecs-policy.ron")) {
            if !paths.is_empty() {
                return Err("Missing root policy while policy fragments remain".into());
            }
            return Ok(Self::default());
        }
        let mut policy = Self::read_git(root, revision, Path::new("ecs-policy.ron"))?;
        policy.check_root()?;
        for path in paths {
            policy.append(&path, Self::read_git(root, revision, &path)?)?;
        }
        Ok(policy)
    }

    pub(super) fn read_git(root: &Path, revision: &str, path: &Path) -> Result<Self, String> {
        let output = Command::new("git")
            .args(["show", &format!("{revision}:{}", path.display())])
            .current_dir(root)
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(format!(
                "Cannot read policy {} at {revision}",
                path.display()
            ));
        }
        ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(&String::from_utf8(output.stdout).map_err(|error| error.to_string())?)
            .map_err(|error| format!("{}: {error}", path.display()))
    }

    pub(super) fn prove_legacy(&self, root: &Path) {
        if self.revision.is_empty() && self.legacy.is_empty() {
            assert!(
                Self::fetched(root).legacy.is_empty(),
                "cannot remove root policy while legacy debt remains on origin/main"
            );
            return;
        }
        assert_eq!(
            self.revision, FROZEN_REVISION,
            "the historical audit revision is immutable"
        );
        assert!(
            self.revision.len() == 40 && self.revision.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "exact historical audit revision required"
        );
        let mut paths = BTreeSet::new();
        for legacy in &self.legacy {
            paths.insert(legacy.key.split('|').next().unwrap());
        }
        let mut historical = Inventory::default();
        for path in paths {
            let output = Command::new("git")
                .args(["show", &format!("{}:{path}", self.revision)])
                .current_dir(root)
                .output()
                .expect("historical source must be available");
            assert!(
                output.status.success(),
                "cannot prove frozen source {path}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let source = String::from_utf8(output.stdout).expect("historical source is UTF-8");
            historical.source(path, &source);
        }
        for legacy in &self.legacy {
            assert!(
                historical.matches(&legacy.key, &legacy.fingerprint),
                "legacy baseline cannot grow or be refreshed: {}",
                legacy.key
            );
        }
    }
}
