use std::ffi::OsString;
use std::path::{Path, PathBuf};

use vmux_job::Job;

use crate::fs_jobs::ReadSymlinkMetadata;

const CONFIG_FILES: &[&str] = &[
    "tailwind.config.js",
    "tailwind.config.cjs",
    "tailwind.config.mjs",
    "tailwind.config.ts",
];

const ENTRY_FILES: &[&str] = &[
    "assets/tailwind.css",
    "assets/index.css",
    "tailwind.input.css",
    "src/tailwind.css",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TailwindTarget {
    pub root: PathBuf,
    pub input: PathBuf,
    pub output: PathBuf,
    pub config: Option<PathBuf>,
}

impl TailwindTarget {
    pub fn detect(project_root: &Path) -> Option<Self> {
        let config = Self::detect_config(project_root);
        let entry = Self::detect_entry(project_root, config.is_some());
        let (input, output) = match entry {
            Some(relative) => (
                project_root.join(relative),
                Self::output_path(project_root, relative),
            ),
            None if config.is_some() => (
                project_root.join(ENTRY_FILES[0]),
                Self::output_path(project_root, ENTRY_FILES[0]),
            ),
            None => return None,
        };
        Some(Self {
            root: project_root.to_path_buf(),
            input,
            output,
            config,
        })
    }

    pub fn contains_directive(source: &str) -> bool {
        source.contains("@import \"tailwindcss\"")
            || source.contains("@import 'tailwindcss'")
            || source.contains("@tailwind")
    }

    fn detect_config(project_root: &Path) -> Option<PathBuf> {
        for candidate in CONFIG_FILES {
            let path = project_root.join(candidate);
            if ReadSymlinkMetadata(path.clone())
                .run()
                .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
            {
                return Some(path);
            }
        }
        None
    }

    fn detect_entry(project_root: &Path, has_config: bool) -> Option<&'static str> {
        let mut fallback = None;
        for candidate in ENTRY_FILES {
            let path = project_root.join(candidate);
            if !ReadSymlinkMetadata(path.clone())
                .run()
                .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
            {
                continue;
            }
            if let Ok(source) =
                vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
                && Self::contains_directive(&source)
            {
                return Some(candidate);
            }
            if has_config && fallback.is_none() {
                fallback = Some(*candidate);
            }
        }
        fallback
    }

    fn output_path(project_root: &Path, relative_input: &str) -> PathBuf {
        if relative_input == "tailwind.input.css" {
            return project_root.join("public/style.css");
        }
        let input = project_root.join(relative_input);
        match input.parent() {
            Some(parent) => parent.join("tailwind.out.css"),
            None => project_root.join("tailwind.out.css"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TailwindPlan {
    pub target: TailwindTarget,
    pub minify: bool,
}

impl TailwindPlan {
    pub fn detect(project_root: &Path, minify: bool) -> Option<Self> {
        let target = TailwindTarget::detect(project_root)?;
        Some(Self { target, minify })
    }

    pub fn detect_workspace(root: &Path, platform: &str, minify: bool) -> Vec<Self> {
        let mut plans = Vec::new();
        if let Ok(config) = crate::project_config::DxProjectConfig::load(root)
            && !config.assets.tailwind.is_empty()
        {
            for entry in &config.assets.tailwind {
                if entry
                    .platform
                    .as_deref()
                    .is_some_and(|configured| configured != platform)
                {
                    continue;
                }
                let directory = match entry.dir.as_deref() {
                    Some(".") | None => root.to_path_buf(),
                    Some(rel) => root.join(rel),
                };
                if let (Some(input), Some(output)) =
                    (entry.input.as_deref(), entry.output.as_deref())
                {
                    let input_path = directory.join(input);
                    if ReadSymlinkMetadata(input_path.clone())
                        .run()
                        .is_ok_and(|metadata| {
                            metadata.is_file() && !metadata.file_type().is_symlink()
                        })
                    {
                        plans.push(Self {
                            target: TailwindTarget {
                                root: directory.clone(),
                                input: input_path,
                                output: directory.join(output),
                                config: TailwindTarget::detect_config(&directory),
                            },
                            minify,
                        });
                    }
                } else if let Some(plan) = TailwindConfig::detect(&directory, minify) {
                    plans.push(plan);
                }
            }
            return plans;
        }
        if let Some(plan) = TailwindConfig::detect(root, minify) {
            plans.push(plan);
        }
        plans
    }

    pub fn args(&self) -> Vec<OsString> {
        let input = self
            .target
            .input
            .strip_prefix(&self.target.root)
            .unwrap_or(&self.target.input);
        let output = self
            .target
            .output
            .strip_prefix(&self.target.root)
            .unwrap_or(&self.target.output);
        let mut args = vec![
            OsString::from("-i"),
            input.as_os_str().to_owned(),
            OsString::from("-o"),
            output.as_os_str().to_owned(),
        ];
        if self.minify {
            args.push(OsString::from("--minify"));
        }
        args
    }
}

pub struct TailwindConfig;

impl TailwindConfig {
    pub fn detect(project_root: &Path, minify: bool) -> Option<TailwindPlan> {
        TailwindPlan::detect(project_root, minify)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn detects_tailwind_v4_css_entries_and_computes_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::write(
            root.join("assets/index.css"),
            "@import \"./theme.css\";\n@import \"tailwindcss\";\n",
        )
        .unwrap();

        let plan = TailwindConfig::detect(root, false).unwrap();
        assert_eq!(plan.target.root, root);
        assert_eq!(plan.target.input, root.join("assets/index.css"));
        assert_eq!(plan.target.output, root.join("assets/tailwind.out.css"));
        assert_eq!(plan.target.config, None);
        assert!(!plan.minify);
        assert_eq!(
            plan.args(),
            vec![
                OsString::from("-i"),
                OsString::from("assets/index.css"),
                OsString::from("-o"),
                OsString::from("assets/tailwind.out.css"),
            ]
        );
    }

    #[test]
    fn detects_tailwind_input_css_with_public_style_output_and_minify_args() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("tailwind.input.css"),
            "@import 'tailwindcss';\n@source \"./src\";\n",
        )
        .unwrap();

        let plan = TailwindConfig::detect(root, true).unwrap();
        assert_eq!(plan.target.input, root.join("tailwind.input.css"));
        assert_eq!(plan.target.output, root.join("public/style.css"));
        assert!(plan.minify);
        assert_eq!(
            plan.args(),
            vec![
                OsString::from("-i"),
                OsString::from("tailwind.input.css"),
                OsString::from("-o"),
                OsString::from("public/style.css"),
                OsString::from("--minify"),
            ]
        );
    }

    #[test]
    fn detects_src_tailwind_css_and_v3_directives() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("src/tailwind.css"),
            "@tailwind base;\n@tailwind utilities;\n",
        )
        .unwrap();

        let plan = TailwindConfig::detect(root, false).unwrap();
        assert_eq!(plan.target.input, root.join("src/tailwind.css"));
        assert_eq!(plan.target.output, root.join("src/tailwind.out.css"));
    }

    #[test]
    fn detects_explicit_tailwind_config_files_with_or_without_css_entry() {
        for config_name in [
            "tailwind.config.js",
            "tailwind.config.cjs",
            "tailwind.config.mjs",
            "tailwind.config.ts",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            fs::write(root.join(config_name), "export default {};\n").unwrap();

            let plan = TailwindConfig::detect(root, true).unwrap();
            assert_eq!(plan.target.config, Some(root.join(config_name)));
            assert_eq!(plan.target.input, root.join("assets/tailwind.css"));
            assert_eq!(plan.target.output, root.join("assets/tailwind.out.css"));
            assert_eq!(
                plan.args(),
                vec![
                    OsString::from("-i"),
                    OsString::from("assets/tailwind.css"),
                    OsString::from("-o"),
                    OsString::from("assets/tailwind.out.css"),
                    OsString::from("--minify"),
                ]
            );
        }

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("tailwind.config.js"), "module.exports = {};\n").unwrap();
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::write(root.join("assets/index.css"), "body { margin: 0; }\n").unwrap();
        let plan = TailwindConfig::detect(root, false).unwrap();
        assert_eq!(plan.target.config, Some(root.join("tailwind.config.js")));
        assert_eq!(plan.target.input, root.join("assets/index.css"));
        assert_eq!(plan.target.output, root.join("assets/tailwind.out.css"));
    }

    #[test]
    fn skips_directories_without_tailwind_config_or_directives() {
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(TailwindConfig::detect(empty.path(), false), None);

        let plain_css = tempfile::tempdir().unwrap();
        fs::create_dir_all(plain_css.path().join("assets")).unwrap();
        fs::write(
            plain_css.path().join("assets/index.css"),
            "body { color: inherit; }\n",
        )
        .unwrap();
        assert_eq!(TailwindConfig::detect(plain_css.path(), true), None);
    }

    #[test]
    fn detects_workspace_targets_per_platform() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("vmux.toml"),
            r#"
