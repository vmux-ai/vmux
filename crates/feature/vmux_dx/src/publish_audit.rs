use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::Result;
use crate::environment::Environment;
use crate::execution::Execution;

pub struct PublishAudit {
    root: PathBuf,
    workspace_version: String,
}

impl PublishAudit {
    pub const SDK_LICENSE: &'static str = "MIT OR Apache-2.0";

    pub const CRATES: &'static [&'static str] = &[
        "vmux_macro",
        "vmux_time",
        "vmux_task",
        "vmux_flex",
        "vmux_clipboard",
        "vmux_path",
        "vmux_markdown",
        "vmux_syntax",
        "vmux_spawn",
        "vmux_api",
        "vmux_channel",
        "vmux_menu",
        "vmux_store",
        "vmux_watch",
        "vmux_profile",
        "vmux_transport",
        "vmux_ecs",
        "vmux_job",
        "vmux_runner",
        "vmux_http",
        "vmux_quic",
        "vmux_lsp",
        "vmux_test",
        "vmux_ui",
        "vmux_page",
        "vmux_window",
        "vmux_sdk",
    ];

    pub fn new(root: &Path) -> Result<Self> {
        let root_manifest = crate::driver::fs::DxFsIo::read_to_string(&root.join("Cargo.toml"))?;
        let parsed: toml::Value = toml::from_str(&root_manifest)?;
        let workspace_version = parsed
            .get("workspace")
            .and_then(|value| value.get("package"))
            .and_then(|value| value.get("version"))
            .and_then(toml::Value::as_str)
            .ok_or("workspace.package.version missing in root Cargo.toml")?
            .to_string();
        Ok(Self {
            root: root.to_path_buf(),
            workspace_version,
        })
    }

    pub fn verify_manifests(&self) -> Result<()> {
        for file in ["LICENSE-MIT", "LICENSE-APACHE"] {
            if !self.root.join(file).is_file() {
                return Err(
                    format!("Missing required SDK license file at repo root: {file}").into(),
                );
            }
        }
        let mut positions = BTreeMap::new();
        for (index, &name) in Self::CRATES.iter().enumerate() {
            if positions.insert(name, index).is_some() {
                return Err(format!("Duplicate crate {name} in PublishAudit::CRATES").into());
            }
        }
        let deps_audit = DependencyAudit {
            expected_version: format!("={}", self.workspace_version),
            positions,
        };
        let mut errors = Vec::new();
        for (index, &name) in Self::CRATES.iter().enumerate() {
            let path = self.root.join("crates/util").join(name).join("Cargo.toml");
            let source = match crate::driver::fs::DxFsIo::read_to_string(&path) {
                Ok(source) => source,
                Err(error) => {
                    errors.push(format!("{name}: cannot read {}: {error}", path.display()));
                    continue;
                }
            };
            let manifest: toml::Value = match toml::from_str(&source) {
                Ok(manifest) => manifest,
                Err(error) => {
                    errors.push(format!("{name}: invalid Cargo.toml: {error}"));
                    continue;
                }
            };
            PackageAudit(name).verify(&manifest, &mut errors);
            deps_audit.verify(name, index, &manifest, &mut errors);
        }
        if !errors.is_empty() {
            return Err(
                format!("SDK publish manifest audit failed:\n{}", errors.join("\n")).into(),
            );
        }
        Ok(())
    }
}

struct PackageAudit<'a>(&'a str);

impl PackageAudit<'_> {
    fn verify(&self, manifest: &toml::Value, errors: &mut Vec<String>) {
        let name = self.0;
        let Some(package) = manifest.get("package").and_then(toml::Value::as_table) else {
            errors.push(format!("{name}: missing [package] section"));
            return;
        };
        if package.get("publish").and_then(toml::Value::as_bool) == Some(false) {
            errors.push(format!("{name}: publish = false must be removed"));
        }
        if package.get("license").and_then(toml::Value::as_str) != Some(PublishAudit::SDK_LICENSE) {
            errors.push(format!(
                "{name}: license must be {:?}",
                PublishAudit::SDK_LICENSE
            ));
        }
        if package
            .get("description")
            .and_then(toml::Value::as_str)
            .is_none_or(|value| value.trim().is_empty())
        {
            errors.push(format!("{name}: missing description"));
        }
        for field in ["repository", "homepage"] {
            let valid = package.get(field).is_some_and(|value| {
                value.as_str().is_some_and(|text| !text.is_empty())
                    || value
                        .get("workspace")
                        .and_then(toml::Value::as_bool)
                        .unwrap_or(false)
            });
            if !valid {
                errors.push(format!("{name}: missing {field}"));
            }
        }
        for field in ["keywords", "categories"] {
            let valid = package
                .get(field)
                .and_then(toml::Value::as_array)
                .is_some_and(|items| !items.is_empty() && items.len() <= 5);
            if !valid {
                errors.push(format!("{name}: {field} must contain 1..=5 entries"));
            }
        }
        if package
            .get("build")
            .and_then(toml::Value::as_str)
            .is_some_and(|value| value.contains(".."))
        {
            errors.push(format!(
                "{name}: build script must be self-contained inside the crate"
            ));
        }
    }
}

