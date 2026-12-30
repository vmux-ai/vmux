use std::path::{Component, Path, PathBuf};

#[cfg(feature = "filesystem")]
use crate::platform::{EnsuredDirectory, ImportedDirectoryLink, PathSymlinkStatus};

const RESERVED_SCHEMES: &[&str] = &[
    "http",
    "https",
    "ws",
    "wss",
    "ftp",
    "file",
    "git",
    "data",
    "mailto",
    "about",
    "blob",
    "javascript",
];

struct CustomScheme<'a>(&'a str);

impl TryFrom<CustomScheme<'_>> for String {
    type Error = ();

    fn try_from(value: CustomScheme<'_>) -> Result<Self, Self::Error> {
        let scheme = value.0.trim().to_ascii_lowercase();
        let mut bytes = scheme.bytes();
        let valid = bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
            && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
            && !RESERVED_SCHEMES.contains(&scheme.as_str());
        valid.then_some(scheme).ok_or(())
    }
}

struct ProjectTail<'a>(&'a str);

impl<'a> TryFrom<ProjectRoute<'a>> for ProjectTail<'a> {
    type Error = ();

    fn try_from(route: ProjectRoute<'a>) -> Result<Self, Self::Error> {
        let (scheme, rest) = route.0.split_once("://").ok_or(())?;
        String::try_from(CustomScheme(scheme))?;
        let tail = rest.strip_prefix(ProjectRoute::HOST).ok_or(())?;
        if tail.is_empty() || tail.starts_with('/') {
            Ok(Self(tail.strip_prefix('/').unwrap_or_default()))
        } else {
            Err(())
        }
    }
}

#[cfg(feature = "filesystem")]
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AttachedProjectRoute(pub String);

#[cfg(feature = "filesystem")]
impl TryFrom<(&str, &Path, &Path)> for AttachedProjectRoute {
    type Error = crate::Error;

    fn try_from((scheme, root, directory): (&str, &Path, &Path)) -> Result<Self, Self::Error> {
        EnsuredDirectory::try_from(root)?;
        let root = root
            .canonicalize()
            .map_err(|error| crate::Error::Unavailable(error.to_string()))?;
        let selected = directory
            .canonicalize()
            .map_err(|error| crate::Error::Unavailable(error.to_string()))?;
        if !selected.is_dir() {
            return Err(crate::Error::InvalidName);
        }
        if let Some(url) = ProjectRoute::from_path(scheme, &root, &selected) {
            return Ok(Self(url));
        }
        let candidate = ImportedDirectoryLink::try_from((root.as_path(), selected.as_path()))?.0;
        ProjectRoute::from_path(scheme, &root, &candidate)
            .map(Self)
            .ok_or(crate::Error::InvalidName)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectRoute<'a>(pub &'a str);

impl ProjectRoute<'_> {
    pub const HOST: &'static str = "projects";

    pub fn is_page(&self) -> bool {
        ProjectTail::try_from(*self).is_ok()
    }

    pub fn is_root(&self) -> bool {
        ProjectTail::try_from(*self).is_ok_and(|tail| tail.0.trim_end_matches('/').is_empty())
    }

    pub fn route_path(&self, root: &Path) -> Option<Result<PathBuf, String>> {
        let root = root.to_path_buf();
        let relative = ProjectTail::try_from(*self)
            .ok()?
            .0
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .trim_end_matches('/');
        if relative.is_empty() {
            return Some(Ok(root));
        }
        let mut path = root;
        for encoded in relative.split('/') {
            let Ok(decoded) = percent_encoding::percent_decode_str(encoded).decode_utf8() else {
                return Some(Err("project URL contains invalid UTF-8".to_string()));
            };
            let mut components = Path::new(decoded.as_ref()).components();
            match (components.next(), components.next()) {
                (Some(Component::Normal(component)), None) => path.push(component),
                _ => return Some(Err("project URL contains an invalid path".to_string())),
            }
        }
        Some(Ok(path))
    }

