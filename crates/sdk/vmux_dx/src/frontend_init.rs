use std::env;
use std::error::Error;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliFlag, CliInvocation};
use vmux_path::{AtomicPublication, BoundedSymlink};

use crate::Result;
use crate::frontend::FrontendPackageManager;
use crate::fs_jobs::ReadSymlinkMetadata;
use crate::project_config::ProjectConfig;

const CANDIDATE_DIRS: &[&str] = &[".", "web", "frontend", "app", "client"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FrontendInitPlan {
    pub(crate) root: PathBuf,
    pub(crate) project_name: String,
    pub(crate) frontend_rel_dir: String,
    pub(crate) package_manager: FrontendPackageManager,
    pub(crate) dev: String,
    pub(crate) build: String,
    pub(crate) dist: String,
    pub(crate) url: String,
    pub(crate) codegen_out: Option<String>,
    pub(crate) has_cargo_toml: bool,
    pub(crate) updated_package_json: Option<String>,
    pub(crate) vmux_toml_contents: String,
}

impl TryFrom<(&Path, Option<&str>, bool)> for FrontendInitPlan {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, explicit_dir, force): (&Path, Option<&str>, bool)) -> Result<Self> {
        let frontend_rel_dir = String::try_from(FrontendDirLocator { root, explicit_dir })?;
        let frontend_abs = if frontend_rel_dir == "." {
            root.to_path_buf()
        } else {
            root.join(&frontend_rel_dir)
        };
        let package_json_path = frontend_abs.join("package.json");
        let raw_pkg =
            String::try_from(BoundedSymlink(package_json_path.as_ref(), 16 * 1024 * 1024))
                .map_err(|error| format!("Cannot read {}: {error}", package_json_path.display()))?;
        let mut pkg: Value = serde_json::from_str(&raw_pkg)
            .map_err(|error| format!("Invalid {}: {error}", package_json_path.display()))?;
        let pm = FrontendPackageManager::from((frontend_abs.as_path(), root));
        let inspected = InspectedFrontend::from((
            PackageJsonInspector(&pkg),
            frontend_rel_dir.as_str(),
            frontend_abs.as_path(),
            pm,
        ));
        let project_name = if let Ok(raw_cargo) = String::try_from(BoundedSymlink(
            (root.join("Cargo.toml")).as_ref(),
            16 * 1024 * 1024,
        )) && let Ok(parsed) = toml::from_str::<toml::Table>(&raw_cargo)
            && let Some(name) = parsed
                .get("package")
                .and_then(|pkg| pkg.get("name"))
                .and_then(toml::Value::as_str)
            && !name.trim().is_empty()
        {
            name.trim().to_owned()
        } else if let Some(name) = pkg
            .get("name")
            .and_then(Value::as_str)
            .map(|name| name.rsplit('/').next().unwrap_or(name).trim())
            .filter(|cleaned| !cleaned.is_empty())
        {
            name.to_owned()
        } else {
            root.file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .unwrap_or("vmux_app")
                .to_owned()
        };
        let has_cargo_toml = ReadSymlinkMetadata::try_from(root.join("Cargo.toml")).is_ok();
        let updated_package_json = Option::<String>::try_from(PackageJsonPatcher {
            pkg: &mut pkg,
            rel_dir: frontend_rel_dir.as_str(),
            version: env!("CARGO_PKG_VERSION"),
        })?;
        let vmux_toml_contents = String::try_from(VmuxTomlUpdater {
            root,
            project_name: &project_name,
            has_cargo_toml,
            force,
            rel_dir: frontend_rel_dir.as_str(),
            inspected: &inspected,
        })?;
        Ok(Self {
            root: root.to_path_buf(),
            project_name,
            frontend_rel_dir,
            package_manager: pm,
            dev: inspected.dev,
            build: inspected.build,
            dist: inspected.dist,
            url: inspected.url,
            codegen_out: inspected.codegen_out,
            has_cargo_toml,
            updated_package_json,
            vmux_toml_contents,
        })
    }
}

