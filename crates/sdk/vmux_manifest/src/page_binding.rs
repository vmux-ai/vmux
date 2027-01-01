use std::any::TypeId;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
#[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
use vmux_ecs::page::{PageManifest, PagePlacement, PageReuse, PageSplitAxis, PageSplitPreference};

#[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
use crate::binding::BindingError;
use crate::manifest::Page;
#[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
use crate::manifest::{PageAssetHost, PageBuiltinIcon};

type BindingKey = (TypeId, &'static str);
type ResolvedCell = OnceLock<ResolvedPage>;
type BindingCache = Mutex<HashMap<BindingKey, &'static ResolvedCell>>;

pub(crate) struct ResolvedPage {
    #[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
    pub(crate) declaration: &'static Page,
    pub(crate) permissions: &'static [&'static str],
    #[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
    keywords: &'static [&'static str],
    #[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
    pub(crate) host: OnceLock<Result<PageManifest, BindingError>>,
}

pub(crate) struct ResolvedPageRef(pub(crate) &'static ResolvedPage);

impl From<(TypeId, &'static Page)> for ResolvedPageRef {
    fn from((owner, declaration): (TypeId, &'static Page)) -> Self {
        static PAGES: OnceLock<BindingCache> = OnceLock::new();
        let cell = {
            let mut pages = PAGES
                .get_or_init(|| Mutex::new(HashMap::new()))
                .lock()
                .expect("page binding cache");
            let key = (owner, declaration.url.as_str());
            if let Some(cell) = pages.get(&key) {
                *cell
            } else {
                let cell: &'static ResolvedCell = Box::leak(Box::new(OnceLock::new()));
                pages.insert(key, cell);
                cell
            }
        };
        Self(cell.get_or_init(|| ResolvedPage::from(declaration)))
    }
}

impl From<&'static Page> for ResolvedPage {
    fn from(declaration: &'static Page) -> Self {
        let mut permissions = Vec::new();
        for permission in &declaration.permissions {
            permissions.push(permission.as_str());
        }
        #[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
        let keywords = {
            let mut keywords = Vec::new();
            for keyword in &declaration.keywords {
                keywords.push(keyword.as_str());
            }
            Box::leak(keywords.into_boxed_slice())
        };
        Self {
            #[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
            declaration,
            permissions: Box::leak(permissions.into_boxed_slice()),
            #[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
            keywords,
            #[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
            host: OnceLock::new(),
        }
    }
}

#[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
impl TryFrom<&ResolvedPage> for PageManifest {
    type Error = BindingError;

    fn try_from(resolved: &ResolvedPage) -> Result<Self, BindingError> {
        let page = resolved.declaration;
        let url = if page.manifest_url.is_empty() {
            page.url.as_str()
        } else {
            page.manifest_url.as_str()
        };
        let title = if page.manifest_title.is_empty() {
            page.title.as_str()
        } else {
            page.manifest_title.as_str()
        };
        let asset_host = PageAssetHost::try_from(page)
            .map_err(|error| BindingError::InvalidPageManifest(error.to_string()))?
            .0;
        let icon = PageBuiltinIcon::try_from(page)
            .map_err(|error| BindingError::InvalidPageManifest(error.to_string()))?
            .0;
        let placement = match &page.placement {
            None => PagePlacement::DEFAULT,
            Some(placement) => {
                let reuse = match placement.reuse {
                    crate::manifest::PageReuse::Exact => PageReuse::Exact,
                    crate::manifest::PageReuse::Group => PageReuse::Group,
                    crate::manifest::PageReuse::Route => PageReuse::Route,
                    crate::manifest::PageReuse::Fragmentless => PageReuse::Fragmentless,
                };
                let split = match &placement.split {
                    None => None,
                    Some(split) => {
                        let mut allowed = Vec::new();
                        for group in &split.allowed_groups {
                            allowed.push(group.as_str());
                        }
                        let axis = match split.axis {
                            crate::manifest::PageSplitAxis::Row => PageSplitAxis::Row,
                            crate::manifest::PageSplitAxis::Column => PageSplitAxis::Column,
                        };
                        Some(PageSplitPreference {
                            anchor_group: &split.anchor_group,
                            allowed_groups: Box::leak(allowed.into_boxed_slice()),
                            axis,
                        })
                    }
                };
                PagePlacement {
                    group: &placement.group,
                    auxiliary: placement.auxiliary,
                    refresh: placement.refresh,
                    reuse,
                    split,
                }
            }
        };
        Ok(PageManifest {
            route: &page.url,
            url,
            asset_host,
            owns_subtree: page.owns_subtree,
            title,
            title_message_id: if page.title_message_id.is_empty() {
                None
            } else {
                Some(&page.title_message_id)
            },
            replaces_command: if page.replaces_command.is_empty() {
                None
            } else {
                Some(&page.replaces_command)
            },
            keywords: resolved.keywords,
            icon,
            command_bar: page.command_bar,
            startup: page.startup,
            reports_title: page.reports_title,
            placement,
        })
    }
}

#[cfg(all(test, not(target_os = "ios"), feature = "page-binding"))]
mod tests {
    use std::marker::PhantomData;
    use std::ptr;

    use super::*;
    use crate::{PageBinding, ValidPageBinding};

    struct Feature;

    impl Feature {
        const MANIFEST: crate::manifest::FeatureDeclaration<Self> =
            crate::manifest::FeatureDeclaration {
                source: r#"(pages: [(
                    name: "main", url: "vmux://logical/", title: "Logical",
                    manifest_url: "vmux://document/", manifest_title: "Document", asset_host: "document",
                    owns_subtree: true, permissions: ["Allowed"], keywords: ["find"], icon: "Code",
                    placement: Some((group: "files", reuse: Fragmentless, split: Some((
                        anchor_group: "files", allowed_groups: ["files", "terminal"], axis: Column,
                    )))),
                )])"#,
                cache: || {
                    static CACHE: OnceLock<crate::manifest::FeatureManifest> = OnceLock::new();
                    &CACHE
                },
                cli_commands: &[],
                marker: PhantomData,
            };
    }

    #[test]
    fn cached_metadata_preserves_logical_aliases_permissions_and_placement_behavior() {
        let binding = PageBinding {
            declaration: Feature::MANIFEST,
            selector: Some("main"),
        };
        let manifest = <&'static PageManifest>::try_from(&binding).unwrap();
        assert!(ptr::eq(
            manifest,
            <&'static PageManifest>::try_from(&binding).unwrap()
        ));
        let permissions = <&'static [&'static str]>::try_from(&binding).unwrap();
        assert!(ptr::eq(
            permissions,
            <&'static [&'static str]>::try_from(&binding).unwrap()
        ));
        assert!(
            vmux_ecs::page::PageRouteSpecificity::from((manifest, "vmux://logical/item"))
                .0
                .is_some()
        );
        assert!(
            vmux_ecs::page::PageRouteSpecificity::from((manifest, "vmux://document/item"))
                .0
                .is_some()
        );
        assert!(
            !vmux_ecs::page::PageRouteSpecificity::from((manifest, "vmux://other/item"))
                .0
                .is_some()
        );
        assert!(manifest.placement.reuses(
            "file:///one#new",
            manifest.placement,
            "file:///one#old"
        ));
        assert!(
            !manifest
                .placement
                .reuses("file:///one", manifest.placement, "file:///two")
        );
        assert_eq!(
            manifest.placement.split.unwrap().allowed_groups,
            ["files", "terminal"]
        );
        assert_eq!(manifest.icon, Some(vmux_api::BuiltinIcon::Code));
        ValidPageBinding::try_from((&binding, &["Allowed"][..])).unwrap();
        assert!(ValidPageBinding::try_from((&binding, &["Denied"][..])).is_err());
    }
}
