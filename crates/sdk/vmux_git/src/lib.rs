use sha2::Digest;
use vmux_path::UserHome;

#[cfg(feature = "host")]
pub use core::{
    GitError, GitRepository, RepositoryDiff, RepositoryQuery, RepositorySnapshot,
    WorkingTreeOperations, worktree,
};
#[cfg(feature = "desktop")]
pub use host::GitPlugin;
#[cfg(feature = "ui")]
pub use host::{FileGit, GitDiffSource};
#[cfg(feature = "host")]
pub use host::{
    GitHostPlugin, GitRuntime, GitTask, RepoInfoCache, RepositoryProvisionCompleted,
    RepositoryProvisionOperation, RepositoryProvisionRequest, RepositorySource,
};
#[cfg(feature = "tui")]
pub use tui::GitTuiPlugin;

#[cfg(feature = "host")]
#[vmux_feature::manifest("vmux.ron")]
pub(crate) struct Feature;

pub mod event;
pub mod review;
pub mod state;
pub mod windows_exec;

pub const GIT_PAGE_URL: &str = "git://";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffAnchor(pub String);

impl From<&[u8]> for DiffAnchor {
    fn from(path: &[u8]) -> Self {
        Self(format!("diff-{:x}", sha2::Sha256::digest(path)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitUrl<'a>(pub &'a str);

struct LegacyGitUrl<'a>(&'a str);

impl LegacyGitUrl<'_> {
    fn path(&self) -> Option<std::path::PathBuf> {
        let parsed = url::Url::parse(self.0).ok()?;
        let mut segments = parsed.path_segments()?;
        crate::state::GitPanel::from_route(segments.next()?)?;
        let locator = percent_encoding::percent_decode_str(segments.next()?)
            .decode_utf8()
            .ok()?;
        url::Url::parse(&locator).ok()?.to_file_path().ok()
    }

    fn selection(&self) -> Option<String> {
        let parsed = url::Url::parse(self.0).ok()?;
        if GitUrl(self.0).panel() == Some(crate::state::GitPanel::Branches) {
            return None;
        }
        let parts = parsed.path_segments()?.collect::<Vec<_>>();
        let encoded = match parts.as_slice() {
            [_, encoded]
                if !percent_encoding::percent_decode_str(encoded)
                    .decode_utf8()
                    .ok()?
                    .starts_with("file:") =>
            {
                encoded
            }
            [_, _, encoded, ..] => encoded,
            _ => return None,
        };
        percent_encoding::percent_decode_str(encoded)
            .decode_utf8()
            .ok()
            .map(|value| value.into_owned())
    }

    fn commit(&self) -> Option<String> {
        let query = self
            .0
            .split_once('?')?
            .1
            .split('#')
            .next()
            .unwrap_or_default();
        url::form_urlencoded::parse(query.as_bytes()).find_map(|(key, value)| {
            (key == "commit" && !value.is_empty()).then(|| value.into_owned())
        })
    }
}

impl GitUrl<'_> {
    pub(crate) const LEGACY_PAGE_URL: &'static str = "vmux://git/";

    pub fn is_page(&self) -> bool {
        self.0.starts_with(GIT_PAGE_URL) || self.0.starts_with(Self::LEGACY_PAGE_URL)
    }

    pub fn parse(&self) -> Option<std::path::PathBuf> {
        self.parse_with_home(UserHome::current().as_ref().map(UserHome::as_path))
    }

    fn parse_with_home(&self, home: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
        let path = if self.0.starts_with(Self::LEGACY_PAGE_URL) {
            LegacyGitUrl(self.0).path()?
        } else {
            let rest = self
                .0
                .strip_prefix(GIT_PAGE_URL)
                .or_else(|| self.0.strip_prefix("GIT://"))?;
            let rest = rest.split(['?', '#']).next().unwrap_or_default();
            if rest.is_empty() {
                return None;
            }
            let encoded = if rest.starts_with('/') {
                format!("file://{rest}")
            } else {
                format!("file:///{rest}")
            };
            url::Url::parse(&encoded).ok()?.to_file_path().ok()?
        };
        let relative = path.strip_prefix("/~").ok();
        match (home, relative) {
            (Some(home), Some(relative)) => Some(home.join(relative)),
            _ => Some(path),
        }
    }

