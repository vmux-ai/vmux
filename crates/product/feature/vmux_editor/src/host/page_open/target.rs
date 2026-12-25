use std::path::{Path, PathBuf};

use super::{CodeDirectory, CodeLanding};
use crate::project::ProjectRoute;

struct PdfPageTarget<'a>(&'a str);

impl PdfPageTarget<'_> {
    fn resolve(
        self,
        projects: Result<&Path, String>,
        knowledge_root: &Path,
        file_landing: Option<&Path>,
    ) -> FilePageTarget {
        let requested = url::Url::parse(self.0).ok().and_then(|parsed| {
            parsed
                .query_pairs()
                .find(|(k, _)| k == "path")
                .map(|(_, v)| PathBuf::from(v.into_owned()))
        });
        let Some(candidate) = requested else {
            return FilePageTarget {
                path: Some(
                    file_landing
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| knowledge_root.to_path_buf()),
                ),
                error: String::new(),
            };
        };
        let Ok(canonical) = candidate.canonicalize() else {
            return FilePageTarget {
                path: None,
                error: format!("PDF file not found: {}", candidate.display()),
            };
        };
        if !canonical.is_file()
            || !canonical
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        {
            return FilePageTarget {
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
            return FilePageTarget {
                path: None,
                error: "PDF path is outside allowed workspace and knowledge roots".into(),
            };
        }
        FilePageTarget {
            path: Some(canonical),
            error: String::new(),
        }
    }
}

pub(super) struct FilePageTarget {
    pub(super) path: Option<PathBuf>,
    pub(super) error: String,
}

impl FilePageTarget {
    pub(super) fn resolve(
        url: &str,
        projects: Result<&Path, String>,
        knowledge_root: &Path,
        knowledge_landing: Option<&Path>,
        file_landing: Option<&Path>,
    ) -> Option<Self> {
        if ProjectRoute(url).is_page() {
            return Some(match projects {
                Ok(projects) => match ProjectRoute(url).resolve(projects) {
                    Some(Ok(path)) => Self {
                        path: Some(path),
                        error: String::new(),
                    },
                    Some(Err(error)) => Self { path: None, error },
                    None => return None,
                },
                Err(error) => Self { path: None, error },
            });
        }
        if url.trim_end_matches('/')
            == vmux_ecs::knowledge::KNOWLEDGE_PAGE_URL.trim_end_matches('/')
        {
            return Some(Self {
                path: Some(knowledge_landing.unwrap_or(knowledge_root).to_path_buf()),
                error: String::new(),
            });
        }
        if url.starts_with("vmux://pdf") {
            return Some(PdfPageTarget(url).resolve(projects, knowledge_root, file_landing));
        }
        if !url.starts_with("file:") && !CodeLanding(url).is_root() {
            return None;
        }
        if CodeLanding(url).is_root() {
            if let Some(path) = file_landing {
                return Some(Self {
                    path: Some(path.to_path_buf()),
                    error: String::new(),
                });
            }
            return Some(match projects {
                Ok(projects) => Self {
                    path: Some(projects.to_path_buf()),
                    error: String::new(),
                },
                Err(error) => Self { path: None, error },
            });
        }
        let mut path = vmux_path::FileUrl::parse(url).and_then(|file| file.path());
        if CodeLanding(url).requested()
            && let Some(directory) = path.as_ref().filter(|path| path.is_dir())
        {
            path = Some(CodeDirectory(directory).select());
        }
        Some(Self {
            path,
            error: format!("malformed file URL '{url}'"),
        })
    }
}
