use std::borrow::Cow;
use std::path::{Path, PathBuf};

use percent_encoding::percent_decode_str;
use url::{Url, form_urlencoded};
#[cfg(not(target_arch = "wasm32"))]
use vmux_path::UserHome;

pub const GIT_PAGE_URL: &str = "git://";
pub const LEGACY_GIT_PAGE_URL: &str = "vmux://git/";
pub const PROJECTS_PAGE_URL: &str = "vmux://projects";
pub const PROJECTS_PAGE_PREFIX: &str = "vmux://projects/";

#[cfg(feature = "settings")]
#[vmux_manifest::manifest("vmux.ron")]
pub struct GitFeature;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IsGitPageUrl(pub bool);

impl From<&str> for IsGitPageUrl {
    fn from(url: &str) -> Self {
        Self(url.starts_with(GIT_PAGE_URL) || url.starts_with(LEGACY_GIT_PAGE_URL))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IsGitAttachedUrl(pub bool);

impl From<&str> for IsGitAttachedUrl {
    fn from(url: &str) -> Self {
        let projects =
            url.trim_end_matches('/') == PROJECTS_PAGE_URL || url.starts_with(PROJECTS_PAGE_PREFIX);
        Self(IsGitPageUrl::from(url).0 || projects)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedGitUrl {
    pub path: Option<PathBuf>,
    pub route: Option<&'static str>,
    pub selection: Option<String>,
    pub commit: Option<String>,
}

impl From<&str> for ParsedGitUrl {
    fn from(url: &str) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let home = UserHome::try_from(()).ok();
        #[cfg(not(target_arch = "wasm32"))]
        let home = home.as_ref().map(AsRef::as_ref);
        #[cfg(target_arch = "wasm32")]
        let home: Option<&Path> = None;
        Self::from((url, home))
    }
}

impl From<(&str, Option<&Path>)> for ParsedGitUrl {
    fn from((url, home): (&str, Option<&Path>)) -> Self {
        let path = GitPath::from((url, home)).0;
        let route = GitRoute::from(url).0;
        let selection = GitSelection::from((url, route)).0;
        let commit = if route == Some("commits") {
            selection.clone().or_else(|| QueryCommit::from(url).0)
        } else {
            QueryCommit::from(url).0
        };
        Self {
            path,
            route,
            selection,
            commit,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitPageUrlInput<'a> {
    pub path: &'a Path,
    pub route: &'a str,
    pub selection: Option<Cow<'a, str>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltGitPageUrl(pub Option<String>);

impl From<&Path> for BuiltGitPageUrl {
    fn from(path: &Path) -> Self {
        Self::from(GitPageUrlInput {
            path,
            route: "changes",
            selection: None,
        })
    }
}

impl From<(&Path, Option<&str>)> for BuiltGitPageUrl {
    fn from((path, commit): (&Path, Option<&str>)) -> Self {
        match commit.filter(|value| !value.is_empty()) {
            Some(commit) => Self::from(GitPageUrlInput {
                path,
                route: "commits",
                selection: Some(Cow::Borrowed(commit)),
            }),
            None => Self::from(path),
        }
    }
}

impl From<(&Path, &str, Option<&str>)> for BuiltGitPageUrl {
    fn from((path, route, selection): (&Path, &str, Option<&str>)) -> Self {
        Self::from(GitPageUrlInput {
            path,
            route,
            selection: selection
                .filter(|value| !value.is_empty())
                .map(Cow::Borrowed),
        })
    }
}

impl From<GitPageUrlInput<'_>> for BuiltGitPageUrl {
    fn from(input: GitPageUrlInput<'_>) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let Ok(locator) = Url::from_file_path(input.path) else {
            return Self(None);
        };
        #[cfg(not(target_arch = "wasm32"))]
        let Some(raw) = locator.as_str().strip_prefix("file://") else {
            return Self(None);
        };
        #[cfg(target_arch = "wasm32")]
        let Some(raw) = input.path.to_str() else {
            return Self(None);
        };
        let Ok(mut page) = Url::parse(&format!("git://{raw}")) else {
            return Self(None);
        };
        {
            let mut query = page.query_pairs_mut();
            query.append_pair("view", input.route);
            if matches!(input.route, "commits" | "stash")
                && let Some(selection) =
                    input.selection.as_deref().filter(|value| !value.is_empty())
            {
                query.append_pair(
                    if input.route == "commits" {
                        "commit"
                    } else {
                        "stash"
                    },
                    selection,
                );
            }
        }
        Self(Some(page.to_string()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreservedGitPageUrl(pub Option<String>);

impl From<(&Path, &str)> for PreservedGitPageUrl {
    fn from((path, current_url): (&Path, &str)) -> Self {
        let parsed = ParsedGitUrl::from(current_url);
        let selection = if parsed.path.as_deref() == Some(path) {
            parsed.selection
        } else {
            None
        };
        Self(
            BuiltGitPageUrl::from((
                path,
                parsed.route.unwrap_or("changes"),
                selection.as_deref(),
            ))
            .0,
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NormalizedLegacyGitUrl(pub Option<String>);

impl From<&str> for NormalizedLegacyGitUrl {
    fn from(url: &str) -> Self {
        if !url.starts_with(LEGACY_GIT_PAGE_URL) {
            return Self(None);
        }
        let parsed = ParsedGitUrl::from(url);
        let next = match parsed.path {
            Some(path) => PreservedGitPageUrl::from((path.as_path(), url))
                .0
                .map(|built| match url.split_once('#') {
                    Some((_, fragment)) if !fragment.is_empty() => format!("{built}#{fragment}"),
                    _ => built,
                }),
            None => Some(GIT_PAGE_URL.to_string()),
        };
        Self(next)
    }
}

struct KnownRoute(Option<&'static str>);

impl From<&str> for KnownRoute {
    fn from(route: &str) -> Self {
        Self(match route {
            "changes" => Some("changes"),
            "branch-changes" => Some("branch-changes"),
            "commits" => Some("commits"),
            "stash" => Some("stash"),
            _ => None,
        })
    }
}

struct FileUrlPath(Option<PathBuf>);

impl From<&str> for FileUrlPath {
    fn from(raw: &str) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self(Url::parse(raw).ok().and_then(|url| url.to_file_path().ok()))
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self(Url::parse(raw).ok().and_then(|url| {
                percent_decode_str(url.path())
                    .decode_utf8()
                    .ok()
                    .map(|decoded| PathBuf::from(decoded.as_ref()))
            }))
        }
    }
}

struct QueryCommit(Option<String>);

impl From<&str> for QueryCommit {
    fn from(url: &str) -> Self {
        let Some((_, rest)) = url.split_once('?') else {
            return Self(None);
        };
        let query = rest.split('#').next().unwrap_or_default();
        Self(
            form_urlencoded::parse(query.as_bytes()).find_map(|(key, value)| {
                (key == "commit" && !value.is_empty()).then(|| value.into_owned())
            }),
        )
    }
}

struct GitPath(Option<PathBuf>);

impl From<(&str, Option<&Path>)> for GitPath {
    fn from((url, home): (&str, Option<&Path>)) -> Self {
        let path = if url.starts_with(LEGACY_GIT_PAGE_URL) {
            let Ok(parsed) = Url::parse(url) else {
                return Self(None);
            };
            let Some(mut segments) = parsed.path_segments() else {
                return Self(None);
            };
            let Some(first) = segments.next() else {
                return Self(None);
            };
            if KnownRoute::from(first).0.is_none() {
                return Self(None);
            }
            let Some(encoded) = segments.next() else {
                return Self(None);
            };
            let Ok(locator) = percent_decode_str(encoded).decode_utf8() else {
                return Self(None);
            };
            let Some(path) = FileUrlPath::from(locator.as_ref()).0 else {
                return Self(None);
            };
            path
        } else {
            let Some(rest) = url
                .strip_prefix(GIT_PAGE_URL)
                .or_else(|| url.strip_prefix("GIT://"))
            else {
                return Self(None);
            };
            let rest = rest.split(['?', '#']).next().unwrap_or_default();
            if rest.is_empty() {
                return Self(None);
            }
            let encoded = if rest.starts_with('/') {
                format!("file://{rest}")
            } else {
                format!("file:///{rest}")
            };
            let Some(path) = FileUrlPath::from(encoded.as_str()).0 else {
                return Self(None);
            };
            path
        };
        let relative = path.strip_prefix("/~").ok();
        Self(match (home, relative) {
            (Some(home), Some(relative)) => Some(home.join(relative)),
            _ => Some(path),
        })
    }
}

struct GitRoute(Option<&'static str>);

impl From<&str> for GitRoute {
    fn from(url: &str) -> Self {
        let Ok(parsed) = Url::parse(url) else {
            return Self(None);
        };
        if parsed.scheme() == "git" {
            for (key, value) in parsed.query_pairs() {
                if key == "view" {
                    return Self(KnownRoute::from(value.as_ref()).0);
                }
            }
            return Self(QueryCommit::from(url).0.map(|_| "commits"));
        }
        if parsed.scheme() != "vmux" || parsed.host_str() != Some("git") {
            return Self(QueryCommit::from(url).0.map(|_| "commits"));
        }
        if let Some(segment) = parsed
            .path_segments()
            .and_then(|mut segments| segments.next())
            && let Some(route) = KnownRoute::from(segment).0
        {
            return Self(Some(route));
        }
        Self(QueryCommit::from(url).0.map(|_| "commits"))
    }
}

struct GitSelection(Option<String>);

impl From<(&str, Option<&'static str>)> for GitSelection {
    fn from((url, route): (&str, Option<&'static str>)) -> Self {
        if url.starts_with(LEGACY_GIT_PAGE_URL) {
            if route == Some("branch-changes") {
                return Self(None);
            }
            let Ok(parsed) = Url::parse(url) else {
                return Self(None);
            };
            let Some(segments) = parsed.path_segments() else {
                return Self(None);
            };
            let parts = segments.collect::<Vec<_>>();
            let encoded = match parts.as_slice() {
                [_, encoded]
                    if percent_decode_str(encoded)
                        .decode_utf8()
                        .ok()
                        .is_some_and(|decoded| !decoded.starts_with("file:")) =>
                {
                    encoded
                }
                [_, _, encoded, ..] => encoded,
                _ => return Self(None),
            };
            return Self(
                percent_decode_str(encoded)
                    .decode_utf8()
                    .ok()
                    .map(Cow::into_owned),
            );
        }
        let Ok(parsed) = Url::parse(url) else {
            return Self(None);
        };
        if parsed.scheme() != "git" {
            return Self(None);
        }
        let key = match route {
            Some("commits") => "commit",
            Some("stash") => "stash",
            _ => return Self(None),
        };
        Self(parsed.query_pairs().find_map(|(name, value)| {
            (name == key && !value.is_empty()).then(|| value.into_owned())
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_urls_use_the_repository_scheme_without_embedded_file_urls() {
        let path = Path::new("/Users/me/a repo");
        let url = BuiltGitPageUrl::from(path).0.unwrap();

        assert_eq!(url, "git:///Users/me/a%20repo?view=changes");
        assert_eq!(ParsedGitUrl::from(url.as_str()).path.as_deref(), Some(path));
    }

    #[test]
    fn canonical_git_views_keep_object_selections_and_drop_workspace_locators() {
        let path = Path::new("/Users/me/a repo");
        for (route, selection) in [
            ("changes", None),
            ("branch-changes", Some("feature/日本語")),
            ("commits", Some("abcdef012345")),
            ("stash", Some("stash@{0}")),
        ] {
            let page = BuiltGitPageUrl::from((path, route, selection)).0.unwrap();
            let parsed = ParsedGitUrl::from(page.as_str());
            assert_eq!(parsed.path.as_deref(), Some(path));
            assert_eq!(parsed.route, Some(route));
            assert_eq!(
                parsed.selection.as_deref(),
                if route == "branch-changes" {
                    None
                } else {
                    selection
                }
            );
        }
        assert_eq!(
            ParsedGitUrl::from("git://Users/me/a%20repo")
                .path
                .as_deref(),
            Some(path)
        );
        assert_eq!(
            ParsedGitUrl::from("git://Users/me/a%20repo?commit=abcdef")
                .commit
                .as_deref(),
            Some("abcdef")
        );
    }

    #[test]
    fn git_url_accepts_the_standard_triple_slash_form_and_home_expansion() {
        assert_eq!(
            ParsedGitUrl::from("git:///Users/me/repo").path,
            Some(PathBuf::from("/Users/me/repo"))
        );
        assert_eq!(
            ParsedGitUrl::from((
                "git://~/.vmux/projects/github.com/vmux-ai/vmux-cloud",
                Some(Path::new("/Users/me")),
            ))
            .path,
            Some(PathBuf::from(
                "/Users/me/.vmux/projects/github.com/vmux-ai/vmux-cloud"
            ))
        );
    }

    #[test]
    fn git_url_round_trips_a_selected_commit_and_legacy_urls() {
        let path = Path::new("/Users/me/a repo");
        let url = BuiltGitPageUrl::from((path, Some("abc/123"))).0.unwrap();

        assert_eq!(
            url,
            "git:///Users/me/a%20repo?view=commits&commit=abc%2F123"
        );
        let parsed = ParsedGitUrl::from(url.as_str());
        assert_eq!(parsed.path.as_deref(), Some(path));
        assert_eq!(parsed.commit.as_deref(), Some("abc/123"));
        assert_eq!(
            PreservedGitPageUrl::from((path, url.as_str())).0,
            Some(url.clone())
        );
        assert_eq!(
            PreservedGitPageUrl::from((Path::new("/Users/me/other"), url.as_str())).0,
            BuiltGitPageUrl::from((Path::new("/Users/me/other"), "commits", None)).0
        );
        assert_eq!(
            NormalizedLegacyGitUrl::from(
                "vmux://git/branch-changes/file:%2F%2F%2FUsers%2Fme%2Fa%2520repo/feature%2Fui#diff-123"
            )
            .0
            .as_deref(),
            Some("git:///Users/me/a%20repo?view=branch-changes#diff-123")
        );
    }

    #[test]
    fn git_page_identity_excludes_project_hosts() {
        assert!(IsGitPageUrl::from("git://").0);
        assert!(IsGitPageUrl::from("git://Users/me/repo").0);
        assert!(IsGitPageUrl::from("vmux://git/").0);
        assert!(!IsGitPageUrl::from("vmux://projects/").0);
        assert!(IsGitAttachedUrl::from("vmux://projects/").0);
    }
}