    pub fn panel(&self) -> Option<crate::state::GitPanel> {
        let parsed = url::Url::parse(self.0).ok()?;
        if parsed.scheme() == "git" {
            for (key, value) in parsed.query_pairs() {
                if key == "view" {
                    return crate::state::GitPanel::from_route(&value);
                }
            }
            return LegacyGitUrl(self.0)
                .commit()
                .map(|_| crate::state::GitPanel::Commits);
        }
        if parsed.scheme() != "vmux" || parsed.host_str() != Some("git") {
            return LegacyGitUrl(self.0)
                .commit()
                .map(|_| crate::state::GitPanel::Commits);
        }
        crate::state::GitPanel::from_route(parsed.path_segments()?.next()?)
    }

    pub fn selection(&self) -> Option<String> {
        if self.0.starts_with(Self::LEGACY_PAGE_URL) {
            return LegacyGitUrl(self.0).selection();
        }
        let parsed = url::Url::parse(self.0).ok()?;
        for (key, value) in parsed.query_pairs() {
            if matches!(key.as_ref(), "commit" | "stash") && !value.is_empty() {
                return Some(value.into_owned());
            }
        }
        None
    }

    pub fn commit(&self) -> Option<String> {
        if self.panel() == Some(crate::state::GitPanel::Commits) {
            self.selection()
        } else {
            LegacyGitUrl(self.0).commit()
        }
    }
}

pub struct GitPageUrl<'a> {
    path: &'a std::path::Path,
    panel: crate::state::GitPanel,
    selection: Option<std::borrow::Cow<'a, str>>,
}

impl<'a> GitPageUrl<'a> {
    pub fn from_path(path: &'a std::path::Path) -> Self {
        Self::from_view(path, crate::state::GitPanel::Files, None)
    }

    pub fn from_view(
        path: &'a std::path::Path,
        panel: crate::state::GitPanel,
        selection: Option<&'a str>,
    ) -> Self {
        Self {
            path,
            panel,
            selection: selection.map(std::borrow::Cow::Borrowed),
        }
    }

    pub fn from_path_with_commit(path: &'a std::path::Path, commit: Option<&'a str>) -> Self {
        let panel = if commit.is_some_and(|value| !value.is_empty()) {
            crate::state::GitPanel::Commits
        } else {
            crate::state::GitPanel::Files
        };
        Self::from_view(path, panel, commit)
    }

    pub fn from_path_preserving_commit(path: &'a std::path::Path, current_url: &str) -> Self {
        let current = GitUrl(current_url);
        let selection = if current.parse().as_deref() == Some(path) {
            current.selection().map(std::borrow::Cow::Owned)
        } else {
            None
        };
        Self {
            path,
            panel: current.panel().unwrap_or_default(),
            selection,
        }
    }

    pub fn build(&self) -> Option<String> {
        let locator = url::Url::from_file_path(self.path).ok()?;
        let mut page = url::Url::parse(&format!(
            "git://{}",
            locator.as_str().strip_prefix("file://")?
        ))
        .ok()?;
        {
            let mut query = page.query_pairs_mut();
            query.append_pair("view", self.panel.route());
            if matches!(
                self.panel,
                crate::state::GitPanel::Commits | crate::state::GitPanel::Stash
            ) && let Some(selection) =
                self.selection.as_deref().filter(|value| !value.is_empty())
            {
                query.append_pair(
                    if self.panel == crate::state::GitPanel::Commits {
                        "commit"
                    } else {
                        "stash"
                    },
                    selection,
                );
            }
        }
        Some(page.to_string())
    }
}

#[cfg(feature = "tui")]
pub mod tui;

#[cfg(any(feature = "desktop", feature = "tui"))]
pub mod ui;

