use std::path::{Path, PathBuf};

use super::CodeLanding;
use crate::project::ProjectRoute;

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
        if ProjectRoute::is_page(url) {
            return Some(match projects {
                Ok(projects) => match ProjectRoute::resolve(url, projects) {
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
        if url.trim_end_matches('/') == vmux_knowledge::KnowledgePlugin::url().trim_end_matches('/')
        {
            return Some(Self {
                path: Some(knowledge_landing.unwrap_or(knowledge_root).to_path_buf()),
                error: String::new(),
            });
        }
        if url.starts_with("vmux://pdf") {
            let requested = url::Url::parse(url).ok().and_then(|parsed| {
                parsed
                    .query_pairs()
                    .find(|(k, _)| k == "path")
                    .map(|(_, v)| PathBuf::from(v.into_owned()))
            });
            let resolved = requested
                .or_else(|| file_landing.map(Path::to_path_buf))
                .unwrap_or_else(|| knowledge_root.to_path_buf());
            return Some(Self {
                path: Some(resolved),
                error: String::new(),
            });
        }
        if !url.starts_with("file:") && !CodeLanding::is_root(url) {
            return None;
        }
        if CodeLanding::is_root(url) {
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
        if CodeLanding::requested(url)
            && let Some(directory) = path.as_ref().filter(|path| path.is_dir())
        {
            path = Some(CodeLanding::select(directory));
        }
        Some(Self {
            path,
            error: format!("malformed file URL '{url}'"),
        })
    }
}