struct DependencyAudit {
    expected_version: String,
    positions: BTreeMap<&'static str, usize>,
}

impl DependencyAudit {
    fn verify(&self, name: &str, index: usize, manifest: &toml::Value, errors: &mut Vec<String>) {
        let mut tables = Vec::new();
        for section in ["dependencies", "build-dependencies", "dev-dependencies"] {
            if let Some(table) = manifest.get(section).and_then(toml::Value::as_table) {
                tables.push((section, table));
            }
        }
        if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
            for target_table in targets.values().filter_map(toml::Value::as_table) {
                for section in ["dependencies", "build-dependencies", "dev-dependencies"] {
                    if let Some(table) = target_table.get(section).and_then(toml::Value::as_table) {
                        tables.push((section, table));
                    }
                }
            }
        }
        for (section, table) in tables {
            for (dep_name, spec) in table {
                let Some(spec_table) = spec.as_table() else {
                    continue;
                };
                if spec_table.contains_key("git") {
                    errors.push(format!(
                        "{name}: {section}.{dep_name} uses a git dependency"
                    ));
                }
                let Some(dep_path) = spec_table.get("path").and_then(toml::Value::as_str) else {
                    continue;
                };
                let target_name = spec_table
                    .get("package")
                    .and_then(toml::Value::as_str)
                    .unwrap_or(dep_name.as_str());
                let version = spec_table.get("version").and_then(toml::Value::as_str);
                if version != Some(self.expected_version.as_str()) {
                    errors.push(format!(
                        "{name}: {section}.{dep_name} (path {dep_path}) must pin version = {:?}",
                        self.expected_version
                    ));
                }
                let Some(&dep_index) = self.positions.get(target_name) else {
                    errors.push(format!(
                        "{name}: {section}.{dep_name} depends on non-publishable crate {target_name}"
                    ));
                    continue;
                };
                if dep_index >= index {
                    errors.push(format!(
                        "{name}: {section}.{dep_name} ({target_name} at index {dep_index}) must precede {name} ({index}) in PublishAudit::CRATES"
                    ));
                }
            }
        }
    }
}

pub struct LicenseAudit {
    allowed: BTreeSet<&'static str>,
}

impl Default for LicenseAudit {
    fn default() -> Self {
        Self {
            allowed: BTreeSet::from([
                "0BSD",
                "Apache-2.0",
                "Apache-2.0 WITH LLVM-exception",
                "BSD-2-Clause",
                "BSD-3-Clause",
                "BSL-1.0",
                "CC0-1.0",
                "CDLA-Permissive-2.0",
                "ISC",
                "MIT",
                "MIT-0",
                "MPL-2.0",
                "Unicode-3.0",
                "Unlicense",
                "Zlib",
                "bzip2-1.0.6",
            ]),
        }
    }
}

