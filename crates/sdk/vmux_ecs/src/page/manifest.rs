use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Component, Query, With};
use bevy_ecs::system::SystemParam;

use crate::platform::{Host as PageAssets, PageAssetsPlatform};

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

#[derive(Clone, Copy)]
pub struct PageManifestOps<'a>(pub &'a PageManifest);

impl PageManifestOps<'_> {
    pub const fn plugin(self) -> PageManifestPlugin {
        PageManifestPlugin {
            manifest: *self.0,
            hosted: None,
            route: None,
            alias: None,
        }
    }

    pub fn answers_for(self, url: &str) -> bool {
        let permissions = vmux_api::UiEventPermissions {
            url: self.0.url,
            owns_subtree: self.0.owns_subtree,
            permissions: &[],
        };
        vmux_api::page::UiPermissionCheck(&permissions).answers_for(url)
    }

    pub fn routes(self, url: &str) -> bool {
        self.route_specificity(url).is_some()
    }

    pub fn route_specificity(self, url: &str) -> Option<(bool, usize)> {
        let primary =
            vmux_api::RoutePattern::new(self.0.route, self.0.owns_subtree).specificity(url);
        let secondary =
            vmux_api::RoutePattern::new(self.0.url, self.0.owns_subtree).specificity(url);
        primary.max(secondary)
    }

    pub fn metadata_for(self, url: impl Into<String>) -> crate::PageMetadata {
        crate::PageMetadata {
            title: self.0.title.to_string(),
            url: url.into(),
            icon: self
                .0
                .icon
                .map(vmux_api::PageIcon::Builtin)
                .unwrap_or_default(),
            bg_color: None,
        }
    }

    pub fn default_document(self) -> String {
        PageAssets::default_document(self.0.asset_host, "index.html")
    }

    pub fn url(self) -> String {
        vmux_api::VmuxRoute::canonical(self.0.url).unwrap_or_else(|| self.0.url.to_string())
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

#[derive(SystemParam)]
pub struct PagePlacementCatalog<'w, 's> {
    pages: Query<'w, 's, &'static PageManifest>,
}

impl PagePlacementCatalog<'_, '_> {
    pub fn registered(&self, url: &str) -> bool {
        self.pages
            .iter()
            .any(|page| crate::page::PageManifestOps(page).routes(url))
    }

    pub fn resolve(&self, url: &str) -> PagePlacement {
        self.pages
            .iter()
            .filter_map(|page| {
                crate::page::PageManifestOps(page)
                    .route_specificity(url)
                    .map(|spec| (spec, page))
            })
            .max_by_key(|(spec, _)| *spec)
            .map(|(_, page)| page.placement)
            .unwrap_or_default()
    }

    pub fn reuses(&self, request_url: &str, existing_url: &str) -> bool {
        self.resolve(request_url)
            .reuses(request_url, self.resolve(existing_url), existing_url)
    }

    pub fn same_group(&self, left: &str, right: &str) -> bool {
        self.resolve(left).group == self.resolve(right).group
    }

    pub fn group_entrypoint(&self, url: &str) -> bool {
        self.pages
            .iter()
            .any(|page| page.url == url && page.placement.reuse == PageReuse::Group)
    }

    pub fn reports_title(&self, url: &str) -> bool {
        self.pages
            .iter()
            .filter_map(|page| {
                crate::page::PageManifestOps(page)
                    .route_specificity(url)
                    .map(|spec| (spec, page))
            })
            .max_by_key(|(spec, _)| *spec)
            .is_some_and(|(_, page)| page.reports_title)
    }
}

#[derive(SystemParam)]
pub struct PageMetadataCatalog<'w, 's> {
    pages: Query<'w, 's, &'static PageManifest>,
}

impl PageMetadataCatalog<'_, '_> {
    pub fn metadata_for(&self, url: &str, fallback_title: &str) -> crate::PageMetadata {
        let manifest = self
            .pages
            .iter()
            .filter_map(|page| {
                crate::page::PageManifestOps(page)
                    .route_specificity(url)
                    .map(|spec| (spec, page))
            })
            .max_by_key(|(spec, _)| *spec)
            .map(|(_, page)| page);
        match manifest {
            Some(manifest) => crate::page::PageManifestOps(manifest).metadata_for(url),
            None => crate::PageMetadata {
                title: fallback_title.to_string(),
                url: url.to_string(),
                ..Default::default()
            },
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostsPage;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartupPage;

#[derive(SystemParam)]
pub struct StartupPageUrl<'w, 's> {
    pages: Query<'w, 's, &'static PageManifest, With<StartupPage>>,
}

impl StartupPageUrl<'_, '_> {
    pub fn get(&self) -> Option<&'static str> {
        self.pages.single().ok().map(|page| page.url)
    }

    pub fn resolve(&self, candidate: Option<&str>) -> String {
        candidate
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .or_else(|| self.get())
            .unwrap_or_default()
            .to_string()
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

pub struct PrewarmPageOps<'a>(pub &'a PrewarmPage);

impl PrewarmPageOps<'_> {
    pub fn answers_for(&self, url: &str) -> bool {
        if self.0.scope == PrewarmScope::Renderer {
            return false;
        }
        if self.0.url == url {
            return true;
        }
        if self.0.scope != PrewarmScope::Host {
            return false;
        }
        let Some(host) = self.0.host else {
            return false;
        };
        let Some((scheme, rest)) = url.split_once("://") else {
            return false;
        };
        let candidate = if scheme.eq_ignore_ascii_case("vmux") {
            rest.split(['/', '?', '#']).next().unwrap_or_default()
        } else {
            scheme
        };
        candidate.eq_ignore_ascii_case(host)
    }

    pub fn reuses(&self, url: &str) -> bool {
        self.answers_for(url)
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

#[derive(Clone, Copy)]
pub struct HostedPageOps<'a>(pub &'a HostedPage);

impl HostedPageOps<'_> {
    pub fn answers_for(self, url: &str) -> bool {
        vmux_api::RoutePattern::new(self.0.url, self.0.owns_subtree).matches(url)
    }

    pub fn specificity(self, url: &str) -> Option<(bool, usize)> {
        vmux_api::RoutePattern::new(self.0.url, self.0.owns_subtree).specificity(url)
    }
}

pub struct PageManifestPlugin {
    manifest: PageManifest,
    hosted: Option<HostedPage>,
    route: Option<crate::host_spawn::HostSpawnRoute>,
    alias: Option<HostedPage>,
}

impl PageManifestPlugin {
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
}

impl Plugin for PageManifestPlugin {
    fn build(&self, app: &mut App) {
        let world = app.world_mut();
        if let Some(alias) = self.alias {
            world.spawn(alias);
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
