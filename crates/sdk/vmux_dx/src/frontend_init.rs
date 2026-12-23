use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use vmux_ecs::cli::CliInvocation;
use vmux_job::Job;

use crate::Result;
use crate::frontend::FrontendPackageManager;
use crate::fs_jobs::ReadSymlinkMetadata;
use crate::project_config::DxProjectConfig;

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

impl FrontendInitPlan {
    pub(crate) fn build(root: &Path, explicit_dir: Option<&str>, force: bool) -> Result<Self> {
        let frontend_rel_dir = FrontendDirLocator(root).detect(explicit_dir)?;
        let frontend_abs = if frontend_rel_dir == "." {
            root.to_path_buf()
        } else {
            root.join(&frontend_rel_dir)
        };
        let package_json_path = frontend_abs.join("package.json");
        let raw_pkg = vmux_path::BoundedFile::read_following_symlinks_to_string(
            &package_json_path,
            16 * 1024 * 1024,
        )
        .map_err(|error| format!("Cannot read {}: {error}", package_json_path.display()))?;
        let mut pkg: Value = serde_json::from_str(&raw_pkg)
            .map_err(|error| format!("Invalid {}: {error}", package_json_path.display()))?;
        let pm = FrontendPackageManager::detect(&frontend_abs, root);
        let inspected = PackageJsonInspector(&pkg).inspect(&frontend_rel_dir, &frontend_abs, pm);
        let project_name = FrontendDirLocator(root).project_name(&pkg);
        let has_cargo_toml = ReadSymlinkMetadata(root.join("Cargo.toml")).run().is_ok();
        let updated_package_json =
            PackageJsonPatcher(&mut pkg).wire_sdk(&frontend_rel_dir, env!("CARGO_PKG_VERSION"))?;
        let vmux_toml_contents = VmuxTomlUpdater {
            root,
            project_name: &project_name,
            has_cargo_toml,
            force,
        }
        .render(&frontend_rel_dir, &inspected)?;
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

    pub(crate) fn write(&self) -> Result<()> {
        let vmux_toml = self.root.join("vmux.toml");
        DxProjectConfig::from_toml(&self.vmux_toml_contents, &vmux_toml)?;
        vmux_path::AtomicFile::write(&vmux_toml, self.vmux_toml_contents.as_bytes())?;
        if let Some(updated_pkg) = &self.updated_package_json {
            let pkg_path = if self.frontend_rel_dir == "." {
                self.root.join("package.json")
            } else {
                self.root.join(&self.frontend_rel_dir).join("package.json")
            };
            vmux_path::AtomicFile::write(&pkg_path, updated_pkg.as_bytes())?;
        }
        Ok(())
    }

    pub(crate) fn execute_invocation(invocation: &CliInvocation) -> Result<()> {
        if !vmux_ecs::cli::CliFlag::from((invocation, "js")).0 {
            return Err("Specify --js to initialize [targets.frontend] in vmux.toml".into());
        }
        let root = vmux_ecs::cli::CliArgOsValue::from((invocation, "path"))
            .0
            .map(PathBuf::from)
            .map_or_else(std::env::current_dir, Ok)?;
        let dir = vmux_ecs::cli::CliArgValue::from((invocation, "dir")).0;
        let force = vmux_ecs::cli::CliFlag::from((invocation, "force")).0;
        let plan = Self::build(&root, dir, force)?;
        plan.write()?;
        println!(
            "Initialized [targets.frontend] ({}, dir '{}') in {}",
            plan.package_manager.label(),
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
        Ok(())
    }
}

struct FrontendDirLocator<'a>(&'a Path);

impl FrontendDirLocator<'_> {
    fn detect(&self, explicit_dir: Option<&str>) -> Result<String> {
        if let Some(dir) = explicit_dir
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let candidate = if dir == "." {
                self.0.to_path_buf()
            } else {
                self.0.join(dir)
            };
            if ReadSymlinkMetadata(candidate.join("package.json"))
                .run()
                .is_err()
            {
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
                self.0.join("package.json")
            } else {
                self.0.join(candidate).join("package.json")
            };
            if ReadSymlinkMetadata(path).run().is_ok() {
                return Ok((*candidate).to_owned());
            }
        }
        Err(format!(
            "No package.json found under '{}' (checked ., web, frontend, app, client); pass --dir <DIR>",
            self.0.display()
        )
        .into())
    }

    fn project_name(&self, pkg: &Value) -> String {
        if let Ok(raw_cargo) = vmux_path::BoundedFile::read_following_symlinks_to_string(
            self.0.join("Cargo.toml"),
            16 * 1024 * 1024,
        ) && let Ok(parsed) = toml::from_str::<toml::Table>(&raw_cargo)
            && let Some(name) = parsed
                .get("package")
                .and_then(|pkg| pkg.get("name"))
                .and_then(toml::Value::as_str)
            && !name.trim().is_empty()
        {
            return name.trim().to_owned();
        }
        if let Some(name) = pkg.get("name").and_then(Value::as_str) {
            let cleaned = name.rsplit('/').next().unwrap_or(name).trim();
            if !cleaned.is_empty() {
                return cleaned.to_owned();
            }
        }
        self.0
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("vmux_app")
            .to_owned()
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

impl PackageJsonInspector<'_> {
    fn inspect(
        &self,
        rel_dir: &str,
        abs_dir: &Path,
        pm: FrontendPackageManager,
    ) -> InspectedFrontend {
        let scripts = self.0.get("scripts").and_then(Value::as_object);
        let dev_script = if scripts.is_some_and(|map| map.contains_key("dev")) {
            "dev"
        } else if scripts.is_some_and(|map| map.contains_key("start")) {
            "start"
        } else {
            "dev"
        };
        let is_next = self.has_dependency("next");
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
        let has_ts = self.has_dependency("typescript")
            || ReadSymlinkMetadata(abs_dir.join("tsconfig.json"))
                .run()
                .is_ok();
        let codegen_out = if has_ts || ReadSymlinkMetadata(abs_dir.join("src")).run().is_ok() {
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
        InspectedFrontend {
            dev: pm.script_command(dev_script),
            build: pm.script_command("build"),
            dist,
            url,
            codegen_out,
        }
    }

    fn has_dependency(&self, name: &str) -> bool {
        ["dependencies", "devDependencies"].iter().any(|section| {
            self.0
                .get(*section)
                .and_then(Value::as_object)
                .is_some_and(|deps| deps.contains_key(name))
        })
    }
}

struct PackageJsonPatcher<'a>(&'a mut Value);

