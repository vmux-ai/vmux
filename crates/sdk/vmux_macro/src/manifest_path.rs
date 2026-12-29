use std::path::{Path, PathBuf};

use proc_macro2::Span;
use syn::LitStr;

const CRATE_MANIFEST_PATHS: [&str; 4] =
    ["vmux.ron", "src/vmux.ron", "feature.ron", "src/feature.ron"];

pub(crate) struct ManifestPathResolver {
    pub(crate) resolved: PathBuf,
    pub(crate) include: LitStr,
}

impl TryFrom<(Option<&LitStr>, Span, Option<&Path>, Option<&Path>)> for ManifestPathResolver {
    type Error = syn::Error;

    fn try_from(
        (explicit, span, call_site_file, manifest_root): (
            Option<&LitStr>,
            Span,
            Option<&Path>,
            Option<&Path>,
        ),
    ) -> syn::Result<Self> {
        let roots = ManifestRoots::try_from((call_site_file, manifest_root, explicit))?;
        if let Some(explicit) = explicit
            && let Some(resolved) = roots.explicit
        {
            let _ = DuplicateGuard::try_from((
                roots.crate_root.as_deref(),
                resolved.as_path(),
                explicit.span(),
            ))?;
            return Ok(Self {
                resolved,
                include: explicit.clone(),
            });
        }
        if let (Some(dir), Some(root)) =
            (roots.call_site_dir.as_deref(), roots.crate_root.as_deref())
            && dir != root
            && dir != root.join("src")
        {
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
            if let Some((name, resolved)) = local.into_iter().next() {
                return Ok(Self {
                    resolved,
                    include: LitStr::new(name, span),
                });
            }
        }
        let root = roots.crate_root.as_deref().ok_or_else(|| {
            syn::Error::new(span, "CARGO_MANIFEST_DIR is not set for manifest codegen")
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
                span,
                format!("duplicate crate manifests in {}: {list}", root.display()),
            ));
        }
        let resolved = found.into_iter().next().ok_or_else(|| {
            syn::Error::new(
                span,
                format!(
                    "no crate manifest found in {}; expected vmux.ron, src/vmux.ron, feature.ron, or src/feature.ron",
                    root.display()
                ),
            )
        })?;
        let include = match roots.call_site_dir.as_deref() {
            Some(dir) => RelativeInclude::from((dir, resolved.as_path())).0,
            None => resolved.to_string_lossy().replace('\\', "/"),
        };
        Ok(Self {
            resolved,
            include: LitStr::new(&include, span),
        })
    }
}

struct ManifestRoots {
    call_site_dir: Option<PathBuf>,
    crate_root: Option<PathBuf>,
    explicit: Option<PathBuf>,
}

impl TryFrom<(Option<&Path>, Option<&Path>, Option<&LitStr>)> for ManifestRoots {
    type Error = syn::Error;

    fn try_from(
        (call_site_file, manifest_root, explicit_lit): (
            Option<&Path>,
            Option<&Path>,
            Option<&LitStr>,
        ),
    ) -> syn::Result<Self> {
        let call_site_dir = call_site_file.and_then(Path::parent).map(|dir| {
            if dir.is_absolute() {
                return dir.to_path_buf();
            }
            if let Some(root) = manifest_root {
                for ancestor in root.ancestors() {
                    let candidate = ancestor.join(dir);
                    if candidate.is_dir() {
                        return candidate;
                    }
                }
            }
            dir.to_path_buf()
        });
        let crate_root = match (call_site_dir.as_deref(), manifest_root) {
            (Some(dir), Some(root)) if dir.starts_with(root) => Some(root.to_path_buf()),
            (Some(dir), _) => Some(if dir.file_name().is_some_and(|name| name == "src") {
                dir.parent().unwrap_or(dir).to_path_buf()
            } else {
                dir.to_path_buf()
            }),
            (None, Some(root)) => Some(root.to_path_buf()),
            (None, None) => None,
        };
        let explicit = match explicit_lit {
            None => None,
            Some(explicit) => {
                let raw = explicit.value();
                let relative = Path::new(&raw);
                if relative.is_absolute() {
                    Some(relative.to_path_buf())
                } else if let Some(direct) = call_site_dir
                    .as_deref()
                    .map(|dir| dir.join(relative))
                    .filter(|candidate| candidate.exists())
                {
                    Some(direct)
                } else {
                    let root = manifest_root.ok_or_else(|| {
                        syn::Error::new_spanned(
                            explicit,
                            "CARGO_MANIFEST_DIR is not set for manifest codegen",
                        )
                    })?;
                    let matched = [
                        root.join("src").join(relative),
                        root.join(relative),
                        root.join("tests").join(relative),
                    ]
                    .into_iter()
                    .find(|candidate| candidate.exists());
                    Some(matched.unwrap_or_else(|| root.join(relative)))
                }
            }
        };
        Ok(Self {
            call_site_dir,
            crate_root,
            explicit,
        })
    }
}

struct DuplicateGuard;

impl TryFrom<(Option<&Path>, &Path, Span)> for DuplicateGuard {
    type Error = syn::Error;

    fn try_from((crate_root, resolved, span): (Option<&Path>, &Path, Span)) -> syn::Result<Self> {
        let name = resolved.file_name().and_then(|value| value.to_str());
        if !matches!(name, Some("vmux.ron" | "feature.ron")) {
            return Ok(Self);
        }
        let canonical = resolved.canonicalize().ok();
        if let Some(root) = crate_root {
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
                return Ok(Self);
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
        Ok(Self)
    }
}

struct RelativeInclude(String);

impl From<(&Path, &Path)> for RelativeInclude {
    fn from((base, target): (&Path, &Path)) -> Self {
        let from = base.canonicalize().unwrap_or_else(|_| base.to_path_buf());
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
        Self(segments.join("/"))
    }
}
