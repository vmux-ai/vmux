use std::path::{Path, PathBuf};

use proc_macro2::Span;
use syn::LitStr;

const CRATE_MANIFEST_PATHS: [&str; 4] =
    ["vmux.ron", "src/vmux.ron", "feature.ron", "src/feature.ron"];

pub(crate) struct ManifestPathResolver<'a> {
    pub(crate) explicit: Option<&'a LitStr>,
    pub(crate) span: Span,
}

impl ManifestPathResolver<'_> {
    pub(crate) fn resolve(
        &self,
        call_site_file: Option<&Path>,
        manifest_root: Option<&Path>,
    ) -> syn::Result<(PathBuf, LitStr)> {
        let roots = ManifestRoots::from_paths(call_site_file, manifest_root);
        if let Some(explicit) = self.explicit {
            let resolved = roots.resolve_explicit(explicit, manifest_root)?;
            DuplicateGuard(roots.crate_root.as_deref()).check(&resolved, explicit.span())?;
            return Ok((resolved, explicit.clone()));
        }
        if let (Some(dir), Some(root)) =
            (roots.call_site_dir.as_deref(), roots.crate_root.as_deref())
            && dir != root
            && dir != root.join("src")
            && let Some(local) = Self::discover_nested(dir, self.span)?
        {
            return Ok(local);
        }
        let root = roots.crate_root.as_deref().ok_or_else(|| {
            syn::Error::new(
                self.span,
                "CARGO_MANIFEST_DIR is not set for manifest codegen",
            )
        })?;
        let found: Vec<PathBuf> = CRATE_MANIFEST_PATHS
            .into_iter()
            .map(|rel| root.join(rel))
            .filter(|path| path.is_file())
            .collect();
        if found.len() > 1 {
            let list = found
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(syn::Error::new(
                self.span,
                format!("duplicate crate manifests in {}: {list}", root.display()),
            ));
        }
        let resolved = found.into_iter().next().ok_or_else(|| {
            syn::Error::new(
                self.span,
                format!(
                    "no crate manifest found in {}; expected vmux.ron, src/vmux.ron, feature.ron, or src/feature.ron",
                    root.display()
                ),
            )
        })?;
        let include = match roots.call_site_dir.as_deref() {
            Some(dir) => RelativeInclude(dir).path_to(&resolved),
            None => resolved.to_string_lossy().replace('\\', "/"),
        };
        Ok((resolved, LitStr::new(&include, self.span)))
    }

    fn discover_nested(dir: &Path, span: Span) -> syn::Result<Option<(PathBuf, LitStr)>> {
        let local: Vec<(&str, PathBuf)> = ["vmux.ron", "feature.ron"]
            .into_iter()
            .map(|name| (name, dir.join(name)))
            .filter(|(_, path)| path.is_file())
            .collect();
        if local.len() > 1 {
            return Err(syn::Error::new(
                span,
                format!(
                    "duplicate manifests in {}: vmux.ron and feature.ron",
                    dir.display()
                ),
            ));
        }
        Ok(local
            .into_iter()
            .next()
            .map(|(name, path)| (path, LitStr::new(name, span))))
    }
}

struct ManifestRoots {
    call_site_dir: Option<PathBuf>,
    crate_root: Option<PathBuf>,
}

impl ManifestRoots {
    fn from_paths(call_site_file: Option<&Path>, manifest_root: Option<&Path>) -> Self {
        let call_site_dir = Self::call_site_dir(call_site_file, manifest_root);
        let crate_root = Self::crate_root(call_site_dir.as_deref(), manifest_root);
        Self {
            call_site_dir,
            crate_root,
        }
    }

    fn call_site_dir(
        call_site_file: Option<&Path>,
        manifest_root: Option<&Path>,
    ) -> Option<PathBuf> {
        let dir = call_site_file.and_then(Path::parent)?;
        if dir.is_absolute() {
            return Some(dir.to_path_buf());
        }
        if let Some(root) = manifest_root {
            for ancestor in root.ancestors() {
                let candidate = ancestor.join(dir);
                if candidate.is_dir() {
                    return Some(candidate);
                }
            }
        }
        Some(dir.to_path_buf())
    }