impl PackageJsonPatcher<'_> {
    fn wire_sdk(&mut self, rel_dir: &str, version: &str) -> Result<Option<String>> {
        let Some(root) = self.0.as_object_mut() else {
            return Err("package.json root must be a JSON object".into());
        };
        let mut changed = false;
        let deps = root
            .entry("dependencies")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(deps_map) = deps.as_object_mut()
            && !deps_map.contains_key("@vmux/sdk")
        {
            deps_map.insert("@vmux/sdk".to_owned(), Value::String(format!("^{version}")));
            changed = true;
        }
        let scripts = root
            .entry("scripts")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(scripts_map) = scripts.as_object_mut()
            && !scripts_map.contains_key("codegen")
        {
            let src_arg = if rel_dir == "." { "src" } else { "../src" };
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
        let mut formatted = serde_json::to_string_pretty(&self.0)?;
        formatted.push('\n');
        Ok(Some(formatted))
    }
}

struct VmuxTomlUpdater<'a> {
    root: &'a Path,
    project_name: &'a str,
    has_cargo_toml: bool,
    force: bool,
}

impl VmuxTomlUpdater<'_> {
    fn render(&self, rel_dir: &str, inspected: &InspectedFrontend) -> Result<String> {
        let mut block = format!(
            "[targets.frontend]\ndir = {:?}\ndev = {:?}\nbuild = {:?}\ndist = {:?}\nurl = {:?}\n",
            rel_dir, inspected.dev, inspected.build, inspected.dist, inspected.url
        );
        if let Some(out) = &inspected.codegen_out {
            block.push_str(&format!("codegen_out = {out:?}\n"));
        }
        let path = self.root.join("vmux.toml");
        if ReadSymlinkMetadata(path.clone()).run().is_ok() {
            let existing =
                vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)?;
            let parsed = DxProjectConfig::from_toml(&existing, &path)?;
            if parsed.targets.frontend.is_some() && !self.force {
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
        let service_section = if self.has_cargo_toml {
            format!(
                "[targets.service]\npackage = {:?}\nbin = {:?}\n\n",
                self.project_name, self.project_name
            )
        } else {
            String::new()
        };
        Ok(format!(
            "[project]\nname = {:?}\nkind = \"app\"\n\n{service_section}{block}",
            self.project_name
        ))
    }
}
