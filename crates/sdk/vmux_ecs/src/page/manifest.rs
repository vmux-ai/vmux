use bevy_app::{App, Plugin};
use bevy_ecs::prelude::Component;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageManifest {
    pub route: &'static str,
    pub url: &'static str,
    pub asset_host: &'static str,
    pub owns_subtree: bool,
    pub title: &'static str,
    pub title_message_id: Option<&'static str>,
    pub replaces_command: Option<&'static str>,
    pub keywords: &'static [&'static str],
    pub icon: Option<vmux_api::BuiltinIcon>,
    pub command_bar: bool,
    pub startup: bool,
    pub reports_title: bool,
    pub placement: PagePlacement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageRouteSpecificity(pub Option<(bool, usize)>);

impl From<(&PageManifest, &str)> for PageRouteSpecificity {
    fn from((manifest, url): (&PageManifest, &str)) -> Self {
        let primary =
            vmux_api::RoutePattern::new(manifest.route, manifest.owns_subtree).specificity(url);
        let secondary =
            vmux_api::RoutePattern::new(manifest.url, manifest.owns_subtree).specificity(url);
        Self(primary.max(secondary))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageManifestMetadata(pub crate::PageMetadata);

impl From<(&PageManifest, &str)> for PageManifestMetadata {
    fn from((manifest, url): (&PageManifest, &str)) -> Self {
        Self(crate::PageMetadata {
            title: manifest.title.to_string(),
            url: url.to_string(),
            icon: manifest
                .icon
                .map(vmux_api::PageIcon::Builtin)
                .unwrap_or_default(),
            bg_color: None,
        })
    }
}

impl From<(&PageManifest, String)> for PageManifestMetadata {
    fn from((manifest, url): (&PageManifest, String)) -> Self {
        Self(crate::PageMetadata {
            title: manifest.title.to_string(),
            url,
            icon: manifest
                .icon
                .map(vmux_api::PageIcon::Builtin)
                .unwrap_or_default(),
            bg_color: None,
        })
    }
}

impl<'a, I> From<(I, &str, &str)> for PageManifestMetadata
where
    I: IntoIterator<Item = &'a PageManifest>,
{
    fn from((pages, url, fallback_title): (I, &str, &str)) -> Self {
        let manifest = pages
            .into_iter()
            .filter_map(|page| {
                PageRouteSpecificity::from((page, url))
                    .0
                    .map(|spec| (spec, page))
            })
            .max_by_key(|(spec, _)| *spec)
            .map(|(_, page)| page);
        match manifest {
            Some(manifest) => Self::from((manifest, url)),
            None => Self(crate::PageMetadata {
                title: fallback_title.to_string(),
                url: url.to_string(),
                ..Default::default()
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageManifestDocument(pub String);

impl From<&PageManifest> for PageManifestDocument {
    fn from(manifest: &PageManifest) -> Self {
        let host = manifest.asset_host.trim().trim_matches('/');
        let document = if host.is_empty() {
            "index.html".to_string()
        } else {
            format!("{host}/index.html")
        };
        Self(document)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagePlacement {
    pub group: &'static str,
    pub auxiliary: bool,
    pub refresh: bool,
    pub reuse: PageReuse,
    pub split: Option<PageSplitPreference>,
}

impl PagePlacement {
    pub const DEFAULT: Self = Self {
        group: "browser",
        auxiliary: false,
        refresh: false,
        reuse: PageReuse::Exact,
        split: None,
    };

    pub fn reuses(&self, request_url: &str, existing: Self, existing_url: &str) -> bool {
        if self.group != existing.group {
            return false;
        }
        match self.reuse {
            PageReuse::Exact => request_url == existing_url,
            PageReuse::Group => true,
            PageReuse::Route => {
                let Some(request) = vmux_api::VmuxRoute::parse(request_url) else {
                    return false;
                };
                let Some(existing) = vmux_api::VmuxRoute::parse(existing_url) else {
                    return false;
                };
                request.same_page(&existing)
            }
            PageReuse::Fragmentless => {
                let request = request_url.split('#').next().unwrap_or(request_url);
                let existing = existing_url.split('#').next().unwrap_or(existing_url);
                request == existing
            }
        }
    }

    fn resolve_pair<'a>(
        pages: impl IntoIterator<Item = &'a PageManifest>,
        left: &str,
        right: &str,
    ) -> (Self, Self) {
        let mut best_left: Option<((bool, usize), Self)> = None;
        let mut best_right: Option<((bool, usize), Self)> = None;
        for page in pages {
            if let Some(spec) = PageRouteSpecificity::from((page, left)).0
                && best_left.is_none_or(|(best, _)| spec >= best)
            {
                best_left = Some((spec, page.placement));
            }
            if let Some(spec) = PageRouteSpecificity::from((page, right)).0
                && best_right.is_none_or(|(best, _)| spec >= best)
            {
                best_right = Some((spec, page.placement));
            }
        }
        (
            best_left
                .map(|(_, placement)| placement)
                .unwrap_or_default(),
            best_right
                .map(|(_, placement)| placement)
                .unwrap_or_default(),
        )
    }

    pub fn reuses_urls<'a>(
        pages: impl IntoIterator<Item = &'a PageManifest>,
        request_url: &str,
        existing_url: &str,
    ) -> bool {
        let (request, existing) = Self::resolve_pair(pages, request_url, existing_url);
        request.reuses(request_url, existing, existing_url)
    }

    pub fn same_group<'a>(
        pages: impl IntoIterator<Item = &'a PageManifest>,
        left: &str,
        right: &str,
    ) -> bool {
        let (left, right) = Self::resolve_pair(pages, left, right);
        left.group == right.group
    }

    pub fn group_entrypoint<'a>(
        pages: impl IntoIterator<Item = &'a PageManifest>,
        url: &str,
    ) -> bool {
        pages
            .into_iter()
            .any(|page| page.url == url && page.placement.reuse == PageReuse::Group)
    }

    pub fn reports_title<'a>(pages: impl IntoIterator<Item = &'a PageManifest>, url: &str) -> bool {
        pages
            .into_iter()
            .filter_map(|page| {
                PageRouteSpecificity::from((page, url))
                    .0
                    .map(|spec| (spec, page))
            })
            .max_by_key(|(spec, _)| *spec)
            .is_some_and(|(_, page)| page.reports_title)
    }
}

impl<'a, I> From<(I, &str)> for PagePlacement
where
    I: IntoIterator<Item = &'a PageManifest>,
{
    fn from((pages, url): (I, &str)) -> Self {
        pages
            .into_iter()
            .filter_map(|page| {
                PageRouteSpecificity::from((page, url))
                    .0
                    .map(|spec| (spec, page))
            })
            .max_by_key(|(spec, _)| *spec)
            .map(|(_, page)| page.placement)
            .unwrap_or_default()
    }
}

impl Default for PagePlacement {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageReuse {
    #[default]
    Exact,
    Group,
    Route,
    Fragmentless,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageSplitPreference {
    pub anchor_group: &'static str,
    pub allowed_groups: &'static [&'static str],
    pub axis: PageSplitAxis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageSplitAxis {
    Row,
    Column,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostsPage;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartupPage;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedStartupPageUrl(pub String);

impl From<(Option<&PageManifest>, Option<&str>)> for ResolvedStartupPageUrl {
    fn from((startup, candidate): (Option<&PageManifest>, Option<&str>)) -> Self {
        Self(
            candidate
                .map(str::trim)
                .filter(|url| !url.is_empty())
                .or_else(|| startup.map(|page| page.url))
                .unwrap_or_default()
                .to_string(),
        )
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindsEditingChords;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct PrewarmPage {
    scope: PrewarmScope,
    host: Option<&'static str>,
    pub url: &'static str,
    pub title: String,
    pub pool_size: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrewarmScope {
    Exact,
    Host,
    Renderer,
}

impl PrewarmPage {
    pub fn renderer(url: &'static str, title: impl Into<String>, pool_size: usize) -> Self {
        Self {
            scope: PrewarmScope::Renderer,
            host: None,
            url,
            title: title.into(),
            pool_size,
        }
    }

    pub fn exact(url: &'static str, title: impl Into<String>, pool_size: usize) -> Self {
        Self {
            scope: PrewarmScope::Exact,
            host: None,
            url,
            title: title.into(),
            pool_size,
        }
    }

    pub fn host(
        host: &'static str,
        url: &'static str,
        title: impl Into<String>,
        pool_size: usize,
    ) -> Self {
        Self {
            scope: PrewarmScope::Host,
            host: Some(host),
            url,
            title: title.into(),
            pool_size,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrewarmMatch(pub bool);

impl From<(&PrewarmPage, &str)> for PrewarmMatch {
    fn from((page, url): (&PrewarmPage, &str)) -> Self {
        if page.scope == PrewarmScope::Renderer {
            return Self(false);
        }
        if page.url == url {
            return Self(true);
        }
        if page.scope != PrewarmScope::Host {
            return Self(false);
        }
        let Some(host) = page.host else {
            return Self(false);
        };
        let Some((scheme, rest)) = url.split_once("://") else {
            return Self(false);
        };
        let candidate = if scheme.eq_ignore_ascii_case("vmux") {
            rest.split(['/', '?', '#']).next().unwrap_or_default()
        } else {
            scheme
        };
        Self(candidate.eq_ignore_ascii_case(host))
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostedPage {
    pub url: &'static str,
    pub title: &'static str,
    pub owns_subtree: bool,
}

impl HostedPage {
    pub const fn page(url: &'static str, title: &'static str) -> Self {
        Self {
            url,
            title,
            owns_subtree: false,
        }
    }

    pub const fn subtree(url: &'static str, title: &'static str) -> Self {
        Self {
            url,
            title,
            owns_subtree: true,
        }
    }
}

pub struct PageManifestPlugin {
    manifest: PageManifest,
    hosted: Option<HostedPage>,
    route: Option<crate::host_spawn::HostSpawnRoute>,
    alias: Option<HostedPage>,
    prewarm: Option<PrewarmPage>,
}

impl PageManifestPlugin {
    pub const fn new(manifest: PageManifest) -> Self {
        Self {
            manifest,
            hosted: None,
            route: None,
            alias: None,
            prewarm: None,
        }
    }

    pub const fn hosted(mut self, hosted: HostedPage) -> Self {
        self.manifest.owns_subtree = self.manifest.owns_subtree || hosted.owns_subtree;
        self.hosted = Some(hosted);
        self
    }

    pub const fn route(mut self, route: crate::host_spawn::HostSpawnRoute) -> Self {
        self.route = Some(route);
        self
    }

    pub const fn alias(mut self, hosted: HostedPage) -> Self {
        self.alias = Some(hosted);
        self
    }

    pub fn prewarm(mut self, prewarm: PrewarmPage) -> Self {
        self.prewarm = Some(prewarm);
        self
    }
}

impl Plugin for PageManifestPlugin {
    fn build(&self, app: &mut App) {
        let world = app.world_mut();
        if let Some(alias) = self.alias {
            world.spawn(alias);
        }
        if let Some(prewarm) = &self.prewarm {
            world.spawn(prewarm.clone());
        }
        let mut registration = world.spawn(self.manifest);
        if self.manifest.startup {
            registration.insert(StartupPage);
        }
        if let Some(hosted) = self.hosted {
            registration.insert(hosted);
        }
        if let Some(route) = self.route {
            registration.insert(route);
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}
