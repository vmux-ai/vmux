use serde::Deserialize;
use vmux_api::BuiltinIcon;
use vmux_api::flag::ValidFlagKey;

use super::ManifestError;

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Page {
    #[serde(default)]
    pub name: String,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub manifest_url: String,
    #[serde(default)]
    pub manifest_title: String,
    #[serde(default)]
    pub asset_host: String,
    #[serde(default)]
    pub owns_subtree: bool,
    #[serde(default)]
    pub title_message_id: String,
    #[serde(default)]
    pub replaces_command: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub command_bar: bool,
    #[serde(default)]
    pub startup: bool,
    #[serde(default)]
    pub reports_title: bool,
    #[serde(default)]
    pub bookmark: Option<i32>,
    #[serde(default)]
    pub manifest: bool,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub placement: Option<PagePlacement>,
    #[serde(default)]
    pub flag: Option<String>,
}

pub(crate) struct PageAssetHost<'a>(pub(crate) &'a str);

impl<'a> TryFrom<&'a Page> for PageAssetHost<'a> {
    type Error = ManifestError;

    fn try_from(page: &'a Page) -> Result<Self, Self::Error> {
        if !page.asset_host.is_empty() {
            return Ok(Self(&page.asset_host));
        }
        let url = if page.manifest_url.is_empty() {
            &page.url
        } else {
            &page.manifest_url
        };
        let Some((scheme, rest)) = url.split_once("://") else {
            return Err(ManifestError::MissingAssetHost {
                page_url: page.url.clone(),
            });
        };
        let host = if scheme == "vmux" {
            rest.split('/').next().unwrap_or_default()
        } else {
            scheme
        };
        if host.is_empty() {
            return Err(ManifestError::MissingAssetHost {
                page_url: page.url.clone(),
            });
        }
        Ok(Self(host))
    }
}

pub(crate) struct PageBuiltinIcon(pub(crate) Option<BuiltinIcon>);

impl TryFrom<&Page> for PageBuiltinIcon {
    type Error = ManifestError;

    fn try_from(page: &Page) -> Result<Self, Self::Error> {
        if page.icon.is_empty() {
            return Ok(Self(None));
        }
        let icon = serde_json::from_value(serde_json::Value::String(page.icon.clone())).map_err(
            |error| ManifestError::InvalidPageIcon {
                page_url: page.url.clone(),
                detail: error.to_string(),
            },
        )?;
        Ok(Self(Some(icon)))
    }
}

pub(super) struct ValidPage;

impl TryFrom<&Page> for ValidPage {
    type Error = ManifestError;

    fn try_from(page: &Page) -> Result<Self, Self::Error> {
        if page.url.is_empty() {
            return Err(ManifestError::ValidationFailed(
                "page requires a route".into(),
            ));
        }
        for url in [&page.url, &page.manifest_url] {
            if url.is_empty() {
                continue;
            }
            let Some((scheme, rest)) = url.split_once("://") else {
                return Err(ManifestError::ValidationFailed(format!(
                    "invalid page route {url}"
                )));
            };
            if scheme.is_empty()
                || !scheme.starts_with(|character: char| character.is_ascii_alphabetic())
                || !scheme
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte))
                || url
                    .chars()
                    .any(|character| character.is_whitespace() || character.is_control())
                || scheme == "vmux" && rest.split('/').next().unwrap_or_default().is_empty()
            {
                return Err(ManifestError::ValidationFailed(format!(
                    "invalid page route {url}"
                )));
            }
        }
        let asset_host = PageAssetHost::try_from(page)?.0;
        if !asset_host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        {
            return Err(ManifestError::ValidationFailed(format!(
                "invalid asset host {asset_host} for {}",
                page.url
            )));
        }
        PageBuiltinIcon::try_from(page)?;
        if let Some(placement) = &page.placement {
            if placement.group.trim().is_empty() {
                return Err(ManifestError::ValidationFailed(
                    "page placement requires a group".into(),
                ));
            }
            if let Some(split) = &placement.split {
                if split.anchor_group.trim().is_empty() || split.allowed_groups.is_empty() {
                    return Err(ManifestError::ValidationFailed(
                        "page split requires an anchor and allowed groups".into(),
                    ));
                }
                for (index, group) in split.allowed_groups.iter().enumerate() {
                    if group.trim().is_empty() || split.allowed_groups[..index].contains(group) {
                        return Err(ManifestError::ValidationFailed(
                            "page split groups must be nonempty and unique".into(),
                        ));
                    }
                }
            }
        }
        if let Some(flag) = &page.flag
            && ValidFlagKey::try_from(flag.as_str()).is_err()
        {
            return Err(ManifestError::ValidationFailed(format!(
                "invalid page flag key {flag} for {}",
                page.url
            )));
        }
        Ok(Self)
    }
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PagePlacement {
    pub group: String,
    #[serde(default)]
    pub auxiliary: bool,
    #[serde(default)]
    pub refresh: bool,
    #[serde(default)]
    pub reuse: PageReuse,
    #[serde(default)]
    pub split: Option<PageSplitPreference>,
}

#[derive(Clone, Default, Deserialize, PartialEq, Eq)]
pub enum PageReuse {
    #[default]
    Exact,
    Group,
    Route,
    Fragmentless,
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PageSplitPreference {
    pub anchor_group: String,
    pub allowed_groups: Vec<String>,
    pub axis: PageSplitAxis,
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
pub enum PageSplitAxis {
    Row,
    Column,
}
