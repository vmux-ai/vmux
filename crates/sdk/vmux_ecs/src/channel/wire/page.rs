use bevy_ecs::component::Component;

use super::{RouteMatch, RouteSpecificity};

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiEventPermissions {
    pub url: &'static str,
    pub owns_subtree: bool,
    pub permissions: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiPermissionAllowed(pub bool);

impl From<(&UiEventPermissions, &str, &str)> for UiPermissionAllowed {
    fn from((page, page_url, permission): (&UiEventPermissions, &str, &str)) -> Self {
        let matched = RouteSpecificity::from(RouteMatch {
            pattern_url: page.url,
            owns_subtree: page.owns_subtree,
            candidate: page_url,
        })
        .0
        .is_some();
        Self(matched && page.permissions.contains(&permission))
    }
}

impl<'p, I> From<(I, &str, &str)> for UiPermissionAllowed
where
    I: IntoIterator<Item = &'p UiEventPermissions>,
{
    fn from((pages, page_url, permission): (I, &str, &str)) -> Self {
        let mut specificity = None;
        let mut allowed = false;
        for page in pages {
            let Some(candidate) = RouteSpecificity::from(RouteMatch {
                pattern_url: page.url,
                owns_subtree: page.owns_subtree,
                candidate: page_url,
            })
            .0
            else {
                continue;
            };
            match specificity {
                Some(current) if candidate < current => {}
                Some(current) if candidate == current => {
                    allowed |= page.permissions.contains(&permission);
                }
                _ => {
                    specificity = Some(candidate);
                    allowed = page.permissions.contains(&permission);
                }
            }
        }
        Self(allowed)
    }
}
