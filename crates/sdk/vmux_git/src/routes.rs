use std::path::{Path, PathBuf};

use bevy_ecs::prelude::{Component, Entity, Message};
use url::{Url, form_urlencoded};
#[cfg(not(target_arch = "wasm32"))]
use vmux_path::UserHome;

use crate::state::GitPanel;

pub const DEFAULT_ROUTE_SCHEME: &str = "repo";
pub const DEFAULT_ROUTE_PREFIX: &str = "repo://";

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CommandInvocation {
    pub page: Entity,
    pub id: String,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteCodec {
    pub scheme: &'static str,
    pub legacy_prefix: Option<&'static str>,
    pub attached_prefixes: &'static [&'static str],
}

impl Default for RouteCodec {
    fn default() -> Self {
        Self {
            scheme: DEFAULT_ROUTE_SCHEME,
            legacy_prefix: None,
            attached_prefixes: &[],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiRoutes {
    pub root_url: &'static str,
    pub scheme: &'static str,
}

impl Default for UiRoutes {
    fn default() -> Self {
        Self {
            root_url: DEFAULT_ROUTE_PREFIX,
            scheme: DEFAULT_ROUTE_SCHEME,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteMatch(pub bool);

impl From<(RouteCodec, &str)> for RouteMatch {
    fn from((routes, url): (RouteCodec, &str)) -> Self {
        let prefix = format!("{}://", routes.scheme);
        let matches_scheme = url
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(&prefix));
        let matches_legacy = routes
            .legacy_prefix
            .is_some_and(|legacy| url.starts_with(legacy));
        Self(matches_scheme || matches_legacy)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttachedRouteMatch(pub bool);

impl From<(RouteCodec, &str)> for AttachedRouteMatch {
    fn from((routes, url): (RouteCodec, &str)) -> Self {
        if RouteMatch::from((routes, url)).0 {
            return Self(true);
        }
        let attached = routes.attached_prefixes.iter().any(|prefix| {
            if prefix.ends_with('/') {
                url.starts_with(prefix)
            } else {
                url.trim_end_matches('/') == *prefix
                    || url
                        .strip_prefix(prefix)
                        .is_some_and(|rest| rest.starts_with('/'))
            }
        });
        Self(attached)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedRoute {
    pub path: Option<PathBuf>,
    pub panel: Option<GitPanel>,
    pub selection: Option<String>,
    pub commit: Option<String>,
}

impl From<(RouteCodec, &str)> for ParsedRoute {
    fn from((routes, url): (RouteCodec, &str)) -> Self {
        let path = RoutePath::from((routes, url)).0;
        let panel = RoutePanel::from((routes, url)).0;
        let selection = RouteSelection::from((routes, url, panel)).0;
        let commit = if panel == Some(GitPanel::Commits) {
            selection
                .clone()
                .or_else(|| QueryParam::from((url, "commit")).0)
        } else {
            QueryParam::from((url, "commit")).0
        };
        Self {
            path,
            panel,
            selection,
            commit,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltRoute(pub Option<String>);

impl From<(&str, &Path)> for BuiltRoute {
    fn from((scheme, path): (&str, &Path)) -> Self {
        Self::from((scheme, path, GitPanel::Files, None))
    }
}

impl From<(&str, &Path, GitPanel, Option<&str>)> for BuiltRoute {
    fn from((scheme, path, panel, selection): (&str, &Path, GitPanel, Option<&str>)) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let Ok(locator) = Url::from_file_path(path) else {
            return Self(None);
        };
        #[cfg(not(target_arch = "wasm32"))]
        let Some(raw) = locator.as_str().strip_prefix("file://") else {
            return Self(None);
        };
        #[cfg(target_arch = "wasm32")]
        let Some(raw) = path.to_str() else {
            return Self(None);
        };
        let Ok(mut page) = Url::parse(&format!("{scheme}://{raw}")) else {
            return Self(None);
        };
        {
            let mut query = page.query_pairs_mut();
            query.append_pair("view", panel.route());
            if matches!(panel, GitPanel::Commits | GitPanel::Stash)
                && let Some(selection) = selection.filter(|value| !value.is_empty())
            {
                query.append_pair(
                    if panel == GitPanel::Commits {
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

impl From<(RouteCodec, &Path)> for BuiltRoute {
    fn from((routes, path): (RouteCodec, &Path)) -> Self {
        Self::from((routes.scheme, path, GitPanel::Files, None))
    }
}

impl From<(RouteCodec, &Path, GitPanel, Option<&str>)> for BuiltRoute {
    fn from((routes, path, panel, selection): (RouteCodec, &Path, GitPanel, Option<&str>)) -> Self {
        Self::from((routes.scheme, path, panel, selection))
    }
}

impl From<(RouteCodec, &Path, &str)> for BuiltRoute {
    fn from((routes, path, current_url): (RouteCodec, &Path, &str)) -> Self {
        let parsed = ParsedRoute::from((routes, current_url));
        let selection = if parsed.path.as_deref() == Some(path) {
            parsed.selection
        } else {
            None
        };
        Self::from((
            routes.scheme,
            path,
            parsed.panel.unwrap_or_default(),
            selection.as_deref(),
        ))
    }
}

impl From<(UiRoutes, &Path)> for BuiltRoute {
    fn from((routes, path): (UiRoutes, &Path)) -> Self {
        Self::from((routes.scheme, path, GitPanel::Files, None))
    }
}

impl From<(UiRoutes, &Path, GitPanel, Option<&str>)> for BuiltRoute {
    fn from((routes, path, panel, selection): (UiRoutes, &Path, GitPanel, Option<&str>)) -> Self {
        Self::from((routes.scheme, path, panel, selection))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NormalizedLegacyRoute(pub Option<String>);

impl From<(RouteCodec, &str)> for NormalizedLegacyRoute {
    fn from((routes, url): (RouteCodec, &str)) -> Self {
        let Some(legacy) = routes.legacy_prefix else {
            return Self(None);
        };
        if !url.starts_with(legacy) {
            return Self(None);
        }
        let parsed = ParsedRoute::from((routes, url));
        let next = match parsed.path {
            Some(path) => BuiltRoute::from((routes, path.as_path(), url))
                .0
                .map(|built| match url.split_once('#') {
                    Some((_, fragment)) if !fragment.is_empty() => format!("{built}#{fragment}"),
                    _ => built,
                }),
            None => Some(format!("{}://", routes.scheme)),
        };
        Self(next)
    }
}

struct PercentDecoded(Option<String>);

impl From<&str> for PercentDecoded {
    fn from(input: &str) -> Self {
        let bytes = input.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%'
                && index + 2 < bytes.len()
                && let (Some(hi), Some(lo)) = (
                    (bytes[index + 1] as char).to_digit(16),
                    (bytes[index + 2] as char).to_digit(16),
                )
            {
                out.push(((hi << 4) | lo) as u8);
                index += 3;
                continue;
            }
            out.push(bytes[index]);
            index += 1;
        }
        Self(String::from_utf8(out).ok())
    }
}

struct QueryParam(Option<String>);

impl From<(&str, &str)> for QueryParam {
    fn from((url, name): (&str, &str)) -> Self {
        let Some((_, rest)) = url.split_once('?') else {
            return Self(None);
        };
        let query = rest.split('#').next().unwrap_or_default();
        let found = form_urlencoded::parse(query.as_bytes()).find_map(|(key, value)| {
            (key == name && !value.is_empty()).then(|| value.into_owned())
        });
        Self(found)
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
            Self(
                Url::parse(raw)
                    .ok()
                    .and_then(|url| PercentDecoded::from(url.path()).0)
                    .map(PathBuf::from),
            )
        }
    }
}

struct RoutePath(Option<PathBuf>);

impl From<(RouteCodec, &str)> for RoutePath {
    fn from((routes, url): (RouteCodec, &str)) -> Self {
        let path = if routes
            .legacy_prefix
            .is_some_and(|legacy| url.starts_with(legacy))
        {
            let Ok(parsed) = Url::parse(url) else {
                return Self(None);
            };
            let Some(mut segments) = parsed.path_segments() else {
                return Self(None);
            };
            let Some(first) = segments.next() else {
                return Self(None);
            };
            if GitPanel::from_route(first).is_none() {
                return Self(None);
            }
            let Some(encoded) = segments.next() else {
                return Self(None);
            };
            let Some(locator) = PercentDecoded::from(encoded).0 else {
                return Self(None);
            };
            let Some(path) = FileUrlPath::from(locator.as_str()).0 else {
                return Self(None);
            };
            path
        } else {
            let prefix = format!("{}://", routes.scheme);
            let Some(head) = url.get(..prefix.len()) else {
                return Self(None);
            };
            if !head.eq_ignore_ascii_case(&prefix) {
                return Self(None);
            }
            let Some(rest) = url.get(prefix.len()..) else {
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
        #[cfg(not(target_arch = "wasm32"))]
        let home = UserHome::current();
        #[cfg(not(target_arch = "wasm32"))]
        let home = home.as_ref().map(UserHome::as_path);
        #[cfg(target_arch = "wasm32")]
        let home: Option<&Path> = None;
        let relative = path.strip_prefix("/~").ok();
        Self(match (home, relative) {
            (Some(home), Some(relative)) => Some(home.join(relative)),
            _ => Some(path),
        })
    }
}

struct RoutePanel(Option<GitPanel>);

impl From<(RouteCodec, &str)> for RoutePanel {
    fn from((routes, url): (RouteCodec, &str)) -> Self {
        let Ok(parsed) = Url::parse(url) else {
            return Self(None);
        };
        if parsed.scheme().eq_ignore_ascii_case(routes.scheme) {
            for (key, value) in parsed.query_pairs() {
                if key == "view" {
                    return Self(GitPanel::from_route(&value));
                }
            }
            return Self(
                QueryParam::from((url, "commit"))
                    .0
                    .map(|_| GitPanel::Commits),
            );
        }
        if routes
            .legacy_prefix
            .is_some_and(|legacy| url.starts_with(legacy))
            && let Some(segment) = parsed
                .path_segments()
                .and_then(|mut segments| segments.next())
            && let Some(panel) = GitPanel::from_route(segment)
        {
            return Self(Some(panel));
        }
        Self(
            QueryParam::from((url, "commit"))
                .0
                .map(|_| GitPanel::Commits),
        )
    }
}

struct RouteSelection(Option<String>);

impl From<(RouteCodec, &str, Option<GitPanel>)> for RouteSelection {
    fn from((routes, url, panel): (RouteCodec, &str, Option<GitPanel>)) -> Self {
        if routes
            .legacy_prefix
            .is_some_and(|legacy| url.starts_with(legacy))
        {
            if panel == Some(GitPanel::Branches) {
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
                    if PercentDecoded::from(*encoded)
                        .0
                        .is_some_and(|decoded| !decoded.starts_with("file:")) =>
                {
                    encoded
                }
                [_, _, encoded, ..] => encoded,
                _ => return Self(None),
            };
            return Self(PercentDecoded::from(*encoded).0);
        }
        let Ok(parsed) = Url::parse(url) else {
            return Self(None);
        };
        if !parsed.scheme().eq_ignore_ascii_case(routes.scheme) {
            return Self(None);
        }
        let key = match panel {
            Some(GitPanel::Commits) => "commit",
            Some(GitPanel::Stash) => "stash",
            _ => return Self(None),
        };
        Self(parsed.query_pairs().find_map(|(name, value)| {
            (name == key && !value.is_empty()).then(|| value.into_owned())
        }))
    }
}