impl TryFrom<&FrontendInitPlan> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(plan: &FrontendInitPlan) -> Result<Self> {
        let vmux_toml = plan.root.join("vmux.toml");
        ProjectConfig::try_from((&plan.vmux_toml_contents, &vmux_toml))?;
        AtomicPublication::from((vmux_toml.as_ref(), plan.vmux_toml_contents.as_bytes())).result?;
        if let Some(updated_pkg) = &plan.updated_package_json {
            let pkg_path = if plan.frontend_rel_dir == "." {
                plan.root.join("package.json")
            } else {
                plan.root.join(&plan.frontend_rel_dir).join("package.json")
            };
            AtomicPublication::from((pkg_path.as_ref(), updated_pkg.as_bytes())).result?;
        }
        Ok(())
    }
}

impl TryFrom<&CliInvocation> for FrontendInitPlan {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(invocation: &CliInvocation) -> Result<Self> {
        if !CliFlag::from((invocation, "js")).0 {
            return Err("Specify --js to initialize [targets.frontend] in vmux.toml".into());
        }
        let root = CliArgOsValue::from((invocation, "path"))
            .0
            .map(PathBuf::from)
            .map_or_else(env::current_dir, Ok)?;
        let dir = CliArgValue::from((invocation, "dir")).0;
        let force = CliFlag::from((invocation, "force")).0;
        let plan = Self::try_from((root.as_path(), dir, force))?;
        <()>::try_from(&plan)?;
        println!(
            "Initialized [targets.frontend] ({}, dir '{}') in {}",
            plan.package_manager.as_ref(),
            plan.frontend_rel_dir,
            plan.root.join("vmux.toml").display()
        );
        if plan.updated_package_json.is_some() {
            println!(
                "Wired @vmux/sdk into {}/package.json",
                plan.frontend_rel_dir
            );
        }
        println!("Next: run `vmux serve` to launch the Rust ECS host and frontend together.");
        Ok(plan)
    }
}

struct FrontendDirLocator<'a> {
    root: &'a Path,
    explicit_dir: Option<&'a str>,
}

impl TryFrom<FrontendDirLocator<'_>> for String {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(locator: FrontendDirLocator<'_>) -> Result<Self> {
        if let Some(dir) = locator
            .explicit_dir
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let candidate = if dir == "." {
                locator.root.to_path_buf()
            } else {
                locator.root.join(dir)
            };
            if ReadSymlinkMetadata::try_from(candidate.join("package.json")).is_err() {
                return Err(format!(
                    "No package.json found in '{}'; pass --dir pointing to your JS/TS app",
                    candidate.display()
                )
                .into());
            }
            return Ok(dir.to_owned());
        }
        for candidate in CANDIDATE_DIRS {
            let path = if *candidate == "." {
                locator.root.join("package.json")
            } else {
                locator.root.join(candidate).join("package.json")
            };
            if ReadSymlinkMetadata::try_from(path).is_ok() {
                return Ok((*candidate).to_owned());
            }
        }
        Err(format!(
            "No package.json found under '{}' (checked ., web, frontend, app, client); pass --dir <DIR>",
            locator.root.display()
        )
        .into())
    }
}

struct InspectedFrontend {
    dev: String,
    build: String,
    dist: String,
    url: String,
    codegen_out: Option<String>,
}

struct PackageJsonInspector<'a>(&'a Value);

impl
    From<(
        PackageJsonInspector<'_>,
        &str,
        &Path,
        FrontendPackageManager,
    )> for InspectedFrontend
{
    fn from(
        (inspector, rel_dir, abs_dir, pm): (
            PackageJsonInspector<'_>,
            &str,
            &Path,
            FrontendPackageManager,
        ),
    ) -> Self {
        let has_dependency = |name: &str| {
            ["dependencies", "devDependencies"].iter().any(|section| {
                inspector
                    .0
                    .get(*section)
                    .and_then(Value::as_object)
                    .is_some_and(|deps| deps.contains_key(name))
            })
        };
        let scripts = inspector.0.get("scripts").and_then(Value::as_object);
        let dev_script = if scripts.is_some_and(|map| map.contains_key("dev")) {
            "dev"
        } else if scripts.is_some_and(|map| map.contains_key("start")) {
            "start"
        } else {
            "dev"
        };
        let is_next = has_dependency("next");
        let dist_leaf = if is_next { ".next" } else { "dist" };
        let dist = if rel_dir == "." {
            dist_leaf.to_owned()
        } else {
            format!("{rel_dir}/{dist_leaf}")
        };
        let url = if is_next {
            "http://127.0.0.1:3000".to_owned()
        } else {
            "http://127.0.0.1:5173".to_owned()
        };
        let has_ts = has_dependency("typescript")
            || ReadSymlinkMetadata::try_from(abs_dir.join("tsconfig.json")).is_ok();
        let codegen_out = if has_ts || ReadSymlinkMetadata::try_from(abs_dir.join("src")).is_ok() {
            let file = if has_ts {
                "src/contracts.ts"
            } else {
                "src/contracts.js"
            };
            Some(if rel_dir == "." {
                file.to_owned()
            } else {
                format!("{rel_dir}/{file}")
            })
        } else {
            None
        };
        let cmd_prefix: &'static str = pm.into();
        Self {
            dev: format!("{cmd_prefix} {dev_script}"),
            build: format!("{cmd_prefix} build"),
            dist,
            url,
            codegen_out,
        }
    }
}