impl LicenseAudit {
    pub fn verify_metadata(&self, metadata_json: &str) -> Result<()> {
        let parsed: serde_json::Value = serde_json::from_str(metadata_json)?;
        let packages = parsed
            .get("packages")
            .and_then(serde_json::Value::as_array)
            .ok_or("cargo metadata missing packages array")?;
        let nodes = parsed
            .get("resolve")
            .and_then(|value| value.get("nodes"))
            .and_then(serde_json::Value::as_array)
            .ok_or("cargo metadata missing resolve.nodes array")?;
        let by_id: BTreeMap<&str, &serde_json::Value> = packages
            .iter()
            .filter_map(|pkg| Some((pkg.get("id")?.as_str()?, pkg)))
            .collect();
        let sdk_set: BTreeSet<&str> = PublishAudit::CRATES.iter().copied().collect();
        let visited = MetadataGraph::new(packages, nodes).closure(&sdk_set);
        let mut violations = Vec::new();
        for id in visited {
            let Some(pkg) = by_id.get(id) else {
                continue;
            };
            let name = pkg
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("<unknown>");
            let version = pkg
                .get("version")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("?");
            if sdk_set.contains(name) {
                continue;
            }
            let Some(license) = pkg.get("license").and_then(serde_json::Value::as_str) else {
                violations.push(format!("{name} {version}: missing SPDX license expression"));
                continue;
            };
            if !self.is_expression_allowed(license) {
                violations.push(format!("{name} {version}: disallowed license {license:?}"));
            }
        }
        if !violations.is_empty() {
            return Err(format!(
                "SDK third-party license audit failed:\n{}",
                violations.join("\n")
            )
            .into());
        }
        Ok(())
    }

    pub fn is_expression_allowed(&self, expression: &str) -> bool {
        SpdxEvaluator::new(&self.allowed).eval(expression)
    }
}

struct SpdxEvaluator<'a> {
    allowed: &'a BTreeSet<&'static str>,
}

impl<'a> SpdxEvaluator<'a> {
    fn new(allowed: &'a BTreeSet<&'static str>) -> Self {
        Self { allowed }
    }

    fn eval(&self, expression: &str) -> bool {
        let normalized = expression.replace('/', " OR ");
        self.eval_or(normalized.trim())
    }

    fn eval_or(&self, expr: &str) -> bool {
        let stripped = Self::strip_outer_parens(expr);
        let parts = Self::split_top_level(stripped, b"OR");
        if parts.len() > 1 {
            return parts.into_iter().any(|part| self.eval_or(part));
        }
        self.eval_and(stripped)
    }

    fn eval_and(&self, expr: &str) -> bool {
        let stripped = Self::strip_outer_parens(expr);
        let parts = Self::split_top_level(stripped, b"AND");
        if parts.len() > 1 {
            return parts.into_iter().all(|part| self.eval_or(part));
        }
        self.allowed.contains(stripped)
    }

    fn strip_outer_parens(mut expr: &str) -> &str {
        loop {
            let trimmed = expr.trim();
            if !(trimmed.starts_with('(') && trimmed.ends_with(')')) {
                return trimmed;
            }
            let mut depth = 0usize;
            let wraps_all = trimmed.char_indices().all(|(index, ch)| {
                if ch == '(' {
                    depth += 1;
                } else if ch == ')' {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && index + 1 < trimmed.len() {
                        return false;
                    }
                }
                true
            });
            if !wraps_all {
                return trimmed;
            }
            expr = &trimmed[1..trimmed.len() - 1];
        }
    }

    fn split_top_level<'b>(expr: &'b str, operator: &[u8]) -> Vec<&'b str> {
        let mut parts = Vec::new();
        let mut depth = 0usize;
        let mut start = 0usize;
        let bytes = expr.as_bytes();
        let mut index = 0usize;
        while index < bytes.len() {
            match bytes[index] {
                b'(' => depth += 1,
                b')' => depth = depth.saturating_sub(1),
                _ if depth == 0 && Self::is_operator_at(bytes, index, operator) => {
                    parts.push(expr[start..index].trim());
                    index += operator.len();
                    start = index;
                    continue;
                }
                _ => {}
            }
            index += 1;
        }
        parts.push(expr[start..].trim());
        parts
    }

    fn is_operator_at(bytes: &[u8], index: usize, operator: &[u8]) -> bool {
        let end = index + operator.len();
        if end > bytes.len() || &bytes[index..end] != operator {
            return false;
        }
        let left_ok =
            index > 0 && (bytes[index - 1].is_ascii_whitespace() || bytes[index - 1] == b')');
        let right_ok =
            end < bytes.len() && (bytes[end].is_ascii_whitespace() || bytes[end] == b'(');
        left_ok && right_ok
    }
}

struct MetadataGraph<'a> {
    packages: &'a [serde_json::Value],
    deps_by_id: BTreeMap<&'a str, &'a serde_json::Value>,
}

impl<'a> MetadataGraph<'a> {
    fn new(packages: &'a [serde_json::Value], nodes: &'a [serde_json::Value]) -> Self {
        let deps_by_id = nodes
            .iter()
            .filter_map(|node| Some((node.get("id")?.as_str()?, node)))
            .collect();
        Self {
            packages,
            deps_by_id,
        }
    }

