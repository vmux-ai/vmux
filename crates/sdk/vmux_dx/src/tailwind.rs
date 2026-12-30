use std::ffi::OsString;
use std::path::{Path, PathBuf};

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

struct DetectedConfig(Option<PathBuf>);

impl From<&Path> for DetectedConfig {
    fn from(project_root: &Path) -> Self {
        for candidate in CONFIG_FILES {
            let path = project_root.join(candidate);
            if ReadSymlinkMetadata::try_from(path.clone())
                .is_ok_and(|metadata| metadata.0.is_file() && !metadata.0.file_type().is_symlink())
            {
                return Self(Some(path));
            }
        }
        Self(None)
    }
}

pub struct DetectedTailwindTarget(pub Option<TailwindTarget>);

impl From<&Path> for DetectedTailwindTarget {
    fn from(project_root: &Path) -> Self {
        let config = DetectedConfig::from(project_root).0;
        let has_config = config.is_some();
        let mut entry = None;
        let mut fallback = None;
        for candidate in ENTRY_FILES {
            let path = project_root.join(candidate);
            if !ReadSymlinkMetadata::try_from(path.clone())
                .is_ok_and(|metadata| metadata.0.is_file() && !metadata.0.file_type().is_symlink())
            {
                continue;
            }
            if let Ok(source) =
                vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
                && (source.contains("@import \"tailwindcss\"")
                    || source.contains("@import 'tailwindcss'")
                    || source.contains("@tailwind"))
            {
                entry = Some(*candidate);
                break;
            }
            if has_config && fallback.is_none() {
                fallback = Some(*candidate);
            }
        }
        let Some(relative) = entry
            .or(fallback)
            .or_else(|| has_config.then_some(ENTRY_FILES[0]))
        else {
            return Self(None);
        };
        let input = project_root.join(relative);
        let output = if relative == "tailwind.input.css" {
            project_root.join("public/style.css")
        } else {
            match input.parent() {
                Some(parent) => parent.join("tailwind.out.css"),
                None => project_root.join("tailwind.out.css"),
            }
        };
        Self(Some(TailwindTarget {
            root: project_root.to_path_buf(),
            input,
            output,
            config,
        }))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TailwindPlan {
    pub target: TailwindTarget,
    pub minify: bool,
}

impl<P: AsRef<Path>> TryFrom<(P, bool)> for TailwindPlan {
    type Error = ();

    fn try_from((project_root, minify): (P, bool)) -> Result<Self, ()> {
        let target = DetectedTailwindTarget::from(project_root.as_ref())
            .0
            .ok_or(())?;
        Ok(Self { target, minify })
    }
}

impl<P: AsRef<Path>> TryFrom<(P, &str, bool)> for TailwindPlan {
    type Error = ();

    fn try_from((root, platform, minify): (P, &str, bool)) -> Result<Self, ()> {
        let root = root.as_ref();
        if let Ok(config) = crate::project_config::DxProjectConfig::try_from(root)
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
                    if ReadSymlinkMetadata::try_from(input_path.clone()).is_ok_and(|metadata| {
                        metadata.0.is_file() && !metadata.0.file_type().is_symlink()
                    }) {
                        return Ok(Self {
                            target: TailwindTarget {
                                root: directory.clone(),
                                input: input_path,
                                output: directory.join(output),
                                config: DetectedConfig::from(directory.as_path()).0,
                            },
                            minify,
                        });
                    }
                } else if let Ok(plan) = Self::try_from((directory.as_path(), minify)) {
                    return Ok(plan);
                }
            }
            return Err(());
        }
        Self::try_from((root, minify))
    }
}

impl From<&TailwindPlan> for Vec<OsString> {
    fn from(plan: &TailwindPlan) -> Self {
        let input = plan
            .target
            .input
            .strip_prefix(&plan.target.root)
            .unwrap_or(&plan.target.input);
        let output = plan
            .target
            .output
            .strip_prefix(&plan.target.root)
            .unwrap_or(&plan.target.output);
        let mut args = vec![
            OsString::from("-i"),
            input.as_os_str().to_owned(),
            OsString::from("-o"),
            output.as_os_str().to_owned(),
        ];
        if plan.minify {
            args.push(OsString::from("--minify"));
        }
        args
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

        let plan = TailwindPlan::try_from((root, false)).ok().unwrap();
        assert_eq!(plan.target.root, root);
        assert_eq!(plan.target.input, root.join("assets/index.css"));
        assert_eq!(plan.target.output, root.join("assets/tailwind.out.css"));
        assert_eq!(plan.target.config, None);
        assert!(!plan.minify);
        assert_eq!(
            Vec::<OsString>::from(&plan),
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

        let plan = TailwindPlan::try_from((root, true)).ok().unwrap();
        assert_eq!(plan.target.input, root.join("tailwind.input.css"));
        assert_eq!(plan.target.output, root.join("public/style.css"));
        assert!(plan.minify);
        assert_eq!(
            Vec::<OsString>::from(&plan),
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

        let plan = TailwindPlan::try_from((root, false)).ok().unwrap();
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

            let plan = TailwindPlan::try_from((root, true)).ok().unwrap();
            assert_eq!(plan.target.config, Some(root.join(config_name)));
            assert_eq!(plan.target.input, root.join("assets/tailwind.css"));
            assert_eq!(plan.target.output, root.join("assets/tailwind.out.css"));
            assert_eq!(
                Vec::<OsString>::from(&plan),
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
        let plan = TailwindPlan::try_from((root, false)).ok().unwrap();
        assert_eq!(plan.target.config, Some(root.join("tailwind.config.js")));
        assert_eq!(plan.target.input, root.join("assets/index.css"));
        assert_eq!(plan.target.output, root.join("assets/tailwind.out.css"));
    }

    #[test]
    fn skips_directories_without_tailwind_config_or_directives() {
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(TailwindPlan::try_from((empty.path(), false)).ok(), None);

        let plain_css = tempfile::tempdir().unwrap();
        fs::create_dir_all(plain_css.path().join("assets")).unwrap();
        fs::write(
            plain_css.path().join("assets/index.css"),
            "body { color: inherit; }\n",
        )
        .unwrap();
        assert_eq!(TailwindPlan::try_from((plain_css.path(), true)).ok(), None);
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

        let desktop = TailwindPlan::try_from((root, "desktop", true)).unwrap();
        assert_eq!(desktop.target.root, root.join("crates/sdk/demo_ui"));
        assert!(desktop.minify);

        assert!(TailwindPlan::try_from((root, "ios", false)).is_err());

        let example = TailwindPlan::try_from((root, "example", false)).unwrap();
        assert_eq!(example.target.root, root.join("examples"));
        assert!(!example.minify);
    }
}
