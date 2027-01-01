use std::path::{Path, PathBuf};

use vmux_contract::knowledge::KNOWLEDGE_PAGE_URL;

use super::{CodeDirectory, CodeLanding};

struct PdfPageTarget<'a>(&'a str);

impl
    From<(
        PdfPageTarget<'_>,
        Result<&Path, String>,
        &Path,
        Option<&Path>,
    )> for FilePageTarget
{
    fn from(
        (target, projects, knowledge_root, file_landing): (
            PdfPageTarget<'_>,
            Result<&Path, String>,
            &Path,
            Option<&Path>,
        ),
    ) -> Self {
        let requested = url::Url::parse(target.0).ok().and_then(|parsed| {
            parsed
                .query_pairs()
                .find(|(k, _)| k == "path")
                .map(|(_, v)| PathBuf::from(v.into_owned()))
        });
        let Some(candidate) = requested else {
            return Self {
                path: Some(
                    file_landing
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| knowledge_root.to_path_buf()),
                ),
                error: String::new(),
            };
        };
        let Ok(canonical) = candidate.canonicalize() else {
            return Self {
                path: None,
                error: format!("PDF file not found: {}", candidate.display()),
            };
        };
        if !canonical.is_file()
            || !canonical
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        {
            return Self {
                path: None,
                error: "vmux://pdf only opens .pdf files".into(),
            };
        }
        let mut allowed_roots = Vec::new();
        if let Ok(root) = knowledge_root.canonicalize() {
            allowed_roots.push(root);
        }
        if let Ok(Ok(root)) = projects.map(Path::canonicalize) {
            allowed_roots.push(root);
        }
        if let Some(landing) = file_landing
            && let Ok(root) = landing.canonicalize()
        {
            allowed_roots.push(if root.is_dir() {
                root
            } else {
                root.parent().map(Path::to_path_buf).unwrap_or(root)
            });
        }
        if !allowed_roots.iter().any(|root| canonical.starts_with(root)) {
            return Self {
                path: None,
                error: "PDF path is outside allowed workspace and knowledge roots".into(),
            };
        }
        Self {
            path: Some(canonical),
            error: String::new(),
        }
    }
}

pub(super) struct FilePageTarget {
    pub(super) path: Option<PathBuf>,
    pub(super) error: String,
}

impl
    TryFrom<(
        &str,
        Result<&Path, String>,
        &Path,
        Option<&Path>,
        Option<&Path>,
    )> for FilePageTarget
{
    type Error = ();

    fn try_from(
        (url, projects, knowledge_root, knowledge_landing, file_landing): (
            &str,
            Result<&Path, String>,
            &Path,
            Option<&Path>,
            Option<&Path>,
        ),
    ) -> Result<Self, Self::Error> {
        if url.trim_end_matches('/') == KNOWLEDGE_PAGE_URL.trim_end_matches('/') {
            return Ok(Self {
                path: Some(knowledge_landing.unwrap_or(knowledge_root).to_path_buf()),
                error: String::new(),
            });
        }
        if url.starts_with("vmux://pdf") {
            return Ok(Self::from((
                PdfPageTarget(url),
                projects,
                knowledge_root,
                file_landing,
            )));
        }
        let landing = CodeLanding::from(url);
        if !url.starts_with("file:") && !landing.is_root {
            return Err(());
        }
        if landing.is_root {
            if let Some(path) = file_landing {
                return Ok(Self {
                    path: Some(path.to_path_buf()),
                    error: String::new(),
                });
            }
            return Ok(match projects {
                Ok(projects) => Self {
                    path: Some(projects.to_path_buf()),
                    error: String::new(),
                },
                Err(error) => Self { path: None, error },
            });
        }
        let mut path = vmux_path::FileUrl::try_from(url)
            .and_then(PathBuf::try_from)
            .ok();
        if landing.requested
            && let Some(directory) = path.as_ref().filter(|path| path.is_dir())
        {
            path = Some(PathBuf::from(CodeDirectory(directory)));
        }
        Ok(Self {
            path,
            error: format!("malformed file URL '{url}'"),
        })
    }
}
