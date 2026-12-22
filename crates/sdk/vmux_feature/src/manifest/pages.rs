use serde::Deserialize;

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

impl Page {
    pub fn asset_host(&self) -> Result<&str, String> {
        if !self.asset_host.is_empty() {
            return Ok(&self.asset_host);
        }
        let url = if self.manifest_url.is_empty() {
            &self.url
        } else {
            &self.manifest_url
        };
        let Some((scheme, rest)) = url.split_once("://") else {
            return Err(format!("page {} requires an asset host", self.url));
        };
        let host = if scheme == "vmux" {
            rest.split('/').next().unwrap_or_default()
        } else {
            scheme
        };
        if host.is_empty() {
            return Err(format!("page {} requires an asset host", self.url));
        }
        Ok(host)
    }

    pub fn builtin_icon(&self) -> Result<Option<vmux_api::BuiltinIcon>, String> {
        if self.icon.is_empty() {
            return Ok(None);
        }
        let icon = serde_json::from_value(serde_json::Value::String(self.icon.clone()))
            .map_err(|error| format!("invalid page icon for {}: {error}", self.url))?;
        Ok(Some(icon))
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        if self.url.is_empty() {
            return Err("page requires a route".into());
        }
        for url in [&self.url, &self.manifest_url] {
            if url.is_empty() {
                continue;
            }
            let Some((scheme, rest)) = url.split_once("://") else {
                return Err(format!("invalid page route {url}"));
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
                return Err(format!("invalid page route {url}"));
            }
        }
        let asset_host = self.asset_host()?;
        if !asset_host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        {
            return Err(format!("invalid asset host {asset_host} for {}", self.url));
        }
        self.builtin_icon()?;
        if let Some(placement) = &self.placement {
            placement.validate()?;
        }
        if let Some(flag) = &self.flag
            && !crate::flag::Declaration::is_valid_key(flag)
        {
            return Err(format!("invalid page flag key {flag} for {}", self.url));
        }
        Ok(())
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

impl PagePlacement {
    fn validate(&self) -> Result<(), String> {
        if self.group.trim().is_empty() {
            return Err("page placement requires a group".into());
        }
        if let Some(split) = &self.split {
            split.validate()?;
        }
        Ok(())
    }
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

impl PageSplitPreference {
    fn validate(&self) -> Result<(), String> {
        if self.anchor_group.trim().is_empty() || self.allowed_groups.is_empty() {
            return Err("page split requires an anchor and allowed groups".into());
        }
        for (index, group) in self.allowed_groups.iter().enumerate() {
            if group.trim().is_empty() || self.allowed_groups[..index].contains(group) {
                return Err("page split groups must be nonempty and unique".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
pub enum PageSplitAxis {
    Row,
    Column,
}
