use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static WORKSPACE_POLICY: OnceLock<Policy> = OnceLock::new();

impl Policy {
    pub(super) fn current() -> &'static Self {
        WORKSPACE_POLICY
            .get_or_init(|| Self::load(Workspace::root()).expect("valid zero-policy workspace"))
    }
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
        if !self.boundaries.is_empty()
            || !self.values.is_empty()
            || !self.shape.enums.is_empty()
            || !self.shape.bodies.is_empty()
        {
            return Err("Root policy holds only upstream references".into());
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
        if !fragment.upstream.is_empty() {
            return Err(format!(
                "Global provenance belongs in root policy: {}",
                relative.display()
            ));
        }
        for record in &fragment.boundaries {
            Self::check_record(directory, &record.key)?;
        }
        for record in &fragment.values {
            Self::check_record(directory, &record.key)?;
        }
        for record in &fragment.shape.enums {
            Self::check_record(directory, &record.key)?;
        }
        for record in &fragment.shape.bodies {
            Self::check_record(directory, &record.key)?;
        }
        self.boundaries.extend(fragment.boundaries);
        self.values.extend(fragment.values);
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
        let mut upstream_by_key = BTreeMap::new();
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
                    upstream_by_key.insert(key.as_str(), fingerprint.as_str());
                }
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
            if upstream_by_key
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
}
