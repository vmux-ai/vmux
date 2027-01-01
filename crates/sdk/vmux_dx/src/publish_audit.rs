use std::collections::BTreeMap;
use std::error::Error;
#[cfg(feature = "development")]
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
#[cfg(feature = "development")]
use std::process::{Command, Output};

use vmux_path::BoundedFile;

use crate::Result;
#[cfg(feature = "development")]
use crate::environment::{CommandSpec, EnvVar, Environment};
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

impl TryFrom<&Path> for PublishAudit {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(root: &Path) -> Result<Self> {
        let root_manifest = BoundedFile::read_following_symlinks_to_string(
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
        let manifest_path = root.join("vmux.toml");
        let source =
            BoundedFile::read_following_symlinks_to_string(&manifest_path, 16 * 1024 * 1024)
                .map_err(|error| format!("Cannot read {}: {error}", manifest_path.display()))?;
        let vmux_parsed: toml::Value = toml::from_str(&source).map_err(|error| {
            format!(
                "Invalid project manifest {}: {error}",
                manifest_path.display()
            )
        })?;
        let entries = vmux_parsed
            .get("publish")
            .and_then(|value| value.get("crates"))
            .and_then(toml::Value::as_array)
            .filter(|items| !items.is_empty())
            .ok_or_else(|| {
                format!(
                    "No [[publish.crates]] entries declared in {}/vmux.toml",
                    root.display()
                )
            })?;
        let mut catalog = Vec::with_capacity(entries.len());
        for entry in entries {
            catalog.push(CrateSpec::try_from((entry, manifest_path.as_path()))?);
        }
        Ok(Self {
            root: root.to_path_buf(),
            workspace_version,
            catalog,
        })
    }
}

impl AsRef<[CrateSpec]> for PublishAudit {
    fn as_ref(&self) -> &[CrateSpec] {
        &self.catalog
    }
}

impl TryFrom<&PublishAudit> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(audit: &PublishAudit) -> Result<Self> {
        for file in ["LICENSE", "LICENSE-MIT", "LICENSE-APACHE", "TRADEMARK.md"] {
            if !audit.root.join(file).is_file() {
                return Err(
                    format!("Missing required license/policy file at repo root: {file}").into(),
                );
            }
        }
        let mut positions = BTreeMap::new();
        for (index, spec) in audit.catalog.iter().enumerate() {
            if positions
                .insert(spec.name.as_str(), (index, spec.tier, spec.in_sdk_closure))
                .is_some()
            {
                return Err(format!("Duplicate crate {} in publish catalog", spec.name).into());
            }
        }
        let expected_version = format!("={}", audit.workspace_version);
        let mut errors = Vec::new();
        for (index, spec) in audit.catalog.iter().enumerate() {
            let path = audit.root.join(&spec.dir).join("Cargo.toml");
            let source =
                match BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024) {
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
            errors.extend(Vec::<String>::from(PackageAudit {
                spec,
                root: &audit.root,
                manifest: &manifest,
            }));
            errors.extend(Vec::<String>::from(DependencyAudit {
                expected_version: &expected_version,
                positions: &positions,
                spec,
                index,
                manifest: &manifest,
            }));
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

struct PackageAudit<'a> {
    spec: &'a CrateSpec,
    root: &'a Path,
    manifest: &'a toml::Value,
}

impl From<PackageAudit<'_>> for Vec<String> {
    fn from(audit: PackageAudit<'_>) -> Self {
        let mut errors = Self::new();
        let name = audit.spec.name.as_str();
        let expected_license = audit.spec.tier.as_ref();
        let Some(package) = audit
            .manifest
            .get("package")
            .and_then(toml::Value::as_table)
        else {
            errors.push(format!("{name}: missing [package] section"));
            return errors;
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
        if audit.spec.in_sdk_closure {
            match package.get("readme").and_then(toml::Value::as_str) {
                Some(readme) if !readme.trim().is_empty() => {
                    let readme_path = audit.root.join(&audit.spec.dir).join(readme);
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
        errors
    }
}

struct DependencyAudit<'a> {
    expected_version: &'a str,
    positions: &'a BTreeMap<&'a str, (usize, LicenseTier, bool)>,
    spec: &'a CrateSpec,
    index: usize,
    manifest: &'a toml::Value,
}

impl From<DependencyAudit<'_>> for Vec<String> {
    fn from(audit: DependencyAudit<'_>) -> Self {
        let mut errors = Self::new();
        let name = audit.spec.name.as_str();
        let mut tables = Vec::new();
        for section in ["dependencies", "build-dependencies", "dev-dependencies"] {
            if let Some(table) = audit.manifest.get(section).and_then(toml::Value::as_table) {
                tables.push((section, table));
            }
        }
        if let Some(targets) = audit.manifest.get("target").and_then(toml::Value::as_table) {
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
                if version != Some(audit.expected_version) {
                    errors.push(format!(
                        "{name}: {section}.{dep_name} (path {dep_path}) must pin version = {:?}",
                        audit.expected_version
                    ));
                }
                let Some(&(dep_index, dep_tier, dep_in_sdk_closure)) =
                    audit.positions.get(target_name)
                else {
                    errors.push(format!(
                        "{name}: {section}.{dep_name} depends on unlisted crate {target_name}"
                    ));
                    continue;
                };
                if audit.spec.tier == LicenseTier::Sdk && dep_tier != LicenseTier::Sdk {
                    errors.push(format!(
                        "{name}: MIT/Apache-2.0 SDK crate cannot depend on copyleft crate {target_name}"
                    ));
                }
                if audit.spec.in_sdk_closure && !dep_in_sdk_closure {
                    errors.push(format!(
                        "{name}: publishable SDK closure crate cannot depend on non-SDK-closure crate {target_name}"
                    ));
                }
                if dep_index >= audit.index {
                    errors.push(format!(
                        "{name}: {section}.{dep_name} ({target_name} at index {dep_index}) must precede {name} ({}) in publish catalog",
                        audit.index
                    ));
                }
            }
        }
        errors
    }
}

#[cfg(feature = "development")]
pub(crate) struct PublishRunner<'a> {
    pub(crate) root: &'a Path,
    pub(crate) target: &'a Path,
    pub(crate) environment: &'a Environment,
}

#[cfg(feature = "development")]
impl TryFrom<PublishRunner<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(runner: PublishRunner<'_>) -> Result<Self> {
        let cargo = |args: &[&str]| -> Command {
            let mut command = Command::from(CommandSpec(
                &runner.environment,
                EnvVar::from((&runner.environment, "CARGO_BIN"))
                    .0
                    .unwrap_or(OsStr::new("cargo")),
                runner.root,
            ));
            command.current_dir(runner.root).args(args);
            command
        };
        let audit = PublishAudit::try_from(runner.root)?;
        <()>::try_from(&audit)?;
        let metadata = Output::try_from(Execution::from(cargo(&[
            "metadata",
            "--format-version",
            "1",
            "--locked",
        ])))?;
        let metadata_json = String::from_utf8(metadata.stdout)?;
        LicenseAudit::try_from((metadata_json.as_str(), audit.as_ref()))?;
        let target = runner.target.join("sdk-package");
        let mut command = cargo(&[
            "package",
            "--locked",
            "--no-verify",
            "--exclude-lockfile",
            "--allow-dirty",
            "--registry",
            "crates-io",
        ]);
        for spec in audit.as_ref() {
            command.args(["-p", spec.name.as_str()]);
        }
        command
            .arg("--target-dir")
            .arg(&target)
            .env("VMUX_SKIP_DX_BUILD", "1");
        <()>::try_from(Execution::from(command))?;
        println!(
            "Verified manifests, licenses, and crate packages for {} publishable workspace crates",
            audit.as_ref().len()
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdk_closure_crate_cannot_depend_on_non_sdk_closure_workspace_crate() {
        let positions = BTreeMap::from([
            ("optional_native_core", (0, LicenseTier::Sdk, false)),
            ("vmux_ecs", (1, LicenseTier::Sdk, true)),
        ]);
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
        let errors = Vec::<String>::from(DependencyAudit {
            expected_version: "=0.0.35",
            positions: &positions,
            spec: &spec,
            index: 1,
            manifest: &manifest,
        });
        assert!(
            errors
                .iter()
                .any(|error| error.contains("non-SDK-closure crate optional_native_core")),
            "{errors:?}"
        );
    }
}