    fn closure(&self, roots: &BTreeSet<&str>) -> BTreeSet<&'a str> {
        let mut stack: Vec<&'a str> = self
            .packages
            .iter()
            .filter_map(|pkg| {
                let name = pkg.get("name")?.as_str()?;
                let id = pkg.get("id")?.as_str()?;
                roots.contains(name).then_some(id)
            })
            .collect();
        let mut visited = BTreeSet::new();
        while let Some(id) = stack.pop() {
            if !visited.insert(id) {
                continue;
            }
            let Some(deps) = self
                .deps_by_id
                .get(id)
                .and_then(|node| node.get("deps"))
                .and_then(serde_json::Value::as_array)
            else {
                continue;
            };
            for dep in deps {
                let is_runtime = dep
                    .get("dep_kinds")
                    .and_then(serde_json::Value::as_array)
                    .is_none_or(|kinds| {
                        kinds.iter().any(|kind| {
                            matches!(
                                kind.get("kind").and_then(serde_json::Value::as_str),
                                None | Some("build")
                            )
                        })
                    });
                if is_runtime && let Some(pkg) = dep.get("pkg").and_then(serde_json::Value::as_str)
                {
                    stack.push(pkg);
                }
            }
        }
        visited
    }
}

pub(crate) struct PublishRunner<'a> {
    root: &'a Path,
    target: &'a Path,
    environment: &'a Environment,
}

impl<'a> PublishRunner<'a> {
    pub(crate) fn new(root: &'a Path, target: &'a Path, environment: &'a Environment) -> Self {
        Self {
            root,
            target,
            environment,
        }
    }

    pub(crate) fn run(&self) -> Result<()> {
        PublishAudit::new(self.root)?.verify_manifests()?;
        let metadata =
            Execution::new(self.cargo(&["metadata", "--format-version", "1", "--locked"]))
                .output(None)?;
        LicenseAudit::default().verify_metadata(&String::from_utf8(metadata.stdout)?)?;
        let target = self.target.join("sdk-package");
        let mut command = self.cargo(&[
            "package",
            "--locked",
            "--no-verify",
            "--exclude-lockfile",
            "--allow-dirty",
            "--registry",
            "crates-io",
        ]);
        for package in PublishAudit::CRATES {
            command.args(["-p", package]);
        }
        command
            .arg("--target-dir")
            .arg(&target)
            .env("VMUX_SKIP_DX_BUILD", "1");
        Execution::new(command).run()?;
        println!(
            "Verified manifests, licenses, and crate packages for {} publishable SDK crates",
            PublishAudit::CRATES.len()
        );
        Ok(())
    }

    fn cargo(&self, args: &[&str]) -> Command {
        let mut command = self.environment.command(
            self.environment
                .get("CARGO_BIN")
                .unwrap_or(std::ffi::OsStr::new("cargo")),
            self.root,
        );
        command.current_dir(self.root).args(args);
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn license_audit_accepts_permissive_dual_options_and_rejects_gpl_only() {
        let audit = LicenseAudit::default();
        assert!(audit.is_expression_allowed("MIT OR Apache-2.0"));
        assert!(audit.is_expression_allowed("Apache-2.0 OR GPL-2.0-only"));
        assert!(audit.is_expression_allowed("MIT OR Apache-2.0 OR LGPL-2.1-or-later"));
        assert!(audit.is_expression_allowed("(MIT OR Apache-2.0) AND Unicode-3.0"));
        assert!(audit.is_expression_allowed("MIT/Apache-2.0"));
        assert!(audit.is_expression_allowed("MPL-2.0"));
        assert!(audit.is_expression_allowed("MIT OR GPL-3.0-only AND GPL-2.0-only"));
        assert!(audit.is_expression_allowed("(MIT OR Apache-2.0)AND BSD-3-Clause"));
        assert!(!audit.is_expression_allowed("(MIT OR GPL-3.0-only) AND GPL-2.0-only"));
        assert!(!audit.is_expression_allowed("é"));
        assert!(!audit.is_expression_allowed("GPL-3.0-or-later"));
        assert!(!audit.is_expression_allowed("MIT AND GPL-3.0-only"));
        assert!(!audit.is_expression_allowed("AGPL-3.0-only"));
    }
}