struct PackageJsonPatcher<'a> {
    pkg: &'a mut Value,
    rel_dir: &'a str,
    version: &'a str,
}

impl TryFrom<PackageJsonPatcher<'_>> for Option<String> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(patcher: PackageJsonPatcher<'_>) -> Result<Self> {
        let Some(root) = patcher.pkg.as_object_mut() else {
            return Err("package.json root must be a JSON object".into());
        };
        let mut changed = false;
        let deps = root
            .entry("dependencies")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(deps_map) = deps.as_object_mut()
            && !deps_map.contains_key("@vmux/sdk")
        {
            deps_map.insert(
                "@vmux/sdk".to_owned(),
                Value::String(format!("^{}", patcher.version)),
            );
            changed = true;
        }
        let scripts = root
            .entry("scripts")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(scripts_map) = scripts.as_object_mut()
            && !scripts_map.contains_key("codegen")
        {
            let src_arg = if patcher.rel_dir == "." {
                "src"
            } else {
                "../src"
            };
            scripts_map.insert(
                "codegen".to_owned(),
                Value::String(format!(
                    "vmux dx codegen --from-rust {src_arg} --out src/contracts.ts"
                )),
            );
            changed = true;
        }
        if !changed {
            return Ok(None);
        }
        let mut formatted = serde_json::to_string_pretty(&patcher.pkg)?;
        formatted.push('\n');
        Ok(Some(formatted))
    }
}

struct VmuxTomlUpdater<'a> {
    root: &'a Path,
    project_name: &'a str,
    has_cargo_toml: bool,
    force: bool,
    rel_dir: &'a str,
    inspected: &'a InspectedFrontend,
}

impl TryFrom<VmuxTomlUpdater<'_>> for String {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(updater: VmuxTomlUpdater<'_>) -> Result<Self> {
        let mut block = format!(
            "[targets.frontend]\ndir = {:?}\ndev = {:?}\nbuild = {:?}\ndist = {:?}\nurl = {:?}\n",
            updater.rel_dir,
            updater.inspected.dev,
            updater.inspected.build,
            updater.inspected.dist,
            updater.inspected.url
        );
        if let Some(out) = &updater.inspected.codegen_out {
            block.push_str(&format!("codegen_out = {out:?}\n"));
        }
        let path = updater.root.join("vmux.toml");
        if ReadSymlinkMetadata::try_from(path.clone()).is_ok() {
            let existing = String::try_from(BoundedSymlink(path.as_ref(), 16 * 1024 * 1024))?;
            let parsed = ProjectConfig::try_from((&existing, &path))?;
            if parsed.targets.frontend.is_some() && !updater.force {
                return Err(format!(
                    "{} already declares [targets.frontend]; pass --force to replace it",
                    path.display()
                )
                .into());
            }
            if parsed.targets.frontend.is_none() {
                let mut merged = existing;
                if !merged.ends_with('\n') {
                    merged.push('\n');
                }
                merged.push('\n');
                merged.push_str(&block);
                return Ok(merged);
            }
        }
        let service_section = if updater.has_cargo_toml {
            format!(
                "[targets.service]\npackage = {:?}\nbin = {:?}\n\n",
                updater.project_name, updater.project_name
            )
        } else {
            Self::new()
        };
        Ok(format!(
            "[project]\nname = {:?}\nkind = \"app\"\n\n{service_section}{block}",
            updater.project_name
        ))
    }
}