    #[cfg(feature = "filesystem")]
    pub fn resolve(&self, root: &Path) -> Option<Result<PathBuf, String>> {
        let root = match root.canonicalize() {
            Ok(root) => root,
            Err(error) => {
                return Some(Err(format!("projects directory is unavailable: {error}")));
            }
        };
        let path = match self.route_path(&root)? {
            Ok(path) => path,
            Err(error) => return Some(Err(error)),
        };
        let canonical = match path.canonicalize() {
            Ok(path) => path,
            Err(error) => {
                return Some(Err(format!("project is unavailable: {error}")));
            }
        };
        let imported = path.parent() == Some(root.join("imported").as_path())
            && PathSymlinkStatus::from(path.as_path()).0;
        if (!canonical.starts_with(&root) && !imported) || !path.is_dir() || !canonical.is_dir() {
            return Some(Err("project is unavailable".to_string()));
        }
        Some(Ok(canonical))
    }

    pub fn from_path(scheme: &str, root: &Path, path: &Path) -> Option<String> {
        let scheme = String::try_from(CustomScheme(scheme)).ok()?;
        let relative = path.strip_prefix(root).ok()?;
        let mut url = url::Url::parse(&format!("{scheme}://{}/", Self::HOST)).ok()?;
        let mut segments = url.path_segments_mut().ok()?;
        segments.pop_if_empty();
        for component in relative.components() {
            let Component::Normal(component) = component else {
                return None;
            };
            segments.push(component.to_str()?);
        }
        drop(segments);
        Some(url.to_string())
    }
}

#[cfg(all(test, feature = "filesystem", unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn directory_attachments_open_managed_external_and_worktree_paths() {
        let root = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        let managed = root.path().join("managed");
        fs::create_dir(&managed).unwrap();
        let worktree = external.path().join("worktree");
        fs::create_dir(&worktree).unwrap();
        fs::write(
            worktree.join(".git"),
            "gitdir: /tmp/repository/worktrees/test",
        )
        .unwrap();
        for path in [&managed, &worktree, &external.path().to_path_buf()] {
            let url = AttachedProjectRoute::try_from(("app", root.path(), path.as_path()))
                .unwrap()
                .0;
            assert_eq!(
                ProjectRoute(&url).resolve(root.path()).unwrap().unwrap(),
                path.canonicalize().unwrap()
            );
            assert_eq!(
                AttachedProjectRoute::try_from(("app", root.path(), path.as_path()))
                    .unwrap()
                    .0,
                url
            );
        }
        assert_eq!(
            fs::read_dir(root.path().join("imported")).unwrap().count(),
            2
        );
    }

    #[test]
    fn route_round_trips_a_project_path() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("github.com/example/a project");
        fs::create_dir_all(&project).unwrap();

        let url = ProjectRoute::from_path("app", root.path(), &project).unwrap();
        let resolved = ProjectRoute(&url).resolve(root.path()).unwrap().unwrap();

        assert_eq!(url, "app://projects/github.com/example/a%20project");
        assert_eq!(resolved, project.canonicalize().unwrap());
        assert!(!ProjectRoute("https://projects/example").is_page());
        assert!(!ProjectRoute("https://projects/").is_root());
    }

    #[test]
    fn route_rejects_parent_directory_segments() {
        let root = tempfile::tempdir().unwrap();

        let result = ProjectRoute("vmux://projects/%2E%2E")
            .resolve(root.path())
            .unwrap()
            .unwrap_err();

        assert_eq!(result, "project URL contains an invalid path");
    }

    #[test]
    fn route_rejects_unmanaged_symlinks_outside_the_projects_root() {
        let root = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        symlink(external.path(), root.path().join("external")).unwrap();

        let result = ProjectRoute("vmux://projects/external")
            .resolve(root.path())
            .unwrap()
            .unwrap_err();

        assert_eq!(result, "project is unavailable");
    }
}