    fn crate_root(call_site_dir: Option<&Path>, manifest_root: Option<&Path>) -> Option<PathBuf> {
        if let (Some(dir), Some(root)) = (call_site_dir, manifest_root) {
            if dir.starts_with(root) {
                return Some(root.to_path_buf());
            }
            return Some(if dir.file_name().is_some_and(|name| name == "src") {
                dir.parent().unwrap_or(dir).to_path_buf()
            } else {
                dir.to_path_buf()
            });
        }
        if let Some(root) = manifest_root {
            return Some(root.to_path_buf());
        }
        call_site_dir.map(|dir| {
            if dir.file_name().is_some_and(|name| name == "src") {
                dir.parent().unwrap_or(dir).to_path_buf()
            } else {
                dir.to_path_buf()
            }
        })
    }

    fn resolve_explicit(
        &self,
        explicit: &LitStr,
        manifest_root: Option<&Path>,
    ) -> syn::Result<PathBuf> {
        let raw = explicit.value();
        let relative = Path::new(&raw);
        if relative.is_absolute() {
            return Ok(relative.to_path_buf());
        }
        if let Some(dir) = self.call_site_dir.as_deref() {
            let direct = dir.join(relative);
            if direct.exists() {
                return Ok(direct);
            }
        }
        let root = manifest_root.ok_or_else(|| {
            syn::Error::new_spanned(
                explicit,
                "CARGO_MANIFEST_DIR is not set for manifest codegen",
            )
        })?;
        for candidate in [
            root.join("src").join(relative),
            root.join(relative),
            root.join("tests").join(relative),
        ] {
            if candidate.exists() {
                return Ok(candidate);
            }
        }
        Ok(root.join(relative))
    }
}

struct DuplicateGuard<'a>(Option<&'a Path>);

impl DuplicateGuard<'_> {
    fn check(&self, resolved: &Path, span: Span) -> syn::Result<()> {
        let name = resolved.file_name().and_then(|value| value.to_str());
        if !matches!(name, Some("vmux.ron" | "feature.ron")) {
            return Ok(());
        }
        let canonical = resolved.canonicalize().ok();
        if let Some(root) = self.0 {
            let existing: Vec<PathBuf> = CRATE_MANIFEST_PATHS
                .into_iter()
                .map(|rel| root.join(rel))
                .filter(|path| path.is_file())
                .collect();
            let in_crate_slots = existing.iter().any(|candidate| {
                candidate == resolved
                    || canonical.is_some() && candidate.canonicalize().ok() == canonical
            });
            if in_crate_slots && existing.len() > 1 {
                let list = existing
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(syn::Error::new(
                    span,
                    format!("duplicate crate manifests in {}: {list}", root.display()),
                ));
            }
            if in_crate_slots {
                return Ok(());
            }
        }
        if let Some(parent) = resolved.parent()
            && parent.join("vmux.ron").is_file()
            && parent.join("feature.ron").is_file()
        {
            return Err(syn::Error::new(
                span,
                format!(
                    "duplicate manifests in {}: vmux.ron and feature.ron",
                    parent.display()
                ),
            ));
        }
        Ok(())
    }
}

struct RelativeInclude<'a>(&'a Path);

impl RelativeInclude<'_> {
    fn path_to(&self, target: &Path) -> String {
        let from = self
            .0
            .canonicalize()
            .unwrap_or_else(|_| self.0.to_path_buf());
        let to = target
            .canonicalize()
            .unwrap_or_else(|_| target.to_path_buf());
        let from_parts: Vec<_> = from.components().collect();
        let to_parts: Vec<_> = to.components().collect();
        let common = from_parts
            .iter()
            .zip(&to_parts)
            .take_while(|(left, right)| left == right)
            .count();
        let mut segments = Vec::new();
        for _ in common..from_parts.len() {
            segments.push("..".to_string());
        }
        for component in &to_parts[common..] {
            segments.push(component.as_os_str().to_string_lossy().into_owned());
        }
        segments.join("/")
    }
}
