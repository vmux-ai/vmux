use std::collections::BTreeMap;
#[cfg(feature = "development")]
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
#[cfg(feature = "development")]
use std::process::Command;

use crate::Result;
#[cfg(feature = "development")]
use crate::environment::Environment;
#[cfg(feature = "development")]
use crate::execution::Execution;

pub use catalog::{CrateSpec, LicenseTier};
pub use spdx::LicenseAudit;

mod catalog;
mod spdx;

pub struct PublishAudit {
    root: PathBuf,
    workspace_version: String,
    catalog: Vec<CrateSpec>,
}

impl PublishAudit {
    pub fn new(root: &Path) -> Result<Self> {
        let root_manifest = vmux_path::BoundedFile::read_following_symlinks_to_string(
            root.join("Cargo.toml"),
            16 * 1024 * 1024,
        )?;
        let parsed: toml::Value = toml::from_str(&root_manifest)?;
        let workspace_version = parsed
            .get("workspace")
            .and_then(|value| value.get("package"))
            .and_then(|value| value.get("version"))
            .and_then(toml::Value::as_str)
            .ok_or("workspace.package.version missing in root Cargo.toml")?
            .to_string();
        let catalog = CrateSpec::load_catalog(root)?;
        Ok(Self {
            root: root.to_path_buf(),
            workspace_version,
            catalog,
        })
    }

    pub fn catalog(&self) -> &[CrateSpec] {
        &self.catalog
    }

    pub fn verify_manifests(&self) -> Result<()> {
        for file in ["LICENSE", "LICENSE-MIT", "LICENSE-APACHE", "TRADEMARK.md"] {
            if !self.root.join(file).is_file() {
                return Err(
                    format!("Missing required license/policy file at repo root: {file}").into(),
                );
            }
        }
        let mut positions = BTreeMap::new();
        for (index, spec) in self.catalog.iter().enumerate() {
            if positions
                .insert(spec.name.as_str(), (index, spec.tier, spec.in_sdk_closure))
                .is_some()
            {
                return Err(format!("Duplicate crate {} in publish catalog", spec.name).into());
            }
        }
        let deps_audit = DependencyAudit {
            expected_version: format!("={}", self.workspace_version),
            positions,
        };
        let mut errors = Vec::new();
        for (index, spec) in self.catalog.iter().enumerate() {
            let path = self.root.join(&spec.dir).join("Cargo.toml");
            let source = match vmux_path::BoundedFile::read_following_symlinks_to_string(
                &path,
                16 * 1024 * 1024,
            ) {
                Ok(source) => source,
                Err(error) => {
                    errors.push(format!(
                        "{}: cannot read {}: {error}",
                        spec.name,
                        path.display()
                    ));
                    continue;
                }
            };
            let manifest: toml::Value = match toml::from_str(&source) {
                Ok(manifest) => manifest,
                Err(error) => {
                    errors.push(format!("{}: invalid Cargo.toml: {error}", spec.name));
                    continue;
                }
            };
            PackageAudit(spec, &self.root).verify(&manifest, &mut errors);
            deps_audit.verify(spec, index, &manifest, &mut errors);
        }
        if !errors.is_empty() {
            return Err(format!(
                "Workspace publish manifest audit failed:\n{}",
                errors.join("\n")
            )
            .into());
        }
        Ok(())
    }
}

struct PackageAudit<'a>(&'a CrateSpec, &'a Path);