#[cfg(feature = "host")]
mod core;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
mod storage;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_hash_matches_githubs_pull_request_diff_anchor() {
        assert_eq!(
            DiffAnchor::from(b".github/workflows/ci.yml".as_slice()).0,
            "diff-b803fcb7f17ed9235f1e5cb1fcd2f5d3b2838429d4368ae4c57ce4436577f03f"
        );
    }

    #[test]
    fn git_urls_use_the_repository_scheme_without_embedded_file_urls() {
        let path = std::path::Path::new("/Users/me/a repo");
        let url = GitPageUrl::from_path(path).build().unwrap();

        assert_eq!(url, "git:///Users/me/a%20repo?view=changes");
        assert_eq!(GitUrl(&url).parse().as_deref(), Some(path));
    }

    #[test]
    fn canonical_git_views_keep_object_selections_and_drop_workspace_locators() {
        let path = std::path::Path::new("/Users/me/a repo");
        for (panel, selection) in [
            (crate::state::GitPanel::Files, None),
            (crate::state::GitPanel::Branches, Some("feature/日本語")),
            (crate::state::GitPanel::Commits, Some("abcdef012345")),
            (crate::state::GitPanel::Stash, Some("stash@{0}")),
        ] {
            let page = GitPageUrl::from_view(path, panel, selection)
                .build()
                .unwrap();
            assert_eq!(GitUrl(&page).parse().as_deref(), Some(path));
            assert_eq!(GitUrl(&page).panel(), Some(panel));
            assert_eq!(
                GitUrl(&page).selection().as_deref(),
                if panel == crate::state::GitPanel::Branches {
                    None
                } else {
                    selection
                }
            );
        }
        assert_eq!(
            GitUrl("git://Users/me/a%20repo").parse().as_deref(),
            Some(path)
        );
        assert_eq!(
            GitUrl("git://Users/me/a%20repo?commit=abcdef")
                .commit()
                .as_deref(),
            Some("abcdef")
        );
    }

    #[test]
    fn git_url_accepts_the_standard_triple_slash_form() {
        assert_eq!(
            GitUrl("git:///Users/me/repo").parse(),
            Some(std::path::PathBuf::from("/Users/me/repo"))
        );
    }

    #[test]
    fn git_url_expands_a_home_relative_path() {
        assert_eq!(
            GitUrl("git://~/.vmux/projects/github.com/vmux-ai/vmux-cloud")
                .parse_with_home(Some(std::path::Path::new("/Users/me"))),
            Some(std::path::PathBuf::from(
                "/Users/me/.vmux/projects/github.com/vmux-ai/vmux-cloud"
            ))
        );
    }

    #[test]
    fn git_url_round_trips_a_selected_commit() {
        let path = std::path::Path::new("/Users/me/a repo");
        let url = GitPageUrl::from_path_with_commit(path, Some("abc/123"))
            .build()
            .unwrap();

        assert_eq!(
            url,
            "git:///Users/me/a%20repo?view=commits&commit=abc%2F123"
        );
        assert_eq!(GitUrl(&url).parse().as_deref(), Some(path));
        assert_eq!(GitUrl(&url).commit().as_deref(), Some("abc/123"));
        assert_eq!(
            GitPageUrl::from_path_with_commit(path, None).build(),
            GitPageUrl::from_path(path).build()
        );
        assert_eq!(
            GitPageUrl::from_path_preserving_commit(path, &url).build(),
            Some(url.clone())
        );
        assert_eq!(
            GitPageUrl::from_path_preserving_commit(std::path::Path::new("/Users/me/other"), &url)
                .build(),
            GitPageUrl::from_view(
                std::path::Path::new("/Users/me/other"),
                crate::state::GitPanel::Commits,
                None
            )
            .build()
        );
    }

    #[test]
    fn git_page_identity_excludes_project_hosts() {
        assert!(GitUrl("git://").is_page());
        assert!(GitUrl("git://Users/me/repo").is_page());
        assert!(GitUrl("vmux://git/").is_page());
        assert!(!GitUrl("vmux://projects/").is_page());
    }
}
