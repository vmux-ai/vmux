use std::path::Path;

use super::Scope;

pub(super) fn macos_path(path: &Path) -> bool {
    for component in path.components() {
        let std::path::Component::Normal(part) = component else {
            continue;
        };
        let Some(name) = part.to_str() else {
            continue;
        };
        let stem = name.strip_suffix(".rs").unwrap_or(name);
        if matches!(stem, "macos" | "darwin")
            || stem.starts_with("macos_")
            || stem.ends_with("_macos")
        {
            return true;
        }
    }
    false
}

pub(super) fn mentions_macos_cfg(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    for needle in [
        "target_os = \"macos\"",
        "target_os=\"macos\"",
        "target_os = \"ios\"",
        "target_os=\"ios\"",
    ] {
        if text.contains(needle) {
            return true;
        }
    }
    false
}

pub(super) fn framework(path: &Path) -> bool {
    if path == Path::new("crates/util/vmux_ecs/src/cli.rs")
        || path.starts_with("crates/util/vmux_ecs/src/cli")
    {
        return false;
    }
    for directory in [
        "crates/util/vmux_api",
        "crates/util/vmux_app",
        "crates/util/vmux_ecs",
        "crates/util/vmux_flex",
        "crates/util/vmux_lsp",
        "crates/util/vmux_macro",
        "crates/util/vmux_profile",
        "crates/feature/vmux_feature",
        "crates/feature/vmux_project",
        "crates/feature/vmux_extension",
        "crates/feature/vmux_layout",
    ] {
        if path.starts_with(directory) {
            return true;
        }
    }
    false
}

pub(super) fn documentation(path: &Path) -> bool {
    path == Path::new(".gitignore")
        || path.starts_with("docs")
        || (!path.starts_with("crates")
            && path.extension().is_some_and(|extension| extension == "md"))
}

pub(super) fn auxiliary_workflow(path: &Path) -> bool {
    path.starts_with(".github/workflows")
        && !matches!(
            path.to_str(),
            Some(
                ".github/workflows/ci.yml"
                    | ".github/workflows/nightly.yml"
                    | ".github/workflows/build-cef.yml"
            )
        )
}

pub(super) fn global(path: &Path) -> bool {
    if documentation(path) || Scope::policy(path) || auxiliary_workflow(path) {
        return false;
    }
    if path.file_name().is_some_and(|name| name == "Cargo.lock") {
        return !path.starts_with("website") && !path.starts_with("examples");
    }
    if matches!(
        path.to_str(),
        Some(
            "Cargo.toml"
                | "build.rs"
                | "rust-toolchain.toml"
                | "tool-versions.env"
                | ".gitattributes"
                | ".env"
        )
    ) || path.to_str().is_some_and(|path| path.starts_with(".env."))
    {
        return true;
    }
    for directory in [".cargo", ".github", "scripts", "cef", "packaging"] {
        if path.starts_with(directory) {
            return true;
        }
    }
    path.parent() == Some(Path::new("crates"))
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("build_") && name.ends_with(".rs"))
}