impl PackageAudit<'_> {
    fn verify(&self, manifest: &toml::Value, errors: &mut Vec<String>) {
        let name = self.0.name.as_str();
        let expected_license = self.0.tier.spdx();
        let Some(package) = manifest.get("package").and_then(toml::Value::as_table) else {
            errors.push(format!("{name}: missing [package] section"));
            return;
        };
        if package.get("name").and_then(toml::Value::as_str) != Some(name) {
            errors.push(format!("{name}: package.name does not match catalog"));
        }
        if package.get("publish").and_then(toml::Value::as_bool) == Some(false) {
            errors.push(format!("{name}: publish = false must be removed"));
        }
        if package.get("license").and_then(toml::Value::as_str) != Some(expected_license) {
            errors.push(format!("{name}: license must be {expected_license:?}"));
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
        if self.0.in_sdk_closure {
            match package.get("readme").and_then(toml::Value::as_str) {
                Some(readme) if !readme.trim().is_empty() => {
                    let readme_path = self.1.join(&self.0.dir).join(readme);
                    if !readme_path.is_file() {
                        errors.push(format!("{name}: declared readme {readme:?} does not exist"));
                    }
                }
                _ => errors.push(format!("{name}: publishable SDK crate must declare readme")),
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

struct DependencyAudit<'a> {
    expected_version: String,
    positions: BTreeMap<&'a str, (usize, LicenseTier, bool)>,
}

impl DependencyAudit<'_> {
    fn verify(
        &self,
        spec: &CrateSpec,
        index: usize,
        manifest: &toml::Value,
        errors: &mut Vec<String>,
    ) {
        let name = spec.name.as_str();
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
            for (dep_name, dep_spec) in table {
                let Some(spec_table) = dep_spec.as_table() else {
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
                let Some(&(dep_index, dep_tier, dep_in_sdk_closure)) =
                    self.positions.get(target_name)
                else {
                    errors.push(format!(
                        "{name}: {section}.{dep_name} depends on unlisted crate {target_name}"
                    ));
                    continue;
                };
                if spec.tier == LicenseTier::Sdk && dep_tier != LicenseTier::Sdk {
                    errors.push(format!(
                        "{name}: MIT/Apache-2.0 SDK crate cannot depend on copyleft crate {target_name}"
                    ));
                }
                if spec.in_sdk_closure && !dep_in_sdk_closure {
                    errors.push(format!(
                        "{name}: publishable SDK closure crate cannot depend on non-SDK-closure crate {target_name}"
                    ));
                }
                if dep_index >= index {
                    errors.push(format!(
                        "{name}: {section}.{dep_name} ({target_name} at index {dep_index}) must precede {name} ({index}) in publish catalog"
                    ));
                }
            }
        }
    }
}

#[cfg(feature = "development")]
pub(crate) struct PublishRunner<'a> {
    root: &'a Path,
    target: &'a Path,
    environment: &'a Environment,
}

#[cfg(feature = "development")]
impl<'a> PublishRunner<'a> {
    pub(crate) fn new(root: &'a Path, target: &'a Path, environment: &'a Environment) -> Self {
        Self {
            root,
            target,
            environment,
        }
    }

    pub(crate) fn run(&self) -> Result<()> {
        let audit = PublishAudit::new(self.root)?;
        audit.verify_manifests()?;
        let metadata =
            Execution::new(self.cargo(&["metadata", "--format-version", "1", "--locked"]))
                .output(None)?;
        LicenseAudit::default()
            .verify_metadata(&String::from_utf8(metadata.stdout)?, audit.catalog())?;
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
        for spec in audit.catalog() {
            command.args(["-p", spec.name.as_str()]);
        }
        command
            .arg("--target-dir")
            .arg(&target)
            .env("VMUX_SKIP_DX_BUILD", "1");
        Execution::new(command).run()?;
        println!(
            "Verified manifests, licenses, and crate packages for {} publishable workspace crates",
            audit.catalog().len()
        );
        Ok(())
    }

    fn cargo(&self, args: &[&str]) -> Command {
        let mut command = self.environment.command(
            self.environment
                .get("CARGO_BIN")
                .unwrap_or(OsStr::new("cargo")),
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
    fn sdk_closure_crate_cannot_depend_on_non_sdk_closure_workspace_crate() {
        let audit = DependencyAudit {
            expected_version: "=0.0.35".into(),
            positions: BTreeMap::from([
                ("optional_native_core", (0, LicenseTier::Sdk, false)),
                ("vmux_ecs", (1, LicenseTier::Sdk, true)),
            ]),
        };
        let manifest: toml::Value = toml::from_str(
            r#"
[dependencies]
native_core = { package = "optional_native_core", version = "=0.0.35", path = "../../patches/native_core", optional = true }
"#,
        )
        .unwrap();
        let spec = CrateSpec {
            name: "vmux_ecs".into(),
            dir: "crates/sdk/vmux_ecs".into(),
            tier: LicenseTier::Sdk,
            in_sdk_closure: true,
        };
        let mut errors = Vec::new();
        audit.verify(&spec, 1, &manifest, &mut errors);
        assert!(
            errors
                .iter()
                .any(|error| error.contains("non-SDK-closure crate optional_native_core")),
            "{errors:?}"
        );
    }
}