[project]
name = "demo"
kind = "workspace"

[[assets.tailwind]]
platform = "desktop"
dir = "crates/sdk/demo_ui"

[[assets.tailwind]]
platform = "ios"
dir = "crates/app/demo_mobile"

[[assets.tailwind]]
platform = "example"
dir = "examples"
"#,
        )
        .unwrap();
        fs::create_dir_all(root.join("crates/sdk/demo_ui/assets")).unwrap();
        fs::write(
            root.join("crates/sdk/demo_ui/assets/index.css"),
            "@import \"tailwindcss\";\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("examples/assets")).unwrap();
        fs::write(
            root.join("examples/assets/index.css"),
            "@import \"tailwindcss\";\n",
        )
        .unwrap();

        let desktop = TailwindPlan::detect_workspace(root, "desktop", true);
        assert_eq!(desktop.len(), 1);
        assert_eq!(desktop[0].target.root, root.join("crates/sdk/demo_ui"));
        assert!(desktop[0].minify);

        let mobile = TailwindPlan::detect_workspace(root, "ios", false);
        assert!(mobile.is_empty());

        let example = TailwindPlan::detect_workspace(root, "example", false);
        assert_eq!(example.len(), 1);
        assert_eq!(example[0].target.root, root.join("examples"));
        assert!(!example[0].minify);
    }
}
